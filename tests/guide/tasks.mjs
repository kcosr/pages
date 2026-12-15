// The keys are both the /help route IDs and the Markdown basenames. Keep these
// visible tasks in sync with consequential controls, even if articles move.
export const tasks = {
  start: ['Username','Password','Sign in','My pages','Library','Help','Tab','Enter','Escape'],
  accounts: ['New token','Permissions','Expiry in days','Revoke','Password','Sign out','Save site settings','Activity'],
  publishing: ['New page','Import folder','Preview','Submit for review','operation_id','MCP','HTTP','receipt','status'],
  library: ['Library','Field guides','Focus mode','Show navigation','Pin sidebar','New folder','Rename','Move','drag'],
  search: ['Filter titles','Search in','This folder and subfolders','Include page text','Show more','No matches'],
  review: ['Drafts','Pending review','Changes','Preview','Who will see it','Publish revision','Reject','Restore','Withdraw'],
  editing: ['Edit source','New page','Replace file','Save draft','Preview','Request review'],
  broker: ['Broker','token','Submit drafts','receipt','denied','retry'],
  teams: ['Users','New local user','Groups','New local group','Projects','Transfer'],
  sharing: ['Share','Library access','Shared with me','Restricted','Snapshot','Expiry','Revoke'],
  microsoft: ['Sign in with Microsoft','Microsoft Entra','Graph','Membership lifetime','Refresh interval','Refresh now'],
  recovery: ['Trash','Restore','Transfer','Empty Trash','recovery'],
}
export const team = new Set(['teams','sharing','microsoft','recovery'])
