CREATE TABLE principals (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    kind principal_kind NOT NULL,
    version bigint NOT NULL DEFAULT 1 CHECK (version > 0),
    display_name text NOT NULL CHECK (length(btrim(display_name)) BETWEEN 1 AND 200),
    disabled_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (id, kind)
);
CREATE TABLE users (
    id uuid PRIMARY KEY,
    kind principal_kind NOT NULL DEFAULT 'user' CHECK (kind = 'user'),
    administrator boolean NOT NULL DEFAULT false,
    ever_administrator boolean NOT NULL DEFAULT false,
    security_version bigint NOT NULL DEFAULT 1 CHECK (security_version > 0),
    local_login text UNIQUE,
    password_hash text,
    FOREIGN KEY (id, kind) REFERENCES principals (id, kind),
    CHECK ((local_login IS NULL) = (password_hash IS NULL)),
    CHECK (local_login IS NULL OR local_login ~ '^[a-z0-9][a-z0-9_.-]{0,63}$')
);
-- Password recovery must remember a prior administrator after demotion.
CREATE FUNCTION record_administrator() RETURNS trigger LANGUAGE plpgsql SET search_path = pg_catalog AS $$
BEGIN
    NEW.ever_administrator := NEW.administrator OR (TG_OP = 'UPDATE' AND OLD.ever_administrator);
    RETURN NEW;
END;
$$;
REVOKE EXECUTE ON FUNCTION record_administrator() FROM PUBLIC;
CREATE TRIGGER administrator_history BEFORE INSERT OR UPDATE OF administrator, ever_administrator
    ON users FOR EACH ROW EXECUTE FUNCTION record_administrator();

CREATE TABLE groups (
    id uuid PRIMARY KEY,
    kind principal_kind NOT NULL DEFAULT 'group' CHECK (kind = 'group'),
    version bigint NOT NULL DEFAULT 1 CHECK (version > 0),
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
    sign_in_after_seq bigint NOT NULL DEFAULT 0,
    observation_source text CHECK (observation_source IN ('claims','graph')),
    observed_at timestamptz,
    valid_until timestamptz,
    groups_complete boolean NOT NULL DEFAULT false,
    next_refresh_at timestamptz,
    refresh_lease_until timestamptz,
    refresh_seq bigint NOT NULL DEFAULT 0,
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
