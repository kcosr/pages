import { useState } from 'react'
import { AppWindow, Plus, ShieldAlert } from 'lucide-react'
import { mutate } from '../app/api'
import { useApp } from '../app/model'
import { CopyValue, Dialog, ErrorNotice, HelpLink, useAction, useRead } from '../app/ui'
import { PermissionPicker, permissionLabel } from './Permissions'

type Client = {
  client_id: string
  name: string
  client_type: 'public' | 'confidential'
  redirect_uri: string
  scopes: string[]
  enabled: boolean
  connected_count: number
}

const path = '/admin/oauth/clients'

function Register({ close, done }: { close: () => void; done: () => void }) {
  const [name, setName] = useState('')
  const [redirect, setRedirect] = useState('')
  const [type, setType] = useState<Client['client_type']>('public')
  const [scopes, select] = useState<string[]>(['browse'])
  const [client, setClient] = useState<Client & { client_secret?: string }>()
  const action = useAction()
  if (client)
    return (
      <Dialog title="Client registered" close={close}>
        <div className="stack">
          <div>
            <h3>{client.name}</h3>
            <small>{client.redirect_uri}</small>
          </div>
          <div className="stack compact">
            <strong>Client ID</strong>
            <CopyValue label="Client ID" value={client.client_id} />
          </div>
          {client.client_type === 'confidential' &&
            (client.client_secret ? (
              <div className="stack compact">
                <strong>Client secret</strong>
                <p>Store this secret on the app’s server now. Pages can only show it once.</p>
                <CopyValue label="Client secret" value={client.client_secret} />
              </div>
            ) : (
              <ErrorNotice error="The secret is unavailable. Disable this client and register a new one." />
            ))}
          <p>
            Use <code>{location.origin}</code> as the OAuth issuer. Ask the app to connect to Pages to start
            authorization.
          </p>
          <div className="actions">
            <HelpLink article="oauth" />
            <button className="primary" onClick={close}>
              Done
            </button>
          </div>
        </div>
      </Dialog>
    )
  return (
    <Dialog title="Register OAuth client" close={close} locked={action.busy}>
      <form
        className="stack"
        onSubmit={(event) => {
          event.preventDefault()
          void action.run(async () => {
            const result = await mutate<Client & { client_secret?: string }>(path, {
              name: name.trim(),
              client_type: type,
              redirect_uri: redirect.trim(),
              scopes,
            })
            setClient(result)
            done()
          })
        }}
      >
        <label>
          Client name
          <input
            required
            autoFocus
            maxLength={100}
            value={name}
            onChange={(e) => setName(e.target.value)}
            placeholder="Observation assistant"
          />
        </label>
        <div className="stack compact">
          <label>
            Client type
            <select value={type} onChange={(e) => setType(e.target.value as Client['client_type'])}>
              <option value="public">Public</option>
              <option value="confidential">Confidential</option>
            </select>
          </label>
          <small>
            {type === 'public'
              ? 'For installed apps and command-line tools without a client secret.'
              : 'For an app with a secure server that can store a client secret.'}
          </small>
        </div>
        <div className="stack compact">
          <label>
            Redirect URI
            <input
              type="url"
              required
              maxLength={2048}
              spellCheck={false}
              autoCapitalize="off"
              autoComplete="off"
              value={redirect}
              onChange={(e) => setRedirect(e.target.value)}
              placeholder="https://app.example.com/callback"
            />
          </label>
          <small>
            Enter the app’s exact HTTPS callback without credentials or a fragment. HTTP is available on loopback
            addresses for local apps.
          </small>
        </div>
        <PermissionPicker selected={scopes} onChange={select} />
        <small>
          The app can request only the permissions you select. Each user reviews the request and chooses projects.
        </small>
        <ErrorNotice error={action.error} />
        <div className="actions">
          <HelpLink article="oauth" />
          <button className="primary" disabled={!scopes.length || !name.trim() || action.busy}>
            Register client
          </button>
        </div>
      </form>
    </Dialog>
  )
}

function ClientChange({ client, close, done }: { client: Client; close: () => void; done: () => void }) {
  const action = useAction()
  const verb = client.enabled ? 'Disable' : 'Enable'
  return (
    <Dialog title={verb + ' ' + client.name + '?'} close={close} locked={action.busy}>
      <div className="stack">
        <div>
          <strong>Client ID</strong>
          <small>{client.client_id}</small>
          <small>{client.redirect_uri}</small>
        </div>
        {client.enabled ? (
          <p className="notice error">
            <ShieldAlert />
            This revokes {client.connected_count} active connection{client.connected_count === 1 ? '' : 's'} and
            cancels pending requests for everyone. Versions saved through these connections cannot be activated for
            the first time. Users must authorize the app again if you re-enable it.
          </p>
        ) : (
          <p>Users can connect this app again. Each person must approve a new request.</p>
        )}
        <ErrorNotice error={action.error} />
        <div className="actions">
          <button disabled={action.busy} onClick={close}>
            Cancel
          </button>
          <button
            className={client.enabled ? 'primary danger' : 'primary'}
            disabled={action.busy}
            onClick={() =>
              action.run(async () => {
                await mutate(
                  path + '/' + encodeURIComponent(client.client_id),
                  { enabled: !client.enabled },
                  'PUT',
                )
                done()
              })
            }
          >
            {verb} client
          </button>
        </div>
      </div>
    </Dialog>
  )
}

export default function OAuthClients() {
  const clients = useRead<{ items: Client[] }>(path)
  const { message } = useApp()
  const [target, edit] = useState<Client | 'new'>()
  const close = () => edit(undefined)
  return (
    <section className="block stack">
      <div className="row wrap client-heading">
        <h2 className="grow">OAuth clients</h2>
        <HelpLink article="oauth" />
        <button className="primary" onClick={() => edit('new')}>
          <Plus />
          Register client
        </button>
      </div>
      <p>
        Register apps that can request access to Pages. To change a redirect URI, permissions or secret, register a
        replacement and disable the old client.
      </p>
      {clients.status ??
        clients.data?.items.map((client) => (
          <div className="row block credential-row client-row" key={client.client_id}>
            <AppWindow />
            <div className="grow stack compact">
              <div>
                <strong>{client.name}</strong>{' '}
                <span className="tag">{client.client_type === 'public' ? 'Public' : 'Confidential'}</span>{' '}
                {!client.enabled && <span className="tag">Disabled</span>}
                <small>
                  Client ID · <code>{client.client_id}</code>
                </small>
                <small>
                  Redirect URI · <bdi dir="ltr">{client.redirect_uri}</bdi>
                </small>
              </div>
              <small>{client.scopes.map(permissionLabel).join(' · ')}</small>
              {client.enabled && (
                <small>
                  {client.connected_count} active connection{client.connected_count === 1 ? '' : 's'}
                </small>
              )}
            </div>
            <button className={client.enabled ? 'danger border' : 'border'} onClick={() => edit(client)}>
              {client.enabled ? 'Disable' : 'Enable'}
            </button>
          </div>
        ))}
      {clients.data?.items.length === 0 && <small>No clients registered.</small>}
      {target === 'new' ? (
        <Register close={close} done={clients.retry} />
      ) : (
        target && (
          <ClientChange
            client={target}
            close={close}
            done={() => {
              clients.retry()
              message(target.enabled ? 'Client disabled' : 'Client enabled')
              close()
            }}
          />
        )
      )}
    </section>
  )
}
