# Publishing, versions and agent access

[Pages design](../DESIGN.md) · [Access](access.md) · [Transactions](storage.md) · [Agent reference](../docs/reference/agents.md) · [Error codes](../docs/reference/errors.md)

## Versions and activation

A page has a stable ID, an ordered history of immutable file packages and at most one active version. **Saving a version** preserves a package. **Activating a version** selects the package readers see. The CLI, MCP and REST all make these separate writes. The browser also offers **Save and activate** in one transaction.

| Action | Numbered versions | Active | Activation counter |
| --- | --- | --- | --- |
| An agent creates a page | v1 | None | 0 |
| The owner activates v1 | v1 | v1 | 1 |
| An editor saves v2 and v3 | v1, v2, v3 | v1 | 1 |
| The editor activates v3 | v1, v2, v3 | v3 | 2 |
| The owner rolls back to v1 | v1, v2, v3 | v1 | 3 |
| The agent saves another package | v1, v2, v3, v4 | v1 | 3 |

Version numbers increase independently of activation order. Rollback selects the original version and appends one activation event. It copies no files and allocates no version number. Every event identifies the version, person, credential, whether an agent acted and the time. Two concurrent saves against the same active version can both succeed. Only one of two activations with the same expected counter can succeed.

### Identifiers and state

| Field | Meaning |
| --- | --- |
| `page_id` | Stable UUID across every version and activation |
| `submission_id` | UUID of a specific saved package or private working draft. Use it for a status lookup or an authorized preview. |
| `version_no` | Immutable number assigned when saving a version. Use it for file reads, previews and activation. |
| `active_version` | The current active version number in page metadata, version lists and receipts. Null before first activation. |
| `base_version`, `base_activation` | Active number and activation counter when the content was saved |
| `activation_no` | Number of successful activations on this page, initially zero. Pass the current value as `expected_activation`. |
| `version` on a library item | Concurrency value for changes such as renaming. It does not select a package. |
| `operation_id` | Caller-generated UUID identifying one mutation across retries |

The API reports `saved` for a never-activated version, `active` for the current selection and `previous` for a formerly active one. A `working` draft has no number. An author or Owner can discard a saved version before its first activation. Discarded version numbers stay reserved. The author or Owner may still check its `discarded` status. File reads, activation and ordinary version lists exclude discarded versions.

