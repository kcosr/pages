-- Rows returned here are the only identities that may contribute an ACL grant.
-- An invited user can retain direct and local grants when claims expire.
CREATE FUNCTION effective_principals(person uuid) RETURNS TABLE(id uuid)
LANGUAGE sql STABLE ROWS 8 SET search_path = pg_catalog, pg_temp AS $$
    WITH external_groups AS MATERIALIZED (
        SELECT m.group_id, g.allow_sign_in
        FROM pages.entra_members m
        JOIN pages.entra_groups g USING (tenant_id, group_id)
        JOIN pages.principals p ON p.id = g.group_id AND p.disabled_at IS NULL
        JOIN pages.entra_users e USING (tenant_id, user_id)
        JOIN pages.site s ON s.tenant_id = e.tenant_id
        WHERE m.user_id = person AND s.microsoft_enabled AND e.blocked_at IS NULL
          AND e.directory_version = s.directory_version AND e.groups_complete
          AND ((s.directory_enabled AND e.observation_source = 'graph'
                   AND (e.valid_until IS NULL OR e.valid_until > statement_timestamp()))
              OR (NOT s.directory_enabled AND e.observation_source = 'claims'
                 AND (e.valid_until > statement_timestamp()
                   OR (e.valid_until IS NULL AND s.external_membership_ttl_seconds IS NULL))))
    ), admitted AS MATERIALIZED (
        SELECT u.id, s.multi_user
        FROM pages.users u JOIN pages.principals p USING (id)
        CROSS JOIN pages.site s LEFT JOIN pages.entra_users e ON u.id = e.user_id
        WHERE u.id = person AND p.disabled_at IS NULL
          AND (e.user_id IS NULL OR (e.blocked_at IS NULL AND s.microsoft_enabled
               AND e.tenant_id = s.tenant_id AND (e.admission = 'invited'
                    OR EXISTS (SELECT 1 FROM external_groups WHERE allow_sign_in))))
    )
    SELECT id FROM admitted
    UNION ALL
    SELECT m.group_id FROM admitted a JOIN pages.local_members m ON m.user_id = a.id
        JOIN pages.principals p ON p.id = m.group_id WHERE a.multi_user AND p.disabled_at IS NULL
    UNION ALL
    SELECT g.group_id FROM admitted a CROSS JOIN external_groups g WHERE a.multi_user
$$;

-- An unlisted page may have an eligible editor. Draft visibility and the
-- requested action remain separate checks in the service.
CREATE FUNCTION item_role(person uuid, project uuid, item uuid) RETURNS integer
LANGUAGE sql STABLE SET search_path = pg_catalog, pg_temp AS $$
    WITH RECURSIVE path AS (
        SELECT id, parent_id FROM pages.items
        WHERE id = item AND project_id = project AND trash_id IS NULL
        UNION
        SELECT i.id, i.parent_id FROM path p JOIN pages.items i ON i.id = p.parent_id
        WHERE i.project_id = project AND i.trash_id IS NULL
    ), subjects AS MATERIALIZED (SELECT id FROM pages.effective_principals(person)),
    permissions AS (
        SELECT g.role FROM pages.project_members g JOIN subjects s ON g.principal_id = s.id
        WHERE g.project_id = project
        UNION ALL
        SELECT g.role FROM pages.item_grants g JOIN subjects s ON g.principal_id = s.id
        JOIN path ON path.id = g.item_id
    )
    SELECT coalesce((SELECT CASE WHEN p.owner_id = person THEN 4
          WHEN NOT cfg.multi_user THEN 0
          ELSE (SELECT max(CASE role WHEN 'viewer' THEN 1 WHEN 'editor' THEN 3
                                   WHEN 'owner' THEN 4 END) FROM permissions) END
        FROM pages.projects p CROSS JOIN pages.site cfg
        WHERE p.id = project AND p.suspended_at IS NULL AND (cfg.multi_user OR NOT p.shared)
          AND EXISTS (SELECT 1 FROM subjects WHERE id = person)
          AND (item IS NULL OR EXISTS (SELECT 1 FROM path WHERE parent_id IS NULL))), 0)
$$;

