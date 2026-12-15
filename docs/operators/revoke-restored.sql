-- Run offline, as pages_owner, on the restored database. Reconcile all
-- accounts, local credentials, groups and grants before allowing traffic.
BEGIN;
SELECT singleton FROM pages.site FOR UPDATE;
UPDATE pages.site SET access_version = access_version + 1,
    directory_version = directory_version + 1,
    directory_revision = directory_revision + 1;
UPDATE pages.projects SET access_version = access_version + 1, tree_version = tree_version + 1;
UPDATE pages.users SET security_version = security_version + 1;
UPDATE pages.credentials SET revoked_at = clock_timestamp(), revocation_reason = 'security'
    WHERE revoked_at IS NULL;
UPDATE pages.share_links SET revoked_at = clock_timestamp() WHERE revoked_at IS NULL;
DELETE FROM pages.purge_confirmations;
DELETE FROM pages.view_tickets;
DELETE FROM pages.uploads;
DELETE FROM pages.oidc_flows;
DELETE FROM pages.oauth_requests;
DELETE FROM pages.oauth_tokens;
UPDATE pages.oauth_clients SET enabled=false WHERE client_id <> 'pages-cli';
DELETE FROM pages.entra_members;
UPDATE pages.entra_users SET groups_complete = false, observed_at = NULL, valid_until = NULL,
    observation_source = NULL, refresh_lease_until = NULL, next_refresh_at = CASE
        WHEN (SELECT directory_enabled FROM pages.site) THEN clock_timestamp() END;
INSERT INTO pages.audit_events(event) VALUES ('restore_access_revoked');
COMMIT;
