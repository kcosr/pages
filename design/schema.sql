-- Pages design reference. Run once in an empty disposable PostgreSQL 16+ database.
-- The deployment migration ledger, roles, and grants are described in storage.md.
BEGIN;
CREATE SCHEMA pages;
REVOKE ALL ON SCHEMA pages FROM PUBLIC;
CREATE EXTENSION pg_trgm WITH SCHEMA pages;
SET LOCAL search_path = pages;

CREATE DOMAIN hash32 AS bytea CHECK (octet_length(VALUE) = 32);
CREATE TYPE principal_kind AS ENUM ('user', 'group');
CREATE TYPE grant_role AS ENUM ('viewer', 'contributor', 'manager');
CREATE TYPE item_kind AS ENUM ('folder', 'page');
CREATE TYPE credential_kind AS ENUM ('session', 'agent', 'oauth');
CREATE TYPE decision AS ENUM ('pending', 'published', 'rejected', 'superseded');

-- Lock this singleton before project locks. Configuration contains no secrets.
CREATE TABLE site (
    singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton),
    multi_user boolean NOT NULL DEFAULT false,
    review_new boolean NOT NULL DEFAULT false,
    review_updates boolean NOT NULL DEFAULT true,
    public_links boolean NOT NULL DEFAULT false,
    allow_api_tokens boolean NOT NULL DEFAULT false,
    policy_version bigint NOT NULL DEFAULT 1 CHECK (policy_version > 0),
    access_version bigint NOT NULL DEFAULT 1 CHECK (access_version > 0),
    tenant_id uuid UNIQUE,
    client_id uuid,
    microsoft_enabled boolean NOT NULL DEFAULT false,
    directory_enabled boolean NOT NULL DEFAULT false,
    jit_provisioning boolean NOT NULL DEFAULT true,
    flow_ttl_seconds integer NOT NULL DEFAULT 600 CHECK (flow_ttl_seconds BETWEEN 120 AND 900),
    max_pending_flows integer NOT NULL DEFAULT 10000 CHECK (max_pending_flows BETWEEN 100 AND 100000),
    -- NULL is the explicit "never" selection for complete sign-in group lists only.
    external_membership_ttl_seconds integer DEFAULT 28800
        CHECK (external_membership_ttl_seconds BETWEEN 900 AND 86400),
    directory_refresh_interval_seconds integer NOT NULL DEFAULT 3600
        CHECK (directory_refresh_interval_seconds BETWEEN 300 AND 86400),
    directory_version bigint NOT NULL DEFAULT 1 CHECK (directory_version > 0),
    CHECK (multi_user OR (tenant_id IS NULL AND client_id IS NULL)),
    CHECK (NOT microsoft_enabled OR (tenant_id IS NOT NULL AND client_id IS NOT NULL)),
    CHECK (NOT directory_enabled OR microsoft_enabled)
);
INSERT INTO site DEFAULT VALUES;

CREATE TABLE principals (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    kind principal_kind NOT NULL,
    display_name text NOT NULL CHECK (length(btrim(display_name)) BETWEEN 1 AND 200),
    disabled_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (id, kind)
);
CREATE TABLE users (
    id uuid PRIMARY KEY,
    kind principal_kind NOT NULL DEFAULT 'user' CHECK (kind = 'user'),
    administrator boolean NOT NULL DEFAULT false,
    security_version bigint NOT NULL DEFAULT 1 CHECK (security_version > 0),
    local_login text UNIQUE,
    password_hash text,
    FOREIGN KEY (id, kind) REFERENCES principals (id, kind),
    CHECK ((local_login IS NULL) = (password_hash IS NULL)),
    CHECK (local_login IS NULL OR local_login ~ '^[a-z0-9][a-z0-9_.-]{0,63}$')
);
CREATE TABLE groups (
    id uuid PRIMARY KEY,
    kind principal_kind NOT NULL DEFAULT 'group' CHECK (kind = 'group'),
    source text NOT NULL CHECK (source IN ('local','entra')),
    FOREIGN KEY (id, kind) REFERENCES principals (id, kind),
    UNIQUE (id, source)
);
CREATE TABLE local_members (
    group_id uuid NOT NULL,
    source text NOT NULL DEFAULT 'local' CHECK (source = 'local'),
    user_id uuid NOT NULL REFERENCES users,
    PRIMARY KEY (group_id, user_id),
    FOREIGN KEY (group_id, source) REFERENCES groups (id, source)
);
CREATE INDEX local_groups_for_user ON local_members (user_id, group_id);