-- Return the nearest explicit override. Requiring a complete path also
-- makes a moved, trashed or invalid target fail closed. Move checks compare
-- configured policies even if the team ceiling currently masks a difference.
CREATE FUNCTION effective_activation_policy(project uuid, item uuid, include_ceiling boolean DEFAULT true) RETURNS text
LANGUAGE sql STABLE SET search_path = pg_catalog, pg_temp AS $$
    WITH RECURSIVE path AS (
        SELECT id,parent_id,agent_activation,ARRAY[id] AS visited FROM pages.items
        WHERE id=item AND project_id=project AND trash_id IS NULL
        UNION ALL
        SELECT i.id,i.parent_id,i.agent_activation,visited||i.id FROM path JOIN pages.items i ON i.id=path.parent_id
        WHERE i.project_id=project AND i.trash_id IS NULL AND NOT (i.id=ANY(visited))
    )
    SELECT CASE WHEN (include_ceiling AND p.shared AND NOT s.allow_team_activation)
          OR (item IS NOT NULL AND NOT EXISTS (SELECT FROM path WHERE parent_id IS NULL)) THEN 'human'
        ELSE coalesce((SELECT agent_activation FROM path WHERE agent_activation<>'inherit'
                       ORDER BY cardinality(visited) LIMIT 1),p.agent_activation) END
    FROM pages.projects p CROSS JOIN pages.site s WHERE p.id=project AND p.suspended_at IS NULL
$$;
REVOKE EXECUTE ON FUNCTION effective_activation_policy(uuid,uuid,boolean) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION effective_activation_policy(uuid,uuid,boolean) TO pages_runtime, pages_maintenance;

CREATE TABLE purge_confirmations (
    handle_hash hash32 PRIMARY KEY,
    session_id uuid NOT NULL,
    session_kind credential_kind NOT NULL DEFAULT 'session' CHECK (session_kind = 'session'),
    owner_id uuid NOT NULL REFERENCES users,
    project_id uuid NOT NULL REFERENCES projects,
    tree_version bigint NOT NULL,
    batch_digest hash32 NOT NULL,
    expires_at timestamptz NOT NULL,
    consumed_at timestamptz,
    FOREIGN KEY (session_id, session_kind) REFERENCES credentials (id, kind),
    FOREIGN KEY (session_id, owner_id) REFERENCES credentials (id, user_id)
);
CREATE INDEX purge_expiry ON purge_confirmations (expires_at);
CREATE INDEX active_batches ON trash_batches (project_id, id) WHERE restored_at IS NULL;
CREATE INDEX blob_gc ON blobs (created_at, digest);
CREATE INDEX manifest_claims ON uploads USING gin (manifest jsonb_path_ops) WHERE consumed_by IS NULL;
CREATE INDEX ticket_targets ON view_tickets (page_id);
CREATE INDEX recent_target ON recent_items (item_id);
CREATE INDEX all_page_submissions ON submissions (page_id, state);
CREATE INDEX package_submissions ON submissions (package_id);
CREATE INDEX link_pages ON share_links (page_id);

-- Pinning a digest must not give the service UPDATE rights on file bytes.
CREATE FUNCTION pin_blob(wanted bytea) RETURNS boolean LANGUAGE plpgsql
SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
BEGIN
    PERFORM FROM pages.blobs WHERE digest = wanted FOR KEY SHARE;
    RETURN FOUND;
END;
$$;

CREATE FUNCTION collect_blobs(max_rows integer) RETURNS bigint LANGUAGE plpgsql
SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
DECLARE
    selected bytea[];
    removed bigint;
