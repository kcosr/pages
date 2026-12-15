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

For the built-in public client `pages-cli`, run `pages login --url https://pages.example.org` and select **My pages**. Use `pages projects --url https://pages.example.org --json` to check the result. The default scopes allow browsing and submission for review. The CLI uses the REST resource.

## Register a client

1. Sign in as a site administrator. Open **Settings → OAuth clients → Register client**. Registration and changes require a sign-in within the last five minutes. Pages requires administrator registration so only approved callbacks and permission sets can receive authorization. Choose an MCP client that accepts a pre-registered client ID. Dynamic registration is unavailable.
2. Choose a recognizable **Client name** of up to 100 characters and a **Client type**. The name **Pages CLI** is reserved. Use **Public** for an installed app that cannot keep a shared secret. Use **Confidential** for a server able to protect its secret. Both types must use S256 PKCE.
3. Enter the application's exact **Redirect URI**. Use HTTPS with no fragment, embedded credentials or reserved OAuth response parameters. HTTP is limited to `127.0.0.1`, `[::1]` or `localhost`. A `localhost` callback must match exactly. A public client using HTTP on a literal loopback IP registered without a port can choose the port at runtime. The CLI registers `http://127.0.0.1/oauth/callback` and listens on a temporary port.
4. Select the maximum **Permissions** needed and choose **Register client**. Give the client its ID. Copy a confidential client's secret directly to its protected configuration. Pages shows that secret once.

### Choose scopes

The client requests a subset of registered scopes, separated by spaces on the wire. The person approves the entire requested set for 1–100 chosen projects, or denies access. No future project is included automatically. Every operation also checks the person's current rights.

| Scope | Delegated action |
| --- | --- |
| `browse` | List projects, browse folders, search and read published metadata |
| `source` | Read published history and files with Contributor or higher access |
| `submit` | Upload packages, submit proposals and check their status. Restore also needs `source`. |
| `publish` | Permit immediate publication in a private destination when policy and Manager or Owner rights allow it. Requires `submit`. |
| `publish_shared` | Extend publication eligibility to wider audiences, including active live links. Requires `publish` and `submit`. |
| `organize` | Create folders with Manager or Owner rights |

Approval grants the app access to Pages. Publication still follows the [review settings](../reference/agents.md#who-reviews-an-agents-update). A person reviews pending work in the browser. An agent cannot approve a pending change or share a page.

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

Reusing an exchanged code or a spent refresh token revokes the grant, even if the caller changes the requested scope or callback. Pages keeps the spent digests for replay detection through the grant deadline. This design treats a lost response and theft the same once the secret has been consumed. The CLI retries on the next command when the request could not connect or was explicitly rejected before rotation. It never repeats a refresh whose outcome is unknown. If a response is lost and the replacement cannot be recovered, reconnect through the browser. Check **Connected apps** for the previous grant and disconnect it if still active. The 30-day grant lifetime runs from the first exchange. Refresh preserves the credential identity for an in-progress upload. A new grant has its own identity. [Check the original receipt](../reference/errors.md#recover-a-write) before restarting an interrupted submission.

## Revoke and recover

- **End a login** — `pages logout` revokes the saved CLI grant. A client can submit either member of its current token pair to `POST /oauth/revoke` as a form field named `token` with the same client authentication. If a refresh response was lost, the previous refresh token can also revoke the grant. Pending proposals remain available for review.
- **Disconnect one app** — in **Account and tokens → Connected apps**, review the application, project selection and last use. Choose **Disconnect → Disconnect app**. This security action also blocks publishing pending proposals submitted through that connection. Reject affected proposals and request fresh submissions.
- **All users of one client** — in **Settings → OAuth clients**, review the connection count and choose **Disable → Disable client**. Pending authorizations and existing grants stop working. Pending proposals from affected connections can no longer be published. Re-enabling the client requires new consent. This also applies to the built-in CLI.
- **Change a registered callback, scope limit or confidential secret** — register a replacement, update the application, obtain new consent and disable the previous registration. Disable a compromised client immediately.
- **After a database restore** — the [offline recovery procedure](postgres.md#upgrade-backup-and-rollback) revokes grants and disables custom clients. Review each callback, scope set and secret before re-enabling an app. Users must grant access again.
- **Unexpected denials** — verify the issuer and exact callback, selected resource, scopes, projects, account status and current roles. For Microsoft membership expiry, the user must [sign in with Microsoft again](entra.md). If authorization itself expired, restart it in one browser.

### Optional personal API tokens

**Settings → Publishing → Site settings → Allow API tokens** is off by default. Enable it only for clients that need manually configured credentials. A person can then select **Account and tokens → API tokens → New token** and choose permissions, projects and a lifetime of 1–90 days. The default is seven days. Store the token in a private credential store when it appears.

Disabling the setting stops issuance and use of personal API tokens across REST, MCP and the CLI. Existing tokens remain listed and revocable. An unexpired token can work again when re-enabled. Revoke exposed tokens individually. OAuth continues to work independently.

## Management API

Use the signed-in browser session on `/api/v1`. Include the management Origin and session CSRF header on writes. Supply a fresh `operation_id` UUID on client registration, enable or disable and revocation. Consent decisions are one-use.

| Route | Request or result |
| --- | --- |
| `GET /admin/oauth/clients` | Registrations with ID, name, type, callback, scopes, enabled state and active connection count |
| `POST /admin/oauth/clients` | Send `name`, `client_type` (`public` or `confidential`), `redirect_uri` and `scopes`. A confidential registration returns a one-time `client_secret`. |
| `PUT /admin/oauth/clients/{client_id}` | Send `enabled` as a boolean |
| `GET /account/connections` | Personal grants including resource, scopes, projects, expiry and last use |
| `POST /account/connections/{id}/revoke` | Revoke this person's selected grant |
| `GET /oauth/requests/{id}` | Consent details for the browser that started authorization |
| `POST /oauth/requests/{id}` | Send `approve` and `project_ids`, using an empty array on denial. Continue to the returned `redirect_uri`. |
| `GET /admin/settings`, `PUT /admin/settings` | Review `active_api_tokens` and set `allow_api_tokens` with the full current site settings and `access_version`. |
| `GET /account/tokens`, `POST /account/tokens` | List personal API tokens or create one with `operation_id`, `label`, `project_ids`, `scopes` and optional `expires_days`. Save the returned `secret` once. |
| `POST /account/tokens/{token_id}/revoke` | Revoke a personal API token, including while the site setting is off |
