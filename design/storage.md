# PostgreSQL and search

[Pages design](../DESIGN.md) · [Reference schema](schema.sql) · [Constraint examples](checks.sql) · [Local precedents](reuse.md)

Use one dedicated PostgreSQL 16+ database for each installation. The reference SQL exercises the core relational design. Apply the [production schema details](interfaces.md#production-schema-details) in the initial application migrations, including transfer, editor and retention constraints. The [application migrations](../migrations/) define the service schema and the runtime role’s privileges. Run the reference SQL only in a disposable empty database.

## Data model

| Tables | Purpose and invariant |
| --- | --- |
| `site` | Installation mode, review flags, anonymous sharing and API token switches, tenant configuration and change counters. Store key references in protected deployment configuration. |
| `principals`, `users`, `groups`, `local_members` | UUID identity, administrative disable, local authentication and membership. Typed foreign keys keep people and groups distinct. Only a local group accepts manual members. |
| `entra_users`, `entra_groups`, `entra_members`, `oidc_flows` | Unique tenant/object identities, admission, account block, directory generation and source-specific group observations, sign-in membership expiry and Graph refresh scheduling. Both sides of membership must share a tenant. Short-lived, one-use login state. |
| `oauth_clients` | Client ID, label, callback, allowed scopes, enabled state and a secret digest for confidential clients. Seed the public `pages-cli` client. |
| `oauth_requests` | Expiring authorization request with selected client, callback, resource, scopes, browser binding and PKCE challenge. Approval adds a one-time code digest, consenting account and security version, and projects. Redemption clears state and records the issued grant. Keep the spent code digest until the grant expires. The partial index counts unfinished flows per verified initiating user, with a separate queue for anonymous starts. Consent after a signed-in start must use the same account. |
| `oauth_tokens` | One current pair of access and refresh digests per OAuth credential. Separate access expiry and grant deadline. Preserve spent refresh digests for replay detection until expiry. |
| `credentials`, `credential_projects` | One user per session, OAuth grant or personal API token. Digests, security version, expiry and revocation. Agent scope is an explicit list of projects and a set of permitted operations. An empty project list grants nothing. |
| `projects`, `project_members` | Named owner. At most one personal root per person, created with the account. Only shared projects admit membership rows. |
| `items`, `item_grants`, `recent_items`, `trash_batches` | Unified folder and page names. Same-project folder parent, null for root. Listed sibling uniqueness includes the root. A page's `listed` flag must agree with the existence of a live revision at commit. Trash is a separate condition. Direct grants target either kind. Independent deletion batches preserve earlier trash. |
| `page_heads`, `packages`, `package_files`, `blobs` | A page has one nullable live pointer. Page-local sealed manifests require `index.html` at commit. SHA-256 keys deduplicate exact bytes globally. Serve through an authorized manifest. |
| `submissions`, `publications`, `withdrawals` | An attempt references one sealed package in that page, expected base, optional restore source, policy version, credential and terminal decision. Only a published submission can receive a unique number. Only same-page publications can become a head, base or restore source. An owner can withdraw a package from serving without mutating it. |
| `share_links`, `link_recipients`, `view_tickets` | Null snapshot number means live and requires v1. A numbered target must be a publication on this page. Restricted links have eligible recipients and require a session. Tickets bind one publication or draft to one short-lived access path. |
| `page_text` | Optional extracted text. A deferred foreign key ties the indexed document to the exact live revision at commit. |
| `uploads`, `upload_chunks`, `receipts`, `audit_events` | Temporary byte transport, user-bound retry results retaining the originating credential with typed project, item and submission references, and durable attributed audit events. A receipt stores only a safe result. A link or credential secret is never returned by replay. |

User, project, item and grant IDs are UUIDs. OAuth client IDs are text. Page numbers are positive per-page integers. Store timestamps as `timestamptz` and use the database clock for expiry decisions. Keep content out of JSON records. Use typed relational fields for every access, version and identity check. Use JSON for bounded temporary manifests, structured receipts and allowlisted event details.

**Application invariants.** Create the user or group subtype with its principal. Create the head with a page, verify title normalization and reject cycles before a move. Ensure every pending item has an authorized path to a reviewer. Validate permitted scopes, account enablement, the latest live revision, a nonempty restricted audience and all ticket bindings. The foreign keys alone cannot evaluate permissions or guarantee these cross-row workflow rules.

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
2. Use consistent ordering. Take an operation-specific transaction advisory lock for the authenticated user and operation UUID on retryable writes. Take `site` for share, then relevant user and credential rows, projects, items and heads in UUID order, then submissions and upload handles. In writes, use shared locks for the rows used to authorize the mutation. Ordinary asset reads authorize live in one statement snapshot and, on a bounded digest-cache miss, fetch immutable SHA-256-verified bytes by primary key. Reserve exclusive site locks for bootstrap, enabling multiple users, global policy, group configuration and directory mappings. Serialize credential revocation, disable and directory refresh on the affected user, then the affected credentials or Entra row. Recheck the reviewer and author where both apply. Lock relevant groups when changing or relying on membership. Project grants, links, tree changes and first publication take the project row for update to serialize subtree confirmations. Ordinary page updates share the project lock and lock the head for update. Determine the lock mode before acquisition. Avoid upgrades. Rate-limit retries on deadlock and serialization failure.
3. Reauthorize before returning any saved receipt. For a known `(user_id, operation_id)` compare the normalized request digest including action, target, expected revision, options and immutable package digest or upload ID. An exact retry returns the original result. Reusing a key with different input is a conflict. Check before validating a now-stale base or looking up expired, consumed upload bytes. Authorize the current caller against typed project, item and submission targets and the original action. A replacement token for the same person needs current project and operation authority. Never turn an upload receipt into transferable access to staged data. Retain publication receipts for the lifetime of the page.
4. Persist each successful mutation, audit event and safe receipt in one transaction. Include the authenticated user, credential ID, operation ID, target, policy version, decision, old and new revision or role and action time. Log denials separately with sanitized reasons. Never log cookies, raw callbacks, package text, link secrets, ticket URLs or database passwords.
5. If the connection drops during COMMIT, report an unknown outcome. Look up the original operation on the writable endpoint. If absent, repeat only the same idempotent request with its original key and credentials. An advisory lock prevents concurrent duplicates. Never synthesize a second operation after uncertainty.

### Write paths

| Operation | Checks under lock and committed changes |
| --- | --- |
| Submit | Check current role, scope, policy and destination. For a create, allocate an unlisted page with a null head. Private proposals reserve no public name. For an update, compare the expected base including null. Recheck upload ownership, expiry and manifest. Reference verified blobs prepared at seal time, create and seal a package or reuse the same page's verified sealed package. Record the submission and consume the upload. If gated, stop before creating a publication. |
| Publish | Recheck the exact pending submission and expected versions for a human decision. For a direct submission, use the already authorized package in the same transaction. Compare the locked head with the base using `IS NOT DISTINCT FROM`. Mark published, append `coalesce(live_no, 0) + 1`, advance the head, mark the item listed, update its timestamp and version, remove or replace old indexed text and supersede competing pending drafts against that base. |
| Reject | Change just one pending submission to rejected. Record reviewer, timestamp and note. Retain its immutable package for comparison. Never advance the live pointer. |
| Withdraw | Require the owner and a fresh impact preview. Lock project and page, insert the package withdrawal, revoke affected link and ticket access and remove current text when affected. Retain publication numbers. Suppress reads through every affected reference. |
| Move or rename | Lock the project, validate source and destination, check the proposed normalized sibling name, walk destination ancestors and reject self or descendant moves. Authorize every affected node, check the confirmation and bump tree and item versions. Refresh derived permissions by query. |
| Transfer | Lock the two projects in UUID order and require one current Owner of both. Finalize the [preview and transfer rules](../PLAN.md#moving-across-projects) atomically, including reauthorization of receipts and revocation of stale access. |
| Trash and recover | Select active descendants recursively under the project lock. Mark one batch, revoke links and remove body index rows in the same transaction. Recovery validates an active parent, conflicts and audience. Clear only the selected batch, retain revoked links, reindex current publications if enabled. |
| Empty Trash | Require enabled policy and owner reauthentication. Perform the [permanent removal transaction](interfaces.md#production-schema-details) against exactly the confirmed batches and preserve retry tombstones. |
| Access changes | Advance the appropriate site, project, user or group version with the change. Update directory observations as a complete generation. Recheck expiry at use even if a version is unchanged. Invalidate outstanding confirmations on grant, link, destination or policy changes. Recheck the acting user's effective membership. |

Use optimistic preconditions for review and move confirmation. Compare the selected item versions and project tree, project access version for grants and links plus current policy under lock. Advance project access version on every local grant or link change. A changed version forces a fresh preview. Show audiences as grants to named people, groups and links whose membership and expiry are evaluated at use. Refreshing an individual's directory evidence need not invalidate unrelated reviews. Never accept client-supplied authorization. Recompute the acting user's rights on every decision. Use short transactions and bounded lock waits.

## Navigation and caching

**Decision.** Make PostgreSQL authoritative for each protected request. Keep the shell responsive with local interaction state, small batched reads, scoped indexes, pooled connections and prepared queries. Start without an in-memory permission snapshot, shared result cache or Redis. This lets a committed revocation take effect on the next read, including on another instance. A database outage makes protected content unavailable. Already delivered bytes cannot be recalled.

### Check access with the data

Pages must already fetch the selected folder, search hits, revision or file. Project membership is only one access input. Direct shares, ancestor paths, live heads, links, ticket expiry and withdrawal change what each reader may receive. A copy of the entire authorization graph would still need invalidation and frequent joins to fresh content. That coordination cost has little benefit for the expected workload.

| Interaction | What stays local | What must be read or checked |
| --- | --- | --- |
| Hover, pin, focus, show an open panel, expand an already displayed path | Current shell state, scroll, previous selection and running frame. No request per gesture. | Revalidate when fetching new data or returning to an inactive tab. Clear protected state after an access failure. |
| Open folder or expand an unloaded branch | Deduplicate concurrent requests by actor, scope, folder and cursor. Show immediate selection and loading feedback. | One bounded response with authorized breadcrumbs, child rows, action flags and next cursor. One set-based query or a small fixed number independent of child count. |
| Back and Forward | Keep route, scroll and selected ID. | Refresh authorization and listing together before showing protected rows again. Never use a cached permission boolean. |
| Search | Debounce, cancel superseded requests and suppress late results. | One scoped query per settled input, ranked and paginated. No per-result role or path lookup. |
| Open a page | Keep the shell mounted. Load viewer metadata and ticket together. | Bind one immutable publication. Fetch assets in parallel within browser and service limits. Recheck the ticket and access on every request. |
| Repeated calculations | Reuse actor facts and ancestor resolution inside one operation or transaction. Cache immutable hashed UI assets and parsed schemas. | Do not reuse an authorization result across operations. Directory refresh is independent of clicks. Enforce deadlines during each check. |

**Query shape.** Resolve an indexed session or token and eligible principals once. Walk the selected folder's ancestors once to determine inherited rights. Seek children using `(project_id, parent_id, kind, title_key, id)` and fetch `limit + 1`. Join explicit child grants, published head and withdrawal status as sets. Keep byte arrays, manifests, full history, total descendant counts and hidden paths out of the response. Limit the first listing to 50 rows. Reuse the same result for main pane and sidebar. A full project tree should never be a startup prerequisite.

### Navigation experiment

On 15 December 2026 a disposable PostgreSQL 16.16 cluster held 50,000 published pages in 500 folders below one shared root. A signed-in fixture user received Viewer through a local group grant on that root. A single prepared statement joined local session, user status, group membership, ancestor and project roles, children, heads and withdrawal checks. It returned a two-segment path and 51 rows including the pagination sentinel. Three warm runs gave the following client-observed query times.

| Load | Measured requests per run | Median | 95th percentile |
| --- | ---: | ---: | ---: |
| One local connection | 500 | 0.93–0.95 ms | 1.03–1.04 ms |
| Eight concurrent connections | 800 total | 1.04–1.06 ms | 1.36–1.43 ms |

A separate connection lost access on its first query after membership removal committed and regained access on the first query after regrant. These tests used a local Unix socket, small shared sample bytes, warm data and a synthetic Node client. They excluded HTTP, browser layout, WAN latency, production authentication, large tenant and grant sets and the full action projection. The measurements support the initial design. They are not a production response-time guarantee.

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

**Visibility in the query.** Derive eligible user and group IDs and full-project roles. For item-only recipients start a recursive shared subtree at each eligible grant, expanding active children with `UNION` to deduplicate overlapping shares. For selective terms an ancestor check from candidate items can avoid expanding large trees. Intersect eligible IDs with the requested scope and active matches in the same query. Require a folder or a page with `live_no IS NOT NULL`. Require all ancestors active. Exclude pages whose live package is withdrawn. A link is never an input to this query.

Apply authorization **before** scoring, limiting, counting, suggestions, snippets and breadcrumbs. Return each item once. Sort by tier, descending score, normalized title and UUID. Sign an opaque keyset cursor bound to the user, credential scope, normalized query, filters and last sort tuple. Recheck visibility on every request. A changed access version may restart pagination. Build breadcrumbs and snippets only for the selected page of results. Recheck authorization independently on open.

**Optional body index.** At publication parse HTML with an inert parser. Collect text nodes and useful headings from package HTML. Ignore scripts, styles, templates, hidden elements, code assets, JSON, binary files and external resources. Never execute JavaScript or fetch remote data. Cap extracted UTF-8 text at 256 KiB. Explain that script-generated content and CSS-dependent visibility are outside this approximation. Generate this projection only when enabled. Precompute the text outside the critical section, verify its package digest, then replace it atomically on publication. A background rebuild must check the locked live pointer before writing. Join on both page and live number. Remove on trash, replace on restore or republish and clear when disabled. Escape excerpts and apply highlighting in the shell. No drafts, old revisions, audience data or public-only discovery.

### Storage and delivery costs

- Reserve upload capacity by locking the user for update, summing unconsumed and unexpired `uploads.total_bytes` for that person and checking the new reservation before insertion. All of a user's credentials count together. Recheck actual size, retained project usage and the credential on consumption. Serialize retained quota charges per project when quotas are enabled. Charge logical bytes so shared hashes cannot leak another project's files.
- Stage bytes and manifests in [unlogged PostgreSQL tables](https://www.postgresql.org/docs/16/sql-createtable.html) to avoid writing temporary bytes into the write-ahead log. A crash or failover can lose an in-progress upload. Restart that upload if its handle disappears, after checking the durable submission receipt. Never keep the only copy of committed content there. Exclude staging data from logical backups.
- Keep immutable blobs in PostgreSQL initially for one atomic backup and restore boundary. Hash and insert verified blobs in digest order during sealing before taking long-lived project locks. Small inline submissions use the same preparation internally. Content remains inaccessible until a sealed manifest and publication or authorized preview exist. A failed submission can leave unreferenced bytes. Account for them in disk budgets. Coordinate the [retention workflow](../PLAN.md#empty-trash) with in-flight submissions and reclaim only unreferenced bytes after a staging grace period. Measure write volume, repeated hashing, index overhead, asset latency and restore duration. If packages outgrow this approach, evaluate digest-keyed object storage with verified writes before manifest commit, retention for referenced bytes, orphan cleanup and tested coordinated restores.
- Authorize asset reads before fetching bytes. Use one bounded query with indexed ticket, credential and link lookups and an ancestor walk. Keep request activity updates off the per-asset path. Coalesce `last_used_at` writes, for example at most once per minute per credential. Benchmark a 50-file view before introducing a permission cache. Any cached decision would have to account for ancestor grants, user and project changes, draft decisions, expiry and link revocation on every request.

## Provisioning and operations

- Provision a dedicated UTF-8 PostgreSQL 16+ database, a trusted `pages` schema and the `pg_trgm` extension in that schema. Use a non-superuser migration owner, separate least-privileged runtime account, protected `DATABASE_URL`, verified TLS for network access, a bounded SQLx pool and finite connection, lock, statement and idle transaction timeouts. Restrict schema creation and the search path. Separate test credentials and database names completely.
- Give the runtime schema usage and specific table permissions. Allow insert and select only on blobs, package files, publications, withdrawals, receipts and audit. Permit package updates only on `sealed`. Allow submission updates only on `state, decided_by, decided_at, decision_note`. Allow ticket renewal to update only `expires_at`, never a target or access binding. Restrict cleanup deletion to disposable transport state, expired login and view records and derived indexes. Keep permanent-removal authority in the narrowly granted routine, outside normal content privileges. Grant required identity/sequence usage. Reserve DDL and the migration ledger for the owner.
- Proposed operator commands are `pages db migrate` on a stopped installation and `pages db verify` before startup. Serialize migrations with an exclusive advisory lock. Record ordered version, SQL checksum, operation ID and time. Verify supported version, checksums, required extension, constraints, triggers, indexes and role privileges. Refuse old, newer, partial or drifted schemas. No startup auto-migration. Report readiness false on database failure and fail closed for assets too.
- Back up the database and protected key material separately before changes. Use encrypted backups with tested retention and restore them into an isolated instance. Verify each page head, manifest hash, sample file bytes, permissions, link status and history. Revoke restored sessions, OAuth grants, personal API tokens and links and clear transient authorization requests and tickets before reopening. Roll back a failed migration with the matching database snapshot and binary.
- Monitor queue age, rejected and stale reviews, directory freshness and failures, token denials, pool wait, lock time, storage growth, index maintenance, search latency and upload expiry. Keep raw bytes out of telemetry. Use a periodic bounded cleanup for expired flows, tickets and uploads. No automatic content purge. The separately enabled, owner-confirmed purge must retain blobs referenced by another package, including rejected submissions and snapshot history.

## Verification scope

On 15 December 2026 the reference SQL loaded into an isolated PostgreSQL 16.16 instance. [The rollback-only checks](checks.sql) exercised a gated publication and 35 expected failures. These covered single-user configuration, Microsoft switch combinations, timing bounds, flow limits, scheduling, membership, duplicate visible names, tenant binding, page parents, hashes, package sealing, agent decisions, unpublished link targets, restricted tickets and receipt identity after token rotation. To repeat the design checks, run [schema.sql](schema.sql) once in a fresh scratch database, then run [checks.sql](checks.sql) with errors treated as fatal.

A separate two-connection SQL exercise locked the same page head, recorded one publication and checked that the second connection saw the new revision and updated zero pending rows. A temporary role limited to the review path could not change the submitted package ID, delete a manifest file, rewrite a blob, edit an audit event or delete a publication. These were database experiments. End-to-end review, deployment privileges, HTTP authentication and directory integration still need application tests.

On 50,000 synthetic titles, selective prefix, multiword and substring queries used the intended indexes without forcing planner settings. A fuzzy query initially chose a sequential scan after bulk insertion. It used the trigram index after flushing pending GIN entries and running `ANALYZE`. Retest with real title distributions, large shared subtrees, tiny grants, actual authorization joins, prepared statements and concurrent writes. This is an index feasibility check, with no latency guarantee.

Before deployment test two concurrent approvals, update against restore, move against share, membership expiry during review, uncertain commit and exact retry, a database outage during asset delivery, and backup restoration. Include multi-recipient searches where only one result is authorized, overlapping grants, punctuation, non-ASCII case folding, draft-only names, stale body rows and identical titles in different folders.
