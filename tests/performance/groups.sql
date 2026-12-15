-- 1,000 enabled local groups all grant the same subtree. Two more groups
-- overlap on each branch. No project-wide membership for the reader.
BEGIN;
INSERT INTO principals(id,kind,display_name)
SELECT md5('overlap'||n)::uuid,'group','Team '||n FROM generate_series(0,999) n;
INSERT INTO groups(id,source)
SELECT md5('overlap'||n)::uuid,'local' FROM generate_series(0,999) n;
INSERT INTO local_members(group_id,user_id)
SELECT md5('overlap'||n)::uuid,'00000000-0000-0000-0000-000000000002' FROM generate_series(0,999) n;
INSERT INTO item_grants(item_id,principal_id,role)
SELECT '00000000-0000-0000-0000-000000000008',md5('overlap'||n)::uuid,'viewer' FROM generate_series(0,999) n;
INSERT INTO item_grants(item_id,principal_id,role)
SELECT md5('branch'||(n/2))::uuid,md5('overlap'||n)::uuid,'viewer' FROM generate_series(0,999) n;
COMMIT;
