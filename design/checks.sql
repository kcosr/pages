-- Run after schema.sql in a fresh, disposable database. No application logic is simulated.
BEGIN;
SET LOCAL search_path = pages;

DO $deployment$
BEGIN
    IF NOT EXISTS (
        SELECT FROM site WHERE NOT multi_user AND NOT public_links AND NOT allow_api_tokens AND NOT allow_team_activation
        AND NOT microsoft_enabled AND NOT directory_enabled
        AND tenant_id IS NULL AND client_id IS NULL
    ) THEN
        RAISE EXCEPTION 'Expected a private single-user installation';
    END IF;
    BEGIN
        UPDATE site SET tenant_id = gen_random_uuid();
        RAISE EXCEPTION 'Single-user installation accepted directory configuration';
    EXCEPTION WHEN check_violation THEN NULL;
    END;
    BEGIN
        UPDATE site SET tenant_id = gen_random_uuid(), client_id = gen_random_uuid(),
            microsoft_enabled = true;
        RAISE EXCEPTION 'Single-user installation enabled Microsoft sign-in';
    EXCEPTION WHEN check_violation THEN NULL;
    END;
    UPDATE site SET multi_user = true, access_version = access_version + 1;
    IF NOT EXISTS (SELECT FROM site WHERE multi_user AND NOT microsoft_enabled AND NOT directory_enabled) THEN
        RAISE EXCEPTION 'Enabling multiple users must leave Microsoft integration off';
    END IF;
END;
$deployment$;

DO $microsoft$
DECLARE
    invalid integer;
BEGIN
    IF NOT EXISTS (
        SELECT FROM site WHERE NOT microsoft_enabled AND NOT directory_enabled
        AND external_membership_ttl_seconds = 28800 AND directory_refresh_interval_seconds = 3600
        AND flow_ttl_seconds = 600 AND max_pending_flows = 10000 AND jit_provisioning
    ) THEN
        RAISE EXCEPTION 'Unexpected Microsoft configuration defaults';
    END IF;
    BEGIN
        UPDATE site SET microsoft_enabled = true;
        RAISE EXCEPTION 'Microsoft enabled without a tenant and client';
    EXCEPTION WHEN check_violation THEN NULL;
    END;
    BEGIN
        UPDATE site SET directory_enabled = true;
        RAISE EXCEPTION 'Graph enabled without Microsoft sign-in';
    EXCEPTION WHEN check_violation THEN NULL;
    END;
    UPDATE site SET tenant_id = gen_random_uuid(), client_id = gen_random_uuid(),
        microsoft_enabled = true, external_membership_ttl_seconds = 900,
        directory_refresh_interval_seconds = 300, flow_ttl_seconds = 120, max_pending_flows = 100;
    UPDATE site SET external_membership_ttl_seconds = NULL;
    UPDATE site SET directory_enabled = true, external_membership_ttl_seconds = 86400,
        directory_refresh_interval_seconds = 86400, flow_ttl_seconds = 900, max_pending_flows = 100000;
    FOREACH invalid IN ARRAY ARRAY[899,86401] LOOP
        BEGIN
            UPDATE site SET external_membership_ttl_seconds = invalid;
            RAISE EXCEPTION 'Invalid membership lifetime accepted';
        EXCEPTION WHEN check_violation THEN NULL;
        END;
    END LOOP;
    FOREACH invalid IN ARRAY ARRAY[299,86401] LOOP
        BEGIN
            UPDATE site SET directory_refresh_interval_seconds = invalid;
            RAISE EXCEPTION 'Invalid Graph interval accepted';
        EXCEPTION WHEN check_violation THEN NULL;
        END;
    END LOOP;
    FOREACH invalid IN ARRAY ARRAY[119,901] LOOP
        BEGIN
            UPDATE site SET flow_ttl_seconds = invalid;
            RAISE EXCEPTION 'Invalid sign-in flow lifetime accepted';
        EXCEPTION WHEN check_violation THEN NULL;
        END;
    END LOOP;
    FOREACH invalid IN ARRAY ARRAY[99,100001] LOOP
        BEGIN
            UPDATE site SET max_pending_flows = invalid;
            RAISE EXCEPTION 'Invalid pending flow limit accepted';
        EXCEPTION WHEN check_violation THEN NULL;
        END;
    END LOOP;
    UPDATE site SET microsoft_enabled = DEFAULT, directory_enabled = DEFAULT, tenant_id = DEFAULT,
        client_id = DEFAULT, external_membership_ttl_seconds = DEFAULT,
        directory_refresh_interval_seconds = DEFAULT, flow_ttl_seconds = DEFAULT, max_pending_flows = DEFAULT;
