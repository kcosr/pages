-- Non-restorable, anonymous in the UI. Keep the ordinary batch and item
-- references so only a confirmed Empty Trash can permanently reclaim them.
ALTER TABLE trash_batches ADD COLUMN private_discard boolean NOT NULL DEFAULT false;

-- Earlier releases left pages with only discarded private copies outside
-- Trash. Do not touch numbered pages, work still in progress or anything
-- already in a folder's Trash batch.
WITH batches AS (
    INSERT INTO trash_batches(project_id, root_id, trashed_by, private_discard)
    SELECT i.project_id, i.id, i.created_by, true
    FROM items i JOIN page_heads h ON h.page_id=i.id
    WHERE NOT i.listed AND i.trash_id IS NULL AND h.active_version IS NULL
      AND EXISTS (SELECT FROM submissions WHERE page_id=i.id)
      AND NOT EXISTS (SELECT FROM submissions WHERE page_id=i.id
                      AND (state <> 'discarded' OR version_no IS NOT NULL))
    RETURNING id,root_id
), moved AS (
    UPDATE items i SET trash_id=b.id, parent_id=NULL, version=i.version+1, changed_at=now()
    FROM batches b WHERE i.id=b.root_id RETURNING i.project_id
)
UPDATE projects SET tree_version=tree_version+1
WHERE id IN (SELECT project_id FROM moved);
