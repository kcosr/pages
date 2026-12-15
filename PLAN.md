# Pages implementation plan

15 December 2026 · Implementation sequence · [Delivery and verification record](IMPLEMENTATION.md)

[Product requirements](DESIGN.md) · [README and illustrated guide](design/documentation.md) · [HTTP and CLI contracts](design/interfaces.md) · [Publishing and MCP](design/publishing.md) · [Identity and access](design/access.md) · [Storage](design/storage.md) · [Reuse candidates](design/reuse.md)

## One stream and one finished application

Implement the entire project in one continuous sequence from 01 through 16. The numbered changes are review boundaries. Completing personal publishing is an intermediate test. The project is complete when one build passes the full workflow in 16, including Microsoft Entra, OAuth clients, sharing, indexed content search, browser editing and recovery.

**One end-to-end story.** An agent saves **Through Webb’s eyes** in **My pages / Field guides**. Its version URL opens an interactive preview. The owner activates v1 and reads the article, filters titles and opens its folder from the breadcrumb. The agent saves an update as v2. The owner tries v2 while readers see v1, then activates it. The operator enables multiple users. The owner shares the guide with a project, adds a second Owner, verifies what a colleague can find, edits it in the browser and shares a snapshot. A Microsoft group change removes access. An OAuth MCP client reads two numbered versions and creates a third. It activates v3 only if the person, connection and current policy permit that separate action. The owner switches back to an earlier version, withdraws exposed content, restores it from Trash and verifies the library after a database restore.