BEGIN
    IF max_rows IS NULL OR max_rows NOT BETWEEN 1 AND 1000
       OR current_setting('transaction_isolation') <> 'read committed' THEN
        RAISE EXCEPTION 'invalid collection parameters' USING ERRCODE = '22023';
    END IF;
    -- The grace period exceeds the 30-minute upload lifetime. Ignore an
    -- unconsumed handle only after expiry, even when chunks are still arriving.
    SELECT array_agg(digest) INTO selected FROM (
        SELECT b.digest FROM pages.blobs b
        WHERE b.created_at < statement_timestamp() - interval '1 hour'
          AND NOT EXISTS (SELECT FROM pages.package_files f WHERE f.digest = b.digest)
          AND NOT EXISTS (SELECT FROM pages.uploads u WHERE u.consumed_by IS NULL
            AND u.expires_at > statement_timestamp()
            AND u.manifest @> jsonb_build_array(jsonb_build_object('sha256', encode(b.digest, 'hex'))))
        -- Match the writer's digest order, including when two batches overlap.
        ORDER BY b.digest LIMIT max_rows FOR UPDATE OF b SKIP LOCKED
    ) candidates;
    -- A fresh statement snapshot after locking closes the race with a writer
    -- that committed a manifest while we were selecting candidates.
    DELETE FROM pages.blobs b WHERE b.digest = ANY(selected)
      AND NOT EXISTS (SELECT FROM pages.package_files f WHERE f.digest = b.digest)
      AND NOT EXISTS (SELECT FROM pages.uploads u WHERE u.consumed_by IS NULL
        AND u.expires_at > statement_timestamp()
        AND u.manifest @> jsonb_build_array(jsonb_build_object('sha256', encode(b.digest, 'hex'))));
    GET DIAGNOSTICS removed = ROW_COUNT;
    RETURN removed;
END;
$$;

-- Internal helper used only by the controlled ownership operations.
CREATE FUNCTION active_session(session_key uuid, fresh boolean) RETURNS uuid
LANGUAGE plpgsql SET search_path = pg_catalog, pg_temp AS $$
DECLARE
    person uuid;
BEGIN
    SELECT c.user_id INTO person FROM pages.credentials c
        JOIN pages.users u ON u.id = c.user_id AND u.security_version = c.security_version
    WHERE c.id = session_key AND c.kind = 'session' AND c.revoked_at IS NULL
      AND c.expires_at > clock_timestamp()
      AND coalesce(c.last_used_at,c.issued_at) > clock_timestamp() - interval '30 minutes'
      AND (NOT fresh OR c.authenticated_at > clock_timestamp() - interval '5 minutes')
      AND EXISTS (SELECT FROM pages.effective_principals(c.user_id) WHERE id = c.user_id)
    FOR SHARE OF u,c;
    IF person IS NULL THEN
        RAISE EXCEPTION 'active session required' USING ERRCODE = '42501';
    END IF;
    RETURN person;
END;
$$;

CREATE FUNCTION transfer_subtree(
    session_key uuid, root_item uuid, src uuid, dst uuid, new_parent uuid,
    item_version bigint, src_tree bigint, src_access bigint, dst_tree bigint, dst_access bigint
) RETURNS bigint LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
DECLARE
    person uuid;
    affected uuid[];
