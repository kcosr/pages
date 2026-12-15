import { RefreshCw } from 'lucide-react'
import { IconButton, shortDate, useRead } from '../app/ui'

type Change = { principal_id: string; display_name: string; role: string }
type Details = {
  target_display_name?: string
  added?: Change[]
  removed?: Change[]
}
type Event = {
  id: string
  occurred_at: string
  actor_id: string | null
  actor_display_name?: string | null
  event: string
  details: Details
}
function Changes({ label, changes }: { label: string; changes?: Change[] }) {
  if (!changes?.length) return null
  return (
    <div>
      <strong>{label}</strong>
      <ul>
        {changes.map(({ display_name, principal_id, role }) => (
          <li key={principal_id + '-' + role}>
            {display_name || principal_id} · {role}
          </li>
        ))}
      </ul>
    </div>
  )
}
export function Activity({ projectId }: { projectId?: string }) {
  const list = useRead<{ items: Event[] }>(projectId ? '/projects/' + projectId + '/audit' : '/admin/audit')
  return (
    <section className="stack block">
      <div className="row">
        <h2 className="grow">Recent activity</h2>
        <IconButton label="Refresh activity" onClick={list.retry}>
          <RefreshCw />
        </IconButton>
      </div>
      {list.status ??
        list.data?.items.map((entry) => (
          <details className="audit" key={entry.id}>
            <summary>
              {entry.event.replaceAll('_', ' ')} · {shortDate(entry.occurred_at)}
            </summary>
            <p>
              {entry.actor_display_name || entry.actor_id || 'System'}
              {entry.details.target_display_name && <> · {entry.details.target_display_name}</>}
            </p>
            <Changes label="Removed" changes={entry.details.removed} />
            <Changes label="Added" changes={entry.details.added} />
            <details>
              <summary>Event details</summary>
              <small>Actor · {entry.actor_id ?? 'System'}</small>
              <pre>{JSON.stringify(entry.details, null, 2)}</pre>
            </details>
          </details>
        ))}
      {list.data?.items.length === 0 && <p>No activity to show.</p>}
    </section>
  )
}