-- One installation tenant. Membership observations never contain a user refresh token.
CREATE SEQUENCE observation_seq;
CREATE TABLE entra_users (
    user_id uuid PRIMARY KEY REFERENCES users,
    tenant_id uuid NOT NULL REFERENCES site (tenant_id),
    object_id uuid NOT NULL,
    admission text NOT NULL CHECK (admission IN ('invited','mapped')),
    blocked_at timestamptz,
    directory_version bigint NOT NULL,
    applied_seq bigint NOT NULL DEFAULT 0,
    observation_source text CHECK (observation_source IN ('claims','graph')),
    observed_at timestamptz,
    valid_until timestamptz,
    groups_complete boolean NOT NULL DEFAULT false,
    next_refresh_at timestamptz,
    last_attempt_at timestamptz,
    last_error_code text,
    UNIQUE (tenant_id, object_id),
    UNIQUE (user_id, tenant_id),
    CHECK ((observed_at IS NULL) = (observation_source IS NULL)),
    CHECK (NOT groups_complete OR observed_at IS NOT NULL),
    CHECK (valid_until IS NULL OR (observed_at IS NOT NULL AND valid_until > observed_at)),
    CHECK (observation_source IS DISTINCT FROM 'claims' OR next_refresh_at IS NULL)
);
CREATE INDEX entra_membership_expiry ON entra_users (valid_until, user_id) WHERE valid_until IS NOT NULL;
CREATE INDEX entra_refresh_due ON entra_users (next_refresh_at, user_id) WHERE next_refresh_at IS NOT NULL;
CREATE TABLE entra_groups (
    group_id uuid PRIMARY KEY,
    source text NOT NULL DEFAULT 'entra' CHECK (source = 'entra'),
    tenant_id uuid NOT NULL REFERENCES site (tenant_id),
    object_id uuid NOT NULL,
    allow_sign_in boolean NOT NULL DEFAULT false,
    UNIQUE (tenant_id, object_id),
    UNIQUE (group_id, tenant_id),
    FOREIGN KEY (group_id, source) REFERENCES groups (id, source)
);
CREATE TABLE entra_members (
    user_id uuid NOT NULL,
    group_id uuid NOT NULL,
    tenant_id uuid NOT NULL,
    PRIMARY KEY (user_id, group_id),
    FOREIGN KEY (user_id, tenant_id) REFERENCES entra_users (user_id, tenant_id),
    FOREIGN KEY (group_id, tenant_id) REFERENCES entra_groups (group_id, tenant_id)
);
CREATE INDEX entra_group_users ON entra_members (group_id, user_id);
CREATE TABLE oidc_flows (
    state_hash hash32 PRIMARY KEY,
    browser_hash hash32 NOT NULL,
    sealed_context bytea NOT NULL,
    directory_version bigint NOT NULL,
    sequence_no bigint NOT NULL DEFAULT nextval('observation_seq'),
    return_path text NOT NULL,
    expires_at timestamptz NOT NULL,
    claimed_at timestamptz
);
CREATE INDEX flow_expiry ON oidc_flows (expires_at);

