# Library HTTP reference

All routes below use `/api/v1`. IDs are UUID strings. A missing or inaccessible item returns 404. A visible item with insufficient authority returns 403. Send a fresh `operation_id` on each business write. Retry with the original ID and original fields if the result is uncertain. A preview uses its own short-lived confirmation. Never reuse a preview after changing the destination or title.

## Browse

List results have `items` and `next_cursor`. Send the latter as `cursor` with the same filters and credential. Null means the end. The optional `limit` is bounded to 1–100. Each request reevaluates permissions. Concurrent moves and renames can change result ordering.

| GET route | Query parameters and result |
| --- | --- |
| `/projects` | Visible project roots sorted with personal first |
| `/items` | `project_id` at root, `parent_id` inside a folder or `shared=true` for roots of direct shares. Also returns `folder`, `project` and `path` |
| `/pages/{page_id}` | One visible page |
| `/search` | `q`, `scope=library\|project\|folder`, corresponding `project_id` or `folder_id`, `kind=all\|folder\|page`, `include_text=false` |
| `/items/{item_id}/access` | Session. Effective `role` and `sources` with `kind`, `display_name`, `role` and `via`. Owner can specify `user_id` |
| `/recent` | Session. Recently opened accessible items |
| `/trash` | Owner session. Optional `project_id`. Rows include `batch_id`, root `id`, `title`, `project_id`, `kind`, `count`, `trashed_at`, `parent_id` |

A project has `id`, `kind` (personal or shared), `name`, `owner_id`, `role`, `access_version`, `tree_version` and `allowed_actions`. An item has `id`, `kind` (folder or page), `title`, `version`, `changed_at`, `project_id`, `parent_id`, `live_no`, `role`, `allowed_actions` and `path`. Unavailable IDs and revision numbers are null. The path includes only visible ancestors in root-first order. Each segment contains `id`, `title` and `kind` (project or folder). The listing path includes the selected folder. Roles are lowercase. A page link never adds an item to the library.

Search favors exact, prefix, all words, substring and similar title matches, then indexed live page text if enabled and requested. Search rows add `match_reason` and a nullable plain text `excerpt` for body matches. Always render the excerpt as text. Only active published and authorized content is searched.

The server folds Unicode case and normalizes to NFC before matching. Excerpts use the original text and stop at 320 characters. A browser session with Contributor or higher access can still request a known page address after its current package is withdrawn. In that case `GET /pages/{page_id}` returns `live_withdrawn=true` and the last `live_no` for recovery. Earlier unaffected revisions remain available in History. There is no current view. Viewer and agent requests return 404. The withdrawn head disappears from browsing, Recent and search for everyone.

## Organize

| Route | Input in addition to operation ID |
| --- | --- |
| `POST /folders` | `title`, `project_id`, optional `parent_id`. A direct folder share can identify the destination by parent alone. Requires Manager and the organize scope for agents. |
| `PATCH /items/{item_id}` | `title`, `expected_version`. Manager on both item and container. |
| `POST /items/{item_id}/move-preview` and `/move` | `expected_version`, destination `project_id` and optional `parent_id`. Use null for project root. |
| `POST /items/{item_id}/trash-preview` and `/trash` | `expected_version` |
| `POST /trash/{batch_id}/restore-preview` and `/restore` | Optional new `title` and destination `parent_id`. Use null for project root. |
| `POST /trash/empty-preview` and `/trash/empty` | `project_id`. Requires administrator enablement and sign-in within five minutes. |

Except for folder creation, these actions require a session. A preview omits the operation ID. Show its `title`, `count`, `history_count`, `draft_count`, `link_count`, `grant_count`, logical `bytes`, `transfer`, `audience_changed`, `before` and `after` grants and affected `items`. Commit with the same request plus `confirmation` from the preview and a new operation ID. If the preview expires or becomes stale, refresh it before proceeding.

Only the owner may change an audience, send a subtree to Trash or recover it. A transfer requires ownership of both projects. It preserves published history, drops direct grants and revokes links. Resolve open drafts, active uploads and independent trash batches in that subtree first. Restoring a trash batch preserves earlier independent deletions. Old sharing links stay revoked. Emptying Trash permanently removes all active batches in that project. Reclaiming unreferenced blob storage happens separately. Copies already downloaded and backups may survive.

For a move, inherited access comparisons omit disabled principals. Transfers count all retained package bytes in the destination quota. Trash clears text projections and indexing errors atomically. Restored titles return immediately. A background worker rebuilds body text outside the tree mutation, checking the live revision again before writing it.

The Owner can also trash a never-published page with at least one rejected submission and no working or pending proposals. The browser review exposes `can_trash` and `expected_version`. The same confirmation flow applies. Restoring this record leaves it unlisted and reserves no title.

## Local query measurements

Run `cargo test --locked --test library_plans -- --nocapture` with the PostgreSQL test fixture configured. It creates 50,000 published pages in 500 branches below a shared root and 1,001 overlapping group memberships. Inaccessible siblings match the selective prefix and the body query. The test runs `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)` and checks that the selective queries use `item_title_prefix` and the `published_words` GIN index. Only the authorized page contributes an excerpt. Removing the memberships makes both queries return zero rows.

On 15 December 2026, PostgreSQL 16.16 on a local AMD EPYC 7543P development host gave these times. Each row represents 20 sequential requests through the Rust library handler and transaction, with zero errors. Values exclude HTTP, authentication middleware, browser rendering and network time.

| Request | p50 | p95 |
| --- | ---: | ---: |
| Selective title prefix `qu` | 8.9 ms | 11.6 ms |
| Body search `zirconium` | 9.8 ms | 11.7 ms |
| Broad title prefix `re`, first 50 of 49,999 | 205.8 ms | 213.2 ms |
| First 50 child folders | 35.7 ms | 44.7 ms |
| Selective title prefix after access loss | 5.9 ms | 6.1 ms |
| Body search after access loss | 6.8 ms | 7.0 ms |

See the [HTTP and browser workload](performance.md) for response times with authentication, parallel reads, reviews, publication and asset delivery.
