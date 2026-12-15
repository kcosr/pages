-- Single-query folder and project root listing. Resolves actor principals,
-- container authority, redacted breadcrumbs and the bounded child page in one
-- snapshot using the tree_children composite index.
WITH RECURSIVE
cfg AS MATERIALIZED (SELECT multi_user FROM site),
subjects AS MATERIALIZED (SELECT id FROM effective_principals($1)),
target_folder AS MATERIALIZED (
    SELECT f.id, f.project_id, f.parent_id, f.title, f.version, f.changed_at
    FROM items f
    WHERE $4::uuid IS NOT NULL
      AND f.id = $4 AND f.kind = 'folder' AND f.listed AND f.trash_id IS NULL
      AND ($3::uuid IS NULL OR f.project_id = $3)
),
project_row AS MATERIALIZED (
    SELECT p.id, p.name, p.shared, p.owner_id, p.tree_version, p.access_version,
           CASE WHEN p.owner_id = $1 THEN 4
                WHEN cfg.multi_user THEN coalesce((
                    SELECT max(CASE pm.role WHEN 'manager' THEN 3 WHEN 'contributor' THEN 2 ELSE 1 END)
                    FROM project_members pm JOIN subjects s ON s.id = pm.principal_id
                    WHERE pm.project_id = p.id
                ), 0)
                ELSE 0 END AS base
    FROM projects p CROSS JOIN cfg
    WHERE p.id = coalesce((SELECT project_id FROM target_folder), $3)
      AND ($4::uuid IS NULL OR EXISTS (SELECT 1 FROM target_folder))
      AND p.suspended_at IS NULL
      AND (cfg.multi_user OR (NOT p.shared AND p.owner_id = $1))
      AND ($2::uuid[] IS NULL OR p.id = ANY($2))
      AND EXISTS (SELECT 1 FROM subjects WHERE id = $1)
),
ancestors(id, parent_id, title, depth, seen) AS (
    SELECT f.id, f.parent_id, f.title, 0, ARRAY[f.id]
    FROM target_folder f JOIN project_row p ON p.id = f.project_id
    UNION ALL
    SELECT i.id, i.parent_id, i.title, a.depth + 1, a.seen || i.id
    FROM ancestors a
    JOIN items i ON i.id = a.parent_id
    WHERE a.parent_id IS NOT NULL
      AND i.listed AND i.trash_id IS NULL
      AND NOT (i.id = ANY(a.seen))
),
ancestor_grants AS MATERIALIZED (
    SELECT a.id, a.depth,
           max(CASE g.role WHEN 'manager' THEN 3 WHEN 'contributor' THEN 2 ELSE 1 END) AS rank
    FROM ancestors a
    JOIN item_grants g ON g.item_id = a.id
    JOIN subjects s ON s.id = g.principal_id
    WHERE (SELECT multi_user FROM cfg)
      AND (SELECT base FROM project_row) < 4
    GROUP BY a.id, a.depth
),
folder_auth AS MATERIALIZED (
    SELECT f.id, f.parent_id, f.title, f.version, f.changed_at,
           greatest(p.base, coalesce((SELECT max(ag.rank) FROM ancestor_grants ag WHERE ag.depth > 0), 0)) AS parent_rank,
           greatest(p.base, coalesce((SELECT max(ag.rank) FROM ancestor_grants ag), 0)) AS rank,
           CASE WHEN p.base > 0 THEN
                jsonb_build_array(jsonb_build_object('id', p.id, 'title', p.name, 'kind', 'project'))
                || coalesce((
                    SELECT jsonb_agg(jsonb_build_object('id', a.id, 'kind', 'folder', 'title', a.title) ORDER BY a.depth DESC)
                    FROM ancestors a WHERE a.depth > 0
                ), '[]'::jsonb)
           ELSE
                coalesce((
                    SELECT jsonb_agg(jsonb_build_object('id', a.id, 'kind', 'folder', 'title', a.title) ORDER BY a.depth DESC)
                    FROM ancestors a
                    WHERE a.depth BETWEEN 1 AND (SELECT max(ag.depth) FROM ancestor_grants ag)
                ), '[]'::jsonb)
           END AS path
    FROM target_folder f JOIN project_row p ON p.id = f.project_id
    WHERE EXISTS (SELECT 1 FROM ancestors WHERE parent_id IS NULL)
),
container AS MATERIALIZED (
    SELECT p.id AS project_id, p.name AS project_name, p.shared AS project_shared,
           p.owner_id AS project_owner_id, p.tree_version AS project_tree_version,
           p.access_version AS project_access_version, p.base AS project_rank,
           f.id AS folder_id, f.title AS folder_title, f.version AS folder_version,
           f.changed_at AS folder_changed_at, f.parent_id AS folder_parent_id,
           coalesce(f.rank, p.base) AS container_rank,
           f.parent_rank AS folder_parent_rank,
           f.path AS folder_path
    FROM project_row p
    LEFT JOIN folder_auth f ON true
    WHERE ($4::uuid IS NULL AND p.base >= 1)
       OR ($4::uuid IS NOT NULL AND f.rank >= 1)
),
withdrawn_live AS MATERIALIZED (
    SELECT DISTINCT n.page_id, n.revision_no
    FROM withdrawals blocked
    JOIN submissions s ON s.package_id = blocked.package_id
    JOIN publications n ON n.submission_id = s.id
),
selected AS MATERIALIZED (
    SELECT i.id, i.kind, i.title, i.title_key, i.version, i.changed_at, h.live_no
    FROM container ct
    JOIN items i ON i.project_id = ct.project_id AND /* parent predicate */
    LEFT JOIN page_heads h ON h.page_id = i.id
    WHERE i.trash_id IS NULL AND i.listed
      AND (i.kind = 'folder' OR h.live_no IS NOT NULL)
      AND NOT EXISTS (
          SELECT 1 FROM withdrawn_live w
          WHERE w.page_id = i.id AND w.revision_no = h.live_no
      )
      /* cursor predicate */
    ORDER BY i.kind, i.title_key, i.id
    LIMIT $5
),
child_grants AS (
    SELECT c.id,
           max(CASE g.role WHEN 'manager' THEN 3 WHEN 'contributor' THEN 2 ELSE 1 END) AS rank
    FROM selected c
    JOIN item_grants g ON g.item_id = c.id
    JOIN subjects s ON s.id = g.principal_id
    WHERE (SELECT multi_user FROM cfg)
      AND (SELECT container_rank FROM container) < 4
    GROUP BY c.id
)
SELECT ct.project_id, ct.project_name, ct.project_shared, ct.project_owner_id,
       ct.project_tree_version, ct.project_access_version, ct.project_rank,
       ct.folder_id, ct.folder_title, ct.folder_version, ct.folder_changed_at,
       ct.folder_parent_id, ct.container_rank, ct.folder_parent_rank, ct.folder_path,
       coalesce((
           SELECT jsonb_agg(jsonb_build_object(
               'id', c.id,
               'kind', c.kind::text,
               'title', c.title,
               'title_key', c.title_key,
               'version', c.version,
               'changed_at', c.changed_at,
               'live_no', c.live_no,
               'rank', greatest(ct.container_rank, coalesce(cg.rank, 0))
           ) ORDER BY c.kind, c.title_key, c.id)
           FROM selected c LEFT JOIN child_grants cg ON cg.id = c.id
       ), '[]'::jsonb) AS children
FROM container ct