-- The primary owner is a person. A personal root has no membership grants.
CREATE TABLE projects (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    name text NOT NULL CHECK (length(btrim(name)) BETWEEN 1 AND 180),
    owner_id uuid NOT NULL REFERENCES users,
    shared boolean NOT NULL,
    access_version bigint NOT NULL DEFAULT 1,
    tree_version bigint NOT NULL DEFAULT 1,
    UNIQUE (id, shared)
);
CREATE UNIQUE INDEX one_personal_project ON projects (owner_id) WHERE NOT shared;
CREATE TABLE project_members (
    project_id uuid NOT NULL,
    shared boolean NOT NULL DEFAULT true CHECK (shared),
    principal_id uuid NOT NULL REFERENCES principals,
    role grant_role NOT NULL,
    PRIMARY KEY (project_id, principal_id),
    FOREIGN KEY (project_id, shared) REFERENCES projects (id, shared)
);
CREATE INDEX member_projects ON project_members (principal_id, project_id);

-- A project is its virtual root. A NULL parent means a direct child of the root.
CREATE TABLE items (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    project_id uuid NOT NULL REFERENCES projects,
    kind item_kind NOT NULL,
    listed boolean NOT NULL CHECK (kind = 'page' OR listed),
    parent_id uuid,
    parent_kind item_kind NOT NULL DEFAULT 'folder' CHECK (parent_kind = 'folder'),
    title text NOT NULL CHECK (length(btrim(title)) BETWEEN 1 AND 180),
    title_key text NOT NULL CHECK (length(title_key) BETWEEN 1 AND 540),
    created_by uuid NOT NULL REFERENCES users,
    created_at timestamptz NOT NULL DEFAULT now(),
    changed_at timestamptz NOT NULL DEFAULT now(),
    version bigint NOT NULL DEFAULT 1 CHECK (version > 0),
    trash_id uuid,
    UNIQUE (id, kind, listed),
    UNIQUE (project_id, id),
    UNIQUE (project_id, id, kind),
    CHECK (parent_id IS DISTINCT FROM id),
    FOREIGN KEY (project_id, parent_id, parent_kind) REFERENCES items (project_id, id, kind)
);
CREATE UNIQUE INDEX active_sibling_name ON items (project_id, parent_id, title_key)
    NULLS NOT DISTINCT WHERE trash_id IS NULL AND listed;
CREATE INDEX tree_children ON items (project_id, parent_id, kind, title_key, id)
    WHERE trash_id IS NULL;
CREATE INDEX project_title_prefix ON items (project_id, title_key text_pattern_ops)
    WHERE trash_id IS NULL AND listed;
CREATE INDEX item_title_prefix ON items (title_key text_pattern_ops) WHERE trash_id IS NULL AND listed;
CREATE INDEX item_title_trgm ON items USING gin (title_key gin_trgm_ops) WHERE trash_id IS NULL AND listed;
CREATE INDEX item_title_words ON items USING gin (to_tsvector('simple', title_key))
    WHERE trash_id IS NULL AND listed;
CREATE TABLE trash_batches (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    project_id uuid NOT NULL,
    root_id uuid NOT NULL,
    trashed_by uuid NOT NULL REFERENCES users,
    trashed_at timestamptz NOT NULL DEFAULT now(),
    restored_at timestamptz,
    UNIQUE (project_id, id),
    FOREIGN KEY (project_id, root_id) REFERENCES items (project_id, id)
);
ALTER TABLE items ADD FOREIGN KEY (project_id, trash_id) REFERENCES trash_batches (project_id, id);
CREATE INDEX trash_contents ON items (trash_id) WHERE trash_id IS NOT NULL;
CREATE TABLE item_grants (
    item_id uuid NOT NULL REFERENCES items,
    principal_id uuid NOT NULL REFERENCES principals,
    role grant_role NOT NULL,
    PRIMARY KEY (item_id, principal_id)
);
CREATE INDEX grants_for_principal ON item_grants (principal_id, item_id);
CREATE TABLE recent_items (
    user_id uuid NOT NULL REFERENCES users,
    item_id uuid NOT NULL REFERENCES items,
    opened_at timestamptz NOT NULL,
    PRIMARY KEY (user_id, item_id)
);
CREATE INDEX recent_by_user ON recent_items (user_id, opened_at DESC);

