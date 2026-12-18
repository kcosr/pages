# PostgreSQL and search

[Pages design](../DESIGN.md) · [Reference schema](schema.sql) · [Constraint examples](checks.sql) · [Local precedents](reuse.md)

Use a dedicated UTF-8 PostgreSQL 16+ database for each installation. The [ordered migrations](../migrations/) define the schema, constraints, routines and role grants. Install with `pages db migrate` and verify with `pages db verify`. [schema.sql](schema.sql) includes the same scripts for a disposable design exercise without a migration ledger. See the [operator procedure](../docs/operators/postgres.md) for setup, pool sizing, backups and restore.

## Data model

| Tables | Purpose and invariant |
| --- | --- |
| `site` | Installation mode, shared-project agent activation switch, anonymous sharing and API token switches, tenant configuration and change counters. Store keys separately in protected deployment configuration. |
| `principals`, `users`, `groups`, `local_members` | UUID identity, administrative disable, local authentication and membership. Typed foreign keys keep people and groups distinct. Only a local group accepts manual members. |
| `entra_users`, `entra_groups`, `entra_members`, `oidc_flows` | Unique tenant/object identities, admission, account block, directory generation and source-specific group observations, sign-in membership expiry and Graph refresh scheduling. Both sides of membership must share a tenant. Short-lived, one-use login state. |
| `oauth_clients` | Client ID, label, callback, allowed scopes, enabled state and a secret digest for confidential clients. Seed the public `pages-cli` client. |
| `oauth_requests` | Expiring authorization request with selected client, callback, resource, scopes, browser binding and PKCE challenge. Approval adds a one-time code digest, consenting account and security version, and projects. Redemption clears state and records the issued grant. Keep the spent code digest until the grant expires. The partial index counts unfinished flows per verified initiating user, with a separate queue for anonymous starts. Consent after a signed-in start must use the same account. |
| `oauth_tokens` | One current pair of access and refresh digests per OAuth credential. Separate access expiry and grant deadline. Preserve spent refresh digests for replay detection until expiry. |
| `credentials`, `credential_projects` | One user per session, OAuth grant or personal API token. Digests, security version, expiry and revocation. Agent scope is an explicit list of projects and a set of permitted operations. An empty project list grants nothing. |
| `projects`, `project_members`, `project_owners` | One primary owner in `projects.owner_id`. Each person owns at most one personal root. Only shared projects admit membership rows. Additional Owners must be individual users. The view combines primary and additional Owners. |
| `items`, `item_grants`, `recent_items`, `trash_batches` | Folders and pages share names within a parent, including the project root. A parent must be a folder in the same project. Listed pages have an active version. Viewer and Editor grants apply directly or through groups. Only projects grant Owner. Trash batches preserve earlier deletions. |
| `page_heads` | One row per page. Before activation, `active_version` is null and `activation_no` is zero. A nonempty head references the exact activation event and its version. |
| `packages`, `package_files`, `blobs` | Each sealed manifest belongs to one page and requires `index.html` at commit. SHA-256 keys deduplicate exact bytes globally. Serve through an authorized manifest. |
| `submissions` | One immutable package and submitting credential per save, with its base version and base activation. Private working drafts have no version number. A numbered save keeps its number even after discard. |
| `publications`, `activations` | One publication row per version on first use. Each switch, including reactivation, appends an event with a per-page activation number, version number, credential and timestamp. |
| `withdrawals` | An Owner can stop delivery of a package across all versions that reference it. Retain its history. |
| `share_links`, `link_recipients`, `view_tickets` | Null `snapshot_no` follows the active version. Both link types need a listed page. A numbered target must have been activated on this page. Restricted links require a current recipient session. A short-lived ticket pins one package. |
| `page_text`, `page_text_errors` | Optional original and folded text plus an indexed document. A deferred foreign key ties indexed text to the active version at commit. Retry state records the target version, generation, failure category and next attempt. |
| `uploads`, `upload_chunks`, `receipts`, `audit_events` | Temporary byte transport, user-bound retry results retaining the originating credential with typed project, item and submission references, and durable attributed audit events. A receipt stores only a safe result. A link or credential secret is never returned by replay. |

