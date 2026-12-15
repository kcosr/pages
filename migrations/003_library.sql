-- The primary owner is a person. A personal root has no membership grants.
CREATE TABLE projects (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    name text NOT NULL CHECK (length(btrim(name)) BETWEEN 1 AND 180),
    owner_id uuid NOT NULL REFERENCES users,
    shared boolean NOT NULL,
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
CREATE TABLE credentials (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id uuid NOT NULL REFERENCES users,
    kind credential_kind NOT NULL,
    ingress text CHECK (ingress IN ('direct','broker')),
    label text NOT NULL,
    secret_hash hash32 NOT NULL UNIQUE,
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
    CHECK ((kind = 'session') = (ingress IS NULL)),
    CHECK (kind <> 'discovery' OR ingress = 'broker'),
    CHECK ((kind = 'agent') = (cardinality(scopes) > 0)),
    CHECK (scopes <@ ARRAY['browse','source','submit','publish','publish_shared','organize']::text[]),
    CHECK (NOT ('publish_shared' = ANY(scopes)) OR 'publish' = ANY(scopes)),
    CHECK (NOT ('publish' = ANY(scopes)) OR 'submit' = ANY(scopes))
);
CREATE INDEX user_credentials ON credentials (user_id, kind) WHERE revoked_at IS NULL;
-- An empty project selection confers no authority. Only an agent may receive scopes.
CREATE TABLE credential_projects (
    credential_id uuid NOT NULL,
    kind credential_kind NOT NULL DEFAULT 'agent' CHECK (kind = 'agent'),
    project_id uuid NOT NULL REFERENCES projects,
    PRIMARY KEY (credential_id, project_id),
    FOREIGN KEY (credential_id, kind) REFERENCES credentials (id, kind)
);
