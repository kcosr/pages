-- Descriptive data for a single, locked selection. Logical bytes charge each
-- retained package file, independent of any other project's references.
WITH selection AS MATERIALIZED (
    SELECT id,version,title,kind,listed,parent_id,trash_id
    FROM items WHERE id=ANY($1)
), grants AS (
    SELECT g.item_id,g.principal_id,p.display_name,g.role
    FROM item_grants g JOIN principals p ON p.id=g.principal_id JOIN selection s ON s.id=g.item_id
), links AS (
    SELECT l.id,l.page_id,l.restricted,l.snapshot_no,l.expires_at FROM share_links l
    JOIN selection s ON s.id=l.page_id
    WHERE l.revoked_at IS NULL AND (l.expires_at IS NULL OR l.expires_at>statement_timestamp())
), drafts AS (
    SELECT d.id,d.page_id,d.state,(d.state='pending' OR c.user_id=$2) AS visible
    FROM submissions d JOIN selection s ON s.id=d.page_id JOIN credentials c ON c.id=d.submitted_by
    WHERE d.state IN ('working','pending')
), published AS (
    SELECT n.page_id, n.revision_no FROM publications n JOIN selection s ON s.id=n.page_id
)
SELECT jsonb_build_object(
    'items',coalesce((SELECT jsonb_agg(s ORDER BY s.id) FROM selection s),'[]'),
    'history_count',(SELECT count(*) FROM published),
    'draft_count',(SELECT count(*) FROM drafts WHERE visible),
    'drafts',coalesce((SELECT jsonb_agg(d ORDER BY d.id) FROM drafts d),'[]'),
    'grants',coalesce((SELECT jsonb_agg(g ORDER BY g.item_id,g.principal_id) FROM grants g),'[]'),
    'grant_count',(SELECT count(*) FROM grants),
    'links',coalesce((SELECT jsonb_agg(l ORDER BY l.id) FROM links l),'[]'),
    'link_count',(SELECT count(*) FROM links),
    'bytes',coalesce((SELECT sum(octet_length(b.bytes)) FROM packages p
        JOIN selection s ON s.id=p.page_id JOIN package_files f ON f.package_id=p.id
        JOIN blobs b ON b.digest=f.digest),0)
)
