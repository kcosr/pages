-- The explicit partial-index predicates match all three title indexes. Bind
-- simple text as data. No SQL regex, wildcards or raw tsquery syntax from callers.
-- The first keystrokes often match most of a library. A prefix includes every
-- exact match, and in text_pattern_ops (~<~ / C) order exact matches (tier 1)
-- precede all strict prefix matches (tier 2), so the prefix-only branch can
-- stream directly from the B-tree index and stop as soon as LIMIT $5 authorized
-- rows are found.
SELECT p.id, p.tier, NULL::timestamptz
FROM (
    WITH direct_ids AS MATERIALIZED (
        SELECT coalesce(array_agg(item_id), '{}'::uuid[]) AS ids FROM direct
    )
    SELECT i.id,
           CASE WHEN i.title_key=$3 THEN 1 ELSE 2 END AS tier
    FROM items i
    JOIN roots r ON r.id=i.project_id
    CROSS JOIN direct_ids ds
    LEFT JOIN page_heads h ON h.page_id=i.id
    LEFT JOIN LATERAL (
        WITH RECURSIVE a(id,parent_id,seen) AS (
            SELECT p.id, p.parent_id, ARRAY[p.id]
            FROM items p
            WHERE p.id=i.parent_id AND p.listed AND p.trash_id IS NULL
            UNION ALL
            SELECT p.id, p.parent_id, a.seen || p.id
            FROM a JOIN items p ON p.id=a.parent_id
            WHERE a.parent_id IS NOT NULL AND p.listed AND p.trash_id IS NULL
              AND NOT (p.id = ANY(a.seen))
        )
        SELECT true AS valid, bool_or(a.id = ANY(ds.ids)) AS granted
        FROM a
        HAVING bool_or(a.parent_id IS NULL)
           AND ($4::uuid IS NULL OR bool_or(a.id=$4))
    ) g ON i.parent_id IS NOT NULL
    WHERE NOT ($13::boolean OR $14::text IS NOT NULL OR $15::boolean OR $16::boolean)
      AND i.listed AND i.trash_id IS NULL
      AND i.title_key LIKE $12 ESCAPE '!'
      AND ($11::uuid IS NULL OR i.project_id=$11)
      AND ($17::text IS NULL OR i.kind::text=$17)
      AND (i.kind='folder' OR h.live_no IS NOT NULL)
      AND (i.kind='folder' OR NOT EXISTS (
          SELECT 1 FROM publications n
          JOIN submissions s ON s.id=n.submission_id
          JOIN withdrawals blocked ON blocked.package_id=s.package_id
          WHERE n.page_id=i.id AND n.revision_no=h.live_no
      ))
      AND ((i.parent_id IS NULL AND $4::uuid IS NULL) OR g.valid IS TRUE)
      AND (r.rank > 0 OR coalesce(g.granted, false) OR i.id = ANY(ds.ids))
      AND ($9::uuid IS NULL
           OR (i.title_key ~>=~ $8::text
               AND (i.title_key ~>~ $8::text OR i.id > $9::uuid)))
    ORDER BY i.title_key USING ~<~, i.id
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
    JOIN page_heads p ON p.page_id=t.page_id AND p.live_no=t.revision_no
    JOIN items i ON i.id=p.page_id
    WHERE $16 AND (SELECT index_text FROM site)
      AND i.listed AND i.trash_id IS NULL AND t.document @@ plainto_tsquery('simple',$3)
      AND ($11 IS NULL OR i.project_id=$11)
) h
WHERE ($13::boolean OR $14::text IS NOT NULL OR $15::boolean OR $16::boolean)
  AND ($17::text IS NULL OR EXISTS(SELECT FROM items WHERE id=h.id AND kind::text=$17))
GROUP BY h.id
