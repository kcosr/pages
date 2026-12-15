-- A page can exist before its first publication. Files belong to an immutable package.
CREATE TABLE page_heads (
    page_id uuid PRIMARY KEY,
    kind item_kind NOT NULL DEFAULT 'page' CHECK (kind = 'page'),
    active_version bigint CHECK (active_version > 0),
    listed boolean GENERATED ALWAYS AS (active_version IS NOT NULL) STORED,
    activation_no bigint NOT NULL DEFAULT 0 CHECK (activation_no >= 0),
    CHECK ((active_version IS NULL) = (activation_no = 0)),
    UNIQUE (page_id, listed),
    UNIQUE (page_id, active_version),
    FOREIGN KEY (page_id, kind, listed) REFERENCES items (id, kind, listed)
        DEFERRABLE INITIALLY DEFERRED
);
CREATE TABLE blobs (
    digest hash32 PRIMARY KEY,
    bytes bytea NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    CHECK (sha256(bytes) = digest)
);
CREATE TABLE packages (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    page_id uuid NOT NULL REFERENCES page_heads DEFERRABLE,
    manifest_hash hash32 NOT NULL,
    sealed boolean NOT NULL DEFAULT false,
    entry_path text NOT NULL DEFAULT 'index.html' CHECK (entry_path = 'index.html'),
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (page_id, id, sealed),
    UNIQUE (page_id, manifest_hash)
);
CREATE TABLE package_files (
    package_id uuid NOT NULL REFERENCES packages DEFERRABLE,
    path text NOT NULL CHECK (octet_length(path) BETWEEN 1 AND 512),
    media_type text NOT NULL,
    digest hash32 NOT NULL REFERENCES blobs,
    PRIMARY KEY (package_id, path)
);
CREATE INDEX blob_references ON package_files (digest);
ALTER TABLE packages ADD FOREIGN KEY (id, entry_path) REFERENCES package_files (package_id, path)
    DEFERRABLE INITIALLY DEFERRED;

-- The service can insert files before sealing and can update only packages.sealed.
-- Lock against a concurrent seal. Deny UPDATE/DELETE on package_files and blobs by grant.
CREATE FUNCTION guard_package() RETURNS trigger LANGUAGE plpgsql SET search_path = pg_catalog AS $$
BEGIN
    IF TG_TABLE_NAME = 'package_files' THEN
        PERFORM 1 FROM pages.packages WHERE id = NEW.package_id AND NOT sealed FOR UPDATE;
        IF NOT FOUND THEN
            RAISE EXCEPTION 'package is sealed or missing' USING ERRCODE = '23514';
        END IF;
    ELSIF OLD.sealed OR NOT NEW.sealed THEN
        RAISE EXCEPTION 'only a first seal is allowed' USING ERRCODE = '23514';
    END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER open_manifest BEFORE INSERT ON package_files
    FOR EACH ROW EXECUTE FUNCTION guard_package();
CREATE TRIGGER seal_once BEFORE UPDATE ON packages
    FOR EACH ROW EXECUTE FUNCTION guard_package();