BEGIN
    PERFORM FROM pages.site WHERE multi_user FOR SHARE;
    IF NOT FOUND OR src IS NOT DISTINCT FROM dst THEN
        RAISE EXCEPTION 'transfer unavailable' USING ERRCODE = '42501';
    END IF;
    person := pages.active_session(session_key, false);
    PERFORM FROM pages.projects WHERE id IN (src,dst) ORDER BY id FOR UPDATE;
    IF (SELECT count(*) FROM pages.projects p JOIN pages.project_owners o ON o.project_id=p.id
        WHERE o.user_id=person AND p.suspended_at IS NULL AND p.id IN (src,dst)) <> 2 THEN
        RAISE EXCEPTION 'owners must match' USING ERRCODE = '42501';
    END IF;
    IF NOT EXISTS (SELECT FROM pages.projects WHERE id = src
                   AND tree_version = src_tree AND access_version = src_access)
        OR NOT EXISTS (SELECT FROM pages.projects WHERE id = dst
                   AND tree_version = dst_tree AND access_version = dst_access)
        OR NOT EXISTS (SELECT FROM pages.items WHERE project_id = src AND id = root_item
                   AND version = item_version AND trash_id IS NULL)
        OR (new_parent IS NOT NULL AND NOT EXISTS (SELECT FROM pages.items
             WHERE project_id = dst AND id = new_parent AND kind = 'folder' AND trash_id IS NULL)) THEN
        RAISE EXCEPTION 'stale transfer' USING ERRCODE = '23514';
    END IF;
    WITH RECURSIVE tree(id) AS (
        SELECT root_item UNION SELECT i.id FROM pages.items i JOIN tree t ON i.parent_id = t.id
        WHERE i.project_id = src
    )
    SELECT array_agg(id ORDER BY id) INTO affected FROM tree;
    PERFORM FROM pages.items WHERE id = ANY(affected) ORDER BY id FOR UPDATE;
    IF EXISTS (SELECT FROM pages.items WHERE id = ANY(affected) AND trash_id IS NOT NULL)
       OR EXISTS (SELECT FROM pages.submissions WHERE page_id = ANY(affected) AND state IN ('working','saved'))
       OR EXISTS (SELECT FROM pages.uploads WHERE (target_page_id = ANY(affected) OR parent_id = ANY(affected))
                   AND consumed_by IS NULL AND expires_at > clock_timestamp()) THEN
        RAISE EXCEPTION 'unresolved trash, draft or upload in subtree' USING ERRCODE = '23514';
    END IF;
    DELETE FROM pages.uploads u WHERE (u.target_page_id = ANY(affected) OR u.parent_id = ANY(affected)) OR u.consumed_by IN
        (SELECT id FROM pages.submissions WHERE page_id = ANY(affected));
    DELETE FROM pages.view_tickets WHERE page_id = ANY(affected);
    UPDATE pages.share_links SET revoked_at = clock_timestamp()
        WHERE page_id = ANY(affected) AND revoked_at IS NULL;
    DELETE FROM pages.item_grants WHERE item_id = ANY(affected);
    DELETE FROM pages.recent_items WHERE item_id = ANY(affected);
    -- The same statement cascades the project key to restored batches and receipts.
    SET CONSTRAINTS ALL DEFERRED;
    UPDATE pages.items SET project_id = dst, agent_activation='inherit',
        parent_id = CASE WHEN id = root_item THEN new_parent ELSE parent_id END,
        version = version + 1, changed_at = clock_timestamp()
        WHERE id = ANY(affected);
    UPDATE pages.projects SET tree_version = tree_version + 1, access_version = access_version + 1
        WHERE id IN (src,dst);
    RETURN cardinality(affected);
END;
$$;

CREATE FUNCTION expire_purge_confirmations(max_rows integer) RETURNS bigint
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
DECLARE
    removed bigint;
BEGIN
    IF max_rows IS NULL OR max_rows NOT BETWEEN 1 AND 1000 THEN
        RAISE EXCEPTION 'invalid expiration batch size' USING ERRCODE = '22023';
    END IF;
    WITH expired AS (
        SELECT handle_hash FROM pages.purge_confirmations
        WHERE expires_at <= statement_timestamp()
        ORDER BY expires_at, handle_hash LIMIT max_rows FOR UPDATE SKIP LOCKED
    )
    DELETE FROM pages.purge_confirmations c USING expired WHERE c.handle_hash = expired.handle_hash;
    GET DIAGNOSTICS removed = ROW_COUNT;
    RETURN removed;
END;
$$;

CREATE FUNCTION prepare_purge(session_key uuid, project uuid, expected_tree bigint, handle bytea)
RETURNS bigint LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
DECLARE
    person uuid;
    batches bigint;
    contents bytea;
    allow_shared boolean;
BEGIN
    SELECT multi_user INTO allow_shared FROM pages.site WHERE allow_empty_trash FOR SHARE;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'empty trash disabled' USING ERRCODE = '42501';
    END IF;
    person := pages.active_session(session_key, true);
    PERFORM FROM pages.projects WHERE id = project
        AND (allow_shared OR NOT shared) AND tree_version = expected_tree AND suspended_at IS NULL FOR UPDATE;
    IF NOT FOUND OR NOT EXISTS (SELECT FROM pages.project_owners WHERE project_id=project AND user_id=person) THEN
        RAISE EXCEPTION 'unavailable purge target' USING ERRCODE = '23514';
    END IF;
    SELECT count(*), sha256(convert_to(string_agg(id::text, ',' ORDER BY id), 'UTF8'))
        INTO batches, contents FROM pages.trash_batches
        WHERE project_id = project AND restored_at IS NULL;
    IF batches > 0 THEN
        INSERT INTO pages.purge_confirmations
          (handle_hash, session_id, owner_id, project_id, tree_version, batch_digest, expires_at)
        VALUES (handle, session_key, person, project, expected_tree, contents,
                clock_timestamp() + interval '5 minutes');
    END IF;
    RETURN batches;
