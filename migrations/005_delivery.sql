CREATE TABLE share_links (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    page_id uuid NOT NULL REFERENCES page_heads,
    secret_hash hash32 NOT NULL UNIQUE,
    restricted boolean NOT NULL,
    snapshot_no bigint,
    -- The first activation may be any version, including v2 or later.
    listed boolean NOT NULL DEFAULT true CHECK (listed),
    created_by uuid NOT NULL REFERENCES users,
    created_at timestamptz NOT NULL DEFAULT now(),
    expires_at timestamptz,
    revoked_at timestamptz,
    UNIQUE (id, restricted),
    UNIQUE (page_id, id, restricted),
    FOREIGN KEY (page_id, listed) REFERENCES page_heads (page_id, listed),
    FOREIGN KEY (page_id, snapshot_no) REFERENCES publications (page_id, version_no),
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
    version_no bigint,
    draft_id uuid,
    session_id uuid,
    session_kind credential_kind NOT NULL DEFAULT 'session' CHECK (session_kind = 'session'),
    link_id uuid,
    link_restricted boolean,
    history boolean NOT NULL DEFAULT false CHECK (NOT history OR (link_id IS NULL AND version_no IS NOT NULL)),
    issued_at timestamptz NOT NULL DEFAULT now(),
    expires_at timestamptz NOT NULL,
    FOREIGN KEY (page_id, version_no) REFERENCES publications (page_id, version_no),
    FOREIGN KEY (page_id, draft_id) REFERENCES submissions (page_id, id),
    FOREIGN KEY (session_id, session_kind) REFERENCES credentials (id, kind),
    FOREIGN KEY (page_id, link_id, link_restricted) REFERENCES share_links (page_id, id, restricted),
    CHECK ((link_id IS NULL) = (link_restricted IS NULL)),
    CHECK (link_restricted IS NOT TRUE OR session_id IS NOT NULL),
    CHECK (num_nonnulls(version_no, draft_id) = 1),
    CHECK (session_id IS NOT NULL OR link_id IS NOT NULL),
    CHECK (link_id IS NULL OR draft_id IS NULL),
    CHECK (expires_at > issued_at)
);
CREATE INDEX ticket_expiry ON view_tickets (expires_at);

-- Optional page text, populated only for the current publication when enabled.
CREATE TABLE page_text (
    page_id uuid PRIMARY KEY,
    version_no bigint NOT NULL,
    body text NOT NULL CHECK (octet_length(body) <= 262144),
    folded text NOT NULL CHECK (octet_length(folded) <= 786432),
    document tsvector GENERATED ALWAYS AS (to_tsvector('simple', folded)) STORED,
    FOREIGN KEY (page_id, version_no) REFERENCES page_heads (page_id, active_version)
        DEFERRABLE INITIALLY DEFERRED
);
CREATE INDEX published_words ON page_text USING gin (document);
CREATE TABLE page_text_errors (
    page_id uuid PRIMARY KEY,
    version_no bigint NOT NULL CHECK (version_no > 0),
    generation bigint NOT NULL CHECK (generation > 0),
    attempts integer NOT NULL CHECK (attempts BETWEEN 1 AND 20),
    last_attempt_at timestamptz NOT NULL,
    retry_at timestamptz NOT NULL,
    reason text NOT NULL CHECK (reason IN ('extraction','write')),
    FOREIGN KEY (page_id,version_no) REFERENCES publications (page_id,version_no) ON DELETE CASCADE
);
CREATE INDEX page_text_retries ON page_text_errors (retry_at);

