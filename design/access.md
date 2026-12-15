# Identity, permissions and Microsoft Entra

[Pages design](../DESIGN.md) · [Database](storage.md) · [Local precedents](reuse.md)

## Single-user mode

New installations start with `site.multi_user = false`. The operator sets a password for one local owner during bootstrap. Pages creates **My pages** automatically. The owner signs in normally, manages their own password and agent grants, sets agent activation rules and chooses which version readers see. No directory setup or extra account is required. The owner can use multiple devices and agents.

- Enforce the mode in the shared service. Allow only the bootstrap owner and their personal project for authenticated work. Hide and reject additional accounts, groups, shared projects, ownership changes, grants, recipient selection and restricted links. Keep anonymous page viewing subject to the separate, default-off public link setting. Show live links in the audience for each activation.
- Skip Microsoft configuration, discovery, redirects, login callbacks, directory calls and refresh workers. Require no Microsoft credentials or flow keys. Keep local sign-in, session checks, per-token scopes, revocation and viewer isolation in force.
- A deliberate [operator action](interfaces.md#deployment-boundary) enables multiple users on the existing installation. Keep the owner, project, paths, page IDs, drafts, numbered versions, activation history and existing token scopes intact. Adding accounts grants no access to existing private content. Do not automatically switch back when the user count falls to one.

The role model below applies to both modes. Collaboration and directory administration require multiple users to be enabled. A personal project also exists for each person in a multi-user installation.

## Authority

People own projects. Projects own each page and folder tree. Groups collect people. The page creator and the author of each saved version are recorded for attribution. Ownership follows the project. The first person sees **My pages** immediately.

| Action in a browser | Viewer | Editor | Owner |
| --- | :---: | :---: | :---: |
| Browse authorized folders and read active pages | Yes | Yes | Yes |
| Inspect numbered versions, available files and activation history | | Yes | Yes |
| Create pages and folders, save versions and preview inactive versions | | Yes | Yes |
| Edit a private working draft | | Own only | Own only |
| Activate an available numbered version, including an older version | | Yes | Yes |
| Discard a never-activated version | | Own only | Yes |
| Rename or move within the same audience and activation policy | | Yes | Yes |
| Manage membership, direct grants, links, activation rules and withdrawal | | | Yes |
| Change inherited access, transfer content, trash or restore a subtree | | | Yes |

### Ownership and membership

- Create the personal project in the user provisioning transaction. Its only Owner is that person. In multi-user mode the Owner can grant access to individual items. A personal project has no project membership list.
- Administrators provision shared projects with one enabled named Owner. Additional named people may become Owners through [Members](../docs/reference/sharing.md#change-shared-ownership). All Owners have equal authority, including the ability to remove or demote themselves and other Owners. Groups and individual item grants support only Viewer and Editor.
- The database requires a user in `projects.owner_id`. Additional Owners are user-only `project_members` rows. The `project_owners` view combines both. Never infer that one custodian is the only authorized Owner. The membership API reads and replaces the complete direct set including all Owners. Preserve the custodian if possible, otherwise select a retained active Owner in the same transaction.
- Check the project's `access_version` under lock. Require sign-in within five minutes for any Owner addition or removal and keep at least one active named Owner. Concurrent departures cannot remove the last one. Apply the entire membership change and record added and removed roles atomically. Keep independent item grants, links and history when the people managing the project change.
- **Site administrators** manage accounts, group rosters, directory mappings, agent clients and site policy. They require independent grants to read or manage content. Group changes affect audiences, so show affected project counts to administrators and record changes for the Owners of each affected project. Protect the last usable local recovery administrator.

### Evaluate a request

1. Authenticate one credential, check expiry, revocation, user status and security version, and apply Microsoft admission and freshness checks. Resolve the person, enabled local memberships and valid external memberships. A disabled group contributes nothing. Local groups can contain local and Microsoft users. They cannot contain other groups.
2. Resolve the project, page state and ancestor chain. Refuse ordinary access through suspended projects, Trash and invalid paths. The strongest current role wins across ownership, project membership and grants on the item and its ancestors. Preserve every source for access inspection. A weaker direct role cannot cap an inherited role.
3. Apply the action matrix, item state and credential restrictions. Creating a page requires Editor or Owner on the destination. Renaming requires edit authority on both the item and its container. A page grant alone confers no right to list or modify its parent. Reevaluate permission on each request and inside write transactions. Deny by default when required evidence is missing. See [OWASP authorization guidance](https://cheatsheetseries.owasp.org/cheatsheets/Authorization_Cheat_Sheet.html).
4. Return only authorized fields. Use indistinguishable missing responses for unknown and invisible resources. Use forbidden for a disallowed action on a known resource. Suppress private ancestor names, unrelated principals, counts, search hints and version metadata. Owners can query the principal picker with an authorized sharing target. Reserve untargeted lookup and exact directory object registration for administrators.

For example, Ada shares **Field guides** from **My pages** with the local Astronomy group. Sam, an independently admitted Microsoft user in Astronomy, sees **Shared with me → Field guides**. Sam cannot see Ada's sibling folder **Finance**. A direct Editor grant on one guide survives removal from Astronomy. Sam can still edit that page, but the folder disappears. A separate restricted link continues working only if its own audience includes Sam.

### Version access and agent activation

A working draft is unnumbered and private to its author with current edit rights. Saving a version assigns an immutable number. A page with only inactive versions appears in **Drafts** for Editors and Owners. Readers first see the page after activation. A later save leaves the active version unchanged. A previously active version remains available in history unless withdrawn. Editors can activate it again in a browser. Each activation increments a separate counter, including when returning to the same version after an intervening change. See [versions and visibility](../docs/reference/library.md#versions-and-visibility).

An agent acts with the intersection of the person's current rights, the authorized projects, the operation scopes and current policy. Check the OAuth resource on each request. Browser-only operations require a valid session, matching origin and CSRF protection. Agent credentials cannot edit working drafts, manage sharing or set activation policy.

- The `submit` scope lets an Editor save numbered versions. The `source` scope permits access to available numbered versions and files with current edit rights. A working draft stays private even from an agent authorized by its author.
- Agent activation requires a separate request, both `submit` and `activate`, and the same credential that saved the inactive version. The page's activation counter must still match both its saved base and the request's `expected_activation`. Author disable, directory block, security revocation of the submitting credential or package withdrawal blocks first activation. Losing edit access removes the author's own ability to act. Another Editor can inspect the author warning before choosing whether to activate eligible work in the browser.
- Resolve the closest explicit page, folder or project rule when activating. Items default to `inherit`. Projects default to `human`. Only `allow` enables an otherwise authorized agent. Shared projects also require the administrator's `allow_team_activation` switch, off by default. Personal projects use their own rules even when content is shared. A live link follows the active version in either kind of project.
- Only Owners can edit [project and item settings](../docs/reference/sharing.md#agent-activation-policy). Require a fresh session and the current access version, or the site policy version for administrator changes. Audit the previous and new values. Inform the person enabling the team switch that existing shared-project overrides may take effect immediately.

## Sessions and agent credentials

- Bootstrap one local owner with a one-time operator action on an empty installation. Use password input through a protected channel and store an [Argon2id verifier](https://cheatsheetseries.owasp.org/cheatsheets/Password_Storage_Cheat_Sheet.html). No open registration or unauthenticated single-user bypass. Keep a separate local recovery account when Microsoft sign-in is enabled. Other local accounts require explicit enablement. An Entra-only account has no local password.
- Issue random 256-bit session secrets in a host-only `__Host-pages` cookie with `Secure`, `HttpOnly`, `Path=/` and `SameSite=Lax`. Rotate on sign-in and privilege changes. Expire sessions after 30 minutes idle or eight hours total. Check the configured management origin and a [session-bound CSRF token](https://cheatsheetseries.owasp.org/cheatsheets/Cross-Site_Request_Forgery_Prevention_Cheat_Sheet.html) on mutating browser requests. Rate-limit local login, callback, token creation, link redemption and uploads. Reject duplicate authorization headers and mixed cookie/bearer authentication.
- Pages is the OAuth authorization server for [REST and MCP](../docs/operators/oauth.md). A site administrator can register clients in either deployment mode. The installed CLI is a pre-registered public client. Each authorization binds one person, a client, exactly one resource, requested scopes and an explicit selection of up to 100 current projects. Never add future projects automatically.
- Require browser confirmation and S256 PKCE for every grant. Issue 15-minute access tokens and rotate the refresh token at each successful exchange. The grant expires 30 days after the first exchange. Refresh cannot add scopes, projects or a different resource. Reuse of a spent refresh token revokes the grant. A person can disconnect an application. Disabling a client closes every existing connection and pending request for that client.
- Personal API tokens require `allow_api_tokens`, off by default. When enabled, issue named, expiring tokens scoped to selected projects and operations. Show the secret once. Allow 1–90 days, overlapping rotation and individual revocation. Turning the switch off suspends issuance and use. Revoke a compromised token even if the switch is off.
- Store digests of random secrets. Keep credential IDs for attribution, expiry, revocation and last use. Role changes take effect on the next request. Disabling an account, resetting credentials or unlinking an identity revokes its sessions and credentials and advances its security version.
- Invalidate a session on logout. A sign-out from Pages does not establish Microsoft-wide revocation. Never accept Microsoft ID tokens, Graph access tokens or a forwarded username as Pages agent credentials.

## Microsoft Entra integration

These settings are available only in multi-user mode. A team can use local accounts and local groups indefinitely with Microsoft integration disabled.

### Microsoft settings

Administrators can enable Microsoft sign-in and independently choose whether to use Microsoft Graph. Request only `openid profile` for Microsoft sign-in. Never request [`offline_access`](https://learn.microsoft.com/en-us/entra/identity-platform/scopes-oidc#the-offline_access-scope) from Microsoft, store a Microsoft user refresh token or attempt delegated Microsoft renewal. Pages issues its own OAuth tokens for agents. Refreshing those tokens cannot renew Microsoft membership evidence.

| Microsoft sign-in | Graph | Source of Microsoft memberships | How membership changes reach Pages |
| --- | --- | --- | --- |
| Off | Off | None. Local users and groups remain available. | Administrators edit local assignments. No Microsoft calls. |
| On | Off | Group object IDs in the validated ID token, matched to configured Microsoft groups | The user signs in with Microsoft again. No automatic contact with Graph, even on overage or expiry. |
| On | On | Application-authorized Graph reads of account status and transitive membership | Startup, periodic synchronization, **Refresh now** and checks for new identities. Ignore token groups in this mode. |
| Off | On | Invalid configuration | Reject the change atomically. |

| Setting in `/api/v1/admin/directory` | Default | Allowed values and effect |
| --- | --- | --- |
| `enabled` | `false` | Microsoft browser sign-in. Requires configured tenant, client and protected credentials. |
| `directory_enabled` | `false` | Enable Graph only after consent and a successful directory setup check. |
| `external_membership_ttl` | `8h` | `15m`–`24h` or explicit `never`. Applies only to group lists from sign-in. |
| `directory_refresh_interval` | `1h` | `5m`–`24h`. Applies only to the Graph worker. |
| `jit_provisioning` | `true` | A first sign-in can provision a user only if a mapped group explicitly allows admission. Disable to require preprovisioning. |
| `flow_ttl` | `10m` | `2m`–`15m` for an unfinished OIDC login. |
| `max_pending_flows` | `10000` | 100–100,000 simultaneous unfinished logins. |

Validate a whole number with one duration unit (`s`, `m`, `h` or `d`) against the inclusive bounds. The three clocks for browser session, agent credential and Microsoft membership are independent. Refreshing membership cannot extend a session or credential. Selecting `never` for complete sign-in lists requires an explicit warning that a removed group can continue granting access indefinitely until the next sign-in or administrative intervention.

### Configure a tenant

1. Register Pages as a **single-tenant confidential Web application** with the exact HTTPS redirect `https://pages.example.com/auth/microsoft/callback`. Use a tenant-specific v2 issuer and discovery document. Configure the public origin, tenant UUID, application client UUID and a protected client certificate reference. Keep private keys and the flow-encryption key outside PostgreSQL and the browser. Use a new key ID during rotation and retain old decryption keys until outstanding flows expire. See [Microsoft registration guidance](https://learn.microsoft.com/en-us/entra/identity-platform/security-best-practices-for-app-registration).
2. Request `openid profile` for browser sign-in. Restrict assignment to the intended pilot population in the Enterprise Application. Pages still enforces admission locally. With Graph off, set `groupMembershipClaims` to `SecurityGroup` and emit group object IDs in ID tokens. Use the separate Graph permissions below only for directory mode.
3. Preprovision a person using verified tenant and user object IDs, or explicitly enable first-login provisioning for a mapped security group. Store directory groups as directory-backed principals with immutable tenant and group object IDs. Manage them separately from editable local groups. The mapping's **Allow sign-in** switch admits eligible users. A mapping alone grants no content role. Grant a project or item role separately.
4. Pin the installation tenant on the first save with tenant and client IDs. Reject silent tenant or object reassignment. Treat a tenant change as an explicit migration requiring a mapping review. Increment the directory version for client, source or mapping changes. Discard mismatched flows and membership evidence. Obtain a fresh observation from the selected source before trusting it. Provide a setup check for discovery, keys, callback, Graph permissions if enabled and a test user's resolved memberships.

### Sign in

1. `GET /auth/microsoft/start` accepts a validated internal return path. Generate independent random state, nonce, PKCE verifier and browser binding. Persist hashes of state and binding, encrypted nonce and verifier with authenticated configuration context, expected directory version, monotonic observation number, safe path and expiry set by `flow_ttl`. Enforce `max_pending_flows` after cleaning expired flows. Bind the flow to a secure short-lived browser cookie. Redirect with authorization code flow and S256 PKCE. See [Microsoft's protocol description](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-auth-code-flow).
2. The callback checks state, browser binding, expiry and version and atomically claims a matching unconsumed flow **before** exchanging a code. Consume valid callbacks on provider error too. Reject replay. Exchange server-side with the registered redirect, verifier and client authentication. Do external I/O outside database transactions. Disallow redirects to arbitrary hosts. Bound time, response size and key refresh on an unknown signing key.
3. Use a maintained OIDC library to validate the ID token signature and allowed algorithms, issuer, audience and authorized party where applicable, tenant, subject, time window and nonce. Resolve the person only by `(tid, oid)`. Display names, usernames and email can change. Never auto-link a local user by email or promote someone based on a domain. See [Microsoft claims validation](https://learn.microsoft.com/en-us/entra/identity-platform/claims-validation) and the [ID token reference](https://learn.microsoft.com/en-us/entra/identity-platform/id-token-claims-reference).
4. In a short transaction, recheck the pinned configuration, sequence, user status, admission and fresh evidence. Handle simultaneous first logins using the unique identity mapping and one personal project. A pre-invited user can sign in directly. A group-admitted user must retain a current admitting membership, including on subsequent requests. Create an ordinary session and redirect to the validated path. Never return provider tokens to the UI. Record sanitized outcome codes and request IDs.

### Membership and offboarding

**Graph off.** Record when a complete group list was observed and when it expires. Check the deadline at authorization, including agent requests, link redemption and asset reads. After expiry remove the Microsoft-derived contribution from the effective role. Users admitted solely through a group lose admission. Independently invited people retain any valid direct and local grants. Leave a working local administrator unaffected.

A user can sign in again at any time to replace the list. Show **Sign in with Microsoft again** when required. For a still-valid agent credential that needs expired membership, return `microsoft_sign_in_required` and the Pages sign-in URL. The owner signs in through the browser. A subsequent authorized request can use the same unexpired credential. No request extends the membership deadline or launches a hidden login. Retrying must preserve the original operation ID.

**Example.** A user signs in at 09:00 and gets access to **Field guides** through Astronomy. With the eight-hour default that grant expires at 17:00. An agent’s OAuth connection cannot keep the membership alive. If the user signs in again and still belongs to Astronomy, the agent can continue. An unrelated explicit grant can still authorize an independently admitted user.

**Changing settings.** Shortening the lifetime clips existing deadlines relative to the original observation. Lengthening it or choosing `never` cannot revive expired evidence or extend old observations. Changing the Graph interval reschedules due work from the last run. Switching sources invalidates the old source and any in-flight results. Run Graph immediately on enablement. On switch-off prompt for a new Microsoft sign-in to obtain token groups. Turning off Microsoft sign-in disables its sessions, agent access and worker without converting Microsoft identities to local accounts.

**Claims.** Treat a valid empty set as removal. Missing groups without positive evidence grants no group access. Microsoft can signal [group overage](https://learn.microsoft.com/en-us/security/zero-trust/develop/configure-tokens-group-claims-app-roles) beyond 200 groups in a JWT. Detect `hasgroups` and `_claim_names.groups`, clear previous group contributions and withhold group admission. Invited users may retain their direct and local rights. Reject malformed claims and invalidate unsafe evidence. Never query URLs supplied by token claims.

**Graph on.** Use a dedicated confidential directory client with administrator consent for the read-only application permissions `User.Read.All` and `GroupMember.Read.All`. Use [client credentials](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-client-creds-grant-flow) with `https://graph.microsoft.com/.default`. Acquire a fresh application token before expiry. Cache it in memory with an expiry margin. This requires no Microsoft user refresh token. Ignore ID token groups in this mode. Target the public Microsoft cloud initially.

- Refresh linked accounts at startup and every `directory_refresh_interval`, with bounded concurrency and one active refresh per identity. Use the last confirmed state for returning users. Require a successful check for new or pending users. Keep Graph off the ordinary browsing, asset and agent request paths.
- Read [the user by object ID](https://learn.microsoft.com/en-us/graph/api/user-get?view=graph-rest-1.0) with `$select=id,accountEnabled,displayName`. Verify the returned ID and an explicit enabled status. A confirmed missing or disabled user is directory-blocked immediately. Revoke sessions, tokens and external evidence. A fresh enabled observation can clear only the directory block. A local disable always wins.
- For the small set of mapped groups, call [`POST /v1.0/users/{oid}/checkMemberGroups`](https://learn.microsoft.com/en-us/graph/api/directoryobject-checkmembergroups?view=graph-rest-1.0) in batches of at most 20 configured group IDs. This includes transitive membership. Verify each response is a subset of its request. Exclude hidden groups from supported mappings. This design avoids downloading whole group rosters. If an admin search uses pagination, constrain next links to the approved Graph host and path and bound page count.
- Assign a monotonically increasing observation number before I/O. Gather every batch outside the transaction. Under lock recheck tenant, directory and user versions, mapping set and the latest applied number. Drop a late response. Atomically replace the complete set for that person and record the last success and next refresh time. No partial append, merging with token groups, or manual additions to directory groups. A person admitted only through groups loses admission when their last admitting membership disappears. Restoring the mapping and observing membership again can restore unexpired authority. An explicit disable or confirmed directory block revokes credentials permanently. Ordinary role loss removes the relevant authority. A failed refresh keeps the last confirmed set. Flag stale data, retry transient failures with backoff and respect `Retry-After`. A prolonged outage can delay detection of group removals. No fallback to token groups or partial results. Administrators can immediately disable a local account or mapping.
- Show source, last success, expiry or next scheduled run and a sanitized failure reason. Offer **Refresh now** only with Graph enabled. Administrators can disable a user or mapping immediately. Test late success after disable, empty groups, overage, revoked consent, 429s, incomplete batches and recovery. No refresh can reactivate a revoked token.

## Sharing and lifecycle

### Library grants and links

A direct grant gives an eligible person a library role. A page-specific link grants view access through that address only. Before activation, show how many grants and live links can receive the change. Owners can inspect grant sources. Grant counts can include groups and overlapping rights, so the number of individual readers can differ.

- Offer [restricted and Anyone links](../docs/reference/sharing.md#view-only-links), a live or snapshot target, expiry and a preview. Restricted links require named recipients and a signed-in eligible person. Anyone links require the site switch. Recheck audience membership at creation, including a group roster change that leaves its count unchanged.
- Live links follow the active version on each open, including a return to an earlier version. A snapshot selects an available version that has been active at least once. Neither opens a private draft or never-activated version. An existing view stays pinned to one package. If a different version is active at renewal, prompt the live reader to reload.
- Show the secret once. Put it in the fragment, redeem via a same-origin POST and promptly clear the fragment. For a restricted sign-in round trip keep the secret only in transient tab storage on the management origin and clear on success, failure or timeout. Never put the secret in OIDC state, return paths, logs, analytics or referrers. Recheck the link and its audience on each [content request](publishing.md#content-delivery).
- Disabling public sharing revokes existing public links. Withdrawing a package blocks every version using that package on the page, invalidates the affected view tickets and revokes affected snapshots. Withdrawal of the active package also revokes live links and removes the page from search and browsing until a clean version is activated. Copies already delivered may survive.

### Moves, Trash and recovery

- Preview the locked subtree and destination. Show changes in inherited roles and configured activation policy, affected versions, drafts, direct grants and links. Protect private working drafts. Show groups and grant sources to Owners. A move can expose earlier files and inactive versions to new Editors. Confirm the exact impact, check current rights again and reject cycles, inaccessible destinations and stale confirmations.
- For a same-project move require edit rights on the item and both containers. Preserve stable IDs, explicit overrides, direct grants and links. Only an Owner can change the inherited audience or configured activation through a move. Compare configured rules even when the team setting currently blocks agents.
- [Cross-project transfer](../PLAN.md#moving-across-projects) requires ownership of both projects. Resolve working drafts, inactive versions, active uploads and nested Trash batches first. Check destination capacity, preview both audiences and count explicit overrides to clear. Keep versions and activation history. Remove direct item grants, revoke links and reset every moved item to inherit from its new location.
- Confirm Trash with the descendant count. Mark the active subtree as one batch, revoke its links and suspend draft actions. Owners can also trash unlisted pages with saved or discarded numbered versions. A working draft alone never qualifies. Preserve earlier independent Trash batches. Show the destination audience before restoring and resolve conflicts. Preserve history, versions and direct grants. Revoked links stay revoked. [Empty Trash](../PLAN.md#empty-trash) requires administrator enablement, fresh sign-in and Owner confirmation.
- For planned departures, add another Owner through **Members**. Emergency account disable always takes effect. A local disable or confirmed directory block revokes credentials, suspends that person's personal project and revokes its links. Independent access to shared projects continues. If an enabled Owner remains, that person manages membership.
- [Independent recovery](../docs/operators/recovery.md#when-someone-leaves) can reassign a shared project only when every named Owner is explicitly disabled or directory-blocked. Recheck at the decision. Expired claims and loss of group admission alone never authorize reassignment. An administrator requests the change and an independent operator decides it. Remove former Owners' direct assignments and project credential bindings. Keep other grants. Converting a suspended personal library requires explicit organizational authority and clears all previous grants and project credential bindings. Both operations revoke project links, view tickets and purge confirmations without giving content access to the operator.