END;
$$;

CREATE FUNCTION purge_trash(session_key uuid, project uuid, handle bytea)
RETURNS bigint LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
DECLARE
    person uuid;
    tree bigint;
    contents bytea;
    affected uuid[];
    allow_shared boolean;
BEGIN
    SELECT multi_user INTO allow_shared FROM pages.site WHERE allow_empty_trash FOR SHARE;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'empty trash disabled' USING ERRCODE = '42501';
    END IF;
    person := pages.active_session(session_key, true);
    SELECT tree_version INTO tree FROM pages.projects WHERE id = project
        AND (allow_shared OR NOT shared) AND suspended_at IS NULL FOR UPDATE;
    IF NOT FOUND OR NOT EXISTS (SELECT FROM pages.project_owners WHERE project_id=project AND user_id=person) THEN
        RAISE EXCEPTION 'unavailable purge target' USING ERRCODE = '42501';
    END IF;
    PERFORM FROM pages.trash_batches WHERE project_id = project AND restored_at IS NULL
        ORDER BY id FOR UPDATE;
    SELECT sha256(convert_to(string_agg(id::text, ',' ORDER BY id), 'UTF8'))
        INTO contents FROM pages.trash_batches WHERE project_id = project AND restored_at IS NULL;
    UPDATE pages.purge_confirmations SET consumed_at = clock_timestamp()
        WHERE handle_hash = handle AND session_id = session_key AND owner_id = person
          AND project_id = project AND tree_version = tree AND batch_digest = contents
          AND consumed_at IS NULL AND expires_at > clock_timestamp();
    IF NOT FOUND THEN
        RAISE EXCEPTION 'purge confirmation is missing, expired or stale' USING ERRCODE = '23514';
    END IF;
    PERFORM FROM pages.items WHERE project_id = project AND trash_id IS NOT NULL
        ORDER BY id FOR UPDATE;
    SELECT array_agg(i.id) INTO affected FROM pages.items i JOIN pages.trash_batches b
        ON b.id = i.trash_id AND b.project_id = i.project_id
        WHERE i.project_id = project AND b.restored_at IS NULL;
    IF affected IS NULL OR EXISTS (
        SELECT FROM pages.trash_batches b JOIN pages.items i ON i.id = b.root_id
        WHERE b.project_id = project AND b.restored_at IS NULL AND i.trash_id IS DISTINCT FROM b.id
    ) OR EXISTS (
        SELECT FROM pages.items WHERE parent_id = ANY(affected) AND NOT (id = ANY(affected))
    ) THEN
        RAISE EXCEPTION 'invalid trash contents' USING ERRCODE = '23514';
    END IF;
    SET CONSTRAINTS ALL DEFERRED;
    DELETE FROM pages.view_tickets WHERE page_id = ANY(affected);
    DELETE FROM pages.link_recipients WHERE link_id IN (
        SELECT id FROM pages.share_links WHERE page_id = ANY(affected));
    DELETE FROM pages.share_links WHERE page_id = ANY(affected);
    DELETE FROM pages.recent_items WHERE item_id = ANY(affected);
    DELETE FROM pages.page_text WHERE page_id = ANY(affected);
    DELETE FROM pages.item_grants WHERE item_id = ANY(affected);
    DELETE FROM pages.uploads WHERE (target_page_id = ANY(affected) OR parent_id = ANY(affected)) OR consumed_by IN
        (SELECT id FROM pages.submissions WHERE page_id = ANY(affected));
    UPDATE pages.receipts SET item_id = NULL, submission_id = NULL, result = '{"status":"removed"}'
        WHERE item_id = ANY(affected);
    DELETE FROM pages.withdrawals WHERE package_id IN
        (SELECT id FROM pages.packages WHERE page_id = ANY(affected));
    DELETE FROM pages.activations WHERE page_id = ANY(affected);
    DELETE FROM pages.publications WHERE page_id = ANY(affected);
    DELETE FROM pages.submissions WHERE page_id = ANY(affected);
    DELETE FROM pages.package_files WHERE package_id IN
        (SELECT id FROM pages.packages WHERE page_id = ANY(affected));
    DELETE FROM pages.packages WHERE page_id = ANY(affected);
    DELETE FROM pages.page_heads WHERE page_id = ANY(affected);
    DELETE FROM pages.items WHERE id = ANY(affected) AND trash_id IS NOT NULL;
    DELETE FROM pages.trash_batches WHERE root_id = ANY(affected);
    UPDATE pages.projects SET tree_version = tree_version + 1, access_version = access_version + 1
        WHERE id = project;
    RETURN cardinality(affected);
