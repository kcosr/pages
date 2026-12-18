-- Disposable PostgreSQL design fixture. Use psql as pages_owner with the
-- roles from docs/operators/roles.sql already provisioned in an empty database.
-- Include the application migrations directly to keep this model in sync.
-- For an installation use pages db migrate, which also writes the verified ledger.
\set ON_ERROR_STOP on
BEGIN;
\ir ../migrations/001_installation.sql
\ir ../migrations/002_identity.sql
\ir ../migrations/003_library.sql
\ir ../migrations/004_publishing.sql
\ir ../migrations/005_delivery.sql
\ir ../migrations/006_authority.sql
\ir ../migrations/007_private_discards.sql
COMMIT;
