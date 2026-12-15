import { useState } from 'react'
import { ShieldAlert } from 'lucide-react'
import { mutate } from '../app/api'
import { useApp } from '../app/model'
import { Dialog, ErrorNotice, HelpLink, useAction, useRead } from '../app/ui'

export type PolicyTarget = { id: string; kind: 'project' | 'folder' | 'page'; title: string }
type Mode = 'allow' | 'human' | 'inherit'
type Policy = {
  policy: Mode
  effective: Exclude<Mode, 'inherit'>
  team_blocked: boolean
  access_version: number
  source: string
}

export function ActivationPolicy({ target }: { target: PolicyTarget }) {
  const { open, refresh } = useApp()
  const root = target.kind === 'project'
  const path = (root ? '/projects/' : '/items/') + target.id + '/activation-policy'
  const policy = useRead<Policy>(path)
  const [choice, choose] = useState<Mode>()
  const action = useAction()
  const value = policy.data
  const mode = choice ?? value?.policy
  const inherited = target.kind === 'folder' || root
  return (
    <Dialog title="Agent activation" close={() => open(null)} locked={action.busy}>
      {policy.status ??
        (value && (
          <form
            className="stack"
            onSubmit={(event) => {
              event.preventDefault()
              if (!choice || choice === value.policy) return
              void action.run(async () => {
                await mutate(path, { access_version: value.access_version, policy: choice }, 'PUT')
                open(null)
                refresh('Activation policy saved')
              })
            }}
          >
            <div className="stack compact">
              <h3>{target.title}</h3>
              <small>
                Current policy · {value.effective === 'human' ? 'People only' : 'People and authorized agents'} ·{' '}
                {value.source}
              </small>
            </div>
            <label>
              Agent activation policy
              <select value={mode} onChange={(event) => choose(event.target.value as Mode)}>
                {!root && <option value="inherit">Inherit from parent</option>}
                <option value="human">People only</option>
                <option value="allow">People and authorized agents</option>
              </select>
            </label>
            {value.team_blocked && (
              <p className="notice error">
                <ShieldAlert />
                Site settings block agent activation in shared projects. Your choice will apply if the
                administrator allows it.
              </p>
            )}
            <p>
              Saving a version never makes it active automatically.{' '}
              {mode === 'allow'
                ? 'Agents with Editor access and activation permission can activate their own new versions.'
                : mode === 'human'
                  ? 'An editor or owner must activate each version in Pages.'
                  : 'The nearest explicit policy applies.'}
            </p>
            {inherited && (
              <small>
                Applies to all descendants that inherit this policy. More specific choices stay in effect.
              </small>
            )}
            <small>Changes require a sign-in within the last five minutes.</small>
            <ErrorNotice
              error={action.error}
              retry={() => {
                action.clear()
                choose(undefined)
                policy.retry()
              }}
            />
            <div className="actions">
              <HelpLink article="publishing" />
              <button className="primary" disabled={!choice || choice === value.policy || action.busy}>
                Save policy
              </button>
            </div>
          </form>
        ))}
    </Dialog>
  )
}
