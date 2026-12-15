# Library HTTP reference

All routes below use `/api/v1`. IDs are UUID strings. A missing or inaccessible item returns 404. A visible item with insufficient authority returns 403. Send a fresh UUID `operation_id` on each business write. Retry with the original ID and original fields if the result is uncertain. Session writes and preview requests need the session's `X-CSRF-Token` header.

## Browse

List results have `items` and `next_cursor`. Send the latter as `cursor` with the same filters and credential. Null means the end. The optional `limit` defaults to 50 and is bounded to 1–100. Each request reevaluates permissions. Concurrent moves and renames can change ordering. The first four routes accept a browser session or an agent with `browse` in the relevant projects.

| GET route | Query parameters and result |
| --- | --- |
| `/projects` | Visible project roots, personal first. |
| `/items` | `project_id` at root, `parent_id` inside a folder or `shared=true` for roots of direct shares. Also returns `folder`, `project` and `path`. |
| `/pages/{page_id}` | One visible page, including its active version number and activation counter. |
| `/search` | `q`, `scope=library\|project\|folder`, corresponding `project_id` or `folder_id`, `kind=all\|folder\|page`, `include_text=false`. |
| `/items/{item_id}/access` | Session. Effective `role` and `sources` with `kind`, `display_name`, `role` and `via`. An Owner can specify `user_id`. |
| `/recent` | Session. Recently opened accessible items. |
| `/trash` | Owner session. Optional `project_id`. Rows include `batch_id`, root `id`, `title`, `project_id`, `kind`, `count`, `trashed_at`, `parent_id`. |

A project has `id`, `kind` (personal or shared), `name`, `owner_id`, `role`, `access_version`, `tree_version` and `allowed_actions`. Use `role` and `allowed_actions` for the current caller. A shared project's `owner_id` names one custodian. Other Owners have identical rights. See [membership and grants](sharing.md#projects-and-grants) for the complete Owner list.

An item has `id`, `kind` (folder or page), `title`, `version`, `changed_at`, `project_id`, `parent_id`, `active_version`, `role`, `allowed_actions` and `path`. Unavailable IDs and version numbers are null. The path includes visible ancestors in root-first order. Each segment contains `id`, `title` and `kind` (project or folder). The listing path includes the selected folder. Roles are `viewer`, `editor` and `owner`. Opening a view-only link never adds a library grant.

## Versions and visibility

A new page appears in the library after its first activation. Further saves create inactive versions. Readers continue seeing the active version until another activation. Editors and Owners can find inactive versions in **Drafts** and inspect earlier versions in history.

| Number | Meaning |
| --- | --- |
| Item `version` | Optimistic concurrency value for organizing a page or folder. Send it as `expected_version`. |
| `active_version` | Active content version. It can decrease when a person reactivates an older version. It is null on a saved version if the page has never been active. |
| `activation_no` | Monotonically increasing count of successful activations. Before the first activation it is zero. Read it from page detail or version data. Collection rows omit it. |

