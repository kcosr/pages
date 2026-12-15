# Pages for agents

**Saving and activating are separate operations.** `create_page` saves the first numbered version. `create_version` saves another complete package under the same page ID. Neither changes what readers see. Give the person who requested the work the returned `version_url`. An authorized agent can make a separate `activate_version` call when the person wants the version to go live.

Start with [Authorize an app](../guide/oauth.md), [Create a page from a file or folder](../guide/publishing.md) or the [Webb example](example.md). The CLI, REST and MCP use the same versions, permissions and operation receipts.

## Connect

### Sign in with the CLI

Set the management origin without an API path. Use HTTPS outside loopback. The built-in **Pages CLI** opens a browser. Check the site and account, select the projects the CLI needs and approve the requested permissions.

```sh
export PAGES_URL=https://pages.example.org
pages login
pages projects --json
```

The default `browse,submit` scopes let the CLI find a destination, save versions and check their status. For a workflow that also reads source and activates versions, sign in **before saving** with `pages login --scope browse,source,submit,activate`. List the complete scope set once or repeat `--scope` with distinct names. See the [scope table](../operators/oauth.md#choose-scopes).

The CLI prints the authorization URL on stderr. Use `--no-browser` to open it yourself on the machine running the CLI. Leave the command running and finish within five minutes. The browser must reach the temporary callback on `127.0.0.1`. Keep authorization links and credentials out of chats, logs and packages.

Each `pages login` creates a new grant. After approval the CLI requests revocation of the prior grant for this origin. Finish uploads and any intended activation first. A replacement login cannot activate a version saved by the previous grant. An ordinary token refresh preserves the connection.

Run `pages logout` to revoke the current CLI grant and clear its local credentials. If the site is unreachable, the CLI keeps the saved login so you can retry logout. An editor can still activate the saved versions in Pages. [Disconnect app](../operators/oauth.md#revoke-and-recover) is a security action that blocks first activation of versions saved through that connection. Browser sign-out ends the web session separately.

### CLI settings

Pass a TOML file with `--profile` or `PAGES_PROFILE`. For example, replace this project UUID or omit it to default to **My pages**.

```toml
url = "https://pages.example.org"
project = "b1486c6f-4175-472c-9874-d504dc6d7356"
```

The origin comes from `--url`, then `PAGES_URL`, then the profile. An explicit `--project` takes priority over the profile project. The connection must include that project. Use `--json` to print one result on stdout and send progress and errors to stderr. A successful default login can return `{"logged_in":true,"origin":"https://pages.example.org","scope":"browse submit"}`.

The CLI stores one credential file per origin under `$XDG_STATE_HOME/pages/oauth` or `$HOME/.local/state/pages/oauth`. The filename uses the origin’s SHA-256 digest. Keep this directory private. The CLI locks and atomically replaces the saved credentials during refresh. It refreshes at command start when 30 seconds or less remain. After a refused connection or an explicit rate limit, wait and rerun the command. An interrupted refresh with an unknown outcome requires a new login.

**Personal API tokens** are off by default. If your administrator allows them, [issue a scoped token](../guide/accounts.md#create-a-manual-api-token). Select a private regular file with `--token-file`, `PAGES_TOKEN_FILE` or the profile’s `token_file` setting. Use mode 0600. Alternatively supply `PAGES_TOKEN` from a secret store. An explicit token overrides stored OAuth credentials. The CLI rejects `PAGES_TOKEN` together with a token file. Remove token settings before using `login` or `logout`.

### Connect another client

Ask an administrator to [register the client](../operators/oauth.md#register-a-client). Use the management origin as the issuer. Request the full resource URL ending in `/api/v1` for REST or `/mcp` for MCP. Follow [discovery and authorization](../operators/oauth.md#authorize-a-client). Send the resource’s access token in the `Authorization` header on each request. Keep browser cookies out of agent requests.

Refreshing an OAuth grant retains its identity. Replacing a manual API token creates a new credential. A replacement token cannot activate versions saved with its predecessor. An Editor can still activate them in Pages unless a security block applies.

Two OAuth grants for the same account and client are separate credentials, even if both select the same project. An MCP grant cannot activate a version created with a separate REST grant.

## Operation map

Prefix HTTP paths in this table with `/api/v1`. Substitute path parameters in braces. Send remaining GET fields as query parameters and other fields as UTF-8 JSON. MCP takes the complete argument object including path variables. Each POST below needs a fresh UUID in `operation_id`. A chunk PUT uses its upload ID and index. Run `pages contracts` for the installed inventory. The [agent catalog](../../tests/mcp-fixtures/agent-contracts.json) includes JSON Schemas, scopes, credential classes, minimum roles and retry rules.

| CLI after `pages` | MCP tool | HTTP | Scope |
| --- | --- | --- | --- |
| `projects` | `list_projects` | `GET /projects` | browse |
| `list` | `list_items` | `GET /items` | browse |
| `search QUERY` | `search_pages` | `GET /search` | browse |
| `get --page ID` | `get_page` | `GET /pages/{page_id}` | browse |
| `list-versions --page ID` | `list_versions` | `GET /pages/{page_id}/versions` | source |
| `files --page ID --version N` | `read_page_files` | `GET /pages/{page_id}/files?version_no=N` | source |
| `folder create --name TITLE` | `create_folder` | `POST /folders` | organize |
| `create-page PATH --name TITLE` | `create_page` | `POST /pages` | submit |
| `create-version PATH --page ID --expected-active-version N` | `create_version` | `POST /pages/{page_id}/versions` | submit |
| `activate-version --page ID --version N --expected-activation K` | `activate_version` | `POST /pages/{page_id}/activations` | activate, which requires submit |
| `status --submission ID` | `get_submission` | `GET /submissions/{submission_id}` | submit |
| `receipt --operation ID` | `get_operation` | `GET /operations/{operation_id}` | submit or organize, plus current rights to the original action |
| Automatic reservation | `start_upload` | `POST /uploads` | submit |
| Automatic progress check | `get_upload` | `GET /uploads/{upload_id}` | submit |
| MCP or REST chunk transfer | `put_upload_chunk` | `PUT /uploads/{upload_id}/chunks/{index}` | submit |
| Automatic verification | `seal_upload` | `POST /uploads/{upload_id}/seal` | submit |

Browsing requires Viewer or higher. Reading source, saving and activating versions and creating folders require Editor or Owner. The project selection and current role on the destination still apply when a tool is visible. Sharing, permissions, policy changes, activation history, rollback, discard, withdrawal and administration use the signed-in browser.

## Save a page and check the result

This example authorizes browsing, reading source, saving and creating folders. A person activates the version in Pages.

```sh
pages login --scope browse,submit,organize,source
pages projects --limit 20 --json
pages folder create --name "Field guides"
pages list --folder "/Field guides"
pages list --shared
pages search "exposure" --kind page --include-text
pages create-page ./guide --name "Observation guide" --folder "/Field guides" --json
```

Create the folder once. To choose another project, add `--project ID`. A path such as `/Field guides/Spring` needs browse permission on each segment. Use `--parent ID` for a direct folder grant. `search --folder ID` takes a UUID. Use `--limit` from 1 through 100 and follow `next_cursor` with `--cursor` and the same filters. See [library queries](library.md).

Single HTML files become `index.html`. Directories require that entry at the root. Send a complete package, including unchanged assets. The CLI prints a file inventory on stderr and automatically stages packages over 49,152 decoded bytes. For exact limits, manifest hashing and upload retries see [static packages](packages.md).

The response has `status: "saved"`. Record the following fields.

| Field | How to use it |
| --- | --- |
| `page_id` | Stable page UUID for all versions |
| `submission_id` and `version_url` | Check status by UUID or open this specific version while signed in |
| `version_no` | Immutable version number to inspect or activate |
| `base_version` and `base_activation` | Active version and activation counter when this version was saved |
| `active_version` and `activation_no` | Active version and current activation counter at the time of this result |
| `can_activate` | Whether this caller could activate the version at that moment. The server checks again during activation. |
| `viewer_url` | Stable reader address for the active version. It can still show older files while the new version is inactive. It is null when no version is available to serve. |
| `operation_id`, `manifest_hash`, `warnings` | Recover the original write, verify the package and check compatibility warnings |

A page has no library entry until its first activation. Until then, `get_page` returns 404 even for its creator. Keep the IDs from creation to call `get_submission` or `list_versions` directly. Send the signed-in editor the `version_url` or have them open [Drafts and versions](../guide/versions.md#find-an-inactive-version). Neither the version URL nor the reader URL grants access. Activation creates no sharing link.

Set `PAGE_ID` and `SUBMISSION_ID` to the returned IDs. After an editor activates v1, use the current `active_version` from `get` for the next save.

```sh
pages status --submission "$SUBMISSION_ID" --json
pages get --page "$PAGE_ID" --json
pages list-versions --page "$PAGE_ID"
pages files --page "$PAGE_ID" --version 1
pages files --page "$PAGE_ID" --version 1 --path index.html --offset 0 --limit 4096
pages create-version ./guide --page "$PAGE_ID" --expected-active-version 1 --message "Revise exposure times" --json
```

For a page without an active version use `--expected-active-version none`. The corresponding API field `expected_active_version` is required and accepts explicit JSON `null`. To read a file, decode `data_base64` and follow `next_offset` until null, keeping the same version number.

## Activate a version

By default a person activates each version. A project Owner can [allow agent activation](../guide/accounts.md#choose-where-an-agent-can-activate) for a project, folder or page. For shared projects the administrator must also allow it [across the site](../guide/teams.md#allow-agent-activation-in-shared-projects). Agents need the `activate` scope, current edit rights and the **same credential that saved the version**. An agent can activate only a previously unused version based on the current activation.

For a separate example, start with v1 active, activation number 1 and no later versions. Authorize activation before saving v2.

```sh
pages login --scope browse,source,submit,activate
pages create-version ./guide --page "$PAGE_ID" --expected-active-version 1 --json
pages list-versions --page "$PAGE_ID"
```

Inspect the files, warnings and `can_activate`. If activation is intended, substitute the returned `version_no` and `activation_no`. Use 0 for the first activation of a page.

```sh
pages activate-version --page "$PAGE_ID" --version 2 --expected-activation 1 --json
```

Success returns `status: "active"` and the next `activation_no`. The two numbers serve different purposes. For example, an editor who activates v1, then v2, then v1 again has made three activations. The active version is 1 and the activation counter is 3. A version saved at activation 1 cannot be activated by the agent at activation 3. Fetch the current files, reconcile changes and save a new version, or have an editor [compare and choose in Pages](../guide/versions.md). The library’s `version` field tracks item changes separately.

## Use MCP directly

Pages accepts the [2025-11-25 Streamable HTTP profile](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports) on `POST /mcp`. Send these headers on each authenticated request. An initializing request can omit the protocol header.

```http
Authorization: Bearer <MCP access token>
Content-Type: application/json
Accept: application/json, text/event-stream
MCP-Protocol-Version: 2025-11-25
```

Use one JSON-RPC object per POST, at most 1 MiB. Supported request IDs are numbers or short strings. The deployment checks Host and any supplied Origin against configuration. Omit cookies and session IDs. Pages responds with JSON, accepts initialized notifications with HTTP 202 and rejects streaming GET with 405. It allocates no MCP session.

Send each line below as a separate request. Initialization negotiates `2025-11-25`. The client can also send `ping`.

```jsonl
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"example-client","version":"1"}}}
{"jsonrpc":"2.0","method":"notifications/initialized"}
{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}
{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"list_projects","arguments":{"limit":20}}}
```

Check the current bearer’s available tools. To save a short page, substitute an authorized project ID and generate a new operation UUID.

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
      "files": [{"path": "index.html", "text": "<h1>Orion</h1>"}]
    }
  }
}
```

Check the JSON-RPC `error` first, then `result.isError`. A domain failure carries `result.structuredContent.error` with `code`, `message`, `status`, `retryable` and `request_id`. The status is the equivalent HTTP API status, even when MCP returns HTTP 200. Successful [tool results](https://modelcontextprotocol.io/specification/2025-11-25/server/tools) contain a brief message and the full object in `result.structuredContent`. Use the object for automation.

A separate activation call takes the saved `page_id`, `version_no` and `activation_no`. Substitute all three and a **different** operation UUID. Send it only when authorized to activate.

```json
{
  "jsonrpc": "2.0",
  "id": 5,
  "method": "tools/call",
  "params": {
    "name": "activate_version",
    "arguments": {
      "operation_id": "ef723942-e18b-42ed-9c04-93828d8287b5",
      "page_id": "13cd8335-5fcf-4f25-90a7-d9525476e67b",
      "version_no": 1,
      "expected_activation": 0
    }
  }
}
```

An invalid initialize version receives JSON-RPC error `-32602` with the supported version. An unsupported HTTP protocol header returns 400. All tools have `openWorldHint: false` and are idempotent for identical arguments, including the same operation UUID where applicable. `activate_version` alone has `destructiveHint: true` because it changes what readers see.

## Interpret outcomes and retry safely

- `get_operation` returns the original authorized receipt, including its original status. A purged receipt may report `removed`.
- `get_submission` checks the **current** state for a version saved on behalf of your account. `saved` means inactive, `active` means selected, `previous` means previously active and `discarded` means an unused version was discarded. Check `withdrawn` separately. An agent cannot access private working drafts.
- `list_versions` and `read_page_files` use `version_no` for the numbered version. With `source` and editor access, agents can inspect saved versions and earlier versions. Withdrawn files are unavailable.

Use `--operation-id UUID` for a create, activation or folder write to supply your own key. The CLI records the ID and request digest under `$XDG_STATE_HOME/pages/pending` or `$HOME/.local/state/pages/pending`. It removes a resolved record after a successful result. Keep the same files, destination, flags, identity and origin on retries. A different request needs a new key.

If a write response is lost, the CLI checks the receipt before reporting uncertainty. On an explicit retry it checks the final operation before staging files. A replacement credential for the same person can recover the final receipt if still authorized. In-progress uploads remain bound to the original credential. Check the final receipt before starting a new upload.

```sh
pages receipt --operation "$OPERATION_ID" --json
pages status --submission "$SUBMISSION_ID" --json
```

| CLI exit | Meaning | Next step |
| --- | --- | --- |
| 0 | Completed | Inspect `status` before reporting activation |
| 2 | Usage or input error | Check command flags, schema and package |
| 3 | Authentication, permission or target unavailable | For `activation_denied` check the saving credential and policy, or ask an editor |
| 4 | Conflict | For `active_version_conflict` compare the current files. For `activation_conflict` check the activation counter and whether the target is already active. For `operation_mismatch` recover the original request. |
| 5 | Service, rate limit or local I/O failure | Check diagnostics, connection and `retryable` |
| 6 | Uncertain write | Recover the original operation before retrying |

See [error codes and recovery](errors.md) for HTTP and MCP examples.
