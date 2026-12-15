-- Bind the ledger to the installed definitions, including column grants and
-- execution privileges. Exclude data, planner statistics and physical object IDs.
WITH ns AS (SELECT oid, nspowner, nspacl FROM pg_namespace WHERE nspname = 'pages'),
relations AS (SELECT c.* FROM pg_class c JOIN ns ON c.relnamespace = ns.oid),
objects(record) AS (
    SELECT jsonb_build_array('schema', pg_get_userbyid(nspowner), nspacl::text) FROM ns
    UNION ALL
    SELECT jsonb_build_array('extension', e.extname, e.extversion)
      FROM pg_extension e JOIN ns ON e.extnamespace = ns.oid
    UNION ALL
    SELECT jsonb_build_array('relation', c.relname, c.relkind, c.relpersistence,
        c.relrowsecurity, pg_get_userbyid(c.relowner), c.relacl::text,
        CASE WHEN c.relkind = 'v' THEN pg_get_viewdef(c.oid) END)
      FROM relations c
    UNION ALL
    SELECT jsonb_build_array('column', c.relname, a.attname, a.attnum,
        format_type(a.atttypid,a.atttypmod), a.attnotnull, a.attidentity, a.attgenerated,
        a.attacl::text, pg_get_expr(d.adbin,d.adrelid))
      FROM relations c JOIN pg_attribute a ON a.attrelid = c.oid
      LEFT JOIN pg_attrdef d ON d.adrelid = c.oid AND d.adnum = a.attnum
      WHERE a.attnum > 0 AND NOT a.attisdropped
    UNION ALL
    SELECT jsonb_build_array('constraint', conname, conrelid::regclass::text,
        contypid::regtype::text, convalidated, condeferrable, condeferred, pg_get_constraintdef(c.oid))
      FROM pg_constraint c JOIN ns ON c.connamespace = ns.oid
    UNION ALL
    SELECT jsonb_build_array('index', c.relname, i.indisvalid, i.indisready, pg_get_indexdef(c.oid))
      FROM relations c JOIN pg_index i ON c.oid = i.indexrelid
    UNION ALL
    SELECT jsonb_build_array('trigger', c.relname, t.tgname, t.tgenabled, pg_get_triggerdef(t.oid))
      FROM relations c JOIN pg_trigger t ON c.oid = t.tgrelid WHERE NOT t.tgisinternal
    UNION ALL
    SELECT jsonb_build_array('fk_trigger', c.relname, t.tgfoid::regproc::text, t.tgenabled)
      FROM relations c JOIN pg_trigger t ON c.oid = t.tgrelid WHERE t.tgisinternal
    UNION ALL
    SELECT jsonb_build_array('enum', t.typname, e.enumsortorder, e.enumlabel)
      FROM pg_type t JOIN pg_enum e ON e.enumtypid = t.oid JOIN ns ON t.typnamespace = ns.oid
    UNION ALL
    SELECT jsonb_build_array('routine', pg_get_userbyid(p.proowner), p.proacl::text,
        pg_get_functiondef(p.oid))
      FROM pg_proc p JOIN ns ON p.pronamespace = ns.oid
)
SELECT sha256(convert_to(string_agg(record::text, E'\n' ORDER BY record::text COLLATE "C"), 'UTF8'))
FROM objects
