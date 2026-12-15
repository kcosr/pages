import { type ReactNode } from 'react'
import { ShieldAlert } from 'lucide-react'

export function Toggle({
  checked,
  onChange,
  children,
  disabled,
}: {
  checked: boolean
  onChange: (value: boolean) => void
  children: ReactNode
  disabled?: boolean
}) {
  return (
    <label>
      <input type="checkbox" checked={checked} disabled={disabled} onChange={(e) => onChange(e.target.checked)} />
      <span>{children}</span>
    </label>
  )
}

const permissions = [
  ['browse', 'Browse folders and titles'],
  ['source', 'Read published source and history'],
  ['submit', 'Submit drafts'],
  ['publish', 'Publish immediately when policy permits'],
  ['publish_shared', 'Publish to shared audiences'],
  ['organize', 'Create folders'],
] as const

export function permissionLabel(scope: string) {
  return permissions.find(([key]) => scope === key)?.[1] ?? scope
}

function toggle(selected: string[], item: string, enabled: boolean) {
  return enabled ? [...selected, item] : selected.filter((value) => value !== item)
}

type Selection = { selected: string[]; onChange: (selection: string[]) => void }

export function PermissionPicker({ selected, onChange }: Selection) {
  function change(scope: string, enable: boolean) {
    const next = new Set(toggle(selected, scope, enable))
    if (enable && scope === 'publish_shared') next.add('publish')
    if (enable && next.has('publish')) next.add('submit')
    if (!enable && scope === 'submit') next.delete('publish')
    if (!next.has('publish')) next.delete('publish_shared')
    onChange([...next])
  }
  return (
    <fieldset className="permissions stack compact">
      <legend>Permissions</legend>
      {permissions.map(([key, text]) => (
        <Toggle key={key} checked={selected.includes(key)} onChange={(value) => change(key, value)}>
          {text}
        </Toggle>
      ))}
      {selected.includes('publish_shared') && (
        <p className="notice error">
          <ShieldAlert />
          This can publish directly to other people and live links when site policy allows.
        </p>
      )}
    </fieldset>
  )
}

export function ProjectPicker({
  projects,
  selected,
  onChange,
}: Selection & { projects: { id: string; name: string }[] }) {
  return (
    <fieldset className="permissions stack compact">
      <legend>Projects</legend>
      {projects.map((p) => (
        <Toggle
          key={p.id}
          checked={selected.includes(p.id)}
          disabled={!selected.includes(p.id) && selected.length >= 100}
          onChange={(value) => onChange(toggle(selected, p.id, value))}
        >
          {p.name}
        </Toggle>
      ))}
      {!projects.length && <small>You need access to a project to continue.</small>}
      {selected.length >= 100 && <small>Up to 100 projects can be selected.</small>}
    </fieldset>
  )
}