| Route | Who can use it and what it returns |
| --- | --- |
| `GET /drafts` | Editor or Owner session. Defaults to the caller's working drafts and accessible inactive versions. Filter by `project_id`, `page_id` or `status` (`working`, `saved`, `all`, or `discarded` for Owners inspecting discarded numbered versions). |
| `GET /submissions/{submission_id}/version` | Editor or Owner session. Inspect the numbered version, changed files, audience, warnings and available actions. |
| `GET /editor/drafts/{submission_id}` | The author with current edit rights can open their private working draft in a session. |
| `GET /pages/{page_id}/versions` | Editors and Owners, with `source` for agents. Lists numbered versions newest first. `version_no` is the content version number. Status is `saved`, `active` or `previous`. Check `withdrawn` separately. |
| `GET /pages/{page_id}/files?version_no=3` | Same source permission. Retrieve a version's manifest or add `path` to read an available file. |
| `GET /pages/{page_id}/activations` | Editor or Owner session. Returns activation events newest first. Each event records its own `activation_no`, the chosen `version_no`, actor, credential and time. |
| `POST /pages/{page_id}/activations` | Send `version_no`, `expected_activation` and `operation_id`. Editors and Owners can activate an available version. [Additional limits apply to agents](sharing.md#agent-activation-policy). |
| `POST /submissions/{submission_id}/discard` | The author with current edit rights or an Owner can discard a never-activated numbered version in a browser. The number stays reserved. |

For example, switching from v1 to v3 and back to v1 gives three activations. The next activation must use `expected_activation: 3`. Stale counters and attempts to activate the current version return HTTP 409 `activation_conflict`. Refresh the page state and inspect the change before trying again. See [preview and activation](../guide/versions.md) and the [viewer reference](viewer.md).

## Search and withdrawal

Search favors exact, prefix, all words, substring and similar title matches, then indexed active page text if enabled and requested. Search rows add `match_reason` and a nullable plain text `excerpt` for body matches. Render excerpts as text. Only authorized, listed content is searched. The server folds Unicode case and normalizes to NFC before matching. Excerpts use the original text and stop at 320 characters.

A browser session with Editor or Owner access can request a known page address after its active package is withdrawn. In that case `GET /pages/{page_id}` returns `live_withdrawn=true`, the last `active_version` and `activation_no` for recovery. There is no current view. Unaffected versions remain available and an Editor can activate a clean version. Viewer and agent requests for the withdrawn page metadata return 404. The page disappears from browsing, Recent and search for everyone while its active package is withdrawn. [Affected links](sharing.md#view-only-links) stay revoked.

## Organize

| Route | Input in addition to operation ID |
| --- | --- |
| `POST /folders` | `title`, `project_id`, optional `parent_id`. A direct folder share can identify the destination by parent alone. Requires Editor or Owner and the `organize` scope for agents. |
| `PATCH /items/{item_id}` | `title`, `expected_version`. Requires Editor or Owner on the item and its container. |
| `POST /items/{item_id}/move-preview` and `/move` | `expected_version`, destination `project_id` and optional `parent_id`. Use null for project root. A destination folder can be identified by parent alone. |
| `POST /items/{item_id}/trash-preview` and `/trash` | `expected_version`. Owner only. |
| `POST /trash/{batch_id}/restore-preview` and `/restore` | Optional new `title` and destination `parent_id`. Use null for project root. Owner only. |
| `POST /trash/empty-preview` and `/trash/empty` | `project_id`. Requires an Owner, administrator enablement and sign-in within five minutes. |

Except for folder creation, these actions require a session. A preview omits the operation ID. Show its `title`, `count`, `history_count`, `draft_count`, `link_count`, `grant_count`, logical `bytes`, `transfer`, `audience_changed`, `before` and `after` grants and affected `items`. Editors receive limited audience details. Commit with the same request plus `confirmation` from the preview and a fresh operation ID. Confirmation lasts five minutes in that session. Refresh the preview if it becomes stale or the title or destination changes.

- **Within a project**, an Editor needs edit authority on the item and both containers. Direct grants, links, explicit activation overrides and stable item IDs follow the subtree. Only an Owner can change inherited access or configured agent activation through a move. The audience comparison omits disabled principals. Preview fields `activation_before` and `activation_after` show the configured rule at the moved root before the team-wide restriction applies. A move that changes either inheritance rule requires an Owner even when the site currently blocks team activation.
- **Across projects**, the person moving the tree must own both projects. A transfer preserves versions and activation history, removes direct item grants, revokes links and clears all item policy overrides in the subtree. `reset_policies` counts overrides that return to `inherit`. Check the destination audience and activation policy. Resolve working drafts, inactive versions, active uploads and nested Trash batches first. All retained package bytes count toward the destination quota.
- **Trash** preserves versions and item grants, revokes links, removes view tickets and clears text projections and indexing errors. An Owner can also trash a page before its first activation if it has a saved or discarded numbered version. Use `can_trash` and `expected_version` from its version data. A private working draft alone never exposes a page to an Owner.
- **Restore** returns just the selected batch. Earlier independent deletions remain in Trash. Check the destination and inherited roles. Resolve any title conflict. Links stay revoked. A page awaiting first activation remains unlisted and reserves no title. Listed titles return to search immediately. A background worker checks the current active version before rebuilding body text.
- **Empty Trash** permanently removes all active batches in that project. Reclaiming unreferenced blob storage happens separately. Copies already downloaded and backups may survive.

## Storage usage

`GET /account/usage` returns the signed-in person's unsuspended owned projects with their IDs, names and logical package bytes, plus the caller's outstanding upload count and reserved bytes. In single-user mode both the report and Empty Trash are limited to the owner's personal project. The database checks the installation mode when preparing and when consuming a purge confirmation.

## Local query measurements

Run `cargo test --locked --test library_plans -- --nocapture` with the PostgreSQL test fixture configured. It creates 50,000 pages with active versions in 500 branches below a shared root and 1,001 overlapping group memberships. Inaccessible siblings match the selective prefix and the body query. The test runs `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)` and checks that the selective queries use `item_title_prefix` and the `published_words` GIN index. Only the authorized page contributes an excerpt. Removing the memberships makes both queries return zero rows.

On 15 December 2026, PostgreSQL 16.16 on a local AMD EPYC 7543P development host gave these times. Each row represents 20 sequential requests through the Rust library handler and transaction, with zero errors. Values exclude HTTP, authentication middleware, browser rendering and network time.

| Request | p50 | p95 |
| --- | ---: | ---: |
| Selective title prefix `qu` | 8.9 ms | 11.6 ms |
| Body search `zirconium` | 9.8 ms | 11.7 ms |
| Broad title prefix `re`, first 50 of 49,999 | 205.8 ms | 213.2 ms |
| First 50 child folders | 35.7 ms | 44.7 ms |
| Selective title prefix after access loss | 5.9 ms | 6.1 ms |
| Body search after access loss | 6.8 ms | 7.0 ms |

See the [HTTP and browser workload](performance.md) for response times with authentication, parallel reads, version saves, activation and asset delivery.