-- Unnumbered working copies belong to the editing user. Saving a version assigns
-- a permanent number under the page lock. Even discarded numbers stay reserved.
CREATE TABLE submissions (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    page_id uuid NOT NULL,
    package_id uuid NOT NULL,
    sealed boolean NOT NULL DEFAULT true CHECK (sealed),
    base_version bigint,
    base_activation bigint NOT NULL DEFAULT 0 CHECK (base_activation >= 0),
    CHECK ((base_version IS NULL) = (base_activation = 0)),
    replaces_submission_id uuid UNIQUE,
    CHECK (replaces_submission_id IS DISTINCT FROM id),
    submitted_by uuid NOT NULL REFERENCES credentials,
    submitted_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    message text NOT NULL DEFAULT '' CHECK (length(message) <= 2000),
    version_no bigint CHECK (version_no > 0),
    state version_state NOT NULL DEFAULT 'saved',
    CHECK (state = 'discarded' OR (state = 'working') = (version_no IS NULL)),
    UNIQUE (page_id, id),
    UNIQUE (page_id, version_no),
    UNIQUE (page_id, id, version_no, state),
    FOREIGN KEY (page_id, replaces_submission_id) REFERENCES submissions (page_id, id) DEFERRABLE,
    FOREIGN KEY (page_id, package_id, sealed) REFERENCES packages (page_id, id, sealed)
);
CREATE INDEX working_drafts ON submissions (submitted_by, page_id) WHERE state = 'working';
CREATE INDEX inactive_versions ON submissions (page_id, submitted_at DESC, id) WHERE state = 'saved';
CREATE INDEX author_submissions ON submissions (submitted_by, submitted_at DESC);
CREATE FUNCTION guard_version() RETURNS trigger LANGUAGE plpgsql SET search_path = pg_catalog AS $$
BEGIN
    IF TG_OP = 'INSERT' THEN
        IF NEW.state = 'working' AND NOT EXISTS (
                SELECT FROM pages.credentials WHERE id = NEW.submitted_by AND kind = 'session'
        ) THEN
            RAISE EXCEPTION 'a private draft needs a session' USING ERRCODE = '23514';
        END IF;
        RETURN NEW;
    END IF;
    IF OLD.state = 'working' AND NEW.state = 'saved' THEN
        NEW.submitted_at := clock_timestamp();
        RETURN NEW;
    END IF;
    IF OLD.version_no IS NOT DISTINCT FROM NEW.version_no AND
       ((OLD.state = 'working' AND NEW.state = 'discarded')
         OR (OLD.state = 'saved' AND NEW.state IN ('activated','discarded'))) THEN
        RETURN NEW;
    END IF;
    RAISE EXCEPTION 'invalid version transition' USING ERRCODE = '23514';
END;
$$;
CREATE TRIGGER version_transition BEFORE INSERT OR UPDATE ON submissions
    FOR EACH ROW EXECUTE FUNCTION guard_version();

-- One immutable publication per version that has ever gone live. This is the
-- only set eligible for historical viewer tickets and snapshot links.
CREATE TABLE publications (
    page_id uuid NOT NULL REFERENCES page_heads DEFERRABLE,
    version_no bigint NOT NULL CHECK (version_no > 0),
    submission_id uuid NOT NULL UNIQUE,
    state version_state NOT NULL DEFAULT 'activated' CHECK (state = 'activated'),
    published_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (page_id, version_no),
    FOREIGN KEY (page_id, submission_id, version_no, state)
        REFERENCES submissions (page_id, id, version_no, state) DEFERRABLE
);
CREATE TABLE activations (
    page_id uuid NOT NULL,
    activation_no bigint NOT NULL CHECK (activation_no > 0),
    version_no bigint NOT NULL,
    activated_by uuid NOT NULL REFERENCES credentials,
    activated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (page_id, activation_no),
    UNIQUE (page_id, activation_no, version_no),
    FOREIGN KEY (page_id, version_no) REFERENCES publications (page_id, version_no) DEFERRABLE
);
ALTER TABLE submissions
    ADD FOREIGN KEY (page_id, base_version) REFERENCES publications (page_id, version_no) DEFERRABLE,
    ADD FOREIGN KEY (page_id, base_activation, base_version)
        REFERENCES activations (page_id, activation_no, version_no) DEFERRABLE;
ALTER TABLE page_heads ADD FOREIGN KEY (page_id, activation_no, active_version)
    REFERENCES activations (page_id, activation_no, version_no) DEFERRABLE;

-- Block every publication of a withdrawn package while retaining its immutable history.
CREATE TABLE withdrawals (
    package_id uuid PRIMARY KEY REFERENCES packages DEFERRABLE,
    withdrawn_by uuid NOT NULL REFERENCES users,
    withdrawn_at timestamptz NOT NULL DEFAULT now(),
    reason text NOT NULL CHECK (length(reason) BETWEEN 1 AND 500)
);