**Current model.** The [versions workstream](DESIGN.md#versions-and-activation) revises the original milestone scope. The historical branch names remain in the table. Use the current commands, role matrix and acceptance checks below for new work. Earlier test evidence is tied to its own commit.

**Complete in code, configurable in deployment.** Default to [single-user mode](design/access.md#single-user-mode) with one local owner. Multi-user mode adds teams and optional Microsoft integration using the same executable and schema. OAuth is available in both modes. Personal API tokens start disabled. Public links, body indexing and permanent removal have independent controls. Build, document and test each enabled and disabled path. A configuration switch is never a reason to omit implementation or tests.

### Verification boundary agreed with Kevin

On 15 December Kevin confirmed that this workspace has no live Microsoft test tenant. The deployment agent on the destination machine will run the live checks for 11 and 16 in [the Entra runbook](docs/operators/entra.md). Development acceptance here uses signed OIDC, a controlled Graph service and real Pages and PostgreSQL processes. Tenant consent, real users and deployment remain separate handoff items.

### Branch stack

The team worked concurrently against a shared service and integrated the modules in a single checkout. The numbered branches identify verification points in that integrated application. Each branch after 01 descends from the tested tip of its predecessor. The table identifies the scope verified at each point. See [the implementation log](IMPLEMENTATION.md) for exact bases, revisions and checks.

| Order and branch | Scope verified at this tip | Check before continuing |
| --- | --- | --- |
| `pages/01-foundation` | Repository, build, operation registry, README and guide tooling | Build, config and documentation tests |
| `pages/02-postgres` | Complete database, migrations, privileges and test harness | Schema, race and recovery tests |
| `pages/03-identity` | Local sign-in, scoped credentials, policy engine | Principal and credential matrix |
| `pages/04-publishing` | Packages, HTTP writes, CLI, receipts and immutable revisions | Idempotent multi-file version saves |
| `pages/05-viewer` | Real isolated content origin and stable iframe | Browser security and full-height interaction tests |
| `pages/06-library` | Navigation, title search, tree and reversible Trash | Navigation, visibility and move races |
| `pages/07-review` | Version history, activation and withdrawal | Effective policy, concurrency and rollback |
| `pages/08-mcp` | Direct authenticated MCP tools | Tool parity and denial tests |
| `pages/09-projects` | Shared projects, groups, inherited roles and administration | Multi-principal visibility tests |
| `pages/10-links` | Restricted and public live and snapshot links | Revocation and forwarding tests |
| `pages/11-entra` | Single-tenant OIDC, claims, Graph and offboarding | Signed fixtures and offline tenant procedure check |
| `pages/12-oauth` | OAuth for REST, MCP and the CLI, client administration and personal grants | Two accounts, both client types, restricted scopes, resource binding and revocation |
| `pages/13-content-search` | Complete authorized title and text search | Backfill, invalidation and result isolation |
| `pages/14-editor` | In-browser file editing, draft save, preview and activation | Multi-file edits, competing versions and reload |
| `pages/15-lifecycle` | Cross-project transfer, owner recovery and controlled Empty Trash | Impact preview, rollback and retention checks |
| `pages/16-acceptance` | Integrated distribution, illustrated guide, runbooks, upgrades and full acceptance | Same final build tested in all profiles and guide walkthroughs verified |

**Documentation travels with each feature.** Update the relevant task guide, sample data, screenshot capture and annotations on the same branch as the UI. The [coverage map](design/documentation.md#walkthrough-coverage) assigns the work to the stack. Branch 16 verifies the whole guide against the final application.

**Working rules for the implementation run**

1. After implementation is authorized, establish the repository and record the starting commit. Keep a single implementation log with branch, base SHA, tip SHA, migration range, exact checks, result and remaining integration evidence. Do not create independent implementations of shared contracts on parallel branches.
2. At each tip run the affected checks and a cumulative clean build. Commit the coherent change locally and continue immediately. No separate go-ahead between numbered changes. If review changes an earlier contract, propagate the fix to descendants and rerun affected checks. Keep old and new request shapes out of the same API.
3. Prepare the isolated Entra tenant, browser certificates and PostgreSQL fixtures early. If an external dependency is unavailable, complete its signed or simulated contract tests, record the precise missing live check and continue the rest of the stream. Do not claim full integration acceptance while required live checks are missing.
4. The user has authorized creating a **private GitHub repository** when the first push is ready. For a stacked review, target each change at its predecessor. For a single review, compare the accumulated tip with the original base. When merging is authorized, land from the bottom of the stack and verify each descendant against the merged base. Run the final suite from a clean checkout. Keep release publication, visibility changes and deployment separate from the private source handoff.

## Proposed repository and service

### Local repository and first push

1. At implementation kickoff, initialize the Pages Git repository **in this workspace root** with `main` as the starting branch. First check for an existing repository and preserve all workspace files. Keep any additional Git worktrees under `worktrees/`.
2. Make a reviewed baseline commit before starting 01. Exclude the independent `executor/` checkout, `worktrees/`, scratch mockups in `work/`, test output, local settings, credentials and build artifacts. Keep reviewed guide images under `docs/guide/images/` in version control. Check the staged paths and content, including accidental nested repositories. Replace workspace-only links with portable sources or retain those research notes locally.
3. When ready to push, select the intended authenticated GitHub owner and verify the repository name is available. Use `pages` as the proposed name. Create an empty **private** repository, confirm its owner and private visibility, and configure the verified remote as `origin`. Never overwrite a pre-existing remote or unrelated repository. Push the baseline and intended branch stack, then verify branch tips and private visibility on GitHub.
4. Verify the README, guides and images in a clean clone with no sibling checkouts. The private repository is the source host. The Pages service serves its own help so a reader does not need GitHub access.

### Application layout

```text
README.md                overview, quick start and task links
design/                  detailed design and technical decisions
Cargo.toml, Cargo.lock, rust-toolchain.toml
src/
  main.rs                command selection, structured exit codes
  config.rs              settings validation, origins, secret references
  server.rs              listeners, readiness, shutdown, embedded UI
  contracts/             typed inputs, receipts, errors and schema generation
  auth/                  local login, sessions, OAuth, personal API tokens, OIDC and Graph
  access/                effective roles, audiences and action checks
  operations/            projects, tree, packages, versions, search and sharing
  postgres/              connection pool, transactions, queries, migrations
  http/                  management API, auth callbacks, content host
  mcp/                   protocol lifecycle and tool projection
  cli/                   file walker, REST client and browser-based OAuth login
  maintenance/           expiry, directory refresh and integrity checks
migrations/              ordered SQL and runtime grants
web/
  src/app/               routes, navigation, authenticated client
  src/library/           tree, search, folder listing and Trash
  src/viewer/            stable frame, history and focus mode
  src/versions/          drafts, package comparison and activation
  src/access/            sharing, memberships, account and settings
  src/help/              bundled guide, search, figure zoom and contextual links
tests/                   database, service, protocol and browser fixtures
tests/guide/             screenshot scenarios and numbered annotation targets
docs/
  guide/                 task walkthroughs and annotated images
  operators/             installation, identity setup, upgrades and recovery
  reference/             package, CLI, HTTP, MCP and configuration contracts
```

Use a single Rust application package with a library of typed operations and one `pages` executable. Tokio and Axum host the service, SQLx accesses PostgreSQL, Clap parses commands, Serde defines wire types, and an HTTP client handles remote calls. Use a maintained OpenID Connect library and a reviewed TLS implementation. Verify the pinned MCP profile over Streamable HTTP using authenticated tool calls and structured errors.

**Dependency direction.** Web and CLI consume the HTTP contracts. HTTP and MCP parse, authenticate, construct an actor and call the same operation functions. Only those functions initiate business transactions. PostgreSQL queries take an explicit transaction or read snapshot. Keep permissions and policy out of React, CLI dispatch and MCP-specific handlers. Never import a sibling application's store or give agent clients database credentials.

## 01 · Define the contract and build harness

**Depends on** the approved design. **Outputs** are the workspace, reproducible build, configuration parser, test bootstrap and operation registry.

- Establish the [documentation structure](design/documentation.md), guide index, stable task IDs, help route, deterministic Playwright capture command and read-only documentation checks. Keep the README short and task-oriented. Link to the detailed guides and reference material.
- Pin Rust and Node toolchains and lock dependencies. Build the React, TypeScript and Vite shell once and embed its hashed assets. Provide a development server using the same origin and route rules. Serve hashed UI assets with long cache lifetimes and the shell document with revalidation. Content responses always use the separate viewer policy.
- Define IDs, roles, operation names, typed targets, input validation, paginated results and stable error codes. For each operation record method, path, credential classes, scope, minimum role, mutability, idempotency and tool name if exposed. Generate the TypeScript client and MCP schemas from reviewed typed definitions. Snapshot the generated contract and check for drift.
- Create synthetic test fixtures for local people, a Microsoft tenant, overlapping groups, projects, a private page, a multi-file tool and a scrolling photo essay. Keep the [navigation](design/baselines/page-library.png) and [long article](design/baselines/page-library-scroll.png) mockups as visual baselines. Generate a small independent HTML fixture with relative CSS, JS modules, images, JSON, local form logic and a second linked document.
- Provide one verification entry point for formatting, lint, locked backend tests, web type checks, tests, build, browser tests and generated files. Start disposable dependencies on allocated ports with a private test root. Refuse to read service database configuration in tests.

**Gate.** From a clean checkout, build the single executable, exercise help and config validation, start and stop isolated fixtures, and verify that unknown fields, overlapping content and management hosts, trusted headers on an untrusted listener and missing secrets are rejected. Render one annotated guide example and validate its link, text, capture targets and image in the bundled reader.

## 02 · Provision PostgreSQL and define transaction ownership

**Depends on** 01. **Outputs** are a migration runner, a role and privilege manifest, readiness checks, an isolated test instance and repeatable fixture data.

Start from the [tested relational model](design/schema.sql) and include the [production schema details](design/interfaces.md#production-schema-details) at this step. Split the resulting definitions in dependency order. Preserve constraints and indexes while moving database provisioning and role setup into installation steps. The numbering below describes the initial migrations.

| Order | Contents |
| --- | --- |
| 001 | Private schema, migration ledger and baseline verification, required `pg_trgm` check, types including editor working state, singleton settings including `multi_user` defaulting to false, search and retention controls and counters |
| 002 | Principals, users, local and Entra groups, login flows, directory evidence, refresh scheduling, administrative versions and security state |
| 003 | Projects including suspension, grants, tree, title indexes, recents, deferrable item and batch references, credentials, OAuth clients, consent requests, token rotation and project scopes |
| 004 | Heads, blobs with creation time, manifests, seal guard, editor replacement lineage, private drafts, immutable versions and activation history, withdrawal and deferrable publication cycles |
| 005 | Links, recipients, tickets, text projection, uploads with target, transferable receipt references, operator recovery requests and audit |
| 006 | Purge confirmations, constrained transfer, purge and blob collection routines, runtime privileges, restricted mutation columns, indexes and catalog verification baseline |

- Use a dedicated database, non-superuser migration owner and independent runtime connection. Run embedded versioned migrations with SQLx. Keep a single owner-maintained ledger with checksums, release operation IDs and database completion times. Treat 001–006 as one initial baseline while unpublished. Edit these definitions together before the first release. Freeze their checksums once released, then add only new migrations. Verify an empty database, stopped upgrade, repeated verification and incompatible schema. Before `serve`, check role, writable endpoint, server version, encoding, extension, version order, checksums, pending changes, triggers, constraints and grants.
- Implement the lock order, authenticated operation key, conditional updates, transaction-local audit and unknown-commit handling described in [storage](design/storage.md#transaction-boundaries). Define a Rust transaction helper that accepts the operation and actor. Send success receipts only after commit. No network I/O within the transaction.
- Port the [40 negative cases](design/checks.sql) to real integration tests. Use the operator role for installation changes and the runtime role for application operations. Verify runtime cannot update `site.multi_user`. Add permission-denied tests for manifest and blob changes, audit deletion, submission retargeting, access to migration metadata and direct mutation of a prior publication.

**Gate.** Run on PostgreSQL 16 and the intended deployment version with separate roles and verified TLS. Two writers, lost connections, rollback, attempted direct edits and a schema mismatch must each produce the documented result. Before continuing, execute the [combined constraint test](design/interfaces.md#production-schema-details) for editor save and replacement, transfer with leftover uploads, restore, purge, concurrent file reuse and restricted-role privileges. Exercise upgrade and rollback with a synthetic forward migration in a test-only fixture. No historical production version exists yet.

## 03 · Bootstrap the owner, sessions and scoped machine identity

**Depends on** 02. **Outputs** are local account provisioning, authenticated UI and agent API, authorization decisions and account management.

- Implement `pages admin bootstrap` for an empty installation only. Serialize the check. Create the named administrator, Argon2id verifier and private personal project atomically. Supply secrets by prompt or protected file. Prevent first-visitor ownership and a second bootstrap.
- Implement the [single-user controls and operator commands](design/interfaces.md#deployment-boundary), including password recovery. Open **My pages** directly. Return mode and allowed actions from the session. Enforce deployment restrictions in the common operation layer across all transports.
- Implement the [session and credential lifecycle](design/access.md#sessions-and-agent-credentials). Issue the session and CSRF material after login. Expose only the current actor, mode, allowed actions and visible roots in the session response. Handle logout, expiry, password reset, token creation, display-once, rotation, revoke and last-use coalescing.
- Define a single internal actor containing user ID, credential ID, credential class, allowed resource, project set and scopes. Populate it exclusively from the authentication boundary. Add one resource permission resolver returning allowed actions and their provenance. Model both personal and shared projects now. Expose personal provisioning at this point in the stack and add the shared-project screens in 09.
- Implement session writes with origin and CSRF checks and bearer validation on API and MCP. Keep manual API tokens off by default. Verify that disabling `allow_api_tokens` prevents issuance and use, while individual revocation remains possible. Security changes invalidate sessions and tokens at the next request. Redact secrets in every error path.

**Gate.** Race two bootstraps and verify exactly one owner and one private library. Test password recovery and revoked credentials. Exercise unauthenticated, wrong-host, mixed credentials, expired session, revoked token, post-logout, wrong-project, insufficient-scope and concurrent disable cases. An administrator who lacks a content role cannot read a private page.

## 04 · Publish one page from the CLI

**Depends on** 03. **Outputs** are direct package upload, validated immutable versions and durable receipts.

- Implement a bounded file walker, manifest serialization, media type policy, author warnings, inline text and binary inputs, streaming upload, digest verification, staging expiry and quota reservation. Test single HTML, JSON and module assets, symlinks, duplicate names, oversize files, corrupted chunks, omitted entry point and interrupted streams.
- Implement `create_page` and `create_version` as inactive saves. Keep saving and activation as separate agent operations. Resolve the target, check the expected base, allocate a permanent number and persist the immutable version. Apply [activation policy](DESIGN.md#activation-policy) only on an explicit activation. See the [write rules](design/publishing.md#versions-and-activation).
- Keep the original operation UUID locally until the result is certain. Record only non-secret retry metadata. Return the version URL and, when active content exists, the viewer URL. Provide `--json` for agents.
- Implement source, manifest and history reads with exact revision IDs and bounded file responses. Resolve titles only for navigation. Revisions always target a stable page ID.

**Gate.** A clean database receives a single document and a multi-file package. An update returns a saved inactive version under every policy. Verify that the previous publication, live URL and assets stay unchanged. Exercise operation replay, changed input with the same key, token rotation and stale bases.

## 05 · Build the isolated viewer

**Depends on** 04. **Outputs** are a dedicated content listener and first real browser view.

- Implement ticket issuance for current, previous, saved and private working content with disjoint authorization requirements. Resolve each file by ticket and normalized relative path. Enforce the [viewer contract](design/publishing.md#content-delivery) on entry points, subdocuments, images and direct URLs. Verify expiry and grant status before returning any bytes. Restrict the management origin to trusted handlers.
- Keep the iframe mounted for one selected view. Stable parent layout uses the available dynamic viewport height, a toolbar row and a remaining-height viewer with zero minimum layout height. Give scrolling to the iframe. Maintain the frame when pinning, showing panels, entering focus or resizing. Preserve the current view when a new revision becomes available.
- Implement ticket renewal from the trusted shell, a short metadata refresh on focus and an explicit reload offer when the head changes. On permission failure stop issuing bytes, remove the preview and show an appropriate error. Keep public link views free of the library, history and account UI.
- Automate separate real HTTPS origins with synthetic certificates, real file response headers, same-site management login, credential-free asset reads, active HTML and SVG, blocked parent DOM and storage, local submit events, blocked form POST, unavailable external scripts and attempted navigation. Include browser Back and Forward inside linked package documents.

**Gate.** Verify Chromium, Firefox and WebKit at phone, tablet and large desktop sizes, including the original wide-window scenario. Exercise nested assets, an open form, long scrolling, navigation reflow, logout, expiry and revocation. Treat unexpected access to management data, external form transmission or another page's content as release blockers.

## 06 · Deliver the library, tree, search and recovery

**Depends on** 03–05. **Outputs** are complete main-pane navigation, the optional sidebar and a reversible organization workflow.

- Implement library roots and main-pane folder listings. Use stable route IDs, authorized breadcrumb segments, Back and Forward state, listing scroll restoration and current selection. Clicking **Field guides** opens the folder in the main pane. The entire journey works with the tree closed.
- Build the pinned tree, a narrow left activation strip, hover intent, click and touch activation, explicit Library button, keyboard controls and focus restoration. The unpinned tree overlays the page. Remember preferences in the management UI. Clear user-specific state on logout. Never give a page script access to these preferences.
- Follow the [measured navigation design](design/storage.md#navigation-and-caching). Fetch one authorized folder, its path and a bounded child listing together. No per-child queries or global permission cache. Implement one server search operation with two presentations. The sidebar filters titles through collapsed branches. Global results include all permitted projects and direct shares. Use the [indexed match tiers](design/storage.md#title-filter-and-library-search), pagination and query-time authorization. Handle cancellation and out-of-order replies. Restore the tree after clearing. Add **Recent**, **Drafts** and **Trash** views.
- Implement create, rename and nested folders. Both drag and drop and **Move to folder** call the same preview and confirmed move operation. Preserve explicit grants, show changes to inherited roles and prevent cycles and cross-project moves. Confirm deletion, apply a single trash batch, suspend links and recover with collision handling. Keep this path reversible. Implement permanent removal separately in 15.

**Gate.** Browser tests cover pointer, touch and keyboard navigation, focus trapping and escape, empty states, breadcrumb click-through, short and multiword searches, duplicate locations and no stale suggestions after a revoke. Confirm that private drafts never reserve visible names. Test a nested independent trash batch and a race between move and grant change.

## 07 · Versions, activation and history

**Depends on** 04–06. **Outputs** are the Drafts list, previews, version history, explicit activation, policy settings and withdrawal.

- List private working copies for the author and inactive versions for Editors and Owners. Show the responsible person, connection, message, current audience and base. Include file additions and removals, bounded text diffs, access to full text, binary metadata and warnings. Run a preview only on request, using the content origin.
- Allow people with edit rights to activate or reactivate by number after confirmation. Recheck the page’s activation counter and authorization. Preserve competing saves. Handle a sibling title conflict by renaming the unlisted page. Record the actor and time of each change. Rollback adds a history event without copying content or consuming another version number.
- Default project policies to human activation. Support inheritance and explicit overrides at folder and page level. Owners control policy within their project. A site switch caps shared projects only. Record policy edits, grants and activation in the audit stream.
- Agents may activate only a new version saved by that same connection against the current activation. Require its project, Editor or Owner rights, `submit` and `activate`, and current permission at the destination. Test policy changes, moves, revoked users, different credentials and competing activations.
- Show an offer to reload when the active version changes. A confirmed Owner withdrawal blocks all deliveries of the package on the page. Allow a clean replacement.

**Intermediate check.** Test an inactive first save, activation, a second inactive save, concurrent activation, rollback and withdrawal after restarting the service. Check that the next allocated number remains unique. Verify that source grants can read the files of saved, active and previously active versions by number but never a working draft. Confirm live links, snapshots and search follow their distinct rules.

## 08 · Expose direct MCP

**Depends on** 07. **Outputs** are one remote MCP endpoint, client configuration, conformance tests and an authoring guide.

- Implement the chosen protocol lifecycle, authenticated capability discovery, origin checks, bounded JSON, schema validation and scoped tools. Bind each tool to its operation definition. Require its exact parameter names and output schema. No direct SQL in handlers.
- Add small inline HTML and binary submissions, staged chunk transport for larger packages and scoped operation status lookup. Include a machine-readable distinction between saved and active, plus warnings and next action. Provide examples using environment references for secrets.
- Generate one parity test per tool. Compare the normalized HTTP result, MCP result, resulting rows, effective permissions and audit events. Ensure HTTP cannot bypass a restriction applied to a tool. A scoped token sees only allowed tool definitions. Test invocation of an undisclosed tool by name.

**Gate.** With a real remote MCP client, save, activate, search, fetch source, update, preview in the UI and observe the final state. Reject mixed credentials, a guessed session-only tool, an unsupported protocol, an inaccessible ID, a changed request under the same operation key and a replay after revocation.

## 09 · Add shared projects and local groups

**Depends on** 07. **Outputs** are membership administration, item-level grants and a visible explanation of effective access.

- In multi-user mode implement shared project creation, multiple equal named Owners and last-owner protection. Build site user and local group management, direct project and item grants, filtered principal picker, **Shared with me** and access-source display. Keep personal projects free of project members. Separate administrator permissions from content ownership.
- Add the recursive visibility query, scope-filtered direct shares, group and grant indexes and redacted paths. Apply the same visibility filter to search, recents, draft counts, history, upload status and opening an asset. Make project, folder and page version increments part of every access change.
- Build a fixture with Ada's private project, the Astronomy team, two shared projects, a direct grant overlapping a group, a disabled user and an outsider. Exercise additions, removals, self-demotion, loss of group membership, scoped agent tokens and last-owner recovery.

**Gate.** Verify single-user installations hide team controls and refuse direct account, group, grant and project creation requests. Enable multiple users on the populated installation and verify a new local user sees none of the original library. Verify each row of the [role matrix](design/access.md#authority) via browser, HTTP and MCP. A single-page recipient cannot enumerate other items, hidden paths or private projects. Removing an independent grant leaves any remaining valid grant intact.

## 10 · Enable restricted and public sharing

**Depends on** 05, 07 and 09. **Outputs** are an owner sharing dialog, safe link redemption and audience lifecycle.

- Restrict named recipients to multi-user installations. Test single-user publication with public links both disabled and enabled, including activation and rollback through live links. Add direct and group recipients, restricted and anonymous modes, live or snapshot selection, expiry, explicit audience confirmation, copy-once and revoke. Keep anonymous sharing disabled until enabled by an administrator. Link secrets use high-entropy random values with only digests at rest.
- Preserve restricted link intent across sign-in without putting a secret in provider requests, server access logs or referrers. Redeem into the specific authorized view. No share endpoint returns source management, draft metadata, history lists or navigation rights.
- Test snapshot immutability, live publication changes, forwarding to the wrong person, revocation during reads, expiry, recipient deletion, disabled owner, Trash, restore, withdrawal and turning public sharing off then on.

**Gate.** Inspect the actual browser network trace, referrers and sanitized server logs. A recipient sees only the linked content. All new requests fail after revocation, including requests using a previously issued ticket. Complete browser isolation testing before enabling anonymous sharing.

## 11 · Integrate Microsoft Entra

**Depends on** 03 and 09. **Outputs** are tenant setup, OIDC login, Microsoft users and groups, optional Graph refresh and offboarding controls.

1. **Registration.** Prepare an isolated test tenant and Web registration, exact callback, certificate-based client authentication and tenant-specific discovery. Implement configuration versioning, safe return paths, browser-bound one-use flows, S256 PKCE, signature, issuer, audience, nonce and time validation. Follow the [registration and callback design](design/access.md#microsoft-entra-integration).
2. **Account resolution.** Add administrator selection by verified object ID, pre-invitation, immutable tenant mapping and optional first sign-in through explicitly admitting groups. Provision one user and personal project under concurrent callbacks. Keep local membership and directory membership separate. Show source, expiry and access contributions.
3. **Settings.** Implement the [Microsoft settings](design/access.md#microsoft-settings) with the specified timing defaults and bounds. Verify single-user startup and operation without Microsoft credentials, prompts, callbacks, network calls or workers. In multi-user mode support local-only, Entra with sign-in groups and Entra with optional Graph. Reject Graph without Entra. Provide separate controls for sign-in group lifetime, Graph cadence, first-login provisioning, login timeout and pending flow cap. Never request `offline_access` or store or redeem a Microsoft user refresh token.
4. **Graph off.** Resolve configured groups from the validated ID token at sign-in. Handle complete, empty, absent, overage and malformed evidence. Keep local and direct grants independent. Expired group-based admission or access requires a fresh Microsoft sign-in by the person, including when an agent encounters it. Show a sign-in link and preserve the operation ID.
5. **Graph on.** Acquire application tokens on the server, ignore token groups and check mapped security groups in bounded batches alongside enabled-user status. Implement startup, periodic and manual refresh with one worker per identity and fenced results. Retain the last confirmed membership on transient errors. Block new grants without successful evidence. Show last success, next attempt, stale status and operator-safe errors.
6. **Lifecycle.** Implement immediate disable, directory block, lost admission, re-admission, client or key rotation, deliberately audited recovery and private project suspension. Invalidate grants, tokens and login flows as specified. Exercise sign-out during refresh and a late response after disable.

**Gate.** Use signed local OIDC fixtures and Graph responses for deterministic cases, including wrong tenant, callback replay, key rotation, clock skew, consent loss, overage and incomplete results. Test with a controlled clock at both timing boundaries. With Graph off, verify zero Graph calls, loss of expired group access, preservation of independent grants and restoration through a new sign-in. With Graph on, test scheduling, removal, failed refresh, recovery and stale responses after changing sources. Inspect the authorization request and token exchange in both modes for absence of offline access and user refresh grants. Verify local administrator recovery when Microsoft is unavailable. Under the [agreed verification boundary](#verification-boundary-agreed-with-kevin), the deployment agent separately exercises both modes with two real users, a nested group, removal, account disable, a restricted link and an unattended agent.

## 12 · OAuth

**Depends on** 08 and 09. **Outputs** are a Pages authorization server, public and confidential client registration, personal grants and CLI sign-in. Follow the [OAuth contract and runbook](docs/operators/oauth.md).

- Serve authorization server metadata and the protected resource metadata for MCP and REST. Advertise the correct resource in authentication challenges. Bind each grant to one resource, a registered client, a person, explicit projects and requested scopes. Exercise requests for the wrong resource.
- Register clients from an administrator session, require a recent login for changes and show confidential secrets once. Seed the public Pages CLI client. Require an approved callback, browser-bound consent, single-use codes and S256 PKCE for both client types. Test denial, mismatched callbacks, code replay and missing or incorrect verifiers.
- Sign in locally or through configured Microsoft sign-in. Show the application, callback, current account and requested authority. Require explicit consent. Test two users, disjoint project selections, revoked membership, insufficient scopes, limited clients and attempts to approve a draft with an agent token.
- Issue short-lived access tokens and rotating refresh tokens. Serialize refresh, revoke the grant on reuse and preserve the credential identity for active uploads. Test logout, disconnect, client disable during consent, re-enablement, expiry, user disable and password reset. Exercise cross-instance revocation.
- Implement `pages login` and `pages logout` with a loopback callback, per-origin credential storage and safe retries. Verify account selection, discovery, a complete multi-file package, upload recovery after refresh and receipts after a lost reply. Exercise optional personal API tokens separately with the site setting on and off.

**Gate.** A local owner authorizes the CLI and publishes a private package. An OAuth MCP client saves an update, then retrieves its status after human activation. A second user cannot access the first person’s private work. Disconnect prevents further use. Exercise the same authorization rules through REST.

## 13 · Finish indexed content search

**Depends on** 06, 07, 09 and 10. **Outputs** are the live text projection, administrator control, backfill command, search toggle and query-plan tests.

- Implement the inert extractor from [the search design](design/storage.md#title-filter-and-library-search). Test Unicode, multiple HTML documents, malformed HTML, inline scripts, hidden markup, oversized reports and repeated navigation text. Never load a browser or contact an external host to produce search text.
- Add the site indexing setting with a generation. When enabled, backfill in bounded batches from non-trashed, non-withdrawn live heads missing the current projection. Capture the revision and generation before extraction. Recheck both under lock before applying. Restart by finding missing heads. Disable queries immediately when switched off, invalidate outstanding jobs and clear the projection. Show completion and errors to administrators.
- Reuse the same authorization and ranking query across UI, HTTP, CLI and MCP. The narrow tree filter always uses titles. Main results offer **Include page text** when available, show matching excerpts and prioritize title hits. Keep content-only hits out of unrelated title filters.
- On publish, restore, transfer, withdrawal, permission change, Trash and recovery ensure there is no stale result window. Test changing group roles while paginating and typing a second query before the first completes.

**Gate.** A unique phrase exists across a current page, inactive version, older version, snapshot link and a private sibling. Only current authorized results appear. Repeat after removal, overage, withdrawal and indexing disable. Track query plans with realistic grant joins and test for snippets from inaccessible content.

## 14 · Deliver the browser editor

**Depends on** 04, 05, 07 and 09. **Outputs** are a multi-file editor, draft recovery, preview and integrated publication flow.

- Add **New page**, **Edit source** and **Continue draft** for authorized people. Load a file tree with path, type, digest and size. Fetch UTF-8 text on demand. Provide find, undo, add, rename, delete with confirmation, binary replacement, asset preview and path errors. Preserve unchanged bytes. Protect the required entry point and show package limits and lint warnings.
- Maintain a working copy in the management origin. Use an accessible plain-text code editor, escaped text and keyboard save. Warn on unsaved navigation. No untrusted code runs in the editor. The last explicit server save is the recovery point. Keep browser-local autosave disabled to avoid persisting private source on shared devices.
- **Save draft** creates a private, unnumbered working copy through a session-only operation. Require the author and exact `replaces_submission_id` to close and replace a working copy. Editing a saved version creates a new working copy and preserves the original files.
- **Preview** saves dirty work privately before opening an isolated viewer. **Save version** creates an immutable inactive version. **Save and activate** combines saving a version and making it live in a transaction. An agent cannot read or modify a private working copy. On conflict, compare the base, local and active files and require an explicit choice for each difference, including additions or deletions.

**Gate.** Edit and add related files, replace an image, preview JavaScript, close and resume a saved draft, then race two saves with activation. Confirm one winner and preservation of the competing private draft. Check the live link and text index before and after activation. Verify that a bearer cannot read or replace a working copy, including via raw HTTP.

## 15 · Complete ownership, transfer and retention

**Depends on** 06–14. **Outputs** are explicit owner-only workflows for crossing project boundaries, account recovery and optional permanent removal. These are proposed defaults for completing the project. Routine delete always goes to Trash.

### Moving across projects

- Keep same-project moves on the existing path. A transfer requires one current human Owner of both projects, an active destination and fresh confirmation. Reject inactive saved versions and working drafts, unresolved independent Trash descendants and active uploads targeting the subtree. Remove consumed and expired staging rows for all affected items under the same lock before changing project IDs. Show the full subtree, published history, loss of the old audience, new inherited roles, direct grants to remove and links to revoke. At least one person must hold Owner rights in both projects.
- Lock both projects in UUID order. Recheck the previewed subtree and both access versions. Update all project keys and the selected root parent atomically. Preserve item IDs, published revision numbers, history, creator attribution and audit. Remove direct grants and revoke all links and tickets in the transferred subtree. Invalidate stale move confirmations. Reset overrides to inherit the destination policy. Reapply destination access. Existing per-project tokens gain no implicit scope. Reauthorize old receipts against current access.
- A transfer exposes version source and history to eligible destination Editors and Owners. Include that consequence explicitly in confirmation. Discarded versions remain visible only to the original author with continuing rights and the common owner. Block a transfer if these rules cannot be met. Never expose a private working copy at the destination.

### Departures and recovery

Suspend grants and revoke links for a disabled personal owner. Preserve private data by default. Use the [two-person recovery commands](design/interfaces.md#owner-recovery) when every shared Owner is disabled or directory-blocked. One administrator cannot both disable an owner and acquire the project. If institutional policy permits conversion of a departed person's private project, require recorded authorization, preview it, remove grants and links, convert it to an unshared team project under a named owner and create a new empty personal root only if that person returns. Keep administrative recovery outside agent tools.

### Empty Trash

- Build this as an administrator-controlled site setting, **off by default**. No per-item hard delete, automatic expiry or agent endpoint. A current project owner must reauthenticate, review project name, exact batches, descendant counts, history and estimated retained bytes, and explicitly confirm. A changed Trash set invalidates the confirmation.
- Use a narrowly granted database routine with a fixed trusted search path and no arbitrary object names. Require a valid, expiring confirmation bound to project, owner, exact batch IDs and tree version. Execute the logical purge in one transaction. Remove referenced ticket, link, search, recent and upload state. Redact receipt payloads to non-reusable tombstones. Remove the selected manifests, history and content references under deferred constraints. Retain only the minimal audit and replay protection.
- Collect blob bytes only after the last retained reference is gone. Coordinate collection against in-flight sealing and concurrent claims. Keep a grace period for orphaned staged blobs, independent of the Trash policy. Report logical removal and storage reclamation separately. Explain backup retention and the limits of recalling downloads. The [persistence changes](design/interfaces.md#production-schema-details) specify the required constraints.

**Gate.** Transfer a folder between personal and team projects with stable URLs and changed permissions. Verify that a failed mid-transfer rolls back all rows. Test stale preview, active, consumed and expired uploads, blocked then unblocked ownership, shared-owner replacement, refused self-approval, deliberate private conversion, mixed active and trashed descendants, two independent projects using identical bytes, concurrent submission during collection, interrupted purge and retry. The default installation cannot perform a purge.

## 16 · Integrate, verify and deliver the application

**Depends on** 01–15, cumulatively tested. **Outputs** are reproducible releases, runbooks, verification results and a rollback plan.

| Area | Implementation and verification |
| --- | --- |
| Configuration | Validate canonical management and content origins, listen addresses, OAuth issuer and resource URLs, database secret references, deployment keys, limits and optional provider configuration at startup. Document which changes require restart and which settings are stored versioned in PostgreSQL. |
| Multiple instances | Run two active instances against the same PostgreSQL database with matching origins, keys and policy configuration. Budget connections across pools. Alternate requests without sticky sessions. Test sign-in, upload, activation, view renewal, revocation and loss of an instance during background work. |
| Service lifecycle | Readiness requires a compatible writable database and valid local configuration. Liveness is independent. Fail closed on outages. Drain requests on shutdown. Never interpret client disconnection as proof of cancellation. |
| Background work | Bound concurrency. Claim cleanup and directory work with transaction-scoped coordination or fenced observations. Handle restarts and duplicate workers. Automatically expire only transient state. Keep permanent removal behind the owner workflow. Track orphaned storage separately from retained page content. |
| Monitoring | Structured event IDs, request and operation correlation, authorization denials, directory staleness, queue age, PostgreSQL pool pressure and waits, upload and blob bytes, search latency and item count. Exclude private query text, path tokens, package data and secrets. |
| Release | Build UI from lockfile, test, embed in a locked release binary, verify production paths without a dev server, record source and asset revision, migration checksums and dependency versions. Provide installation, authoring and recovery instructions. |
| User documentation | Run the README quick start on a clean installation. Recapture guide figures against the release candidate, review callout placement and verify each task and its outcome. Check the private repository rendering and the bundled guide with GitHub access unavailable. |
| Recovery | Stop writers, take an encrypted backup and verify it on a separate instance. Migrate with the owner role. Start with runtime credentials. Repeat fresh reads and publication tests. For rollback restore the matching database and binary, verify grants and invalidate restored credentials, tickets and links before traffic. |
| Performance | Compare empty, 50,000-title and large shared libraries. Measure selective and broad search plans, large group overlap, cold and warm 50-asset views, 25 MiB submission, concurrent activations, WAL size and restore duration. Record machine, dataset, p50, p95, error counts and execution plans. Test the [pilot latency budgets](design/storage.md#performance-gates) and investigate misses before release. |
| Security | Review browser isolation, hostile content and secret exposure, key custody, session and token lifetimes, storage grants, permission checks, privileged operations and denial paths. Perform a dedicated review before sharing outside a trusted pilot. |

### Acceptance suite to retain

| Test | Required result |
| --- | --- |
| Private update with concurrent activation and CLI retry | At most one new activation, immutable original receipt and a fresh status query. |
| Inactive creation in a shared folder | Only Editors and Owners see it. No reader URL, search result or visible name reservation. Activation checks the current title. |
| Shared-authority matrix | Every agent save is inactive. Personal and shared activation rules apply to REST, CLI and MCP across both credential types. |
| Private search | Results, breadcrumbs, counts, snippets, suggestions and cursors obey the same grants after removal, move and expiry. |
| Active tool while navigating | Full available height, usable long scroll, retained application state across shell toggles, clear return from focus mode on keyboard and touch. |
| Repeated rollback and withdrawal | Reactivation preserves the selected number. An owner withdrawal blocks each publication that references the package and cannot be bypassed by a link. |
| Group and session races | Late refresh after disable cannot restore rights. No stale agent activation after a role, policy or destination change. |
| Database disruption | No published partial package, no stale access on failure, no duplicate after an uncertain commit, and verifiable restore from backup. |

### Final acceptance on the same build

Run from an empty installation and then a populated baseline restored to an isolated environment. Before the first release, exercise upgrade behavior with a test-only synthetic successor and restore the baseline. Once a prior supported release exists, include a real upgrade from that release. Exercise the full story above in each applicable configuration.

| Profile | Required evidence |
| --- | --- |
| Single user | One local owner, no directory or team administration, password recovery, CLI/HTTP/MCP publication, private browsing, interactive viewing, title and content search, browser edits, activation, history, Trash and restore without external identity services |
| Enable multiple users | Begin with a populated single-user library. Enable local team administration once across both instances. Verify private content, page URLs, history, working drafts and inactive versions, existing links and token scopes are preserved. Confirm the new account gains nothing until explicitly granted access. |
| Team | Local groups plus signed Entra fixtures with sign-in group claims and app-only Graph tested separately, two projects, restricted and public links, group removal, administrative policy changes, cross-project moves, offboarding and optional Empty Trash |
| OAuth | CLI login and logout, public and confidential clients, two people, REST and MCP resource checks, grants, upload through refresh, revocation, optional API token controls |
| Recovery | Restore database and keys independently, verify manifests, invalidate credentials and grants as prescribed, repeat the same publication and authorized viewing flow |

**Completion requires all of the following**

See the [development results](docs/reference/acceptance.md), [guide review](docs/reference/guide-review.md) and [implementation record](IMPLEMENTATION.md) for outcomes by revision. Deployment requires a separate decision.

- [x] The final application includes every user-facing workflow in 01–15. Every exposed control and tool invokes the real operation. No mock data, unimplemented screens or pending integration branches.
- [x] Installation, migration, clean build, database constraints, operation parity, authorization, search, browser interaction, signed Microsoft and OAuth checks pass at the same recorded revision. The live tenant exercise remains with the deployment agent under the agreement above.
- [x] The final integrated run records configuration profiles, exact dependency versions, results, screenshots, failures and resolved defects without credentials or private user data.
- [ ] The concise README leads to a verified quick start and focused guides. Every user-facing workflow has a walkthrough with annotated screenshots for its visual steps, text instructions, expected results and recovery guidance. The [guide acceptance checks](design/documentation.md#acceptance) pass.
- [x] Operators have setup, upgrade, backup, restore, key rotation, access recovery and incident instructions. The CLI, HTTP, MCP and package reference matches the shipped contracts.
- [x] A fresh operator can reproduce installation and the acceptance story using the documented artifacts. The verified application is ready for an authorized deployment decision.

The automated guide and reader checks passed. Human review of the [flagged images](docs/reference/guide-review.md) and a reader walkthrough remain open.

### Scope boundaries

Build the features above even when their deployment defaults are off. Apply the [documented defaults](DESIGN.md#decisions-to-review) until changed during design review. Static packages run entirely in the browser. Arbitrary server-side programs, third-party runtime networking, persistent application storage inside published pages and scheduled job execution would require distinct product and isolation requirements.
