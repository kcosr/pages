-- Run once per dedicated cluster as the provisioning administrator.
-- Manage credentials separately. None of these roles require superuser.
BEGIN;
CREATE ROLE pages_owner LOGIN;
CREATE ROLE pages_runtime LOGIN;
CREATE ROLE pages_maintenance NOLOGIN;
GRANT pages_maintenance TO pages_owner WITH INHERIT FALSE, SET TRUE;
ALTER ROLE pages_runtime SET lock_timeout = '5s';
ALTER ROLE pages_runtime SET statement_timeout = '30s';
ALTER ROLE pages_runtime SET idle_in_transaction_session_timeout = '30s';
COMMIT;