END;
$$;

-- Explicitly transfer privileged routines to an owner with no login and only
-- the table access each routine requires. CREATE is temporary during migration.
GRANT USAGE, CREATE ON SCHEMA pages TO pages_maintenance;
ALTER FUNCTION pin_blob(bytea) OWNER TO pages_maintenance;
ALTER FUNCTION collect_blobs(integer) OWNER TO pages_maintenance;
ALTER FUNCTION active_session(uuid, boolean) OWNER TO pages_maintenance;
ALTER FUNCTION transfer_subtree(uuid, uuid, uuid, uuid, uuid, bigint, bigint, bigint, bigint, bigint)
    OWNER TO pages_maintenance;
ALTER FUNCTION expire_purge_confirmations(integer) OWNER TO pages_maintenance;
ALTER FUNCTION prepare_purge(uuid, uuid, bigint, bytea) OWNER TO pages_maintenance;
ALTER FUNCTION purge_trash(uuid, uuid, bytea) OWNER TO pages_maintenance;
REVOKE CREATE ON SCHEMA pages FROM pages_maintenance;
REVOKE EXECUTE ON FUNCTION guard_package(), guard_version(), effective_principals(uuid),
    item_role(uuid,uuid,uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION effective_principals(uuid) TO pages_maintenance;
SET LOCAL ROLE pages_maintenance;
REVOKE EXECUTE ON FUNCTION pin_blob(bytea), collect_blobs(integer), active_session(uuid,boolean),
    transfer_subtree(uuid,uuid,uuid,uuid,uuid,bigint,bigint,bigint,bigint,bigint),
    expire_purge_confirmations(integer), prepare_purge(uuid,uuid,bigint,bytea), purge_trash(uuid,uuid,bytea) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION pin_blob(bytea), collect_blobs(integer),
    transfer_subtree(uuid,uuid,uuid,uuid,uuid,bigint,bigint,bigint,bigint,bigint),
    expire_purge_confirmations(integer), prepare_purge(uuid,uuid,bigint,bytea), purge_trash(uuid,uuid,bytea) TO pages_runtime;
RESET ROLE;

GRANT SELECT ON site, users, credentials, principals, local_members, entra_groups, entra_users,
    entra_members, projects, items, page_heads, publications, activations, withdrawals, submissions,
    receipts, trash_batches, package_files, packages, blobs, uploads, view_tickets,
    link_recipients, share_links, recent_items, page_text, item_grants TO pages_maintenance;
-- Row locking requires UPDATE on at least one column.
GRANT UPDATE (singleton) ON site TO pages_maintenance;
GRANT UPDATE (id) ON users TO pages_maintenance;
GRANT UPDATE (id) ON credentials TO pages_maintenance;
GRANT UPDATE (digest) ON blobs TO pages_maintenance;
GRANT UPDATE (tree_version,access_version) ON projects TO pages_maintenance;
GRANT UPDATE (version,project_id,parent_id,changed_at,agent_activation) ON items TO pages_maintenance;
GRANT UPDATE (restored_at) ON trash_batches TO pages_maintenance;
GRANT UPDATE (item_id,submission_id,result) ON receipts TO pages_maintenance;
GRANT UPDATE (revoked_at) ON share_links TO pages_maintenance;
GRANT SELECT, INSERT, DELETE, UPDATE (consumed_at) ON purge_confirmations TO pages_maintenance;
GRANT DELETE ON view_tickets, link_recipients, share_links, recent_items, page_text, item_grants,
    uploads, withdrawals, activations, publications, submissions, package_files, packages, page_heads, items,
    trash_batches, blobs TO pages_maintenance;

GRANT USAGE ON SCHEMA pages TO pages_runtime;
GRANT SELECT ON project_owners TO pages_runtime, pages_maintenance;
GRANT USAGE, SELECT ON SEQUENCE observation_seq, audit_events_id_seq TO pages_runtime;
GRANT EXECUTE ON FUNCTION effective_principals(uuid), item_role(uuid,uuid,uuid) TO pages_runtime;
GRANT SELECT ON installed_schema, site TO pages_runtime;
GRANT UPDATE (allow_team_activation,public_links,allow_api_tokens,index_text,index_generation,
    allow_empty_trash,policy_version,access_version,tenant_id,client_id,microsoft_enabled,
    directory_enabled,jit_provisioning,flow_ttl_seconds,max_pending_flows,
    external_membership_ttl_seconds,directory_refresh_interval_seconds,directory_revision,
    directory_key_hash,directory_version) ON site TO pages_runtime;
GRANT SELECT, INSERT ON principals, users, groups, entra_users, entra_groups, projects, items,
    trash_batches, credentials, page_heads, packages, blobs, package_files, submissions,
    publications, activations, withdrawals, share_links, link_recipients, receipts, audit_events,
    audit_project_impact TO pages_runtime;
GRANT SELECT (id,expires_at,old_owner_ids), INSERT (id,project_id,requested_by,old_owner_id,old_owner_ids,new_owner_id,kind,reason,
    "authorization",owner_version,owner_security_version,new_owner_version,new_owner_security_version,
    requester_security_version,access_version,tree_version,created_at,expires_at)
    ON recovery_requests TO pages_runtime;
GRANT SELECT, INSERT, UPDATE, DELETE ON local_members, entra_members, oidc_flows, project_members,
    item_grants, recent_items, page_text, page_text_errors, uploads, upload_chunks, rate_windows TO pages_runtime;
GRANT SELECT, INSERT, UPDATE (enabled) ON oauth_clients TO pages_runtime;
GRANT SELECT, INSERT, DELETE, UPDATE (code_hash,user_id,security_version,project_ids,expires_at,redeemed_by,state)
    ON oauth_requests TO pages_runtime;
GRANT SELECT, INSERT, DELETE, UPDATE (rotated_at) ON oauth_tokens TO pages_runtime;
GRANT SELECT, INSERT, DELETE ON credential_projects, view_tickets TO pages_runtime;
GRANT UPDATE (expires_at) ON view_tickets TO pages_runtime;
GRANT UPDATE (version,display_name,disabled_at) ON principals TO pages_runtime;
GRANT UPDATE (administrator,security_version,local_login,password_hash) ON users TO pages_runtime;
GRANT UPDATE (version) ON groups TO pages_runtime;
GRANT UPDATE (admission,blocked_at,directory_version,applied_seq,sign_in_after_seq,observation_source,
    observed_at,valid_until,groups_complete,next_refresh_at,last_attempt_at,last_error_code,
    refresh_seq,refresh_lease_until) ON entra_users TO pages_runtime;
GRANT UPDATE (allow_sign_in) ON entra_groups TO pages_runtime;
GRANT UPDATE (owner_id,agent_activation,name,access_version,tree_version,suspended_at,suspension_reason)
    ON projects TO pages_runtime;
GRANT UPDATE (agent_activation,parent_id,title,title_key,listed,version,changed_at,trash_id) ON items TO pages_runtime;
GRANT UPDATE (restored_at) ON trash_batches TO pages_runtime;
GRANT UPDATE (last_used_at,revoked_at,revocation_reason,authenticated_at,csrf_hash)
    ON credentials TO pages_runtime;
GRANT UPDATE (active_version,activation_no) ON page_heads TO pages_runtime;
GRANT UPDATE (sealed) ON packages TO pages_runtime;
GRANT UPDATE (state,version_no) ON submissions TO pages_runtime;
GRANT UPDATE (revoked_at) ON share_links TO pages_runtime;