Identity, project, item and submission IDs are UUIDs. OAuth client IDs are text. Use `timestamptz` and the database clock for expiry checks. Keep content bytes out of JSON records. Use typed relational fields for access, version and identity checks. Use JSON for bounded temporary manifests, structured receipts and allowlisted event details.

### Versions and activation

[Migration 004](../migrations/004_publishing.sql) separates the identity of saved content from the order in which readers see it.

| Field | Meaning |
| --- | --- |
| `submissions.version_no` | Positive, unique number allocated under the page lock. The API also uses `version_no` to select a numbered version. |
| `page_heads.active_version` | Number readers currently see. Returned as `active_version` on version receipts. |
| `page_heads.activation_no` | Number of successful switches. Supply it as `expected_activation` to activate a version. |
| `submissions.base_version` and `base_activation` | Version and activation the author started from. A save checks `expected_active_version`, including null before the first activation. |
| `items.version` | Metadata concurrency counter used for moves, renames and related changes. |

For example, a page can have saved versions 1, 2 and 3 before anyone activates it. Choosing v2, then v3, then v2 again produces three activation events, two publication rows and a head of `active_version=2`, `activation_no=3`. A client with an old counter of 1 gets `activation_conflict` even though the same version is active again. A live link can therefore target a page whose first active version was v2.

The database enforces same-page references, an unambiguous head at commit and the allowed state transitions. The service creates each principal with its matching subtype and each page with its head. It checks permissions, scope, package integrity, title normalization, ancestor cycles, current link audiences and ticket bindings. The service also serializes version allocation and activation under the page lock.

### Access and agent activation

Viewer opens active content. Editor adds editing, access to numbered versions and human activation. Owner adds project membership, sharing, policy, package withdrawal and permanent removal. Read ownership through `project_owners` and apply account and project availability checks. The full shared-project member list includes every Owner. Ownership changes require recent authentication and a current project access version. A shared project must retain an active Owner.

The project policy `agent_activation` defaults to `human`. The nearest page or ancestor setting of `allow` or `human` overrides the project value. Items default to `inherit`. For a shared project, `site.allow_team_activation=false` always requires human activation. Personal projects are independent of that switch. Policy changes affect later activation checks, including versions already saved.

An agent needs Editor or Owner access, the selected project, and both `submit` and `activate` scopes. It may activate only its own saved version, submitted by the same credential against the current activation. OAuth token rotation preserves the credential. Human Editors and Owners may reactivate a previous version. Agents cannot reactivate one. A blocked author or submitting credential prevents first activation.

### Installation mode

