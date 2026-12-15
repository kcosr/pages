-- All candidate sources return (id, tier, at). The source is an internal SQL
-- constant. No request fields are interpolated. A candidate is not a result.
WITH RECURSIVE
subjects AS MATERIALIZED (SELECT id FROM effective_principals($1)),
direct AS MATERIALIZED (
    SELECT item_id, max(CASE role WHEN 'owner' THEN 4 WHEN 'editor' THEN 3 ELSE 1 END) AS rank
    FROM item_grants JOIN subjects ON principal_id=subjects.id
    WHERE (SELECT multi_user FROM site)
    GROUP BY item_id
),
roots AS MATERIALIZED (
    SELECT p.id, p.name,
           CASE WHEN p.owner_id=$1 THEN 4 ELSE coalesce(m.rank,0) END AS rank
    FROM projects p CROSS JOIN site cfg
    LEFT JOIN (
        SELECT project_id, max(CASE role WHEN 'owner' THEN 4 WHEN 'editor' THEN 3 ELSE 1 END) AS rank
        FROM project_members JOIN subjects ON principal_id=subjects.id
        GROUP BY project_id
    ) m ON m.project_id=p.id AND cfg.multi_user
    WHERE p.suspended_at IS NULL AND (cfg.multi_user OR (NOT p.shared AND p.owner_id=$1))
      AND ($2::uuid[] IS NULL OR p.id=ANY($2))
      AND EXISTS (SELECT FROM subjects WHERE id=$1)
      AND (p.owner_id=$1 OR coalesce(m.rank,0)>0 OR EXISTS (SELECT 1 FROM direct))
),
candidates(id,tier,at) AS (
    /* source */
),
live AS MATERIALIZED (
    SELECT i.id, i.project_id, i.parent_id, i.title_key, c.tier, c.at, h.active_version, h.activation_no, r.rank AS base,
           w.withdrawn
    FROM candidates c JOIN items i ON i.id=c.id JOIN roots r ON r.id=i.project_id
    LEFT JOIN page_heads h ON h.page_id=i.id
    CROSS JOIN LATERAL (
        SELECT (i.kind='page' AND h.active_version IS NOT NULL AND EXISTS (
            SELECT 1 FROM publications n
            JOIN submissions s ON s.id=n.submission_id
            JOIN withdrawals blocked ON blocked.package_id=s.package_id
            WHERE n.page_id=i.id AND n.version_no=h.active_version
        )) AS withdrawn
    ) w
    WHERE i.listed AND i.trash_id IS NULL
      AND (i.kind='folder' OR h.active_version IS NOT NULL)
      AND (NOT w.withdrawn OR /* browser history */ false)
),
-- Siblings have the same inherited grants. Walk each distinct parent only
-- once, rejecting broken, trashed and cyclic paths. UNION terminates a cycle.
ancestors (container,id,parent_id) AS (
    SELECT p.id,p.id,p.parent_id
    FROM (SELECT DISTINCT parent_id FROM live WHERE parent_id IS NOT NULL) l
    JOIN LATERAL (
        SELECT id,parent_id FROM items WHERE id=l.parent_id AND listed AND trash_id IS NULL OFFSET 0
    ) p ON true
    UNION
    SELECT a.container,i.id,i.parent_id FROM ancestors a
    JOIN LATERAL (
        SELECT id,parent_id FROM items WHERE id=a.parent_id AND listed AND trash_id IS NULL OFFSET 0
    ) i ON true
),
grants AS (
    SELECT a.container,max(d.rank) AS rank
    FROM ancestors a LEFT JOIN direct d ON d.item_id=a.id
    GROUP BY a.container
    HAVING bool_or(a.parent_id IS NULL)
       AND ($4::uuid IS NULL OR bool_or(a.id=$4))
),
authorized AS (
    SELECT l.*, greatest(l.base,g.rank,d.rank) AS rank,
           greatest(l.base,g.rank) AS parent_rank
    FROM live l LEFT JOIN grants g ON g.container=l.parent_id
    LEFT JOIN direct d ON d.item_id=l.id
    WHERE ((l.parent_id IS NULL AND $4 IS NULL) OR g.container IS NOT NULL)
      AND greatest(l.base,g.rank,d.rank)>=CASE WHEN l.withdrawn THEN 3 ELSE 1 END
),
scored AS (
    SELECT a.*, CASE WHEN tier=5 THEN -round(similarity(title_key,$3::text)*1000000)::int
                     ELSE 0 END AS score
    FROM authorized a
),
-- Use C collation for title_key ordering and keyset cursors so search, shared
-- and recent queries match text_pattern_ops (~<~) deterministically in any DB
-- locale (folder listings in children.sql follow tree_children's DB collation).
selected AS MATERIALIZED (
    SELECT * FROM scored
    WHERE $9::uuid IS NULL
       OR (at IS NOT NULL AND (at,id)<($10::timestamptz,$9))
       OR (at IS NULL AND (tier,score,title_key COLLATE "C",id)>($6::int,$7::int,$8::text COLLATE "C",$9))
    ORDER BY at DESC, CASE WHEN at IS NOT NULL THEN id END DESC, tier, score, title_key COLLATE "C", id
    LIMIT $5
),
-- Build and redact the path and optional excerpt only for this result page.
paths(target,id,parent_id,path) AS (
    SELECT id,id,parent_id,'[]'::jsonb FROM selected
    UNION ALL
    SELECT p.target,f.id,f.parent_id,jsonb_build_array(jsonb_build_object(
        'id',f.id,'kind','folder','title',f.title)) || p.path
    FROM paths p JOIN LATERAL (
        SELECT id,parent_id,title FROM items WHERE id=p.parent_id OFFSET 0
    ) f ON true
),
allowed_paths AS (
    SELECT DISTINCT ON (p.target) p.target,
        CASE WHEN s.base>0 THEN jsonb_build_array(jsonb_build_object(
            'id',r.id,'title',r.name,'kind','project')) ELSE '[]'::jsonb END || p.path AS path
    FROM paths p JOIN selected s ON s.id=p.target
    JOIN roots r ON r.id=s.project_id
    LEFT JOIN direct d ON d.item_id=p.id
    WHERE (s.base>0 AND p.parent_id IS NULL) OR d.item_id IS NOT NULL
    ORDER BY p.target,jsonb_array_length(p.path) DESC
)
SELECT s.id, s.tier, s.score, s.title_key, s.at, s.rank, s.parent_rank,
       i.kind::text AS kind, i.title, i.version, i.changed_at,
       CASE WHEN s.base>0 THEN s.project_id END AS project_id,
       CASE WHEN s.parent_rank>0 THEN s.parent_id END AS parent_id,
       s.active_version, s.activation_no, s.withdrawn, ap.path,
       CASE WHEN s.tier=6 THEN left(ts_headline('simple',t.body,plainto_tsquery('simple',
           -- Case folding can change character counts (Straße becomes strasse).
           -- Both projections use the extractor's single word separator. Use
           -- the matching word's original spelling to locate a late excerpt.
           CASE WHEN t.folded<>t.body AND hit.position>0 THEN
             split_part(t.body,' ',cardinality(string_to_array(left(t.folded,hit.position),' ')))
           ELSE $3 END),
           'MaxWords=24, MinWords=8, StartSel="", StopSel=""'),320) END AS excerpt
FROM selected s JOIN items i ON i.id=s.id JOIN allowed_paths ap ON ap.target=s.id
LEFT JOIN page_text t ON s.tier=6 AND t.page_id=s.id AND t.version_no=s.active_version
CROSS JOIN LATERAL (SELECT strpos(t.folded,split_part($3,' ',1)) AS position) hit
ORDER BY s.at DESC, CASE WHEN s.at IS NOT NULL THEN s.id END DESC, s.tier, s.score, s.title_key COLLATE "C", s.id