-- Temporary transport state. The client sends bytes in the canonical manifest order.
CREATE UNLOGGED TABLE uploads (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    credential_id uuid NOT NULL,
    user_id uuid NOT NULL REFERENCES users,
    project_id uuid NOT NULL REFERENCES projects,
    target_page_id uuid,
    parent_id uuid,
    parent_kind item_kind NOT NULL DEFAULT 'folder' CHECK (parent_kind = 'folder'),
    FOREIGN KEY (project_id, parent_id, parent_kind) REFERENCES items (project_id, id, kind),
    CHECK (num_nonnulls(target_page_id, parent_id) <= 1),
    FOREIGN KEY (project_id, target_page_id) REFERENCES items (project_id, id),
    FOREIGN KEY (target_page_id) REFERENCES page_heads,
    manifest jsonb NOT NULL CHECK (jsonb_typeof(manifest) = 'array'),
    manifest_hash hash32 NOT NULL,
    total_bytes bigint NOT NULL CHECK (total_bytes > 0),
    expires_at timestamptz NOT NULL,
    sealed_at timestamptz,
    consumed_by uuid UNIQUE REFERENCES submissions,
    FOREIGN KEY (credential_id, user_id) REFERENCES credentials (id, user_id),
    CHECK (consumed_by IS NULL OR sealed_at IS NOT NULL)
);
CREATE INDEX upload_parent ON uploads (parent_id);
CREATE INDEX upload_target ON uploads (target_page_id);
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
    FOREIGN KEY (project_id, item_id) REFERENCES items (project_id, id) ON UPDATE CASCADE,
    FOREIGN KEY (item_id, submission_id) REFERENCES submissions (page_id, id),
    FOREIGN KEY (credential_id, user_id) REFERENCES credentials (id, user_id),
    PRIMARY KEY (user_id, operation_id)
);
CREATE INDEX receipt_targets ON receipts (item_id) WHERE item_id IS NOT NULL;

-- Only the database owner can bind an independently provisioned recovery key.
CREATE TABLE recovery_operators (
    user_id uuid PRIMARY KEY REFERENCES users,
    token_hash hash32 NOT NULL UNIQUE,
    security_version bigint NOT NULL,
    disabled_at timestamptz
);

CREATE TABLE recovery_requests (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    project_id uuid NOT NULL REFERENCES projects,
    requested_by uuid NOT NULL REFERENCES users,
    -- The custodian guards the original account version. Preserve all
    -- affected owners for inspection even after the project changes hands.
    old_owner_id uuid NOT NULL REFERENCES users,
    old_owner_ids uuid[] NOT NULL CHECK (array_position(old_owner_ids,NULL) IS NULL
                                         AND old_owner_id = ANY(old_owner_ids)),
    new_owner_id uuid NOT NULL REFERENCES users,
    kind text NOT NULL CHECK (kind IN ('reassign','convert')),
    reason text NOT NULL CHECK (length(btrim(reason)) BETWEEN 1 AND 2000),
    "authorization" text,
    owner_version bigint NOT NULL,
    owner_security_version bigint NOT NULL,
    new_owner_version bigint NOT NULL,
    new_owner_security_version bigint NOT NULL,
    requester_security_version bigint NOT NULL,
    access_version bigint NOT NULL,
    tree_version bigint NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    expires_at timestamptz NOT NULL,
    state text NOT NULL DEFAULT 'pending' CHECK (state IN ('pending','applied','rejected','cancelled')),
    decided_by uuid REFERENCES users,
    decided_at timestamptz,
    CHECK (new_owner_id <> ALL(old_owner_ids)),
    CHECK (expires_at > created_at),
    CHECK (kind <> 'convert' OR length(btrim(coalesce("authorization", ''))) > 0),
    CHECK ((state = 'pending') = (decided_at IS NULL)),
    CHECK ((state = 'pending') = (decided_by IS NULL)),
    CHECK (decided_by <> requested_by AND decided_by <> new_owner_id AND decided_by <> ALL(old_owner_ids))
);
CREATE INDEX recovery_by_project ON recovery_requests (project_id, state);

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
CREATE INDEX audit_project ON audit_events (project_id,id DESC) WHERE project_id IS NOT NULL;

-- A group edit has one audit record, even when many projects use the group.
-- Capture its audience at the time of the edit. New grants cannot expose
-- historical membership changes that concerned only other projects.
CREATE TABLE audit_project_impact (
    project_id uuid NOT NULL REFERENCES projects,
    event_id bigint NOT NULL REFERENCES audit_events,
    PRIMARY KEY(project_id,event_id)
);