Until first activation, the new page appears in **Drafts** for authorized editors and stays out of the library, search results and sharing links. Title uniqueness is checked at first activation. If a sibling already uses that title, rename the new page and retry activation. Saving another version of an active page leaves its current body index and links unchanged. Each activation updates the page pointer and, when enabled, the text index in the [same transaction](storage.md#transaction-boundaries). Live links follow that pointer. Snapshot links keep their selected version.

### Who can activate

A Viewer can open active content. Editors and Owners can save, compare, preview, activate and reactivate available versions. A personal library has one Owner. A shared project may have several individual Owners and must retain an active one. A group can grant Viewer or Editor access. Administration alone gives no right to open another person's private files.

An agent can activate a version only when **all** of these conditions hold at execution time.

1. The grant covers the current project, the user still has Editor or Owner access and the credential has both `submit` and `activate`.
2. That exact credential saved this never-activated version. Two clients for the same person have separate credentials. OAuth refresh preserves the credential identity.
3. The version's `base_activation` and the request's `expected_activation` both match the current counter. If a page moves from v1 to v2 and back to v1, a version based on the original v1 still needs reconciliation or human activation.
4. The effective agent activation policy allows it. The version and its author remain eligible.

Only a person can reactivate a previously active version. The counter check applies to people too. An editor can deliberately select an older saved version after inspecting the current page. A blocked or disabled author, or a submitting credential revoked for security, prevents first activation even by another editor. Routine logout or token rotation leaves the version available to people. A human can still roll back to a previously active, available version.

### Effective agent activation policy

| Control | Who can change it | Effect |
| --- | --- | --- |
| Project root | Owner | `human` by default, or `allow` |
| Folder or page | Owner | `inherit` by default, or `human` or `allow`. The nearest explicit setting wins. |
| Shared project ceiling | Site administrator | `allow_team_activation` defaults to false. When false, every shared project requires a person to activate. |
| Credential scopes and projects | Account holder within the client registration | Limit the agent to selected actions and projects |

The shared project ceiling does not apply to personal libraries. An Owner can allow an automation folder in an otherwise human-only project, then require a human for one page inside that folder. A page may have its own rule before first activation. An agent can never change its own policy. Changing a rule immediately affects future activation attempts, including versions already saved. Consider the current audience when allowing automation on a page with inherited access or a live link.

### Working drafts

**Save draft** creates private, unnumbered work. Only the author, in a browser session with current edit access, can load, preview, replace or discard it. Other Owners and the author's own agents have no access. Replacement identifies the prior working copy with `replaces_submission_id`. For an existing page, send `expected_active_version` and include `expected_activation` to detect a rollback during editing.

**Save version** checks the working draft's manifest hash and recorded activation counter, then assigns the next number. **Save and activate** also switches readers to that version. A conflict leaves the private draft intact and consumes no number. Reopen it, reconcile the active content and save the rebased draft. A different version's activation leaves other numbered versions available.

### Emergency withdrawal

An Owner can preview and confirm withdrawal of an activated package with a reason. The preview binds every matching saved or activated version number, counts affected links and indicates whether readers will lose the active version. A change to the numbered set invalidates confirmation. Private working drafts stay outside the preview and its validity check. Matching drafts remain visible only to their authors for discard. Pages blocks reads, previews, reuse and reactivation of that page's withdrawn package and revokes affected links and tickets. If the active package is withdrawn, Pages removes its indexed text and keeps the last active number for concurrency checks. Recovery requires explicit activation of a safe version. Withdrawal cannot recall bytes already delivered, remove separate packages with similar content or rewrite backups.

## Package contract

A package is one HTML file mapped to `index.html` or a directory with that UTF-8 entry point.

```text
build-planner/
  index.html
  planner.js
  styles.css
  data/jobs.json
  images/logo.svg
```

Every version contains a complete file set. Omitted files disappear from that version. Use relative paths for HTML, styles, classic scripts, modules, images, fonts and JSON. Pages stores and indexes static bytes without executing package code.

- The [package rules](../docs/reference/packages.md) cover supported types, paths and quotas. Upper limits are 256 files, 10 MiB per file, 25 MiB per package and 512 UTF-8 bytes per normalized path. An installation may set smaller byte limits.
- The CLI accepts regular files and rejects symlinks and special files. Paths are relative, case-sensitive and NFC-normalized. Pages rejects duplicate normalized names, file and directory collisions, dot segments, hidden files, known credential filenames and unsafe URL characters. Inspect the output directory for secrets before sending.
- The server determines media types. The manifest lists entries in UTF-8 path order. The digest covers a versioned, length-delimited serialization of each path, media type, byte length and SHA-256 file digest. Pages verifies the bytes and stores immutable packages backed by shared blobs.

### Small and large submissions

Supply exactly one of `files` and `upload_id`. Inline files have a 48 KiB combined decoded limit. Each includes `path` and either UTF-8 `text` or binary `data_base64`. For larger packages the CLI reads files locally and streams the bytes. MCP accepts bytes and metadata only. It cannot read a server path, fetch a remote URL or unpack an archive.

1. Reserve an upload against the destination and credential using the ordered manifest. A reservation lasts 30 minutes. A user can have up to 16 outstanding uploads and 256 MiB reserved across credentials.
2. Send the concatenated bytes in manifest order to the HTTP byte endpoint with `application/octet-stream`, or use indexed base64 chunks of 48 KiB except for the final chunk. Retrying identical bytes is safe. A conflicting chunk fails. Check `get_upload` to resume missing chunks.
3. Seal the upload to verify the complete package. Compare its manifest hash with the local snapshot. The final save consumes the upload once, in the same transaction as the version or draft.
4. After an interrupted request, [check the receipt](../docs/reference/errors.md#recover-a-write) before starting over. Active upload handles and staging receipts belong to the original credential. A replacement credential may recover an authorized final write receipt for the same user.

## Operations

The management origin serves REST under `/api/v1` and MCP at `/mcp`. Both invoke the same Rust operations. A bearer must cover the requested resource, project and scope. The user's current permissions also apply. Inspect the installed routes, roles and scopes with `pages contracts`. See the [agent catalog](../tests/mcp-fixtures/agent-contracts.json) for request and response schemas.

| HTTP under `/api/v1` | MCP tool | Scope and result |
| --- | --- | --- |
| `GET /projects`, `GET /items` | `list_projects`, `list_items` | `browse` lists accessible roots or children |
| `GET /search` | `search_pages` | `browse` searches titles and optionally [indexed active content](storage.md#title-filter-and-library-search) |
| `GET /pages/{page_id}` | `get_page` | `browse` reads metadata including `active_version` and `activation_no`. Unlisted pages return 404 until first activation. Use the creation receipt, `get_submission` or `list_versions` for saved content. |
| `GET /pages/{page_id}/versions` | `list_versions` | `source` lists numbered versions, newest first |
| `GET /pages/{page_id}/files` | `read_page_files` | `source` reads a manifest or bounded byte range at a required `version_no` |
| `POST /uploads`, `GET /uploads/{upload_id}` | `start_upload`, `get_upload` | `submit` reserves or inspects an upload |
| `PUT /uploads/{upload_id}/bytes` | HTTP only | `submit` streams the complete package |
| `PUT /uploads/{upload_id}/chunks/{index}`, `POST /uploads/{upload_id}/seal` | `put_upload_chunk`, `seal_upload` | `submit` stages and verifies bytes |
| `POST /pages` | `create_page` | `submit` creates a page with inactive v1 |
| `POST /pages/{page_id}/versions` | `create_version` | `submit` saves a complete package against `expected_active_version`, including explicit null before first activation |
| `POST /pages/{page_id}/activations` | `activate_version` | `activate` requires `submit`. Send `version_no`, `expected_activation` and a fresh operation ID. |
| `GET /submissions/{submission_id}` | `get_submission` | `submit` reads current status for a version saved on behalf of the same user |
| `GET /operations/{operation_id}` | `get_operation` | `submit` or `organize` retrieves a receipt subject to the original operation's permissions |
| `POST /folders` | `create_folder` | `organize` creates a folder where the user can edit |

**Reading versions.** A credential with `source` and current Editor or Owner access can inspect the files of inactive saved, active and previously active versions, including another author's work. A grant for a folder can permit one page without exposing its project root. A private working draft, discarded version or withdrawn package has no readable agent source. The submission status lookup is narrower than version history.

### CLI examples

Login defaults to `browse,submit`. Request `source` to inspect version history and files. Add `activate` only for a client that should make its own versions live. Select the projects in the browser when granting access.

```sh
pages login --scope browse,source,submit,activate
pages create-page ./build-planner --name "Build planner" --project "$PROJECT_ID" --json
```

Use the returned `page_id` for `PAGE_ID` and `submission_id` for `SUBMISSION_ID`. These commands assume a fresh page with inactive v1, an effective `allow` policy and the same credential throughout. When `can_activate` is false, ask an editor to open `version_url` and activate v1 in Pages before saving v2.

```sh
pages status --submission "$SUBMISSION_ID" --json
pages list-versions --page "$PAGE_ID" --json
pages files --page "$PAGE_ID" --version 1 --json
pages files --page "$PAGE_ID" --version 1 --path planner.js --offset 0 --limit 4096 --json
pages activate-version --page "$PAGE_ID" --version 1 --expected-activation 0 --json
pages create-version ./build-planner --page "$PAGE_ID" --expected-active-version 1 --json
```

The last command saves a new version and leaves v1 active. If the page has never been activated, use `--expected-active-version none` when saving a second version. For a new page, use `--folder` for a path within the selected project or `--parent` for a folder UUID. A configured profile project or an authorized **My pages** root is the default. See the [agent reference](../docs/reference/agents.md) for destination selection, credentials, recovery and MCP examples.

### Browser management

These additional operations require a browser session, except for public link redemption and renewal of a valid public ticket. Browser writes use the configured origin and session CSRF token. Version and policy writes carry operation UUIDs.

| Surface | Browser operations under `/api/v1` |
| --- | --- |
| Drafts | `GET /drafts` combines private working drafts and available saved versions. Filter by `working` or `saved`. Owners can find discarded versions with `status=discarded`. |
| Version details | `GET /submissions/{id}/version` shows authorship, activation rights, audience, warnings and a bounded comparison against active files. `GET /submissions/{id}/files` reads available files. `POST /submissions/{id}/discard` discards an eligible saved version. |
| Editing | `POST /editor/drafts` saves private work. `GET /editor/drafts/{id}` and its `/files` route reopen it. `POST /editor/drafts/{id}/version` takes `manifest_hash` and `activate`. `POST /editor/drafts/{id}/discard` closes the draft. |
| Activation history | `GET /pages/{id}/activations` lists events in descending activation order, including reactivations. |
| Agent policy | `GET` or `PUT` on `/projects/{id}/activation-policy` or `/items/{id}/activation-policy` uses `access_version`. The administration route `/admin/activation-policy` uses `policy_version`. Changes require a recent sign-in. |
| Withdrawal | `POST /pages/{id}/versions/{n}/withdraw-preview` followed by `/withdraw` with fresh preconditions and a reason |
| Viewer | `POST /views` issues a page, version or draft ticket. `POST /links/redeem` opens a link. `POST /views/renew` checks continuing access. |

Owners manage shared project owners through the [membership and sharing controls](../docs/reference/sharing.md). Moving, trashing, sharing, identity administration, agent policy changes and credential management stay outside the agent tools.

### Receipt and errors

The following excerpt shows a successful save of v2 while v1 is active.

```json
{
  "operation_id": "947f43b4-c400-459a-abca-4def1d41a432",
  "page_id": "936c717c-c2fa-41d8-931a-c9ae3966fe91",
  "submission_id": "d8b5fcec-f1a5-4af2-af80-fa348562c3aa",
  "status": "saved",
  "version_no": 2,
  "base_version": 1,
  "base_activation": 1,
  "active_version": 1,
  "activation_no": 1,
  "agent": true,
  "warnings": [],
  "viewer_url": "https://pages.example.com/p/936c717c-c2fa-41d8-931a-c9ae3966fe91",
  "version_url": "https://pages.example.com/versions/d8b5fcec-f1a5-4af2-af80-fa348562c3aa"
}
```

The viewer URL opens the active version and is null before first activation or while that version is withdrawn. The version URL opens the saved version for an authorized person. Neither grants access. A receipt describes the original commit, even after activation or rollback. For a lost response, use `pages receipt --operation "$OPERATION_ID" --json` before retrying the identical request. To check the current state, use the submission ID. The [troubleshooting reference](../docs/reference/errors.md) explains conflicts, uncertain commits and authorization failures.

## MCP and OAuth

### MCP endpoint

Pages implements [Streamable HTTP](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports) with protocol version `2025-11-25`. The stateless endpoint supports `initialize`, `notifications/initialized`, `ping`, `tools/list` and `tools/call`. It verifies the bearer, origin when present, content type, protocol header and request shape. Cookies are rejected. Accepted notifications return HTTP 202. Streaming GET returns 405.

Tool discovery filters by scope. Knowing a tool name confers no access. Invalid JSON-RPC requests produce protocol errors. A rejected operation returns `isError` with a structured error, matching the tool's output schema. Clients should check the result before interpreting a version number.

### OAuth clients

Pages advertises [OAuth discovery](../docs/operators/oauth.md) for two resources on the management origin, `/mcp` and `/api/v1`. Each needs a separate grant. The bearer challenge points to that resource's metadata. The authorization server uses the management origin as issuer.

An administrator registers an exact callback and allowed scopes. Both public and confidential clients use S256 PKCE. The person signs in, inspects the client, callback and requested scopes, then chooses projects and grants or declines access. Pages rechecks current permissions and any Microsoft membership deadlines at execution. A refresh rotates both tokens while retaining the grant's credential identity. Disconnect, client disable or confirmed refresh reuse revoke the grant. The [account lifecycle](access.md#sessions-and-agent-credentials) covers personal API tokens and changes to user status.

## Content delivery

The shell and API use the management origin. A separate content origin serves ticketed files. Management credentials, sharing secrets and operator routes stay off that host. Use distinct host routing, TLS, host-only cookies and the configured frame origin.

1. An authorized browser requests the active page by `page_id`, a specific activated version by `page_id` and `version_no`, or a private draft or saved version by `submission_id`. A restricted link requires a signed-in recipient. A public link requires public sharing to remain enabled. Pages checks the ticket, target, access, expiry, withdrawal and revocation on asset requests.
2. The content URL at `/v/{ticket}/{path}` is a short-lived capability. Redact it in logs. Tickets start with a 15-minute window and the shell renews while authorized. An existing live view can retain its selected bytes until expiry. After a switch, it must reload to renew against the new active version. Snapshot links stay fixed. Replacing or closing private work invalidates its preview. First activation or discard closes the saved-version preview.
3. Keep one iframe mounted as the library opens, closes or resizes. The sandbox permits scripts and local form handlers with `allow-scripts allow-forms`. The content security policy limits frame ancestors to the management origin and uses `form-action 'none'` to block outbound form submission. Use `preventDefault()` for in-page calculations.
4. The content policy permits inline styles and scripts and ticket-relative package assets. Bundled modules, fonts and JSON load with credential-free CORS. Use relative paths. Remote fetches, workers, nested frames and same-origin access are unavailable. The viewer keeps management actions outside the frame.
5. Pages checks packages without running them and returns author warnings. Treat previews and active pages as untrusted. The sandbox cannot recall delivered data or prevent a reader copying it. See the [viewer reference](../docs/reference/viewer.md) for response headers, ticket renewal, navigation and browser behavior.
