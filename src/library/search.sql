-- The explicit partial-index predicates match all three title indexes. Bind
-- simple text as data. No SQL regex, wildcards or raw tsquery syntax from callers.
-- The first keystrokes often match most of a library. A prefix includes every
-- exact match, so the common prefix-only case need not group or deduplicate.
WITH options AS NOT MATERIALIZED (
    SELECT $13::boolean OR $14::text IS NOT NULL OR $15::boolean OR $16::boolean AS multiple
)
SELECT id,CASE WHEN title_key=$3 THEN 1 ELSE 2 END,NULL::timestamptz
FROM items, options
WHERE NOT multiple AND listed AND trash_id IS NULL AND title_key LIKE $12 ESCAPE '!'
    AND ($11::uuid IS NULL OR project_id=$11) AND ($17::text IS NULL OR kind::text=$17)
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
) h, options
WHERE multiple AND ($17::text IS NULL OR EXISTS(SELECT FROM items WHERE id=h.id AND kind::text=$17))
GROUP BY h.id
