-- Synthetic active pages. All immutable packages can refer to one small
-- shared blob. Insert through the regular constraints and sealing triggers.
BEGIN;
SET LOCAL statement_timeout = '120s';
INSERT INTO items(id,project_id,parent_id,kind,listed,title,title_key,created_by)
SELECT md5('branch'||n)::uuid,project_id,id,'folder',true,'Branch '||n,'branch '||n,created_by
FROM items,generate_series(0,499) n WHERE title='Guides';

INSERT INTO items(id,project_id,parent_id,kind,listed,title,title_key,created_by)
SELECT md5('report'||n)::uuid,project_id,id,'page',true,label,lower(label),created_by
FROM generate_series(0,49999) n
JOIN items ON id=md5('branch'||(n/100))::uuid
CROSS JOIN LATERAL (
    SELECT CASE WHEN n=123 THEN 'Quasar XYZ' ELSE 'Report '||n END AS label
) named;
INSERT INTO page_heads(page_id)
SELECT md5('report'||n)::uuid FROM generate_series(0,49999) n;
INSERT INTO packages(id,page_id,manifest_hash)
SELECT md5('package'||n)::uuid,md5('report'||n)::uuid,manifest_hash
FROM generate_series(0,49999) n CROSS JOIN packages WHERE page_id='00000000-0000-0000-0000-00000000000a';
INSERT INTO package_files(package_id,path,media_type,digest)
SELECT md5('package'||n)::uuid,'index.html','text/html',sha256('<h1>Common content</h1>'::bytea)
FROM generate_series(0,49999) n;
UPDATE packages SET sealed=true WHERE NOT sealed;
-- The pre-existing library predates the timed submissions and is outside
-- the account's rolling one-minute rate window.
INSERT INTO submissions(id,page_id,package_id,submitted_by,version_no,state,submitted_at)
SELECT md5('submission'||n)::uuid,md5('report'||n)::uuid,md5('package'||n)::uuid,
    id,1,'activated',now()-interval '1 day'
FROM generate_series(0,49999) n CROSS JOIN credentials
WHERE credentials.id='00000000-0000-0000-0000-000000000005';
INSERT INTO publications(page_id,version_no,submission_id)
SELECT md5('report'||n)::uuid,1,md5('submission'||n)::uuid FROM generate_series(0,49999) n;
INSERT INTO activations(page_id,activation_no,version_no,activated_by,activated_at)
SELECT md5('report'||n)::uuid,1,1,'00000000-0000-0000-0000-000000000004',now()-interval '1 day'
FROM generate_series(0,49999) n;
UPDATE page_heads SET active_version=1,activation_no=1 WHERE active_version IS NULL;
INSERT INTO page_text(page_id,version_no,body,folded)
SELECT md5('report'||n)::uuid,1,'Common content','common content' FROM generate_series(0,49999) n;

-- The selective body hit belongs to a real 25 MiB submission.
INSERT INTO item_grants(item_id,principal_id,role) SELECT id,'00000000-0000-0000-0000-000000000003','viewer' FROM items WHERE title='Bundle 2';
-- An inaccessible sibling deliberately matches the title prefix.
INSERT INTO items(project_id,kind,listed,title,title_key,created_by)
SELECT project_id,'folder',true,'Quasar XYZ','quasar xyz',created_by FROM items WHERE title='Guides';
WITH RECURSIVE chain(n,id,parent) AS (
    SELECT 1,md5('depth1')::uuid,id FROM items WHERE title='Guides'
    UNION ALL SELECT n+1,md5('depth'||(n+1))::uuid,id FROM chain WHERE n<12
)
INSERT INTO items(id,project_id,parent_id,kind,listed,title,title_key,created_by)
SELECT chain.id,project_id,parent,'folder',true,'Depth '||n,'depth '||n,created_by
FROM chain,items WHERE title='Guides';
COMMIT;
