-- The primary owner is a person. A personal root has no membership grants.
CREATE TABLE projects (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    name text NOT NULL CHECK (length(btrim(name)) BETWEEN 1 AND 180),
    owner_id uuid NOT NULL REFERENCES users,
    shared boolean NOT NULL,
    agent_activation text NOT NULL DEFAULT 'human' CHECK (agent_activation IN ('allow','human')),
    suspended_at timestamptz,
    suspension_reason text,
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
    -- Additional owners must be named users, never groups.
    owner_user_id uuid GENERATED ALWAYS AS (CASE WHEN role='owner' THEN principal_id END) STORED REFERENCES users,
    PRIMARY KEY (project_id, principal_id),
    FOREIGN KEY (project_id, shared) REFERENCES projects (id, shared)
);
CREATE INDEX member_projects ON project_members (principal_id, project_id);

-- A project always has one named custodian. Shared projects may have peers
-- with identical authority. Only the personal root uses the custodian alone.
CREATE VIEW project_owners AS
    SELECT id AS project_id, owner_id AS user_id FROM projects
    UNION
    SELECT project_id, principal_id FROM project_members WHERE role='owner';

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
    agent_activation text NOT NULL DEFAULT 'inherit' CHECK (agent_activation IN ('inherit','allow','human')),
    trash_id uuid,
    UNIQUE (id, kind, listed),
    UNIQUE (project_id, id),
    UNIQUE (project_id, id, kind),
    CHECK (parent_id IS DISTINCT FROM id),
    FOREIGN KEY (project_id, parent_id, parent_kind) REFERENCES items (project_id, id, kind) DEFERRABLE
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
        ON UPDATE CASCADE DEFERRABLE
);
ALTER TABLE items ADD FOREIGN KEY (project_id, trash_id) REFERENCES trash_batches (project_id, id) DEFERRABLE;
CREATE INDEX trash_contents ON items (trash_id) WHERE trash_id IS NOT NULL;
CREATE TABLE item_grants (
    item_id uuid NOT NULL REFERENCES items,
    principal_id uuid NOT NULL REFERENCES principals,
    role grant_role NOT NULL CHECK (role <> 'owner'),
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
        scopes <@ ARRAY['browse','source','submit','activate','organize']),
    enabled boolean NOT NULL DEFAULT true,
    created_at timestamptz NOT NULL DEFAULT now()
);
INSERT INTO oauth_clients(client_id,name,redirect_uri,scopes)
    VALUES ('pages-cli','Pages CLI','http://127.0.0.1/oauth/callback',
        ARRAY['browse','source','submit','activate','organize']);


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
    authenticated_at timestamptz NOT NULL DEFAULT now(),
    revocation_reason text,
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
    CHECK (scopes <@ ARRAY['browse','source','submit','activate','organize']::text[]),
    CHECK (NOT ('activate' = ANY(scopes)) OR 'submit' = ANY(scopes))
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
