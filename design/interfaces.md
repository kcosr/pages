# Pages implementation contracts

[Full plan](../PLAN.md) · [Product](../DESIGN.md) · [Agent operations](publishing.md#operations) · [Authorization](access.md) · [Database model](storage.md)

These contracts describe the implementation stream. Consult the [operation catalog](../tests/mcp-fixtures/agent-contracts.json) and [installation guide](../docs/operators/installation.md) for the executable's precise inputs.

## Deployment boundary

Use one `pages` executable and one authoritative configuration. The service account has the runtime database role. Run migration commands separately with the owner role. The CLI needs the management origin and a Pages OAuth grant or an enabled personal API token. No GUI user or agent needs filesystem access on the server.

| Source | Fields and responsibility |
| --- | --- |
| Pages TOML | Management and content origins, listener addresses, pool size, file and package size limits |
| HTTPS proxy | Terminate TLS separately for each origin. Configure certificate and TLS key references at the proxy. Overwrite the private proxy header and trusted client address. Exclude sensitive URLs, headers and bodies from proxy logs. |
| Fixed service policy | Allow only the Microsoft public cloud discovery, authorization, token, signing key and Graph hosts for the configured tenant. Pages logs identifiers, operation names, timings, counts and result codes. There is no endpoint override or switch to log credentials or content. |
| Protected environment or files | `DATABASE_URL` for runtime, separate owner connection for migrations, flow encryption keys and key IDs, client certificate and private key, cursor signing key. Support rotation and restrictive file permissions. |
| Site settings in PostgreSQL | Operator-controlled `multi_user`, permission for shared projects to opt into agent activation (`allow_team_activation`, default false), allow public links, allow personal API tokens (`allow_api_tokens`, default false), enable text indexing and Empty Trash, tenant ID, client ID, membership source and setting versions |
| Account state | Administrator flag, account status, enabled local login or verified Microsoft identity, groups, credential selection and project grants |
| CLI profile | Management origin (`url`), optional default `project` UUID and optional `token_file` for personal API tokens. Never put raw tokens in command arguments or source control. |

Serve OAuth, API and UI on the management origin. Resolve the content listener only to `GET` or `HEAD /v/{ticket}/{path}`. Reject cookies on MCP and mixed cookie and bearer authentication on REST. Use the configured origin for the OAuth issuer and resource URLs. Never trust a supplied Host or forwarded header to choose a tenant, callback, origin or identity. For HTTPS configure `PAGES_PROXY_KEY` on the management and content listeners. See [proxy configuration](../docs/operators/installation.md#https-and-the-reverse-proxy), [OAuth registration](../docs/operators/oauth.md) and [Microsoft registration](../docs/operators/entra.md).

**Operational commands.** Provide `pages config check`, `pages db migrate`, `pages db verify`, `pages admin bootstrap`, `pages admin recovery`, `pages serve` and `pages admin rebuild-search`. Restrict the database and bootstrap commands to operators. Expose process-only liveness and dependency-aware readiness on a private listener. Return build identity, migration version and dependency state to administrators without connection details or secrets.

**Installation mode.** Use [single-user mode](access.md#single-user-mode) by default. All instances read `site.multi_user` from the same database. Restrict these actions to the operator channel.

- `pages admin bootstrap` creates the local owner and library once. In single-user mode `pages admin reset-owner-password` resets only that owner's password via protected input, revokes existing sessions and tokens, and audits the reset. It cannot create a user or change ownership.
- `pages admin enable-multi-user` requires an initialized installation and explicit confirmation. Under the site lock, enable local administration, advance `access_version` and audit once. Repeating the command reports the current state. Keep Microsoft integration off and preserve all data, shares and token bindings. Offer no reverse toggle that would silently strand existing users.

## UI routes and state

| Management URL | Expected behavior |
| --- | --- |
| `/` | Start in My pages. Offer Recent, Drafts and Trash. Add the project switcher and Shared with me only in multi-user mode. |
| `/projects/{id}`, `/folders/{id}` | Main-pane listing, accessible breadcrumbs, restored selection and compatible sidebar selection |
| `/p/{page_id}` | Resolve and pin the current publication. Keep UI panels outside the iframe. |
| `/p/{page_id}/history/{version_no}` | Historical preview and comparison for Editors and Owners. Opening the preview leaves the active version unchanged. |
| `/search` | Query, scope, kind and optional body matching. Avoid putting private query text in analytics or access logs. |
| `/drafts`, `/versions/{submission_id}` | Private drafts, saved versions, source comparison, audience, preview and explicit activation or discard |
| `/new`, `/p/{page_id}/edit` | Package editor, saved-draft resume and explicit preview. No publication by autosave. |
| `/s#<secret>` | Redeem link fragment. Remove it promptly. Keep the reader separate from ordinary library navigation. |
| `/account`, `/admin` | OAuth connections and clients, optional API token controls, project administration, directory setup, policy settings, activity and diagnostics with action-specific permissions |
| `/help`, `/help/{article_id}` | Bundled illustrated guide, task index, keyword search and accessible figure enlargement. Contextual links open the relevant article while preserving the current view or editor. |

Use the URL for resource selection. Keep pinning and display preferences in the shell. Put pending file edits in an isolated editor state associated with one actor and page. Key the viewer by the selected ticket target, independent of tree visibility or focus. Do not remount it on a toolbar or search change. Clear private caches on account change. Provide accessible names, keyboard equivalents, visible focus, dialog focus return, reduced motion and mobile touch navigation.

## API envelope

Use the [HTTP and MCP operation map](publishing.md#operations) for content operations. The following routes supplement it. All paths below are relative to `/api/v1` except the OIDC browser redirects. Return an explicit JSON schema for each success and a common error shape. Use HTTPS, UTF-8, UUID identifiers, UTC RFC 3339 timestamps and cursor pagination.

- Mutating operations accept a caller-generated `operation_id`. Idempotency covers business mutations, including activations, moves and access changes. Login, one-use authentication callbacks, transient ticket issuance and read-only previews use their own security lifecycle. Chunk PUT uses its upload and index. Repeating a successful secret-issuing operation returns only metadata. Rotate a credential if the original response was lost.
- Use the current item `version` for metadata, `expected_active_version` for new version saves, `expected_activation` for activating a numbered version, and the relevant project or site versions for authority-sensitive operations. Preview responses include exact affected IDs or a server-side selection reference, counts, owner, destination, grant changes, affected links and version preconditions. A commit supplies the same target and versions. Repeat all authorization and validation in the transaction.
- Normalize API errors to `{error:{code,message,request_id,retryable}}`. Add a safe `active_version` or `current_version` only for authorized conflicts. Use specific codes such as `active_version_conflict`, `activation_conflict`, `title_unavailable`, `operation_mismatch`, `upload_expired` and `microsoft_sign_in_required`. Unknown write outcome requires a status query. Never echo raw SQL, provider tokens, file contents or hidden item paths.

### Account and administration

Return `multi_user` and the permitted actions in an authenticated session. In single-user mode show only personal account controls and applicable settings. Preselect the owner's sole project for tokens. Hide the Share action unless public links are enabled, then offer only **Anyone with the link**. Reject team-only operations at the service boundary, including direct API requests, cross-project moves and restricted link creation. Return `404` for unavailable routes. Reject attempts to set `multi_user` through the settings API. Keep project listing scoped to **My pages** across HTTP, CLI and MCP.

| Operations | Authorization and contract |
| --- | --- |
| `POST /session`, `GET /session`, `DELETE /session` | Local login, current identity and allowed actions, logout. Rotate the secure session cookie and CSRF value at sign-in. |
| `POST /account/password` | Local account holder's session and current password. Replace the verifier, revoke sessions and tokens, audit and require a new sign-in. |
| `GET /auth/microsoft/start` and `GET /auth/microsoft/callback` on the management origin | Browser-only redirects, one-time state, PKCE and safe local return per the [Entra flow](access.md#sign-in) |
| `GET /account/tokens`, `POST /account/tokens`, `POST /account/tokens/{id}/revoke` | Session owner. Personal API tokens require the site switch for issuance and use. Create with label, project IDs, scope list and lifetime. Return the secret once. |
| `GET /admin/oauth/clients`, `POST /admin/oauth/clients`, `PUT /admin/oauth/clients/{client_id}` | Administrator, fresh sign-in for writes. Register a public or confidential client and enable or disable it. Show a confidential secret once. |
| `GET /account/connections`, `POST /account/connections/{id}/revoke` | Session owner. List grants and disconnect an application. |
| `GET /oauth/requests/{id}`, `POST /oauth/requests/{id}` | Browser-bound consent. Inspect the client, resource and requested scopes. Approve with selected project IDs or deny. One-use decision with no replay. |
| `GET /principals` | Permission-filtered search of eligible people and groups. No wholesale directory enumeration. |
| `GET /admin/users`, `POST /admin/users`, `PATCH /admin/users/{id}` | Administrator. Local or invited Microsoft account, immutable external ID, enablement, reset, administrator assignment and last-recovery-admin protection |
| `GET /admin/groups`, `POST /admin/groups`, `PATCH /admin/groups/{id}`, `PUT /admin/groups/{id}/members` | Administrator. Versioned complete local member set, impact preview and audit. Reject manual members for external groups. |
| `GET /admin/directory`, `PUT /admin/directory`, `POST /admin/directory/test`, `POST /admin/directory/refresh` | Administrator. Versioned [Microsoft settings](access.md#microsoft-settings), mapping management, diagnostics and Graph-only manual refresh |
| `GET /admin/activation-policy`, `PUT /admin/activation-policy` | Multi-user administrator. Check `policy_version` and write `allow_team_activation`. This ceiling applies to shared projects. Enabling it does not activate any saved version. |
| `GET /admin/settings`, `PUT /admin/settings`, `GET /admin/audit` | Administrator. Public link, personal API token, indexing and purge switches, plus sanitized operational events. Restrict content detail to authorized project owners. |
| `GET /admin/diagnostics` | Administrator session only, no parameters. Serving executable version and SHA-256, installed and expected schema versions, database readiness, Microsoft mode and Graph failure count. No connection details or external calls. |

**Directory contract.** `GET /admin/directory` returns the [Microsoft settings](access.md#microsoft-settings), tenant and client IDs, configuration version and effective source. `PUT` requires the current version and one complete settings object. Validate both switches, credentials and all timer bounds before writing. Reject unknown fields, including `membership_renewal`. Keep secrets outside the response. A timing-only change updates scheduling and applicable deadlines without resetting existing observations. A source change invalidates the previous generation. Test discovery and callback setup without Graph permissions when Graph is off. Refuse manual directory refresh in that mode.

Show users whether membership came from sign-in or Graph. If an authorized operation requires expired sign-in groups, return `microsoft_sign_in_required` with a safe management link. Agent tools give that link to the person. After sign-in recheck current permission on the original operation. Preserve 404 for inaccessible targets without revealing which grant would open them.

### Library and recovery

| Operations | Authorization and contract |
| --- | --- |
| `POST /projects`, `PATCH /projects/{id}` | Administrator creates a shared project with its first named Owner. Owners can rename it. |
| `GET` and `PUT /projects/{id}/members` or `/items/{id}/grants` | Owner. Provide expected access version and the full set of direct grants. Show inherited grants separately. Owners are named people on shared projects only. Require fresh authentication for ownership changes. Preview the exact proposed membership with `POST /projects/{id}/members-preview` and send the returned `confirmation` with the write. Show current and proposed Owners, affected content and the caller’s remaining access. At least one active Owner must remain. |
| `GET` and `PUT /projects/{id}/activation-policy` or `/items/{id}/activation-policy` | Owner session. Report stored `policy`, `source`, `effective`, `team_blocked` and project `access_version`. Require recent authentication and that access version to change `human` or `allow`. An item can also `inherit`. |
| `GET /items/{id}/access`, `GET /recent`, `GET /trash` | Return caller actions and permitted access reasons. Only owners can inspect other users' effective grants and project Trash. The Trash list and Empty Trash preview return only an aggregate `discarded_private_pages` for non-restorable pages that never had a numbered version. |
| `PATCH /items/{id}`, `POST /items/{id}/move-preview` and `/move` | Title or parent change. Supply expected item version, destination and preview versions. A project change selects stricter transfer checks in the same operation. |
| `POST /items/{id}/trash-preview` and `/trash`, `POST /trash/{batch}/restore-preview` and `/restore` | Owner-confirmed batch. Resolve conflicts at the destination, preserve nested deletions and revoke existing link secrets. |
| `POST /trash/empty-preview` and `/trash/empty` | Only when enabled. Freshly authenticated Owner, exact project and batch set, single-use confirmation and operation UUID. |
| `GET /pages/{id}/links`, `POST /pages/{id}/links`, `POST /links/{id}/revoke` | Owner. Audience, named principal IDs where applicable, optional snapshot number, expiry and version preconditions. Return raw secret once. |
| `POST /links/redeem`, `POST /views`, `POST /views/renew` | Explicit link or current session. Return only the selected target, short-lived frame URL and expiry. Renew only a still-authorized ticket without changing its target. |
| `GET /drafts`, `GET /submissions/{id}/version`, `GET /submissions/{id}/files` | Editor session. Authorized work, current audience, bounded file diffs and file ranges. Private working copies are visible only to their author. |
| `POST /submissions/{id}/discard` | Author with edit rights or Owner. Close an inactive version that has never been activated. |
| `GET /pages/{id}/activations` | Editor session. Return paginated activation events with the selected version, when, who and which connection. |
| `POST /pages/{id}/activations` | Editor session or explicitly permitted agent. Require `version_no`, `expected_activation` and an operation ID. Follow the [activation rules](publishing.md#versions-and-activation). |
| `POST /pages/{id}/versions/{n}/withdraw-preview` and `/withdraw` | Owner. Confirm impact on all versions of the same package before withdrawing it. |

### Editor operations

- `POST /editor/drafts` accepts the package contract and either a new destination or an existing page ID and expected base. Save a private `working` submission. Only its author can provide `replaces_submission_id`. Preserve the previous immutable package for audit. Resolve concurrent edits with an explicit choice across the base, local and live files, including additions and deletions.
- `GET /editor/drafts/{id}` and `GET /editor/drafts/{id}/files` require an author session with current edit rights. Use `POST /views` with `submission_id` for an isolated preview. Only the author can preview a working copy. A saved version is available to Editors and Owners. Use a publication number for an active or previously active version.
- `POST /editor/drafts/{id}/discard` closes a private working copy. `POST /editor/drafts/{id}/version` accepts `operation_id`, `manifest_hash` and `activate`. Save as an immutable numbered version, optionally activating it in the same transaction. Invalidate private preview tickets at the transition. If the activation counter changed, preserve the working copy and return a conflict.
- Keep browser-only actions out of MCP. Use the shared registry and common package, authorization and transaction logic for all writes. No endpoint accepts raw SQL, arbitrary build commands, arbitrary URLs or trusted actor fields.

### Owner recovery

Project reassignment and conversion require multi-user mode. A single owner who loses their password uses the [operator reset](#deployment-boundary) and keeps the same account.

A recovery administrator can request reassignment of an ownerless shared project or conversion of a disabled person's personal root via `POST /admin/recoveries`. Require fresh authentication, reason, project, original owner, proposed new owner, operation kind and owner and project versions. Return an expiring reference and impact summary, without granting read access. No ordinary administrator endpoint can execute a conversion.

A distinct authorized operator runs `pages admin recovery inspect ID`, then `pages admin recovery apply ID` or `pages admin recovery reject ID` through a separately protected operator channel. Require an authenticated, independently bound operator identity. Refuse the requester and proposed recipient as approver. A personal conversion additionally requires explicit recorded organizational authorization. Recheck the disabled state, intended recipient, expiry and versions. Cancel a recovery if the original block has cleared. If a team has no independent operator, keep the project suspended until its owner is re-enabled. Owner reactivation restores personal access through an audited recovery action with revoked links remaining off.

Record request, decision, old and new IDs, actor and time. Apply changes and revoke old access in one transaction. Never grant the approving operator content access. Test stale requests, requester self-approval, an unbound operator, an unblocked owner, refused conversion and approved shared reassignment.

## CLI contract

| Command | Operation |
| --- | --- |
| `pages login`, `pages logout` | Authorize the pre-registered CLI through a browser with S256 PKCE or revoke its stored OAuth grant. See [profile and scope options](../docs/reference/agents.md). |
| `pages projects`, `pages list`, `pages search` | List authorized destinations or results, with explicit project, folder, query, kind, text and cursor options |
| `pages get`, `pages list-versions --page ID`, `pages files --page ID --version N` | Inspect an active page, list numbered versions or read source for a selected version. Use the same number for every range request. |
| `pages create-page PATH --name TITLE` | Create an inactive version from a document or directory. Select a project and destination folder if needed. |
| `pages create-version PATH --page ID --expected-active-version N` | Save a complete replacement under a new number. Use `none` if the page has no active version. |
| `pages activate-version --page ID --version N --expected-activation M` | Activate this credential’s own eligible saved version with the current activation counter. |
| `pages status --submission ID`, `pages receipt --operation ID` | Current state or original operation receipt with current authorization |
| `pages folder create` | Optional nested organization when authorized. Move, delete and sharing continue to require the browser confirmation workflows. |

Use `--message`, `--operation-id` and `--json` where supported. A successful create returns status `saved`. A successful activation returns `active`. Both exit 0. Keep diagnostics separate from JSON. See [CLI status and recovery](../docs/reference/agents.md).

### Example create request

```json
{
  "operation_id": "315bb5d5-d222-4690-8984-11d6af8fdc96",
  "project_id": "20167dd1-f509-4ce3-8eba-ff88a6a82be6",
  "parent_id": null,
  "title": "Build planner",
  "files": [{"path":"index.html","text":"<!doctype html><title>Build planner</title><h1>Build planner</h1>"}],
  "message": "Initial planner"
}
```

Open the returned `version_url` for a human preview. A new page has no `viewer_url` until activation. The [receipt](publishing.md#receipt-and-errors) includes the version and activation numbers.

## Production schema details

The [psql design fixture](schema.sql) includes the [six application migrations](../migrations/). Use the migration runner for installations. Earlier development schemas require a fresh database.

| Area | Concrete implementation |
| --- | --- |
| Deployment settings | Add `site.index_text boolean`, `site.index_generation bigint` and `site.allow_empty_trash boolean`, initially false, 1 and false. Record explicit policy and configuration changes in the same transaction as their audit event. |
| OAuth | Use one stable grant per consent in `credentials` with project bindings, registered client and exact resource. Rotate digests in `oauth_tokens` and retain spent refresh digests through expiry. See [OAuth persistence](storage.md#oauth-persistence). |
| Concurrency | Give principals and groups an expected version for administrator edits. Keep role, tree and link mutation counters transactionally consistent. Bind editor replacements with nullable `submissions.replaces_submission_id` and a same-page foreign key. A unique non-null replacement target and locked supersession prevent two saves from replacing the same working copy. |
| Versions and activation | `submissions.state` is `working`, `saved`, `activated` or `discarded`. Allocate a permanent `version_no` on save. First activation writes a publication. Each activation appends to `activations` and sets `page_heads.active_version` and `activation_no` together. The composite foreign key binds both numbers to the same event. |
| Owners and policy | `project_owners` presents every shared Owner equally. A personal project retains a sole owner. The effective activation policy follows current ancestry and the team ceiling. |
| Refresh and activity | Use the indexed `next_refresh_at`, observation source, last successful check, attempt time and error code on `entra_users`. Keep these fields free of Microsoft user tokens. Keep observed evidence expiration separate from retry scheduling. Maintain session authentication time for step-up requirements and `credentials.revocation_reason` to distinguish sign-out, routine rotation and security incidents. |
| Ownership suspension | Add `projects.suspended_at` and `suspension_reason` plus `recovery_requests` with requester, target project, old and new owner, reason, expected versions, expiry, independent decision identity and terminal state. Check them on every access path. A block immediately prevents content and link access. Recovery requires a specific authorized action. |
| Transfers | Make same-project tree and batch references deferrable for the admitted subtree transaction. Keep upload target binding explicit for updates with `uploads.target_page_id` and a matching project constraint. Refuse open uploads and working drafts or inactive saved versions. Delete consumed and expired-but-unswept upload rows targeting moved items before switching project keys. Coordinate new upload reservations with the same project lock. Preserve original project in audit. Rebind current receipt project and previously restored trash-batch references via composite `ON UPDATE CASCADE` when an item changes project. Reauthorize on the new target. |
| Purge control | Add `purge_confirmations` with hashed random handle, session, owner, project, expected tree version, expiry, batch set digest and consumed time. Single-use conditional claim, exact set re-evaluation and fresh authentication are mandatory. Keep the feature switch off on a fresh installation. |
| Storage reclamation | Add `blobs.created_at`. In Submit lock reused digests in sorted order with `FOR KEY SHARE`, retry insertion from the verified staged bytes if the row vanished, then link the file in that transaction. Provide a narrow, fixed-search-path locking function for this operation so runtime callers need no general blob update privilege. A conflicting insert alone does not pin the existing row. A narrowly granted maintenance routine selects aged candidates `FOR UPDATE SKIP LOCKED`, then checks again for manifest and staging references in a fresh statement before deletion. Use a grace period longer than the maximum upload lifetime. The runtime has no unrestricted blob delete privilege. |
| Idempotency after purge | Keep the operation UUID, initiating user, request hash and generic removed status. Null item and submission references and remove identifying result fields inside the approved purge routine. Replaying an old key cannot recreate the page. |

**Permanent removal transaction.** Use a dedicated non-login function owner with only required table permissions. Apply a trusted fixed search path, fully qualified objects and explicit execution grants to every privileged routine. Revoke public execution. Allow the runtime to execute a single fixed routine guarded by the installation switch and the confirmed project and identity. Lock project and selected batches. Recheck that every affected node is trashed. In the creation migrations declare the circular item and batch, page and head, publication and submission (including base, activation and replacement), package and entry-file references `DEFERRABLE`. Defer those checks until commit during the controlled operation. Revoke and remove link and ticket records, then remove recents, derived text, access grants, consumed uploads and any other delivery state. Replace affected receipts with tombstones. Remove withdrawal markers, activation events, publications, submissions, manifest entries, packages, heads, items and batch rows in dependency order. Retain sanitized audit evidence. Any failure rolls back the whole operation. Blob collection is independent and must be safe to repeat.

**Foreign-key review before migration freeze.** Run a combined test at migration step 02 for transfer after a prior restore, active and leftover consumed and expired uploads, repeated draft replacement, discard, withdrawal, purge and a second project's retained blob. Compete orphan collection against concurrent submission and verify successful file linking or a bounded retry. Repeat end-to-end at 15. Verify initially deferred constraints at commit, failed-operation rollback, and negative privileges with the actual service role. Use disposable test data throughout.