`site.multi_user` defaults to false. The reference schema excludes Microsoft tenant and application IDs in this mode. OAuth clients remain available to the local owner. The service enforces [one owner and one personal library](access.md#single-user-mode). Serialize first bootstrap and enabling multiple users with `site FOR UPDATE`. On bootstrap check for an empty installation again under lock. Insert the owner, verifier and personal root in one transaction. Check the mode under the normal shared site lock before provisioning any other identity, project or grant. Exclude `multi_user` from runtime column update grants. Verify the single-user invariants during startup and restore. Refuse inconsistent data without changing the mode or dropping accounts.

### Microsoft setting persistence

Store the [Microsoft settings](access.md#microsoft-settings) once in `site`. Map the directory API's `enabled` to `microsoft_enabled`. The pair with `directory_enabled` determines the source. Use integer seconds for validated durations. A null `external_membership_ttl_seconds` encodes the explicit `never` option. Updating only the cadence must leave current group observations intact.

For `entra_users` check source, tenant, generation, account status, complete evidence and enabled mappings before trusting memberships. A missing observation is never a grant. A complete claims observation has a finite deadline by default. Only a fresh complete list acquired under `never` can be created without one. Graph observations use `next_refresh_at` for scheduling, independent of `valid_until`. A failed refresh records the attempt and sanitized error without replacing the last confirmed set. No Microsoft user refresh credentials are persisted. Enforce source changes, deadline clipping and membership replacement atomically.

### OAuth persistence

[Migration 003](../migrations/003_library.sql) ties an approved grant to a stable credential row. Bind its resource and client there and store explicit project selections in `credential_projects`. The `oauth_current` unique index permits one unrotated pair per grant. Rotate the hashes atomically and revoke the credential on reuse of a spent refresh token. Refresh must preserve the person, scopes, resource, project set, final expiry and ownership of staged uploads. Block disabled clients, expired grants and security-version mismatches on every protected request.

## Transaction boundaries

### Ordering and retries

1. Validate format and limits early. Hash large files, extract optional static text, fetch directory evidence and perform external I/O before the critical section. Recheck inputs, bindings, policy and membership in the transaction. Use PostgreSQL `READ COMMITTED` with explicit [row locks](https://www.postgresql.org/docs/16/explicit-locking.html) and new reads after acquisition. Use one snapshot for a read that joins identity, access and content.
2. For a retryable write, take a transaction advisory lock on the authenticated user and operation UUID. Acquire the site lock, affected users and credentials in UUID order, projects, items and heads, then submission and upload rows. Use shared locks for ordinary authorization. Take the site lock exclusively for bootstrap, installation mode, global policy and identity configuration. Lock the acting and submitting credentials for activation. Serialize project grants, links, tree changes and first activation with the project row. Avoid lock upgrades. Bound retries on deadlock or serialization failure.
3. Before replaying a receipt, reauthorize the current caller against its typed project, item and submission targets and the original action. Compare the operation and request digest for `(user_id, operation_id)`. Different input yields `operation_mismatch`. An exact retry returns the original safe result, subject to current visibility of parent and project IDs. Check for a replay before checking a stale version or consuming an upload. A replacement credential needs current project and operation authority and cannot take over another credential’s staged bytes.
4. Persist each retryable mutation, audit event and safe receipt in one transaction. Record the authenticated user, credential, operation, target, timestamp and relevant change details. Record version and activation numbers independently. Log denials with sanitized reasons. Never log cookies, raw callbacks, package text, link secrets, ticket URLs or database passwords.
5. If the connection drops during COMMIT, report an unknown outcome. Look up the original operation on the writable endpoint. If absent, repeat only the same idempotent request with its original key and credentials. An advisory lock prevents concurrent duplicates. Never synthesize a second operation after uncertainty.

### Write paths

| Operation | Checks under lock and committed changes |
| --- | --- |
| Save a version | Require current Editor or Owner access. Check scope, destination, expected active version, upload ownership, expiry and manifest. Create an unlisted page for a first save. Reuse a matching sealed package on this page or seal a new one, assign the next version number, record `saved` and consume the upload. The page title is reserved on first activation. |
| Edit a working draft | A browser session creates private `working` rows. A replacement discards its predecessor. Saving a version assigns a number and changes the row to `saved`. Explicit Save and activate performs both operations atomically. A stale base leaves the working draft intact for the author. |
| Activate | Recheck the target, expected activation counter, access, withdrawal and applicable agent policy. A stale counter or already-active target returns `activation_conflict`. First use moves `saved` to `activated`, records the publication and closes its inactive previews. Every switch appends one event and advances the head, item version and derived text together. Reactivation reuses the same version. Other saved versions remain available. |
| Discard | Only the author can discard a private working draft. Explicitly discarding the last draft of a never-numbered page detaches it from its folder and creates a non-restorable private Trash batch under the project and page locks. Replacing a working draft skips this step. The author with editing access or an Owner can discard an inactive numbered version. Discard closes previews and leaves the current activation unchanged. A previously active version cannot be discarded. |
| Withdraw | Require the Owner and a current impact preview. Lock project and page, record the package withdrawal, invalidate affected links and tickets and remove current text when affected. Retain version numbers and block reading and reusing that package. |
| Move or rename | Lock the project, validate source and destination, check the proposed normalized sibling name, walk destination ancestors and reject self or descendant moves. Authorize every affected node, check the confirmation and bump tree and item versions. Refresh derived permissions by query. |
| Transfer | Lock both projects in UUID order and require the caller to own both. Block unresolved Trash, working drafts, inactive versions and open uploads in the subtree. Revoke links and tickets, clear grants and recent entries, reset item policies to `inherit` and move typed receipt references with the subtree. |
| Trash and recover | Select active descendants recursively under the project lock. Mark one batch, revoke links and remove indexed text together. Recovery checks destination, title conflicts and audience. Clear only the selected batch, retain revoked links and rebuild active text when enabled. |
| Empty Trash | Require enabled policy, recent Owner authentication and an unexpired confirmation for the exact batches. The maintenance routine deletes the selected subtree and its content references, retains audit evidence and redacts retry receipts. |
| Access changes | Advance the appropriate site, project, user or group version with the change. Update directory observations as a complete generation. Recheck expiry at use even if a version is unchanged. Invalidate outstanding confirmations on grant, link, destination or policy changes. Recheck the acting user's effective membership. |

Moves and sharing use optimistic confirmations. Compare item, tree and access versions under lock and recompute the caller’s authority. Require a fresh preview when relevant state changes. Evaluate group membership, expiry and directory evidence at use. Activation has its own explicit counter, independent of those confirmations.

## Navigation and caching

**Decision.** Make PostgreSQL authoritative for each protected request. Keep the shell responsive with local interaction state, small batched reads, scoped indexes, pooled connections and prepared queries. Start without an in-memory permission snapshot, shared result cache or Redis. This lets a committed revocation take effect on the next read, including on another instance. A database outage makes protected content unavailable. Already delivered bytes cannot be recalled.

### Check access with the data

Authorize the requested folder, search results, version or file against current PostgreSQL state. Each request can depend on direct grants, group membership, ancestors, activation, link and ticket expiry, withdrawal and project suspension. A second copy of the authorization graph would still require fresh checks and invalidation.

| Interaction | What stays local | What must be read or checked |
| --- | --- | --- |
| Hover, pin, focus, show an open panel, expand an already displayed path | Current shell state, scroll, previous selection and running frame. No request per gesture. | Revalidate when fetching new data or returning to an inactive tab. Clear protected state after an access failure. |
| Open folder or expand an unloaded branch | Deduplicate concurrent requests by actor, scope, folder and cursor. Show immediate selection and loading feedback. | One bounded response with authorized breadcrumbs, child rows, action flags and next cursor. One set-based query or a small fixed number independent of child count. |
| Back and Forward | Keep route, scroll and selected ID. | Refresh authorization and listing together before showing protected rows again. Never use a cached permission boolean. |
| Search | Debounce, cancel superseded requests and suppress late results. | One scoped query per settled input, ranked and paginated. No per-result role or path lookup. |
| Open a page or preview a version | Keep the shell mounted. Load viewer metadata and ticket together. | Bind one immutable package. Fetch assets in parallel within browser and service limits. Recheck the ticket and access on every request. |
| Repeated calculations | Reuse actor facts and ancestor resolution inside one operation or transaction. Cache immutable hashed UI assets and parsed schemas. | Do not reuse an authorization result across operations. Directory refresh is independent of clicks. Enforce deadlines during each check. |

**Query shape.** Resolve an indexed session or token and eligible principals once. Walk the selected folder's ancestors once to determine inherited rights. Seek children using `(project_id, parent_id, kind, title_key, id)` and fetch `limit + 1`. Join explicit child grants, active version and withdrawal status as sets. Keep byte arrays, manifests, full history, total descendant counts and hidden paths out of the response. Limit the first listing to 50 rows. Reuse the same result for main pane and sidebar. A full project tree should never be a startup prerequisite.

**Viewer targets.** The [viewer API](../docs/reference/viewer.md) uses `page_id` alone for current readers. An explicit `version_no` pins an active or previously active version for Editors and Owners. To preview an inactive version use `submission_id`. A working draft also uses `submission_id`, with access restricted to its author. The database records a preview target in `view_tickets.draft_id` even when the inactive version already has a number. Replacing a draft, converting it to a version, activating a saved version or discarding it closes the corresponding preview. An open reader ticket pins the original bytes until its deadline while access remains valid. Its renewal checks that the same version is still active. A historical ticket or snapshot link retains its selected version across switches.

### Navigation experiment

A trial on 15 December 2026 predates the activation model. Its disposable PostgreSQL 16.16 cluster held 50,000 pages in 500 folders below one shared root. A signed-in fixture user received Viewer through a local group grant on that root. A single prepared statement joined local session, user status, group membership, ancestor and project roles, children, heads and withdrawal checks. It returned a two-segment path and 51 rows including the pagination sentinel. Three warm runs gave the following client-observed query times.

| Load | Measured requests per run | Median | 95th percentile |
| --- | ---: | ---: | ---: |
| One local connection | 500 | 0.93–0.95 ms | 1.03–1.04 ms |
| Eight concurrent connections | 800 total | 1.04–1.06 ms | 1.36–1.43 ms |

A separate connection lost access on its first query after membership removal committed and regained access on the first query after regrant. These tests used a local Unix socket, small shared sample bytes, warm data and a synthetic Node client. They excluded HTTP, browser layout, WAN latency, production authentication, large tenant and grant sets and the full action projection. Use the [current workload](../docs/reference/performance.md) for sizing on the deployment network.

### Performance gates

- Instrument pool wait, SQL time, query count, serialization, network, time to render a usable listing and time to first page content independently. Count queries for 1, 50 and 100 rows to detect per-row database traffic.
- Proposed pilot budgets at p95 on a normal internal network are 100 ms for a folder API response, 200 ms from folder selection to usable rows and 300 ms for indexed search results after debounce. Keep pin and focus transitions independent of data loading. Measure cold and warm data, deep hierarchies, sparse shares, 50-asset pages and overlapping membership updates.
- If a budget fails, inspect query plans and round trips first. Address missing composite indexes, wide rows, serialization and pool saturation before adding state. Consider caching immutable asset bytes by digest **after** live authorization if byte reads dominate. Bound memory and measure hit rate.
- Consider a permission cache only if profiling still identifies permission resolution as the bottleneck. Require a measured advantage, explicit dependencies, an authoritative version check on use, expiry clipping, multi-instance revocation tests and failure behavior. A fixed TTL or a notification alone cannot establish that access is current.

## Title filter and library search

### Contract

`GET /api/v1/search?q=webb&scope=library&kind=all&include_text=false&limit=25`

- `scope` is `library`, `project` or `folder`. Supply the corresponding ID for the last two. An optional `kind` selects page or folder. Clamp page sizes to 1–100. Use a 150 ms sidebar debounce, abort obsolete requests and discard late responses. Empty queries restore tree state. Never fetch every title to filter client-side.
- Normalize title and query identically in the service using Unicode NFC, full case folding and collapsed whitespace. Preserve the original display title. Bound input by characters and bytes. Bind all SQL values. Escape literal `%`, `_` and the escape character in LIKE expressions. A user query is never SQL, a regular expression or raw `tsquery` syntax.
- The sidebar uses project or authorized shared-subtree scope, title matching only and compact authorized paths. Provide **Show all results** when capped. The main pane supports all modes, a shareable filter state without secret link values, arrow navigation, Enter and Back. Highlight matches using plain text nodes and preserve keyboard focus.
- The server returns title, kind, authorized path segments, item ID, permitted destination, last change and match reason. Include a bounded escaped body excerpt only on an authorized content hit. Never return hidden ancestor names or IDs, inaccessible project identifiers, private count estimates or a draft title to viewers.

### Index and rank

Use a B-tree for short prefixes, [`pg_trgm`](https://www.postgresql.org/docs/16/pgtrgm.html) for substring and approximate text, and [GIN full-text indexes](https://www.postgresql.org/docs/16/textsearch-indexes.html) with the `simple` configuration for unordered words and optional page text. Use the explicit predicate `listed AND trash_id IS NULL` in indexed branches. Private draft titles and trash stay out. A project-leading prefix index serves the sidebar, while a global prefix index supports library-wide searches. Use separate parameterized candidate branches with `UNION ALL` and keep the best match per item.

| Priority | Indexed condition | When |
| --- | --- | --- |
| 1. Exact title | `title_key = $1` | All queries |
| 2. Starts with | `title_key LIKE $2` with escaped trailing wildcard pattern, `text_pattern_ops` | All queries including one or two characters |
| 3. All title words | `to_tsvector('simple', title_key) @@ plainto_tsquery('simple', $1)` | Multiple words |
| 4. Contains | `title_key LIKE $3` with escaped surrounding wildcard pattern | At least three characters and an extractable trigram |
| 5. Similar spelling | `title_key % $1` then `similarity(title_key, $1)` | Library only, at least four characters. Tune the transaction-local threshold on real titles. |
| 6. Body text | `document @@ plainto_tsquery('simple', $1)` | Only when enabled and requested |

**Visibility in the query.** Derive eligible user and group IDs and full-project roles. For item-only recipients start a recursive shared subtree at each eligible grant, expanding active children with `UNION` to deduplicate overlapping shares. For selective terms an ancestor check from candidate items can avoid expanding large trees. Intersect eligible IDs with the requested scope and active matches in the same query. Require a folder or a page with `active_version IS NOT NULL`. Require all ancestors active. Exclude pages whose live package is withdrawn. A link is never an input to this query.

Apply authorization **before** scoring, limiting, counting, suggestions, snippets and breadcrumbs. Return each item once. Sort by tier, descending score, normalized title and UUID. Sign an opaque keyset cursor bound to the user, credential scope, normalized query, filters and last sort tuple. Recheck visibility on every request. A changed access version may restart pagination. Build breadcrumbs and snippets only for the selected page of results. Recheck authorization independently on open.

**Optional body index.** Parse package HTML with an inert parser. Ignore scripts, styles, templates, hidden elements, code assets, JSON, binary files and external resources. Never execute JavaScript or fetch remote data. Cap extracted UTF-8 text at 256 KiB. Script-generated text and CSS-dependent visibility are outside this approximation. Use the original for excerpts and the Unicode-folded text for search. Precompute outside the critical section, check the package under lock, then replace the projection atomically on every activation, including reactivation of an older version. Never index working drafts, inactive versions, historical contents or link audiences. Remove affected rows on withdrawal or Trash. Rebuild after restore when enabled and clear when disabled. A background rebuild rechecks the active version and index generation under lock before writing. Escape excerpts and apply highlighting in the shell.

### Storage and delivery costs

- Reserve upload capacity by locking the user for update, summing unconsumed and unexpired `uploads.total_bytes` for that person and checking the new reservation before insertion. All of a user's credentials count together. Recheck actual size, retained project usage and the credential on consumption. Serialize retained quota charges per project when quotas are enabled. Charge logical bytes so shared hashes cannot leak another project's files.
- Stage bytes and manifests in [unlogged PostgreSQL tables](https://www.postgresql.org/docs/16/sql-createtable.html) to avoid writing temporary bytes into the write-ahead log. A crash or failover can lose an in-progress upload. Restart that upload if its handle disappears, after checking the durable submission receipt. Never keep the only copy of committed content there. Exclude staging data from logical backups.
- Keep immutable blobs in PostgreSQL for one atomic backup and restore boundary. Use digest order when storing or reclaiming bytes. Inline saves use the same package validation as uploads. A failed save can leave unreferenced bytes. Reclaim only after the staging grace period, checking both active uploads and retained packages. Any retained reference protects that digest, including private drafts, inactive and discarded versions, and historical snapshots. Measure write volume, repeated hashing, indexes, file latency and restore time before considering a separate object store.
- Authorize each asset request before serving bytes. The service uses an indexed ticket lookup with current credential, role, link and ancestor checks. A bounded in-memory cache stores immutable bytes by SHA-256 digest. A miss fetches the bytes by primary key and verifies the digest. Asset reads do not extend session deadlines. Any permission cache would need to account for changes to grants, memberships, versions, previews, expiry, withdrawal and revocation across instances.

## Provisioning and operations

- Provision a dedicated UTF-8 PostgreSQL 16+ database, a trusted `pages` schema and the `pg_trgm` extension in that schema. Use a non-superuser migration owner, separate least-privileged runtime account, protected `DATABASE_URL`, verified TLS for network access, a bounded SQLx pool and finite connection, lock, statement and idle transaction timeouts. Restrict schema creation and the search path. Separate test credentials and database names completely.
- Follow the grants in [migration 006](../migrations/006_authority.sql). The runtime can insert and select blobs, package files, publications, activation events, withdrawals, receipts and audit records. It cannot rewrite those rows. Package updates are limited to `sealed`. Submission updates are limited to `state` and `version_no`, with a trigger enforcing transitions. Ticket renewal updates only `expires_at`. Restrict physical removal to narrowly granted maintenance routines. Reserve DDL and the migration ledger for the owner.
- Run `pages db migrate` while the application is stopped and `pages db verify` before startup. An exclusive advisory lock serializes migrations. Record ordered migration numbers, SQL checksums, operation IDs, timestamps and a catalog fingerprint. Verify schema, extension, constraints, triggers, indexes, role privileges and installation invariants. Startup refuses incompatible, partial or drifted schemas. The service reports unavailable on database failure and refuses new asset reads.
- Back up the database and protected key material separately before changes. Use encrypted backups with tested retention and restore them into an isolated instance. Verify each page head, manifest hash, sample file bytes, permissions, link status and history. Revoke restored sessions, OAuth grants, personal API tokens and links and clear transient authorization requests and tickets before reopening. Roll back a failed migration with the matching database snapshot and binary.
- Monitor activation conflicts, directory freshness and failures, token denials, pool wait, lock time, storage growth, index maintenance, search latency and upload expiry. Keep raw bytes out of telemetry. Use bounded cleanup for expired flows, tickets and uploads. Permanent removal requires separately enabled, Owner-confirmed Empty Trash. Blob collection preserves every digest referenced by a retained package.

## Verification scope

The [PostgreSQL integration suite](../tests/postgres.rs) runs the [rollback-only checks](checks.sql) against fresh PostgreSQL clusters. On 15 December 2026 the versioned schema passed 41 expected failures as `pages_owner` and 39 as `pages_runtime` on PostgreSQL 16.16. The two extra cases check installation mode. These tests exercise identity, scope and ownership constraints, private defaults, Microsoft timing and configuration bounds, immutable packages, version numbering, activation targets, link and ticket eligibility, indexing and operation identity.

The SQL exercise can also run in a new disposable database owned by `pages_owner` after provisioning the [cluster roles](../docs/operators/roles.sql). Use a protected connection profile pointing only at that database.

```sh
psql -X -v ON_ERROR_STOP=1 -U pages_owner -d pages_scratch -f design/schema.sql -f design/checks.sql
```

The [two-process tests](../tests/instances.rs) save versions on separate workers, compete to activate two versions against the same head and verify exactly one succeeds. After switching back to the original version, a stale activation still conflicts. The original operation receipt replays without another switch. The PostgreSQL tests also block two real writes behind a locked head and verify one activation, receipt and audit event. A lost commit reply test verifies durable results before retry. Outage, worker loss and isolated restore are covered in the [operator guide](../docs/operators/postgres.md).

The [library tests](../tests/library.rs) verify title conflicts, active content after rollback and exclusion of inactive and discarded text. [Plan tests](../tests/library_plans.rs) use 50,000 active pages with sparse and overlapping permissions. The [performance and recovery report](../docs/reference/performance.md) distinguishes the current workload from earlier release timings. In an earlier 50,000-title feasibility exercise, selective prefix, multiword and substring queries used their intended indexes. A fuzzy query used a sequential scan immediately after bulk insertion and switched to the trigram index after flushing pending GIN entries and running `ANALYZE`. Recheck plans with real data and concurrent writes before deployment.
