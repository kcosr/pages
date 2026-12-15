# Authorize agents with OAuth

Pages issues its own OAuth tokens for REST and MCP. The local owner can authorize the CLI on a new installation. In a team, each person signs in to their own Pages account and chooses which projects the app can use. Microsoft sign-in is optional. An OAuth connection cannot renew Microsoft group membership.

[Illustrated setup](../guide/oauth.md) · [CLI and MCP examples](../reference/agents.md) · [Error recovery](../reference/errors.md)

## Check the installation

Use the exact management origin as the issuer, with no trailing slash. These examples use `https://pages.example.org`. The [management proxy](installation.md#https-and-the-reverse-proxy) must preserve authorization and challenge headers, redirects and cookies. Keep request bodies, query strings and credentials out of logs. The authorization server and both protected resources run on this origin.

| Request on the management origin | Check |
| --- | --- |
| `GET /.well-known/oauth-authorization-server` | The issuer matches the origin. Check the authorization, token and revocation endpoints and S256 support. |
| `GET /.well-known/oauth-protected-resource/mcp` | The resource is `https://pages.example.org/mcp`. The root `/.well-known/oauth-protected-resource` also describes MCP. |
| `GET /.well-known/oauth-protected-resource/api/v1` | The resource is `https://pages.example.org/api/v1`. |
| `GET /api/v1/projects` without a bearer or cookies | Look for HTTP 401 and a Bearer challenge in `WWW-Authenticate` pointing to the appropriate `resource_metadata` URL. |

Anonymous requests share 1,024 pending slots across all instances. Each IPv4 address or IPv6 /64 prefix supplied by a trusted proxy can start 30 requests per minute. Anonymous requests without a verified address share one local allowance. Each signed-in user has a separate allowance of ten starts per minute and 32 pending requests. A full anonymous queue leaves these slots available. A decision clears the binding cookie. Completing the exchange frees the slot immediately. Each verified proxy address can also make 600 combined token and revocation requests per minute. Check the proxy address mapping if many users receive HTTP 429 together.

For the built-in public client `pages-cli`, run `pages login --url https://pages.example.org` and select **My pages**. Use `pages projects --url https://pages.example.org --json` to check the result. The default `browse,submit` scopes let an editor browse, save versions and check their status. The CLI uses the REST resource. Pages saves every agent-created version as inactive, including the first one. A person can activate it in the browser. To allow a separate agent activation, configure [activation policy](#configure-agent-activation) and include `activate` in the grant **before saving the version**.

## Register a client

1. Sign in as a site administrator. Open **Settings → OAuth clients → Register client**. Registration and changes require a sign-in within the last five minutes. Pages requires administrator registration so only approved callbacks and permission sets can receive authorization. Choose an MCP client that accepts a pre-registered client ID. Dynamic registration is unavailable.
2. Choose a recognizable **Client name** of up to 100 characters and a **Client type**. The name **Pages CLI** is reserved. Use **Public** for an installed app that cannot keep a shared secret. Use **Confidential** for a server able to protect its secret. Both types must use S256 PKCE.
3. Enter the application's exact **Redirect URI**. Use HTTPS with no fragment, embedded credentials or reserved OAuth response parameters. HTTP is limited to `127.0.0.1`, `[::1]` or `localhost`. A `localhost` callback must match exactly. A public client using HTTP on a literal loopback IP registered without a port can choose the port at runtime. The CLI registers `http://127.0.0.1/oauth/callback` and listens on a temporary port.
4. Select the maximum **Permissions** needed and choose **Register client**. Give the client its ID. Copy a confidential client's secret directly to its protected configuration. Pages shows that secret once.

### Choose scopes

The client requests a subset of its registered scopes, separated by spaces on the wire. Each name must appear once. The person approves the entire request for 1–100 chosen projects, or denies it. On a single-user site select the personal project. A new project needs new consent. Every operation also checks the signed-in person’s current role and access to the destination.

| Scope | Permission in Pages | Delegated action |
| --- | --- | --- |
| `browse` | Browse folders and titles | List projects, browse folders, search and read visible page metadata as Viewer or higher |
| `source` | Read source and version history | List numbered versions and read available packages, including inactive ones, as Editor or Owner |
| `submit` | Save versions | Stage packages, save an inactive first or later version and check the status of versions saved for this account as Editor or Owner |
| `activate` | Activate own versions | Make a separate activation request for a new version saved by this credential. Requires `submit`, Editor or Owner rights and an effective policy allowing agents. |
| `organize` | Create folders | Create folders as Editor or Owner |

For a read-only browser, request `browse`. An agent updating an existing package usually needs `browse source submit`. Add `activate` only when the person wants the client to change what readers see. A client without this scope can still save a version for an editor to inspect and activate. Private working drafts, sharing, policy administration, rollback, discard and withdrawal remain browser actions.

## Configure agent activation

**People only** is the default for every project. Granting an app a scope leaves that rule in place. Configure both layers when delegating activation.

1. An Owner opens the project root and chooses **Agent activation → People and authorized agents → Save policy**. For a smaller area, use **Folder actions → Agent activation** or **Page actions → Agent activation**. The nearest explicit rule wins, starting at the page and moving up through folders to the project. **Inherit from parent** removes a local override. Recheck the effective policy after moving a page.
2. For a shared project, an administrator must also turn on **Settings → Site settings → Agent activation → Allow agent activation in shared projects** and choose **Save activation policy**. This switch defaults to off. Turning it on lets previously saved project and item choices take effect. Review those choices before enabling it. Personal projects follow their own policies regardless of this switch.
3. Authorize the app with `submit` and `activate` for the selected project. For the CLI, `pages login --scope browse,source,submit,activate` also permits finding the page and inspecting the package. The connection must be the one used to save the version. A separate OAuth grant for the same person, client or project has its own identity.
4. Save the version and inspect `can_activate`. Use `get_submission` or `pages status --submission ID` for the current result if access or policy might have changed. An explicit `activate_version` request checks the current grant, permissions, effective policy, package and activation counter again.

Each activation increments `activation_no`. An agent may activate only a version it saved on the current activation and which has never been active. If an editor switches to another version and back, the active files may look familiar but the counter has advanced. Have the editor compare versions in Pages or save a new version based on the latest files. See [activation examples](../reference/agents.md#activate-a-version), [project and item policies](../guide/accounts.md#choose-where-an-agent-can-activate) and [shared-project controls](../guide/teams.md#allow-agent-activation-in-shared-projects).

## Authorize a client

Use one grant for each resource. The example below authorizes an MCP client. A REST client follows the same steps with `https://pages.example.org/api/v1` as its resource.

### Start authorization

Discover the issuer and endpoints above. Generate fresh random state and a private PKCE verifier for this attempt. Use 43–128 ASCII letters, digits or `-._~` characters for the verifier. Store them with the expected issuer, redirect URI and resource. The S256 challenge is the SHA-256 digest of the verifier's ASCII bytes, encoded as unpadded base64url.

Open `GET /oauth/authorize` in the user's browser with the following query fields. URL-encode the values. The table shows decoded values.

| Field | Example value |
| --- | --- |
| `response_type` | `code` |
| `client_id` | The registered client ID |
| `redirect_uri` | `https://client.example.org/callback` |
| `resource` | `https://pages.example.org/mcp` |
| `scope` | `browse submit` |
| `state` | The client's random value for this attempt |
| `code_challenge` | The S256 challenge |
| `code_challenge_method` | `S256` |

If omitted, the resource defaults to MCP and the scope to `browse` where allowed. Supply both explicitly.

### Complete consent and exchange the code

1. Pages redirects to a browser-bound consent screen. Sign in if prompted. Pending requests expire after ten minutes. The Pages CLI waits five minutes for its callback. Verify the account, application, callback, resource and permissions. Review **Projects**, then choose **Allow access** or **Deny access**. Keep the same browser throughout.
2. On the registered callback, validate `iss` against the issuer and match `state` to the initiating request. Stop on denial or any mismatch. Exchange the returned code once within 60 seconds.
3. Send `POST /oauth/token` as `application/x-www-form-urlencoded`. Keep cookies and query parameters off the token and revocation requests. Supply `grant_type=authorization_code`, `code`, `code_verifier`, the same `redirect_uri` and the same `resource`. A public client includes `client_id` in the form. A confidential client authenticates using HTTP Basic (`client_secret_basic`) or the form fields `client_id` and `client_secret` (`client_secret_post`). Use one method.

An example success response for MCP follows. Store both tokens privately. Send only the access token in the Bearer header on calls to this resource.

```json
{
  "token_type": "Bearer",
  "access_token": "<access token>",
  "expires_in": 900,
  "refresh_token": "<refresh token>",
  "scope": "browse submit",
  "resource": "https://pages.example.org/mcp"
}
```

### Refresh safely

Access tokens last up to 15 minutes. Before expiry, send `POST /oauth/token` with the same client authentication and form fields `grant_type=refresh_token` and `refresh_token`. Optional resource and scope fields must match the grant. Save the replacement pair atomically. Coordinate all workers using the same grant so only one refresh runs at a time.

Reusing an exchanged code or a spent refresh token revokes the grant, even if the caller changes the requested scope or callback. Pages keeps the spent digests for replay detection through the grant deadline. This design treats a lost response and theft the same once the secret has been consumed. The CLI retries on the next command when the request could not connect or was explicitly rejected before rotation. It never repeats a refresh whose outcome is unknown. If a response is lost and the replacement cannot be recovered, reconnect through the browser. Check **Connected apps** for the previous grant and disconnect it if still active. The 30-day grant lifetime runs from the first exchange. Refresh preserves the credential identity for in-progress uploads and agent activation. [Check the original receipt](../reference/errors.md#recover-a-write) before restarting an interrupted save or activation.

## Revoke and recover

Choose the action that matches the reason for ending access. **Disconnect app blocks the first activation of affected versions.** A routine logout leaves those versions available for a person to activate. Neither action changes which version is active.

| Situation | Action and effect |
| --- | --- |
| End an ordinary CLI login | Run `pages logout`. It revokes the saved CLI grant, then clears the local file. Retry if revocation could not be confirmed. A new login also requests revocation of the previous grant for that origin. |
| End a client session through OAuth | Send a form-encoded `POST /oauth/revoke` with `token` and the same client authentication as the exchange. Either member of the current pair can revoke the grant. After a lost refresh response the previous refresh token can also revoke it. |
| Block a specific connection | In **Account and tokens → Connected apps**, check the app name, project selection and last use. Choose **Disconnect → Disconnect app**. Requests through this grant stop working. Even an editor cannot activate one of its never-activated versions for the first time. |
| Block an entire client | In **Settings → OAuth clients**, review the connection count and choose **Disable → Disable client**. Pages ends pending authorizations and revokes active grants across users. Versions saved through those grants are blocked from first activation. Re-enabling requires new consent. This also applies to the built-in CLI. |
| Change the registered callback, maximum permissions or confidential secret | Register a replacement, deploy the new settings, obtain new consent and disable the old registration. Disable a compromised client immediately. |
| Recover after database restore | The [offline recovery procedure](postgres.md#upgrade-backup-and-rollback) revokes grants and disables custom clients. Review callbacks, permissions and secrets before re-enabling a client. Users must approve access again. |

After a security incident, inspect the affected versions. Discard unused content where appropriate. Ask a trusted author to prepare a fresh version from verified files. If a sensitive package was ever active, [withdraw it](../guide/versions.md#stop-access-to-a-sensitive-package) and check for copies on other pages. Revoking credentials cannot recall files that readers already saved.

For unexpected denials check issuer, callback, selected resource, scopes, projects, account state and role. For `activation_denied` also check the saving credential and effective policy. For `activation_conflict` read the current version and counter. If Microsoft membership expired, the user must [sign in with Microsoft again](entra.md). If the authorization request expired, restart it within a single browser.

### Optional personal API tokens

**Settings → Site settings → Allow API tokens** is off by default. Enable it only for clients that need manually configured credentials. A person can then choose **Account and tokens → API tokens → New token** and select scopes, projects and a lifetime of 1–90 days. The default lifetime is seven days. Store the token in a private credential store when it appears. Each token has its own identity, so a replacement cannot activate the old token’s inactive versions.

Disabling this setting stops issuance and use of manual tokens across REST, MCP and the CLI. The tokens remain listed and revocable. An unexpired, unrevoked token can work again if the administrator enables them later. OAuth continues to work independently. For a compromised token use the [security incident option](../guide/accounts.md#replace-or-revoke-a-token) during revocation to block its versions from first activation.

## Management API

Use a signed-in browser session on `/api/v1`. Send the management `Origin` and the session’s `X-CSRF-Token` on writes. Include a fresh `operation_id` UUID for each write in these tables except the one-use consent decision. A lost response to a secret-bearing operation cannot be recovered by reading the secret again. Replace a registration or token if you cannot recover its secret.

| Route | Request or result |
| --- | --- |
| `GET /admin/oauth/clients` | `items` includes `client_id`, `name`, `client_type`, `redirect_uri`, `scopes`, `enabled` and `connected_count` |
| `POST /admin/oauth/clients` | Send `name`, `client_type` (`public` or `confidential`), `redirect_uri` and `scopes`. A confidential registration returns a one-time `client_secret`. |
| `PUT /admin/oauth/clients/{client_id}` | Send `enabled` as a boolean |
| `GET /account/connections` | Personal grants with grant ID, client, resource, scopes, projects, expiry and last use |
| `POST /account/connections/{id}/revoke` | Disconnect this person’s selected OAuth grant as a security action |
| `GET /oauth/requests/{id}` | Consent details for the browser that started authorization |
| `POST /oauth/requests/{id}` | Send `approve` and `project_ids`, using an empty array on denial. Continue to the returned `redirect_uri`. |
| `GET /admin/settings`, `PUT /admin/settings` | Review `active_api_tokens`. Send current `access_version` and all four booleans `index_text`, `public_links`, `allow_api_tokens` and `allow_empty_trash`. |
| `GET /account/tokens`, `POST /account/tokens` | List tokens or send `label`, `project_ids`, `scopes` and optional `expires_days`. Save the returned `secret` once. |
| `POST /account/tokens/{token_id}/revoke` | Revoke a manual token, even while issuance is off. Set `security: true` to block first activation of its unused versions. |

### Activation policy API

Policy changes require a sign-in within the last five minutes. Administrators manage the shared-project switch. Owners manage their own project, folder and page rules. Read the corresponding resource first and send the current concurrency field with the new setting.

| GET and PUT route | PUT fields in addition to `operation_id` |
| --- | --- |
| `/admin/activation-policy` | `policy_version` and `allow_team_activation` (boolean) |
| `/projects/{project_id}/activation-policy` | `access_version` and `policy` (`human` or `allow`) |
| `/items/{item_id}/activation-policy` | `access_version` and `policy` (`inherit`, `human` or `allow`) |

Project and item responses include `project_id`, `item_id` (null at the root), the stored `policy`, the nearest rule’s `source`, the `effective` choice, `team_blocked` and `access_version`. When `team_blocked` is true, the shared-project restriction takes precedence even if the stored choice is `allow`. After `settings_changed` or `access_conflict`, reload the policy, inspect changes and submit a new operation if the intended choice still applies.