END;
$microsoft$;

DO $checks$
DECLARE
    person uuid := gen_random_uuid();
    team uuid := gen_random_uuid();
    tenant uuid := gen_random_uuid();
    library uuid := gen_random_uuid();
    other_library uuid := gen_random_uuid();
    agent uuid := gen_random_uuid();
    browser uuid := gen_random_uuid();
    agent2 uuid := gen_random_uuid();
    operation uuid := gen_random_uuid();
    restricted_link uuid := gen_random_uuid();
    page_a uuid := gen_random_uuid();
    page_b uuid := gen_random_uuid();
    bundle uuid := gen_random_uuid();
    draft uuid := gen_random_uuid();
    bytes bytea := convert_to('<title>Star atlas</title>', 'UTF8');
BEGIN
    INSERT INTO principals (id, kind, display_name)
        VALUES (person, 'user', 'Reader'), (team, 'group', 'Observatory');
    INSERT INTO users (id) VALUES (person);
    INSERT INTO groups (id, source) VALUES (team, 'entra');
    UPDATE site SET tenant_id = tenant;
    INSERT INTO entra_users (user_id, tenant_id, object_id, admission, directory_version)
        VALUES (person, tenant, gen_random_uuid(), 'invited', 1);
    UPDATE entra_users SET observation_source = 'claims', observed_at = now(),
        valid_until = now() + interval '8 hours', groups_complete = true WHERE user_id = person;
    BEGIN
        UPDATE entra_users SET next_refresh_at = now() WHERE user_id = person;
        RAISE EXCEPTION 'A sign-in observation scheduled a background refresh';
    EXCEPTION WHEN check_violation THEN NULL;
    END;
    UPDATE entra_users SET observation_source = 'graph', observed_at = now(),
        valid_until = NULL, next_refresh_at = now() + interval '1 hour' WHERE user_id = person;
    BEGIN
        INSERT INTO entra_groups (group_id, tenant_id, object_id) VALUES (team, gen_random_uuid(), gen_random_uuid());
        RAISE EXCEPTION 'An external group belonged to an unconfigured tenant';
    EXCEPTION WHEN foreign_key_violation THEN NULL;
    END;
    INSERT INTO projects (id, name, owner_id, shared)
        VALUES (library, 'Personal', person, false), (other_library, 'Shared', person, true);
    BEGIN
        INSERT INTO project_members (project_id, principal_id, role) VALUES (library, team, 'viewer');
        RAISE EXCEPTION 'A personal project accepted a member';
    EXCEPTION WHEN foreign_key_violation THEN NULL;
    END;
    BEGIN
        INSERT INTO project_members (project_id, principal_id, role) VALUES (other_library, team, 'owner');
        RAISE EXCEPTION 'A group became a project owner';
    EXCEPTION WHEN foreign_key_violation THEN NULL;
    END;
    BEGIN
        INSERT INTO local_members (group_id, user_id) VALUES (team, person);
        RAISE EXCEPTION 'An external group accepted manual membership';
    EXCEPTION WHEN foreign_key_violation THEN NULL;
    END;

    -- Two pages can have the same title before activation.
    INSERT INTO items (id, project_id, kind, title, title_key, created_by, listed)
        VALUES (page_a, library, 'page', 'Star atlas', 'star atlas', person, false),
               (page_b, library, 'page', 'STAR ATLAS', 'star atlas', person, false);
    INSERT INTO page_heads (page_id) VALUES (page_a), (page_b);
    BEGIN
        INSERT INTO item_grants (item_id, principal_id, role) VALUES (page_a, person, 'owner');
        RAISE EXCEPTION 'A page grant assigned project ownership';
    EXCEPTION WHEN check_violation THEN NULL;
    END;
    BEGIN
        UPDATE items SET parent_id = page_a WHERE id = page_b;
        RAISE EXCEPTION 'A page became a folder';
    EXCEPTION WHEN foreign_key_violation THEN NULL;
    END;
    BEGIN
        INSERT INTO blobs VALUES (sha256('wrong'::bytea), bytes);
        RAISE EXCEPTION 'Incorrect blob hash was accepted';
    EXCEPTION WHEN check_violation THEN NULL;
    END;
    INSERT INTO blobs VALUES (sha256(bytes), bytes);
    INSERT INTO packages (id, page_id, manifest_hash) VALUES (bundle, page_a, sha256('manifest'::bytea));
    INSERT INTO package_files VALUES (bundle, 'index.html', 'text/html', sha256(bytes));
    UPDATE packages SET sealed = true WHERE id = bundle;
    BEGIN
        INSERT INTO package_files VALUES (bundle, 'extra.html', 'text/html', sha256(bytes));
        RAISE EXCEPTION 'A file was added to a sealed manifest';
    EXCEPTION WHEN check_violation THEN NULL;
    END;
    BEGIN
        UPDATE packages SET sealed = false WHERE id = bundle;
        RAISE EXCEPTION 'A sealed package was reopened';
    EXCEPTION WHEN check_violation THEN NULL;
    END;
    SET CONSTRAINTS ALL IMMEDIATE;
    BEGIN
        INSERT INTO packages (page_id, manifest_hash) VALUES (page_b, sha256('empty'::bytea));
        RAISE EXCEPTION 'A package without an entry file was accepted';
    EXCEPTION WHEN foreign_key_violation THEN NULL;
    END;
    INSERT INTO credentials (id, user_id, kind, label, secret_hash, security_version, scopes, expires_at)
        VALUES (agent, person, 'agent', 'Test CLI', sha256('mock token'::bytea), 1,
                ARRAY['submit','activate'], now() + interval '1 day');
    INSERT INTO credential_projects (credential_id, project_id) VALUES (agent, library), (agent, other_library);
    BEGIN
        INSERT INTO credentials (user_id, kind, label, secret_hash, security_version, scopes, expires_at)
            VALUES (person, 'agent', 'Incomplete authority', sha256('bad scope'::bytea), 1,
                    ARRAY['activate'], now() + interval '1 day');
        RAISE EXCEPTION 'Activation was granted without submit';
    EXCEPTION WHEN check_violation THEN NULL;
    END;
    INSERT INTO credentials (id, user_id, kind, label, secret_hash, security_version, scopes, expires_at)
        VALUES (agent2, person, 'agent', 'Replacement', sha256('second'::bytea), 1,
                ARRAY['submit','activate'], now() + interval '1 day');
    INSERT INTO credential_projects (credential_id, project_id) VALUES (agent2, library);
    INSERT INTO credentials (id, user_id, kind, label, secret_hash, security_version, csrf_hash, expires_at)
        VALUES (browser, person, 'session', 'Test session', sha256('mock cookie'::bytea), 1,
                sha256('mock csrf'::bytea), now() + interval '1 hour');
    INSERT INTO submissions (id, page_id, package_id, submitted_by, version_no, state)
        VALUES (draft, page_a, bundle, agent, 1, 'saved');
    BEGIN
        INSERT INTO publications (page_id, version_no, submission_id) VALUES (page_a, 1, draft);
        RAISE EXCEPTION 'A saved version was recorded as active';
    EXCEPTION WHEN foreign_key_violation THEN NULL;
    END;
    BEGIN
        INSERT INTO submissions (page_id, package_id, submitted_by, version_no, state)
            VALUES (page_a, bundle, browser, 1, 'saved');
        RAISE EXCEPTION 'A version number was reused on the same page';
    EXCEPTION WHEN unique_violation THEN NULL;
    END;
    BEGIN
        INSERT INTO submissions (page_id, package_id, submitted_by, base_activation, version_no, state)
            VALUES (page_a, bundle, browser, 1, 2, 'saved');
        RAISE EXCEPTION 'A base activation was accepted without its version';
    EXCEPTION WHEN check_violation THEN NULL;
    END;
    BEGIN
        UPDATE submissions SET version_no = 2 WHERE id = draft;
        RAISE EXCEPTION 'A saved version was renumbered';
    EXCEPTION WHEN check_violation THEN NULL;
    END;
    BEGIN
        INSERT INTO share_links (page_id, secret_hash, restricted, snapshot_no, created_by)
            VALUES (page_a, sha256('inactive'::bytea), false, 1, person);
        RAISE EXCEPTION 'A link pinned a never-activated version';
    EXCEPTION WHEN foreign_key_violation THEN NULL;
    END;
    BEGIN
        INSERT INTO share_links (page_id, secret_hash, restricted, created_by)
            VALUES (page_a, sha256('too soon'::bytea), false, person);
        RAISE EXCEPTION 'A live link targeted a never-activated page';
    EXCEPTION WHEN foreign_key_violation THEN NULL;
    END;
    SET CONSTRAINTS ALL DEFERRED;
    UPDATE submissions SET state = 'activated' WHERE id = draft;
    INSERT INTO publications (page_id, version_no, submission_id) VALUES (page_a, 1, draft);
    INSERT INTO activations (page_id, activation_no, version_no, activated_by)
        VALUES (page_a, 1, 1, browser);
    UPDATE items SET listed = true WHERE id = page_a;
    UPDATE page_heads SET active_version = 1, activation_no = 1 WHERE page_id = page_a;
    SET CONSTRAINTS ALL IMMEDIATE;
    BEGIN
        INSERT INTO activations (page_id, activation_no, version_no, activated_by)
            VALUES (page_a, 1, 1, agent);
        RAISE EXCEPTION 'An activation number was reused';
    EXCEPTION WHEN unique_violation THEN NULL;
    END;
    BEGIN
        INSERT INTO activations (page_id, activation_no, version_no, activated_by)
            VALUES (page_a, 2, 2, browser);
        RAISE EXCEPTION 'An activation targeted a missing version';
    EXCEPTION WHEN foreign_key_violation THEN NULL;
    END;
    BEGIN
        UPDATE items SET listed = true WHERE id = page_b;
        RAISE EXCEPTION 'A duplicate active root title was accepted';
    EXCEPTION WHEN unique_violation THEN NULL;
    END;
    BEGIN
        UPDATE items SET listed = true, title = 'Comets', title_key = 'comets' WHERE id = page_b;
        RAISE EXCEPTION 'A never-activated page entered the library';
    EXCEPTION WHEN foreign_key_violation THEN NULL;
    END;
    BEGIN
        UPDATE submissions SET state = 'discarded' WHERE id = draft;
        RAISE EXCEPTION 'An activated version was discarded';
    EXCEPTION WHEN check_violation THEN NULL;
    END;
    INSERT INTO page_text (page_id, version_no, body, folded) VALUES (page_a, 1, 'Star atlas', 'star atlas');
    BEGIN
        UPDATE page_text SET version_no = 2 WHERE page_id = page_a;
        RAISE EXCEPTION 'A non-current body was indexed';
    EXCEPTION WHEN foreign_key_violation THEN NULL;
    END;
    INSERT INTO share_links (page_id, secret_hash, restricted, snapshot_no, created_by)
        VALUES (page_a, sha256('live'::bytea), false, 1, person);
    INSERT INTO share_links (id, page_id, secret_hash, restricted, created_by)
        VALUES (restricted_link, page_a, sha256('restricted'::bytea), true, person);
    INSERT INTO link_recipients (link_id, principal_id) VALUES (restricted_link, person);
    BEGIN
        INSERT INTO view_tickets (secret_hash, page_id, version_no, link_id, link_restricted, expires_at)
            VALUES (sha256('anonymous'::bytea), page_a, 1, restricted_link, true, now() + interval '1 minute');
        RAISE EXCEPTION 'A restricted link got an anonymous ticket';
    EXCEPTION WHEN check_violation THEN NULL;
    END;
    INSERT INTO receipts (user_id, credential_id, operation_id, project_id, item_id, submission_id,
                          request_hash, action, result)
        VALUES (person, agent, operation, library, page_a, draft, sha256('request'::bytea), 'create_page', '{}');
    BEGIN
        INSERT INTO receipts (user_id, credential_id, operation_id, project_id, item_id, submission_id,
                              request_hash, action, result)
            VALUES (person, agent2, operation, library, page_a, draft, sha256('request'::bytea), 'create_page', '{}');
        RAISE EXCEPTION 'Replacing a token admitted a duplicate receipt';
    EXCEPTION WHEN unique_violation THEN NULL;
    END;
    BEGIN
        INSERT INTO receipts (user_id, credential_id, operation_id, project_id, item_id, submission_id,
                              request_hash, action, result)
            VALUES (person, agent, gen_random_uuid(), other_library, page_a, draft,
                    sha256('mismatch'::bytea), 'create_page', '{}');
        RAISE EXCEPTION 'A receipt mixed project and item authority';
    EXCEPTION WHEN foreign_key_violation THEN NULL;
    END;
    BEGIN
        UPDATE page_heads SET active_version = 1, activation_no = 1 WHERE page_id = page_b;
        RAISE EXCEPTION 'A different page used the version_no';
    EXCEPTION WHEN foreign_key_violation THEN NULL;
    END;
    BEGIN
        INSERT INTO view_tickets (secret_hash, page_id, version_no, session_id, expires_at)
            VALUES (sha256('ticket'::bytea), page_a, 1, agent, now() + interval '10 minutes');
        RAISE EXCEPTION 'A bearer token became the session on a view ticket';
    EXCEPTION WHEN foreign_key_violation THEN NULL;
    END;
END;
$checks$;
ROLLBACK;