-- Preserve IDs for attribution after revocation. Credentials never contain raw secrets.
-- Registration is explicit. Disabling a client invalidates pending requests
-- and revokes its grants. Callback and scope changes require a new registration.
CREATE TABLE oauth_clients (
    client_id text PRIMARY KEY,
    name text NOT NULL CHECK (length(name) BETWEEN 1 AND 100),
    redirect_uri text NOT NULL CHECK (length(redirect_uri) BETWEEN 1 AND 2048),
    client_secret_hash hash32,
    scopes text[] NOT NULL CHECK (cardinality(scopes)>0 AND
        scopes <@ ARRAY['browse','source','submit','publish','publish_shared','organize']),
    enabled boolean NOT NULL DEFAULT true,
    created_at timestamptz NOT NULL DEFAULT now()
);
INSERT INTO oauth_clients(client_id,name,redirect_uri,scopes)
    VALUES ('pages-cli','Pages CLI','http://127.0.0.1/oauth/callback',
        ARRAY['browse','source','submit','publish','publish_shared','organize']);


CREATE TABLE credentials (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id uuid NOT NULL REFERENCES users,
    kind credential_kind NOT NULL,
    oauth_client_id text REFERENCES oauth_clients,
    oauth_resource text,
    label text NOT NULL,
    secret_hash hash32 UNIQUE,
    csrf_hash hash32,
    security_version bigint NOT NULL,
    scopes text[] NOT NULL DEFAULT '{}',
    issued_at timestamptz NOT NULL DEFAULT now(),
    last_used_at timestamptz,
    expires_at timestamptz NOT NULL,
    revoked_at timestamptz,
    UNIQUE (id, kind),
    UNIQUE (id, user_id),
    CHECK (expires_at > issued_at),
    CHECK ((kind = 'session') = (csrf_hash IS NOT NULL)),
    CHECK ((kind = 'oauth') = (oauth_client_id IS NOT NULL)),
    CHECK ((kind = 'oauth') = (oauth_resource IS NOT NULL)),
    CHECK ((kind = 'oauth') = (secret_hash IS NULL)),
    CHECK ((kind <> 'session') = (cardinality(scopes) > 0)),
    CHECK (scopes <@ ARRAY['browse','source','submit','publish','publish_shared','organize']::text[]),
    CHECK (NOT ('publish_shared' = ANY(scopes)) OR 'publish' = ANY(scopes)),
    CHECK (NOT ('publish' = ANY(scopes)) OR 'submit' = ANY(scopes))
);
CREATE INDEX user_credentials ON credentials (user_id, kind) WHERE revoked_at IS NULL;
-- An empty project selection confers no authority. Only an agent may receive scopes.
CREATE TABLE credential_projects (
    credential_id uuid NOT NULL,
    kind credential_kind NOT NULL DEFAULT 'agent' CHECK (kind IN ('agent','oauth')),
    project_id uuid NOT NULL REFERENCES projects,
    PRIMARY KEY (credential_id, project_id),
    FOREIGN KEY (credential_id, kind) REFERENCES credentials (id, kind)
);
CREATE INDEX connected_apps ON credentials(oauth_client_id,user_id) WHERE kind='oauth' AND revoked_at IS NULL;

-- The browser binding and one-time code are stored as separate digests.
-- A code inherits the approving person's security version at consent.
CREATE TABLE oauth_requests (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    client_id text NOT NULL REFERENCES oauth_clients,
    redirect_uri text NOT NULL,
    resource text NOT NULL,
    scopes text[] NOT NULL CHECK (cardinality(scopes)>0),
    state text,
    challenge hash32 NOT NULL,
    browser_hash hash32 NOT NULL,
    initiated_by uuid REFERENCES users,
    expires_at timestamptz NOT NULL,
    code_hash hash32 UNIQUE,
    user_id uuid REFERENCES users,
    security_version bigint,
    project_ids uuid[],
    redeemed_by uuid REFERENCES credentials,
    CHECK (initiated_by IS NULL OR user_id IS NULL OR initiated_by=user_id),
    CHECK ((code_hash IS NULL AND user_id IS NULL AND security_version IS NULL AND project_ids IS NULL AND redeemed_by IS NULL)
        OR (code_hash IS NOT NULL AND user_id IS NOT NULL AND security_version IS NOT NULL
            AND project_ids IS NOT NULL AND cardinality(project_ids) BETWEEN 1 AND 100))
);
CREATE INDEX oauth_request_expiry ON oauth_requests(expires_at);
CREATE INDEX oauth_request_client ON oauth_requests(client_id);
CREATE INDEX oauth_pending ON oauth_requests(initiated_by,expires_at) WHERE redeemed_by IS NULL;

