CREATE SCHEMA pages;
REVOKE ALL ON SCHEMA pages FROM PUBLIC;
SET LOCAL search_path = pages, pg_temp;
CREATE EXTENSION pg_trgm WITH SCHEMA pages;

-- Only pages_owner manages the ledger. Runtime verification receives the applied
-- version and checksums through a restricted view.
CREATE TABLE schema_migrations (
    version bigint PRIMARY KEY CHECK (version > 0),
    checksum bytea NOT NULL CHECK (octet_length(checksum) = 32),
    operation_id uuid NOT NULL UNIQUE,
    applied_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    catalog_hash bytea NOT NULL CHECK (octet_length(catalog_hash) = 32)
);
CREATE VIEW installed_schema AS
    SELECT version, checksum, catalog_hash FROM schema_migrations;

CREATE DOMAIN hash32 AS bytea CHECK (octet_length(VALUE) = 32);
CREATE TYPE principal_kind AS ENUM ('user', 'group');
CREATE TYPE grant_role AS ENUM ('viewer', 'contributor', 'manager');
CREATE TYPE item_kind AS ENUM ('folder', 'page');
CREATE TYPE credential_kind AS ENUM ('session', 'agent', 'discovery');
CREATE TYPE decision AS ENUM ('working', 'pending', 'published', 'rejected', 'superseded');

-- Lock this singleton before project locks. Configuration contains no secrets.
CREATE TABLE site (
    singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton),
    multi_user boolean NOT NULL DEFAULT false,
    review_new boolean NOT NULL DEFAULT false,
    review_updates boolean NOT NULL DEFAULT true,
    public_links boolean NOT NULL DEFAULT false,
    direct_agents boolean NOT NULL DEFAULT true,
    index_text boolean NOT NULL DEFAULT false,
    index_generation bigint NOT NULL DEFAULT 1 CHECK (index_generation > 0),
    allow_empty_trash boolean NOT NULL DEFAULT false,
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
    directory_revision bigint NOT NULL DEFAULT 1 CHECK (directory_revision > 0),
    directory_key_hash bytea,
    directory_version bigint NOT NULL DEFAULT 1 CHECK (directory_version > 0),
    CHECK (multi_user OR (tenant_id IS NULL AND client_id IS NULL)),
    CHECK (NOT microsoft_enabled OR (tenant_id IS NOT NULL AND client_id IS NOT NULL)),
    CHECK (NOT directory_enabled OR microsoft_enabled)
);
INSERT INTO site DEFAULT VALUES;

-- Opaque buckets keep sign-in throttling consistent across service instances.
CREATE TABLE rate_windows (
    bucket bytea NOT NULL PRIMARY KEY,
    opens_at timestamptz NOT NULL,
    attempts integer NOT NULL CHECK (attempts > 0)
);
CREATE INDEX rate_windows_opens_at ON rate_windows (opens_at);
