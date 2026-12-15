-- A page can exist before its first publication. Files belong to an immutable package.
CREATE TABLE page_heads (
    page_id uuid PRIMARY KEY,
    kind item_kind NOT NULL DEFAULT 'page' CHECK (kind = 'page'),
    live_no bigint CHECK (live_no > 0),
    listed boolean GENERATED ALWAYS AS (live_no IS NOT NULL) STORED,
    UNIQUE (page_id, live_no),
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

-- A draft has a submission ID but no publication number. Direct writes also have a submission.
CREATE TABLE submissions (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    page_id uuid NOT NULL,
    package_id uuid NOT NULL,
    sealed boolean NOT NULL DEFAULT true CHECK (sealed),
    base_no bigint,
    restore_no bigint,
    replaces_submission_id uuid UNIQUE,
    CHECK (replaces_submission_id IS DISTINCT FROM id),
    submitted_by uuid NOT NULL REFERENCES credentials,
    submitted_at timestamptz NOT NULL DEFAULT now(),
    message text NOT NULL DEFAULT '' CHECK (length(message) <= 2000),
    policy_version bigint NOT NULL,
    review_reason text CHECK (review_reason IN ('policy','scope','requested','first_pending','editor')),
    state decision NOT NULL DEFAULT 'pending',
    review_requested_at timestamptz,
    decided_by uuid REFERENCES credentials,
    decided_at timestamptz,
    decision_note text CHECK (length(decision_note) <= 2000),
    reviewer_kind credential_kind GENERATED ALWAYS AS
        (CASE WHEN state IN ('published','rejected') AND review_reason IS NOT NULL
              THEN 'session'::credential_kind END) STORED,
    UNIQUE (page_id, id),
    UNIQUE (page_id, id, state),
    FOREIGN KEY (page_id, replaces_submission_id) REFERENCES submissions (page_id, id) DEFERRABLE,
    FOREIGN KEY (page_id, package_id, sealed) REFERENCES packages (page_id, id, sealed),
    FOREIGN KEY (decided_by, reviewer_kind) REFERENCES credentials (id, kind),
    CHECK ((state IN ('working','pending')) = (decided_at IS NULL)),
    CHECK ((state IN ('working','pending')) = (decided_by IS NULL)),
    CHECK (state <> 'working' OR review_reason = 'editor'),
    CHECK (review_reason IS NOT NULL OR (state = 'published' AND decided_by = submitted_by))
);
CREATE INDEX working_drafts ON submissions (submitted_by, page_id) WHERE state = 'working';
CREATE INDEX review_inbox ON submissions (page_id, submitted_at DESC, id) WHERE state = 'pending';
CREATE INDEX author_submissions ON submissions (submitted_by, submitted_at DESC);
-- The runtime role can update only state, decided_by, decided_at and decision_note.
CREATE FUNCTION decide_once() RETURNS trigger LANGUAGE plpgsql SET search_path = pg_catalog AS $$
BEGIN
    IF TG_OP = 'INSERT' THEN
        IF NEW.review_requested_at IS NOT NULL OR (NEW.review_reason = 'editor' AND
            (NEW.state <> 'working' OR NOT EXISTS (
                SELECT FROM pages.credentials WHERE id = NEW.submitted_by AND kind = 'session'
            ))) THEN
            RAISE EXCEPTION 'invalid editor submission' USING ERRCODE = '23514';
        END IF;
        RETURN NEW;
    END IF;
    IF OLD.state = 'working' AND NEW.state = 'pending' THEN
        NEW.review_requested_at := clock_timestamp();
    END IF;
    IF (OLD.state = 'working' AND NEW.state IN ('pending','superseded'))
        OR (OLD.state = 'pending' AND NEW.state IN ('published','rejected','superseded')) THEN
        RETURN NEW;
    END IF;
    RAISE EXCEPTION 'invalid submission transition' USING ERRCODE = '23514';
END;
$$;
CREATE TRIGGER terminal_decision BEFORE INSERT OR UPDATE ON submissions
    FOR EACH ROW EXECUTE FUNCTION decide_once();

CREATE TABLE publications (
    page_id uuid NOT NULL REFERENCES page_heads DEFERRABLE,
    revision_no bigint NOT NULL CHECK (revision_no > 0),
    submission_id uuid NOT NULL UNIQUE,
    state decision NOT NULL DEFAULT 'published' CHECK (state = 'published'),
    published_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (page_id, revision_no),
    FOREIGN KEY (page_id, submission_id, state) REFERENCES submissions (page_id, id, state) DEFERRABLE
);
ALTER TABLE submissions
    ADD FOREIGN KEY (page_id, base_no) REFERENCES publications (page_id, revision_no) DEFERRABLE,
    ADD FOREIGN KEY (page_id, restore_no) REFERENCES publications (page_id, revision_no) DEFERRABLE;
ALTER TABLE page_heads ADD FOREIGN KEY (page_id, live_no) REFERENCES publications (page_id, revision_no) DEFERRABLE;

-- Block every publication of a withdrawn package while retaining its immutable history.
CREATE TABLE withdrawals (
    package_id uuid PRIMARY KEY REFERENCES packages DEFERRABLE,
    withdrawn_by uuid NOT NULL REFERENCES users,
    withdrawn_at timestamptz NOT NULL DEFAULT now(),
    reason text NOT NULL CHECK (length(reason) BETWEEN 1 AND 500)
);
