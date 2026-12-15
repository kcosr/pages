# Pages for agents

The CLI, REST and MCP use the same project permissions, publication policy and operation receipts. Start with [Authorize an app](../guide/oauth.md) or the [publishing walkthrough](../guide/publishing.md). Human decisions, sharing, destructive actions and administration stay in the browser. See [error codes and recovery](errors.md) if an operation fails or loses its response.

## Connect

### Sign in with the CLI

Set the management origin with no path or trailing slash. Use HTTPS outside local development. The pre-registered **Pages CLI** client opens your browser. Check the site and account, select the projects and approve the requested permissions.

```sh
export PAGES_URL=https://pages.example.org
pages login
pages projects --json
```

The default `browse,submit` permissions let an agent find a destination and submit a draft. Request other permissions explicitly. For example, `pages login --scope browse,submit,publish` also requests immediate publication where policy allows. Repeat `--scope` or separate names with commas. Include each scope once. Use only what the task needs. See the [scope table](../operators/oauth.md#choose-scopes).

The CLI prints the authorization URL to stderr. Use `--no-browser` to open it yourself on the machine running the CLI. Leave that command running and finish within five minutes. The browser must reach the temporary callback on `127.0.0.1`. Keep authorization links and credentials out of chats, logs and packages.

A new `pages login` requests revocation of the previous grant after you approve the new one. Finish active uploads before changing accounts or permissions. Run `pages logout` to revoke the current CLI grant and clear the saved login for this origin. Logout leaves pending submissions available for review. If the site is unreachable, retry logout when it recovers. The [Disconnect app action](../operators/oauth.md#revoke-and-recover) also blocks publication of pending submissions from that connection. Signing out of the web UI ends the browser session separately.

### CLI settings

```toml
url = "https://pages.example.org"
project = "b1486c6f-4175-472c-9874-d504dc6d7356"
```

Pass this TOML file with `--profile` or `PAGES_PROFILE`. The origin comes from `--url`, then `PAGES_URL`, then the profile. Change the example project UUID or omit it to default to **My pages**. An explicit project must still be in the authorized selection.

Login credentials are stored per origin in `$XDG_STATE_HOME/pages/oauth` or `$HOME/.local/state/pages/oauth`. Keep this directory private. The CLI stores its credentials in a private file named by the origin’s SHA-256 digest. It refreshes the access token on the next command when 30 seconds or less remain. An interrupted refresh can require a new login. Use `--json` to print one result on stdout and send progress and diagnostics to stderr. For example, `pages login --json` can return `{"logged_in":true,"origin":"https://pages.example.org","scope":"browse submit"}`.

**Personal API tokens** are off by default. If your administrator allows them, [issue a scoped API token](../guide/accounts.md). Select a private file with `--token-file`, `PAGES_TOKEN_FILE` or the profile's `token_file` setting. Use a regular file with mode 0600. The CLI can also receive `PAGES_TOKEN` from a secret store. Configure one source. An explicit API token takes precedence over saved OAuth credentials. Remove API token settings before using `login` or `logout`.

### Connect another client

Ask the administrator to [register the client](../operators/oauth.md). Use the management origin as the issuer. For REST request the full resource URL ending in `/api/v1`. For MCP request the resource ending in `/mcp`. Follow [discovery and authorization](../operators/oauth.md#authorize-a-client), then send the access token in the `Authorization` header on each request. Keep browser cookies out of agent requests.

## Operation map

Prefix every HTTP path below with `/api/v1`. Put IDs shown in braces in the URL. Send remaining GET fields as query parameters and other fields as UTF-8 JSON. MCP takes the complete argument object including path variables. Every POST requires a fresh UUID in `operation_id`. PUT identifies the chunk by upload ID and index. Use `pages contracts` for the installed operation inventory. The [reviewed catalog](../../tests/mcp-fixtures/agent-contracts.json) includes JSON Schemas, scopes, credential classes, role requirements and retry rules.

| CLI after `pages` | MCP tool | HTTP | Scope |
| --- | --- | --- | --- |
| `projects` | `list_projects` | `GET /projects` | browse |
| `list` | `list_items` | `GET /items` | browse |
| `search QUERY` | `search_pages` | `GET /search` | browse |
| `get --page ID` | `get_page` | `GET /pages/{page_id}` | browse |
| `history --page ID` | `list_revisions` | `GET /pages/{page_id}/revisions` | source |
| `files --page ID --revision N` | `read_page_files` | `GET /pages/{page_id}/files` | source |
| `folder create --name TITLE` | `create_folder` | `POST /folders` | organize |
| `publish PATH --name TITLE` | `create_page` | `POST /pages` | submit |
| `publish PATH --page ID --expected-revision N` | `update_page` | `POST /pages/{page_id}/submissions` | submit |
| `restore --page ID --revision N --expected-revision M` | `restore_revision` | `POST /pages/{page_id}/restores` | source and submit |
| `status --submission ID` | `get_submission` | `GET /submissions/{submission_id}` | submit |
| `receipt --operation ID` | `get_operation` | `GET /operations/{operation_id}` | submit or organize, plus current rights to the original action |
| Automatic upload reservation | `start_upload` | `POST /uploads` | submit |
| Automatic resume check | `get_upload` | `GET /uploads/{upload_id}` | submit |
| MCP or REST chunk transfer | `put_upload_chunk` | `PUT /uploads/{upload_id}/chunks/{index}` | submit |
| Automatic verification | `seal_upload` | `POST /uploads/{upload_id}/seal` | submit |

Browse requires Viewer access. Published source and submissions require Contributor. Creating folders and restoring revisions require Manager. Project selection and current access still apply even if a tool is visible. Authorization is checked again inside the transaction.

## Browse and publish

For all examples below, authorize `browse`, `submit`, `organize` and `source`. Folder creation requires Manager access. For example, sign in with `pages login --scope browse,submit,organize,source`.

```sh
pages projects --limit 20 --json
pages folder create --name "Field guides"
pages list --folder "/Field guides"
pages list --shared
pages search "exposure" --kind page --include-text
pages publish ./guide --name "Observation guide" --folder "/Field guides" --draft-only --json
```

Create the folder once. To target a project, add `--project ID`. An existing path like `/Field guides/Spring` requires browse permission on each segment. A direct folder grant can use `--parent ID` alone. `search --folder ID` takes a UUID. Use `--limit 1` through `--limit 100` and follow `next_cursor` with `--cursor` and the same filters. See [library queries](library.md).

After the draft is published, set `PAGE_ID` to the returned page UUID. When updating, supply the stable ID and live revision from `get`. Use `--expected-revision none`, or an explicit JSON null, only for a page that has never gone live. A restore submits the selected historical package under the current policy. Both forms support `--message` and `--draft-only`.

```sh
pages get --page "$PAGE_ID"
pages history --page "$PAGE_ID"
pages files --page "$PAGE_ID" --revision 1
pages files --page "$PAGE_ID" --revision 1 --path index.html --offset 0 --limit 4096
pages publish ./guide --page "$PAGE_ID" --expected-revision 1 --message "Revise exposure times"
pages restore --page "$PAGE_ID" --revision 1 --expected-revision 2 --draft-only
```

Run the final example only after revision 2 is live. Read `data_base64` and follow `next_offset` while pinning the same revision. Publication replaces the full package. Use [package rules](packages.md) for formats, hashing and the exact chunk sequence.

Single HTML files become `index.html`. Directories require that entry at the root. The CLI snapshots up to 256 regular files, 10 MiB each and 25 MiB total. It rejects symlinks, hidden entries, special files and common credential filenames. It prints the file inventory on stderr. Review the input directory before running the command. Inline submissions fit 49,152 decoded bytes. For larger submissions the CLI streams raw bytes to `PUT /api/v1/uploads/{upload_id}/bytes`. MCP clients send numbered chunks of up to 49,152 decoded bytes. Local file paths stay on the client.

## Use MCP directly

Pages accepts the [2025-11-25 Streamable HTTP profile](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports) on `POST /mcp`. Send these headers on each authenticated request. An initializing request can omit the protocol header.

```http
Authorization: Bearer <MCP access token>
Content-Type: application/json
Accept: application/json, text/event-stream
MCP-Protocol-Version: 2025-11-25
```

Use one JSON-RPC object per POST, at most 1 MiB. Supported request IDs are numbers or short strings. The deployment checks Host and any supplied Origin against configuration. Omit cookies and session IDs. Pages responds with JSON, accepts initialized notifications with HTTP 202 and rejects streaming GET with 405. It allocates no MCP session.

Send each line below as a separate request in order. The response to initialization must negotiate `2025-11-25`. The client can also send `ping`.

```json
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"example-client","version":"1"}}}
{"jsonrpc":"2.0","method":"notifications/initialized"}
{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}
{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"list_projects","arguments":{"limit":20}}}
```

Review the returned schemas and `readOnlyHint` for the current bearer. To submit a short page, replace the project ID and generate a unique operation ID before posting.

```json
{
  "jsonrpc": "2.0",
  "id": 4,
  "method": "tools/call",
  "params": {
    "name": "create_page",
    "arguments": {
      "operation_id": "b04ce364-3467-42fb-aa2c-cc84aa824341",
      "project_id": "b1486c6f-4175-472c-9874-d504dc6d7356",
      "title": "Observation log",
      "files": [{"path": "index.html", "text": "<h1>Orion</h1>"}],
      "draft_only": true
    }
  }
}
```

Check the JSON-RPC `error` first, then `result.isError`. Domain failures carry `result.structuredContent.error` with `code`, `message`, `status`, `retryable` and `request_id`. The status is the equivalent HTTP API status, even when MCP returns HTTP 200. Successful [tool results](https://modelcontextprotocol.io/specification/2025-11-25/server/tools) have a short human-readable message and the full object in `result.structuredContent`. Use this object for automation.

The [initialization lifecycle](https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle) distinguishes protocol negotiation from HTTP header validation. An invalid initialize version receives JSON-RPC error `-32602` with the supported version. An unsupported version in the HTTP header returns 400. All current tools are idempotent for identical arguments, including the same operation UUID where applicable. Update and restore carry `destructiveHint` because an authorized publication replaces the live package. All tools have `openWorldHint` set to false.

## Who reviews an agent's update?

By default an agent can publish an eligible new personal page immediately. An update returns a proposal. Give the person who requested the change its `review_url`. They can [compare, preview and publish](../guide/review.md) it themselves if they have Manager or Owner access to that page. A Contributor needs a Manager or Owner to decide. Enabling teams does not require a second person to approve every change.

The [agent publishing settings](../guide/accounts.md#decide-which-agent-submissions-need-review) apply to agent calls. In the browser, **Save draft** keeps the working copy private. **Request review** moves it to the human decision step once the author confirms. A solo owner can complete both steps.

An authorized agent can check the status of a submitted proposal under the same account using its submission ID. Agents cannot open private working copies, read proposed files, run draft previews, or publish or reject a pending proposal. The `source` permission covers published revisions. For feedback before submitting, provide the source files directly to the agent.

## Interpret outcomes and retry safely

- `published` records the revision that went live. Open `viewer_url`. Normal access checks apply.
- `pending` records a proposal. Give the human reviewer `review_url`. The existing `live_revision` stays available. A new unpublished page has no live revision.
- `draft_only: true` always requests review. Otherwise site policy, Manager access, `publish` and, for shared audiences, `publish_shared` govern immediate publication. An agent cannot approve or reject a proposal.
- `get_operation` returns the original authorized receipt. `get_submission` gives the current status, which may have changed since submission. A purged receipt can report `removed`.

| CLI exit | Meaning | Next step |
| --- | --- | --- |
| 0 | Completed, including pending review | Inspect the status |
| 2 | Usage or input problem | Check flags, schema and package |
| 3 | Authentication, permission or unavailable target | Check the account, resource, scopes and project |
| 4 | Conflict | Compare revisions or recover the original request |
| 5 | Service, rate limit or local I/O failure | Check diagnostics and connection |
| 6 | Uncertain write | Check the original operation ID before retrying |

Use `--operation-id UUID` on a publication, restore or folder creation to supply your own key. The CLI records the ID and a request digest under `$XDG_STATE_HOME/pages/pending`, defaulting to `$HOME/.local/state/pages/pending`. It removes the pending record once the outcome is confirmed. Keep the same key, files, destination, flags, identity and origin when retrying. Use a fresh key for a different request. Reusing a key with changed fields returns `operation_mismatch`.

On a lost response the CLI checks the receipt before reporting uncertainty. For an explicit retry it checks the final operation before staging files. An authorized replacement token for the same person can recover the final receipt and repeat the same completed submission. An in-progress upload remains bound to the original credential. If staging expires, check the final receipt and confirm that nothing committed before starting a new upload. An OAuth refresh keeps the same grant and upload identity.