-- A credential is one consent grant. Refresh rotates both secrets without
-- changing the attribution of submissions or ownership of an upload.
CREATE TABLE oauth_tokens (
    credential_id uuid NOT NULL,
    kind credential_kind NOT NULL DEFAULT 'oauth' CHECK (kind='oauth'),
    refresh_hash hash32 PRIMARY KEY,
    access_hash hash32 NOT NULL UNIQUE,
    minted_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    access_expires_at timestamptz NOT NULL,
    expires_at timestamptz NOT NULL,
    rotated_at timestamptz,
    FOREIGN KEY (credential_id,kind) REFERENCES credentials(id,kind),
    CHECK (access_expires_at<=expires_at)
);
CREATE UNIQUE INDEX oauth_current ON oauth_tokens(credential_id) WHERE rotated_at IS NULL;
CREATE INDEX oauth_token_expiry ON oauth_tokens(expires_at);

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
    CHECK (sha256(bytes) = digest)
);
CREATE TABLE packages (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    page_id uuid NOT NULL REFERENCES page_heads,
    manifest_hash hash32 NOT NULL,
    sealed boolean NOT NULL DEFAULT false,
    entry_path text NOT NULL DEFAULT 'index.html' CHECK (entry_path = 'index.html'),
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (page_id, id, sealed),
    UNIQUE (page_id, manifest_hash)
);
CREATE TABLE package_files (
    package_id uuid NOT NULL REFERENCES packages,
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
    submitted_by uuid NOT NULL REFERENCES credentials,
    submitted_at timestamptz NOT NULL DEFAULT now(),
    message text NOT NULL DEFAULT '' CHECK (length(message) <= 2000),
    policy_version bigint NOT NULL,
    review_reason text CHECK (review_reason IN ('policy','scope','requested','first_pending')),
    state decision NOT NULL DEFAULT 'pending',
    decided_by uuid REFERENCES credentials,
    decided_at timestamptz,
    decision_note text CHECK (length(decision_note) <= 2000),
    reviewer_kind credential_kind GENERATED ALWAYS AS
        (CASE WHEN state IN ('published','rejected') AND review_reason IS NOT NULL
              THEN 'session'::credential_kind END) STORED,
    UNIQUE (page_id, id),
    UNIQUE (page_id, id, state),
    FOREIGN KEY (page_id, package_id, sealed) REFERENCES packages (page_id, id, sealed),
    FOREIGN KEY (decided_by, reviewer_kind) REFERENCES credentials (id, kind),
    CHECK ((state = 'pending') = (decided_at IS NULL)),
    CHECK ((state = 'pending') = (decided_by IS NULL)),
    CHECK (review_reason IS NOT NULL OR (state = 'published' AND decided_by = submitted_by))
);
CREATE INDEX review_inbox ON submissions (page_id, submitted_at DESC, id) WHERE state = 'pending';
CREATE INDEX author_submissions ON submissions (submitted_by, submitted_at DESC);
-- The runtime role can update only state, decided_by, decided_at and decision_note.
CREATE FUNCTION decide_once() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION 'expected one pending-to-terminal decision' USING ERRCODE = '23514';
END;
$$;
CREATE TRIGGER terminal_decision BEFORE UPDATE ON submissions
    FOR EACH ROW WHEN (OLD.state <> 'pending' OR NEW.state = 'pending')
    EXECUTE FUNCTION decide_once();
