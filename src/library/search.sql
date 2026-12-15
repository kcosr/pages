-- The explicit partial-index predicates match all three title indexes. Bind
-- simple text as data. No SQL regex, wildcards or raw tsquery syntax from callers.
-- The first keystrokes often match most of a library. A prefix includes every
-- exact match, and in text_pattern_ops (~<~ / C) order exact matches (tier 1)
-- precede all strict prefix matches (tier 2). Separate project-level access
-- (streamed per authorized project via project_title_prefix) from item-only
-- grants (probe children of up to 64 folders when sparse, stream only
-- granted projects and filter by visible parent IDs when broad).
SELECT p.id, p.tier, NULL::timestamptz
FROM (
    WITH RECURSIVE
    direct_roots AS MATERIALIZED (
        SELECT i.id, i.project_id, i.kind, i.parent_id, i.title_key,
               ((i.parent_id IS NULL AND $4::uuid IS NULL) OR coalesce(up.in_scope, false)) AS strict_scope,
               ($4::uuid IS NULL OR i.id = $4 OR coalesce(up.in_scope, false)) AS subtree_scope
        FROM direct d
        JOIN items i ON i.id = d.item_id
        JOIN roots r ON r.id = i.project_id
        LEFT JOIN direct dp ON dp.item_id = i.parent_id
        LEFT JOIN items pi ON pi.id = dp.item_id AND pi.listed AND pi.trash_id IS NULL
        LEFT JOIN LATERAL (
            WITH RECURSIVE u(id, parent_id, seen) AS (
                SELECT p.id, p.parent_id, ARRAY[p.id]
                FROM items p
                WHERE p.id = i.parent_id AND p.listed AND p.trash_id IS NULL
                UNION ALL
                SELECT p.id, p.parent_id, u.seen || p.id
                FROM u JOIN items p ON p.id = u.parent_id
                WHERE u.parent_id IS NOT NULL AND p.listed AND p.trash_id IS NULL
                  AND NOT (p.id = ANY(u.seen))
            )
            SELECT true AS valid, ($4::uuid IS NULL OR bool_or(u.id = $4)) AS in_scope
            FROM u
            HAVING bool_or(u.parent_id IS NULL)
        ) up ON i.parent_id IS NOT NULL AND pi.id IS NULL
        WHERE NOT ($13::boolean OR $14::text IS NOT NULL OR $15::boolean OR $16::boolean)
          AND r.rank = 0
          AND ($11::uuid IS NULL OR i.project_id = $11)
          AND i.listed AND i.trash_id IS NULL
          AND pi.id IS NULL
          AND (i.parent_id IS NULL OR up.valid IS TRUE)
    ),
    down_folders(id, project_id, in_scope) AS (
        SELECT dr.id, dr.project_id, dr.subtree_scope
        FROM direct_roots dr
        WHERE dr.kind = 'folder'
        UNION
        SELECT c.id, c.project_id, df.in_scope OR c.id = $4
        FROM down_folders df
        JOIN items c ON c.project_id = df.project_id AND c.parent_id = df.id
        WHERE c.kind = 'folder' AND c.listed AND c.trash_id IS NULL
    ),
    -- Cache visible parents, never every page in their subtrees. Bound
    -- expansion even for grants on roots of very large folder hierarchies.
    capped_folders AS MATERIALIZED (
        SELECT id, project_id, in_scope FROM down_folders LIMIT 4097
    ),
    folder_summary AS MATERIALIZED (
        SELECT count(*) > 64 AS broad, count(*) > 4096 AS overflow FROM capped_folders
    ),
    project_hits AS (
        SELECT i.id, i.title_key, CASE WHEN i.title_key = $3 THEN 1 ELSE 2 END AS tier
        FROM roots r
        JOIN LATERAL (
            SELECT i.id, i.title_key
            FROM items i
            LEFT JOIN page_heads h ON h.page_id = i.id
            LEFT JOIN LATERAL (
                WITH RECURSIVE a(id, parent_id, seen) AS (
                    SELECT p.id, p.parent_id, ARRAY[p.id]
                    FROM items p
                    WHERE p.id = i.parent_id AND p.listed AND p.trash_id IS NULL
                    UNION ALL
                    SELECT p.id, p.parent_id, a.seen || p.id
                    FROM a JOIN items p ON p.id = a.parent_id
                    WHERE a.parent_id IS NOT NULL AND p.listed AND p.trash_id IS NULL
                      AND NOT (p.id = ANY(a.seen))
                )
                SELECT true AS valid
                FROM a
                HAVING bool_or(a.parent_id IS NULL)
                   AND ($4::uuid IS NULL OR bool_or(a.id = $4))
            ) g ON i.parent_id IS NOT NULL
            WHERE i.project_id = r.id
              AND i.listed AND i.trash_id IS NULL
              AND i.title_key LIKE $12 ESCAPE '!'
              AND ($17::text IS NULL OR i.kind::text = $17)
              AND (i.kind = 'folder' OR h.active_version IS NOT NULL)
              AND (i.kind = 'folder' OR NOT EXISTS (
                  SELECT 1 FROM publications n
                  JOIN submissions s ON s.id = n.submission_id
                  JOIN withdrawals blocked ON blocked.package_id = s.package_id
                  WHERE n.page_id = i.id AND n.version_no = h.active_version
              ))
              AND ((i.parent_id IS NULL AND $4::uuid IS NULL) OR g.valid IS TRUE)
              AND ($9::uuid IS NULL
                   OR (i.title_key ~>=~ $8::text
                       AND (i.title_key ~>~ $8::text OR i.id > $9::uuid)))
            ORDER BY i.title_key USING ~<~, i.id
            LIMIT $5
        ) i ON true
        WHERE NOT ($13::boolean OR $14::text IS NOT NULL OR $15::boolean OR $16::boolean)
          AND r.rank > 0
          AND ($11::uuid IS NULL OR r.id = $11)
    ),
    sparse_item_candidates AS (
        SELECT dr.id
        FROM direct_roots dr
        WHERE NOT (SELECT broad FROM folder_summary)
          AND dr.strict_scope
          AND dr.title_key LIKE $12 ESCAPE '!'
          AND ($17::text IS NULL OR dr.kind::text = $17)
          AND ($9::uuid IS NULL
               OR (dr.title_key ~>=~ $8::text
                   AND (dr.title_key ~>~ $8::text OR dr.id > $9::uuid)))
        UNION
        SELECT i.id
        FROM (SELECT DISTINCT id, project_id FROM capped_folders WHERE in_scope) cf
        JOIN items i ON i.project_id = cf.project_id AND i.parent_id = cf.id
        WHERE NOT (SELECT broad FROM folder_summary)
          AND i.listed AND i.trash_id IS NULL
          AND i.title_key LIKE $12 ESCAPE '!'
          AND ($17::text IS NULL OR i.kind::text = $17)
          AND ($9::uuid IS NULL
               OR (i.title_key ~>=~ $8::text
                   AND (i.title_key ~>~ $8::text OR i.id > $9::uuid)))
    ),
    sparse_item_hits AS (
        SELECT i.id, i.title_key, CASE WHEN i.title_key = $3 THEN 1 ELSE 2 END AS tier
        FROM sparse_item_candidates c
        JOIN items i ON i.id = c.id
        LEFT JOIN page_heads h ON h.page_id = i.id
        WHERE (i.kind = 'folder' OR h.active_version IS NOT NULL)
          AND (i.kind = 'folder' OR NOT EXISTS (
              SELECT 1 FROM publications n
              JOIN submissions s ON s.id = n.submission_id
              JOIN withdrawals blocked ON blocked.package_id = s.package_id
              WHERE n.page_id = i.id AND n.version_no = h.active_version
          ))
        ORDER BY i.title_key USING ~<~, i.id
        LIMIT $5
    ),
    broad_projects AS (
        SELECT DISTINCT project_id FROM direct_roots
    ),
    broad_item_hits AS (
        SELECT i.id, i.title_key, CASE WHEN i.title_key = $3 THEN 1 ELSE 2 END AS tier
        FROM broad_projects bp
        JOIN LATERAL (
            SELECT i.id, i.title_key
            FROM items i
            LEFT JOIN page_heads h ON h.page_id = i.id
            WHERE i.project_id = bp.project_id
              AND i.listed AND i.trash_id IS NULL
              AND i.title_key LIKE $12 ESCAPE '!'
              AND ($17::text IS NULL OR i.kind::text = $17)
              -- These independent sets can be hashed once. Walk an item's
              -- path only if the folder cache could not cover its ancestry.
              AND (i.id IN (SELECT id FROM direct_roots WHERE strict_scope)
                   OR i.parent_id IN (SELECT id FROM capped_folders WHERE in_scope)
                   OR ((SELECT overflow FROM folder_summary) AND EXISTS (
                       WITH RECURSIVE a(id, parent_id) AS (
                           SELECT p.id, p.parent_id
                           FROM items p
                           WHERE p.id = i.parent_id AND p.listed AND p.trash_id IS NULL
                           UNION
                           SELECT p.id, p.parent_id
                           FROM a JOIN items p ON p.id = a.parent_id
                           WHERE p.listed AND p.trash_id IS NULL
                       )
                       SELECT FROM a
                       HAVING bool_or(a.parent_id IS NULL)
                          AND ($4::uuid IS NULL OR bool_or(a.id = $4))
                          AND bool_or(a.id IN (SELECT id FROM direct_roots))
                   )))
              AND (i.kind = 'folder' OR h.active_version IS NOT NULL)
              AND (i.kind = 'folder' OR NOT EXISTS (
                  SELECT 1 FROM publications n
                  JOIN submissions s ON s.id = n.submission_id
                  JOIN withdrawals blocked ON blocked.package_id = s.package_id
                  WHERE n.page_id = i.id AND n.version_no = h.active_version
              ))
              AND ($9::uuid IS NULL
                   OR (i.title_key ~>=~ $8::text
                       AND (i.title_key ~>~ $8::text OR i.id > $9::uuid)))
            ORDER BY i.title_key USING ~<~, i.id
            LIMIT $5
        ) i ON true
        WHERE NOT ($13::boolean OR $14::text IS NOT NULL OR $15::boolean OR $16::boolean)
          AND (SELECT broad FROM folder_summary)
    ),
    combined AS (
        SELECT id, title_key, tier FROM project_hits
        UNION ALL
        SELECT id, title_key, tier FROM sparse_item_hits
        UNION ALL
        SELECT id, title_key, tier FROM broad_item_hits
    )
    SELECT id, tier
    FROM combined
    ORDER BY title_key USING ~<~, id
    LIMIT $5
) p
UNION ALL
SELECT h.id, min(h.tier), NULL::timestamptz
FROM (
    SELECT id,1 AS tier FROM items
    WHERE listed AND trash_id IS NULL AND title_key=$3
      AND ($11::uuid IS NULL OR project_id=$11)
    UNION ALL
    SELECT id,2 FROM items
    WHERE listed AND trash_id IS NULL AND title_key LIKE $12 ESCAPE '!'
      AND ($11 IS NULL OR project_id=$11)
    UNION ALL
    SELECT id,3 FROM items
    WHERE listed AND trash_id IS NULL AND $13 AND to_tsvector('simple',title_key) @@ plainto_tsquery('simple',$3)
      AND ($11 IS NULL OR project_id=$11)
    UNION ALL
    SELECT id,4 FROM items
    WHERE listed AND trash_id IS NULL AND $14::text IS NOT NULL AND title_key LIKE $14 ESCAPE '!'
      AND ($11 IS NULL OR project_id=$11)
    UNION ALL
    SELECT id,5 FROM items
    WHERE listed AND trash_id IS NULL AND $15 AND title_key % $3
      AND ($11 IS NULL OR project_id=$11)
    UNION ALL
    SELECT i.id,6 FROM page_text t
    JOIN page_heads p ON p.page_id=t.page_id AND p.active_version=t.version_no
    JOIN items i ON i.id=p.page_id
    WHERE $16 AND (SELECT index_text FROM site)
      AND i.listed AND i.trash_id IS NULL AND t.document @@ plainto_tsquery('simple',$3)
      AND ($11 IS NULL OR i.project_id=$11)
) h
WHERE ($13::boolean OR $14::text IS NOT NULL OR $15::boolean OR $16::boolean)
  AND ($17::text IS NULL OR EXISTS(SELECT FROM items WHERE id=h.id AND kind::text=$17))
GROUP BY h.id