CREATE TABLE publications (
    page_id uuid NOT NULL REFERENCES page_heads,
    revision_no bigint NOT NULL CHECK (revision_no > 0),
    submission_id uuid NOT NULL UNIQUE,
    state decision NOT NULL DEFAULT 'published' CHECK (state = 'published'),
    published_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (page_id, revision_no),
    FOREIGN KEY (page_id, submission_id, state) REFERENCES submissions (page_id, id, state)
);
ALTER TABLE submissions
    ADD FOREIGN KEY (page_id, base_no) REFERENCES publications (page_id, revision_no),
    ADD FOREIGN KEY (page_id, restore_no) REFERENCES publications (page_id, revision_no);
ALTER TABLE page_heads ADD FOREIGN KEY (page_id, live_no) REFERENCES publications (page_id, revision_no);

-- Block every publication of a withdrawn package while retaining its immutable history.
CREATE TABLE withdrawals (
    package_id uuid PRIMARY KEY REFERENCES packages,
    withdrawn_by uuid NOT NULL REFERENCES users,
    withdrawn_at timestamptz NOT NULL DEFAULT now(),
    reason text NOT NULL CHECK (length(reason) BETWEEN 1 AND 500)
);

CREATE TABLE share_links (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    page_id uuid NOT NULL REFERENCES page_heads,
    secret_hash hash32 NOT NULL UNIQUE,
    restricted boolean NOT NULL,
    snapshot_no bigint,
    -- A live link needs a published v1. A snapshot needs that exact publication.
    required_no bigint GENERATED ALWAYS AS (coalesce(snapshot_no, 1)) STORED,
    created_by uuid NOT NULL REFERENCES users,
    created_at timestamptz NOT NULL DEFAULT now(),
    expires_at timestamptz,
    revoked_at timestamptz,
    UNIQUE (id, restricted),
    UNIQUE (page_id, id, restricted),
    FOREIGN KEY (page_id, required_no) REFERENCES publications (page_id, revision_no),
    CHECK (expires_at > created_at)
);
CREATE INDEX active_links ON share_links (page_id) WHERE revoked_at IS NULL;
CREATE TABLE link_recipients (
    link_id uuid NOT NULL,
    restricted boolean NOT NULL DEFAULT true CHECK (restricted),
    principal_id uuid NOT NULL REFERENCES principals,
    PRIMARY KEY (link_id, principal_id),
    FOREIGN KEY (link_id, restricted) REFERENCES share_links (id, restricted)
);

-- Viewer secrets are opaque. The current session or link and ACL must still authorize the read.
CREATE TABLE view_tickets (
    secret_hash hash32 PRIMARY KEY,
    page_id uuid NOT NULL REFERENCES page_heads,
    revision_no bigint,
    draft_id uuid,
    session_id uuid,
    session_kind credential_kind NOT NULL DEFAULT 'session' CHECK (session_kind = 'session'),
    link_id uuid,
    link_restricted boolean,
    issued_at timestamptz NOT NULL DEFAULT now(),
    expires_at timestamptz NOT NULL,
    FOREIGN KEY (page_id, revision_no) REFERENCES publications (page_id, revision_no),
    FOREIGN KEY (page_id, draft_id) REFERENCES submissions (page_id, id),
    FOREIGN KEY (session_id, session_kind) REFERENCES credentials (id, kind),
    FOREIGN KEY (page_id, link_id, link_restricted) REFERENCES share_links (page_id, id, restricted),
    CHECK ((link_id IS NULL) = (link_restricted IS NULL)),
    CHECK (link_restricted IS NOT TRUE OR session_id IS NOT NULL),
    CHECK (num_nonnulls(revision_no, draft_id) = 1),
    CHECK (session_id IS NOT NULL OR link_id IS NOT NULL),
    CHECK (link_id IS NULL OR draft_id IS NULL),
    CHECK (expires_at > issued_at)
);
CREATE INDEX ticket_expiry ON view_tickets (expires_at);

-- Optional page text, populated only for the current publication when enabled.
CREATE TABLE page_text (
    page_id uuid PRIMARY KEY,
    revision_no bigint NOT NULL,
    body text NOT NULL CHECK (octet_length(body) <= 262144),
    folded text NOT NULL CHECK (octet_length(folded) <= 786432),
    document tsvector GENERATED ALWAYS AS (to_tsvector('simple', folded)) STORED,
    FOREIGN KEY (page_id, revision_no) REFERENCES page_heads (page_id, live_no)
        DEFERRABLE INITIALLY DEFERRED
);
CREATE INDEX published_words ON page_text USING gin (document);
CREATE TABLE page_text_errors (
    page_id uuid PRIMARY KEY,
    revision_no bigint NOT NULL CHECK (revision_no > 0),
    generation bigint NOT NULL CHECK (generation > 0),
    attempts integer NOT NULL CHECK (attempts BETWEEN 1 AND 20),
    last_attempt_at timestamptz NOT NULL,
    retry_at timestamptz NOT NULL,
    reason text NOT NULL CHECK (reason IN ('extraction','write')),
    FOREIGN KEY (page_id,revision_no) REFERENCES publications (page_id,revision_no) ON DELETE CASCADE
);
CREATE INDEX page_text_retries ON page_text_errors (retry_at);

-- Temporary transport state. The client sends bytes in the canonical manifest order.
CREATE UNLOGGED TABLE uploads (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    credential_id uuid NOT NULL,
    user_id uuid NOT NULL REFERENCES users,
    project_id uuid NOT NULL REFERENCES projects,
    manifest jsonb NOT NULL CHECK (jsonb_typeof(manifest) = 'array'),
    manifest_hash hash32 NOT NULL,
    total_bytes bigint NOT NULL CHECK (total_bytes > 0),
    expires_at timestamptz NOT NULL,
    sealed_at timestamptz,
    consumed_by uuid UNIQUE REFERENCES submissions,
    FOREIGN KEY (credential_id, user_id) REFERENCES credentials (id, user_id),
    CHECK (consumed_by IS NULL OR sealed_at IS NOT NULL)
);
CREATE INDEX upload_expiry ON uploads (expires_at);
CREATE INDEX user_uploads ON uploads (user_id, expires_at) WHERE consumed_by IS NULL;
CREATE UNLOGGED TABLE upload_chunks (
    upload_id uuid NOT NULL REFERENCES uploads ON DELETE CASCADE,
    chunk_no integer NOT NULL CHECK (chunk_no >= 0),
    bytes bytea NOT NULL CHECK (octet_length(bytes) BETWEEN 1 AND 49152),
    PRIMARY KEY (upload_id, chunk_no)
);

-- The reservation and its receipt commit together. Missing receipts cannot mean success.
CREATE TABLE receipts (
    user_id uuid NOT NULL REFERENCES users,
    credential_id uuid NOT NULL,
    operation_id uuid NOT NULL,
    project_id uuid REFERENCES projects,
    item_id uuid,
    submission_id uuid,
    request_hash hash32 NOT NULL,
    action text NOT NULL,
    result jsonb NOT NULL CHECK (jsonb_typeof(result) = 'object'),
    recorded_at timestamptz NOT NULL DEFAULT now(),
    CHECK (item_id IS NULL OR project_id IS NOT NULL),
    CHECK (submission_id IS NULL OR item_id IS NOT NULL),
    FOREIGN KEY (project_id, item_id) REFERENCES items (project_id, id),
    FOREIGN KEY (item_id, submission_id) REFERENCES submissions (page_id, id),
    FOREIGN KEY (credential_id, user_id) REFERENCES credentials (id, user_id),
    PRIMARY KEY (user_id, operation_id)
);
CREATE TABLE audit_events (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    occurred_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    actor_id uuid REFERENCES users,
    credential_id uuid REFERENCES credentials,
    operation_id uuid,
    event text NOT NULL,
    project_id uuid,
    item_id uuid,
    submission_id uuid,
    details jsonb NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(details) = 'object')
);
CREATE INDEX audit_item ON audit_events (item_id, occurred_at DESC);
CREATE INDEX audit_operation ON audit_events (operation_id) WHERE operation_id IS NOT NULL;
COMMIT;
