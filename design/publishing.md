# Publishing, MCP and Broker

[Pages design](../DESIGN.md) · [Access](access.md) · [Transactions](storage.md) · [Reuse evidence](reuse.md)

## Package contract

```text
build-planner/
  index.html
  planner.js
  styles.css
  data/jobs.json
  images/logo.svg
```

Accept one HTML file as `index.html` or a complete directory containing that UTF-8 entry point. Every submission replaces the whole package. Missing files disappear from the new revision. Preserve relative directories for linked HTML, CSS, classic and module scripts, images, fonts and JSON. Never execute package code during upload, indexing or publication.

- Start with 256 files, 10 MiB per file, 25 MiB per package, 512 UTF-8 bytes per path and a 256 MiB outstanding upload budget per user. Bound request bytes before parsing, decoded sizes, total manifest size, concurrent uploads, retained project bytes and publication rate. Show usage and actionable quota errors. Tune after trying real reports.
- Walk only regular files beneath the chosen root. Reject symlinks, special files, absolute paths, drive prefixes, empty segments, dot segments, backslashes, control characters, URL delimiters and encoded path separators. Normalize filenames to NFC and reject duplicates and file/directory collisions after normalization. Resolve requests with the same canonical rules after a single strict URL decode. Case-sensitive package paths are independent of library titles.
- Allow explicit supported extensions and server-determined media types. Reject unknown executable formats, dotfiles and known credential files. Treat HTML and SVG as active content even if uploaded as images. Show the file list before sending. A secret scanner is no guarantee that a package is safe to distribute.
- Sort manifest entries by UTF-8 path bytes. Hash a versioned, length-delimited serialization of path, media type, byte length and SHA-256 of the exact bytes. Use this digest for comparison and review. Recalculate server-side. Each snapshot references immutable blobs, including unchanged assets.

### Small and large submissions

For small payloads use `files`, an array with up to 48 KiB decoded in total. Each file declares exactly one encoding, `{path, text}` for UTF-8 or `{path, data_base64}` for binary. Reject ambiguous entries. For a larger bundle use `upload_id`. Exactly one input is required. The CLI selects a transport and packages local files. A remote MCP tool never accepts a server filesystem path, arbitrary download URL or archive to unpack.

1. Start an upload with the destination project, ordered file manifest and digests. Reserve quota, bind it to the authenticated credential and project, and return an opaque upload ID, 48 KiB chunk size and 30-minute expiry.
2. Over HTTP the CLI sends one length-bounded `application/octet-stream` body to `PUT /uploads/{id}/bytes` in manifest order. Stream into the same staging records and expose no partial bundle. A retry of an identical completed body is safe. Through MCP send numbered base64 chunks. Accept concurrent chunks within a bounded window. Retrying identical bytes at the same index succeeds. Conflicting bytes fail. Check indices, exact lengths and final byte count.
3. Seal once. Check all bytes against the manifest and package rules. Immutable sealed upload data can be reused for an identical request retry. The final write consumes the handle once in the same transaction as the submission. Clean temporary data after success or expiry. Check a committed receipt before looking for a consumed handle.
4. An MCP client can resume using the received chunk list. An HTTP client can restart the bounded stream. If staging was lost after a restart, check the write receipt and reserve a new upload if still needed. A brokered agent uses the same tools throughout. Reduce chunk size in a future negotiated contract if an intermediary has smaller limits. Verify the intended chain with real package sizes before enabling it.

## Operations

Expose JSON under `/api/v1` on the management origin. The Rust CLI calls HTTP with an agent token or uses the configured Broker transport. The MCP adapter invokes the same typed operations in process. Browser sessions use the same read and mutation rules. Do not run an operator CLI with database privileges in an agent workspace.

| HTTP under `/api/v1` | MCP tool | Input or result |
| --- | --- | --- |
| `GET /connection?token_id={id}` | `check_connection` | Confirm the active personal agent credential matches the supplied public ID and return its ingress. Deny sessions, discovery tokens and mismatches. |
| `GET /projects`, `GET /items` | `list_projects`, `list_items` | Visible roots or children, allowed actions and cursor. Include only projects the caller may see. |
| `GET /search` | `search_pages` | Query, project or folder scope, kind, optional body text, cursor. Same [search rules](storage.md#title-filter-and-library-search) as the UI. |
| `GET /pages/{id}` | `get_page` | Stable ID, allowed path, live number, title, item version and permitted actions |
| `GET /pages/{id}/revisions`, `GET /pages/{id}/files` | `list_revisions`, `read_page_files` | Authorized history, manifest or bounded file ranges at an explicit published revision |
| `POST /uploads`, `GET /uploads/{id}` | `start_upload`, `get_upload` | Credential-bound handle, limits, expiry and chunk map |
| `PUT /uploads/{id}/bytes` | Direct HTTP only | Bounded stream of the complete package in manifest order |
| `PUT /uploads/{id}/chunks/{n}`, `POST /uploads/{id}/seal` | `put_upload_chunk`, `seal_upload` | Chunk acknowledgement and verified manifest digest |
| `POST /pages` | `create_page` | Destination project, parent folder or root, new title and package |
| `POST /pages/{id}/submissions` | `update_page` | Stable page ID, expected live revision and package. No rename, move or access change. |
| `POST /pages/{id}/restores` | `restore_revision` | Expected live revision and source publication number, subject to update policy |
| `GET /submissions/{id}`, `GET /operations/{id}` | `get_submission`, `get_operation` | Current status of an authorized submission or the original receipt for the authorized user |
| `POST /folders` | `create_folder` | Optional scoped organization tool for creating one folder at an allowed destination |

Use one request schema per operation, reject unknown fields, emit explicit nulls for absent revision pointers and paginate listings. `pages publish` chooses create or update deterministically. Resolve a folder path only within the selected project. Default a person's interactive CLI to **My pages** when authorized. Never guess a destination from a matching title or silently choose a shared project.

**Scope.** `browse` covers listings and published metadata. `source` covers published files and history with Contributor rights. `submit` permits packages, draft proposals and status of one's own submissions. `publish` additionally permits immediate publication when the user is Manager or Owner and policy allows it. Default this permission to private destinations owned by the token holder. `publish_shared` additionally covers shared projects, someone else's project, any inherited or direct audience beyond the holder, and active live links. Require explicit opt-in when issuing the token. Snapshot links remain fixed to their publication. Missing either direct permission results in a draft for an eligible submitter. `organize` covers folder creation with Manager rights. A restore needs `source` and `submit`. Scope the bearer to an explicit set of projects, initially one, then authorize each operation and item. Reject a missing project selection if the destination is ambiguous. Verify project, page, folder and upload bindings together. A discovery credential can inspect tool schemas only.

### Browser management

| Surface | Proposed browser operations |
| --- | --- |
| Review | `GET /drafts`, `GET /submissions/{id}/review`, `POST /submissions/{id}/publish` or `/reject`. Require the exact reviewed submission and version preconditions. |
| Withdrawal | `POST /pages/{id}/revisions/{n}/withdraw`. Owner session, explicit confirmation of affected versions and links, reason and current item version. |
| Tree | `PATCH /items/{id}` for rename. `POST /items/{id}/move-preview` then `/move`. `POST /items/{id}/trash-preview` then `/trash`. `GET /trash` and `POST /trash/{batch}/restore-preview` then `/restore`. |
| People and access | Project creation, owner transfer, member and item grant lists, principal picker, grant changes and link creation or revocation. Show effective sources. |
| Account and settings | Token creation and revocation, sessions, local groups, Microsoft mapping and sync status. `GET` and version-checked `PUT /admin/publishing-policy` for the two review switches. |
| Viewer | `POST /views` for a page, history or draft ticket. `POST /links/redeem` for a link ticket. An anonymous link can use only the public redemption path. |

Keep decisions, sharing, identity administration, credential management, moves and destructive actions session-only in the initial release. This preserves the requested user confirmations. No tool approves, discards, unpublishes, trashes or shares. A future agent move request needs its own reviewed confirmation design.

## Publication and review

**One decision point.** Under the [write locks](storage.md#transaction-boundaries), determine the operation from server state, current privileges, credential and administrator policy. A caller may request a draft explicitly with `draft_only: true`. An agent has no flag to force publication. A valid session may publish via explicit human interaction. A missing permission to submit is a denial, never a draft.

| Input | Stored outcome | Effect on readers |
| --- | --- | --- |
| New, direct publication allowed | New page, sealed package, published submission, v1 | Appears in the chosen library with inherited rights |
| New, review required | New ID and pending submission, no live revision | No published page, library search result or link |
| Update or restore, direct allowed | New published submission at current + 1 | Live viewers can request the new version |
| Update or restore, review required | Pending submission with immutable base and package | Current version, index and all links stay unchanged |
| Editor saves privately | Working submission, visible only to the author | No review, link or listing until explicitly submitted and published |
| Reviewer publishes | Pending → published, append one publication | Live links follow the new revision. Snapshot links stay fixed. |
| Reviewer rejects | Pending → rejected with optional note | No change |
| Another proposal wins | Other pending submissions against the replaced base → superseded | No automatic rebase or secondary publication |

- For updates require `expected_revision`. Use explicit `null` only on an authorized draft-only page. Every such resubmission still requires a person to publish v1. Before first publication titles are private suggestions. Two drafts may share a title. Keep rejected work in **Drafts → Closed** without reserving a library name. Check sibling uniqueness when publishing v1. On a collision return a name conflict to the authorized publisher, allow an explicit new title and require a fresh review. Never treat the colliding item as the target.
- Allow independent pending submissions against the same live base. Never overwrite a draft under review. Revisions of proposals get new submission IDs. Provide a comparison against the live version and the exact submission selected. Display the full manifest, removed files, bounded escaped text diff, binary changes, and an opt-in sandbox preview. Link to the audience at risk, including current live links and inherited grants.
- Return the immutable submission ID, page ID, manifest hash, base revision, current item, project tree, project access and policy versions as explicit review preconditions. Require them back on the decision request. Use the same preview-and-confirm pattern for moves and recovery. GET never changes workflow state. Check Origin, CSRF and an operation UUID for every decision.
- Recompute permissions, current audience, expiry and state under lock. Require the reviewing user still has publish rights. Normal sign-out, session expiry, token expiry or a changed role leaves an existing submission available for review. Warn the reviewer when that author lacks current rights. Block promotion from a disabled or directory-blocked author or an submitting credential explicitly revoked for a security incident. Distinguish this from ordinary session closure in the credential record. A reviewer can reject it and request a new submission. A change in grants, links or destination requires fresh review. A stale base requires resubmission. One user may review their own agent's work. A two-person rule is outside the current requirement.
- An administrator changing the switches affects future writes only. Persist the policy version and reason (`policy`, `scope`, `requested` or `first_pending`) with each draft. Restore always uses a published package from the same page. Concurrent approval, rejection, recovery, revoke and restore requests must serialize.

### Emergency withdrawal

A confirmed withdrawal records the page-local package and the responsible owner. Block all reads of those bytes through affected publication numbers, including snapshot links, preview, source, download and restore. Revoke affected links and tickets and reject reuse of the same withdrawn package. Keep non-sensitive history metadata. Remove indexed text and omit a page with a withdrawn head from normal discovery. Retain its last number to prevent stale writes. The next safe revision requires explicit human publication. Never automatically expose an older version. This controls future service access only. Downloads, prior readers, other packages containing the same material and backups need a separate response.

### Receipt and errors

Mutations use a caller-generated UUID `operation_id` in JSON. Persist it before sending so a disconnected CLI can resume. Chunk writes are addressed by upload and index. An example update under the default policy returns this result.

```json
{
  "operation_id": "947f43b4-c400-459a-abca-4def1d41a432",
  "page_id": "936c717c-c2fa-41d8-931a-c9ae3966fe91",
  "submission_id": "d8b5fcec-f1a5-4af2-af80-fa348562c3aa",
  "status": "pending",
  "review_reason": "policy",
  "warnings": [],
  "base_revision": 1,
  "published_revision": null,
  "live_revision": 1,
  "viewer_url": "https://pages.example.com/p/936c717c-c2fa-41d8-931a-c9ae3966fe91",
  "review_url": "https://pages.example.com/review/d8b5fcec-f1a5-4af2-af80-fa348562c3aa"
}
```

A new pending page has `viewer_url: null` and `live_revision: null`. A published receipt has `status: "published"`, the committed number and a null review URL. Review URLs require sign-in and confer no authority. Include any sandbox lint warnings as a bounded `warnings` array. A receipt describes the original commit. An authorized replacement credential for the same person can find a publication receipt after rotation. An upload handle remains bound to the credential that created it. Fetch the submission for its present state. Print **Draft submitted** or **Published vN** distinctly in CLI output and MCP text.

Use stable error codes, a request ID and a retry indication. Map invalid input to 400, unauthenticated to 401, known forbidden to 403, missing or hidden to 404, stale or reused keys to 409, oversized to 413, quota pressure to 429 and unavailable dependencies to 503. Include the current revision on a conflict only when authorized. An uncertain commit requires receipt lookup before retry.

## MCP and Broker

### Direct endpoint

Target one tested [Streamable HTTP profile](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports), `2025-11-25`, supported by the reviewed Dispatch and Broker implementations. Serve `POST /mcp` with bounded JSON and no persistent transport session. Implement `initialize`, `notifications/initialized`, `ping`, `tools/list` and `tools/call`. Validate protocol headers, content type, request IDs, exact origin if supplied and the bearer on every call. Return 202 for accepted notifications, 405 for unsupported streaming GET, and a protocol error for unsupported methods. Reject cookies and unknown arguments.

Derive JSON Schemas, tool metadata and route tests from the operation definitions. Filter advertised tools by credential scope. The administrator's discovery credential sees the complete importable catalog but cannot invoke it. Supply concise descriptions, accurate read/write hints, typed structured content and a short text rendering. Separate invalid JSON-RPC requests from domain errors returned as `isError`. Do the same permission checks even if a caller knows an undisclosed tool name.

A configured bearer token is the initial private deployment contract. It requires clients that support an explicit bearer. It does not provide automatic [MCP OAuth discovery](https://modelcontextprotocol.io/specification/2025-11-25/basic/authorization). Microsoft browser sign-in does not turn Pages into an authorization server. A later delegated flow needs an authorization server, protected resource metadata, PKCE, correct resource and audience and request-level scope checks.

### Managed route

**Recommendation.** Keep Pages usable on its own. For centrally managed agents, import the Pages MCP endpoint into Broker. Use the existing import mechanism before considering a custom provider. The [source review](reuse.md#agent-access-broker) distinguishes upstream credentials, incoming Broker authentication and access-key resolution.

1. Register `https://pages.example.com/mcp` as an approved `mcp_http` endpoint under service ID `pages`. Pin the destination, require verified TLS, set timeouts and size limits. Give Broker a dedicated discovery token. Select personal `static_token` bearer execution only. Each person connects a separately revocable Pages token. Use a single personal binding with an explicit project list if the same agent needs several projects. Prefer narrower tokens for unrelated jobs.
2. Discover and review schema, classification and limits. Explicitly mark uploads, folder creation, submission and restore as writes. Accept a minimal tool set, enable the service and grant actions to approved subjects and contexts. Re-review changed definitions before reactivation. Test discovery and credential verification with both discovery and execution credentials.
3. Agents can connect to Broker's `/mcp/pages`, use `agent-access mcp serve --service pages` or invoke accepted actions through `agent-access invoke` or `POST /v1/invoke/pages/{action}`. Discover the actual accepted action names. Broker HTTP MCP wraps tool arguments in `inputs`. Send the same operation UUID through that wrapper. No local paths or multipart through imported MCP.
4. Broker authenticates the incoming caller, applies its action policy and sends the selected Pages bearer upstream. Pages sees the token owner and credential ID. Record the common operation ID in Pages and retain the Broker invocation ID in client diagnostics. Never infer an upstream human from arbitrary headers. A shared credential would collapse user attribution. Broker cannot distinguish a long-lived caller from its upstream token owner inside Pages.
5. Inspect `result.upstreamMcp.structuredContent` for the Pages receipt. Broker's `applied_unverified` can mean a stored draft. An uncertain dispatched write with `retrySafe: false` requires checking `get_operation` using the original key. Never retry with a new ID, automatically switch to a direct route or bypass a Broker denial.

**Broker CLI transport.** The proposed `pages publish --via broker` reads local files itself. It calls the existing `agent-access invoke` CLI with the accepted action IDs and a private `--input-file` per operation, without a shell. Clean up temporary inputs including errors. The CLI handles manifest creation, chunk encoding, retries, progress and receipt inspection. No Pages bearer or model-generated base64 is needed. Short text-only submissions can go directly into an MCP call. At 48 KiB per chunk a 25 MiB package needs 534 chunk calls. Benchmark against actual Broker limits. Use bounded concurrency, honor rate limits and expose remaining bytes. For sustained high volume evaluate a separately reviewed streaming integration before raising quotas.

**Ingress.** Check `credentials.ingress` against authenticated listener identity. A Broker-bound token must fail on a direct connection even for its creator. `site.direct_agents=false` denies direct agent issuance and use, including previously issued tokens. Derive the ingress from trusted transport configuration. A request header alone cannot supply it.

**Limits.** Imported MCP grants cover entire actions. Project, folder, page, draft, link and file authorization remain in Pages. If agent traffic must go through Broker, restrict the automation routes to authenticated Broker ingress using a dedicated listener or private network plus client identity. Enforce it on REST writes as well as MCP. Issuing a bearer or hiding a button cannot guarantee the route. Keep browser login, review, viewer traffic and public links on their own Pages routes. Broker unavailability then blocks managed agent operations while Pages remains readable when its own dependencies are healthy.

## Content delivery

1. Serve the shell and API from `pages.example.com`, files from `content.example.net`. Use distinct host routing, TLS, host-only cookies and a strict allowlist. The content host exposes only file reads. No management credentials, public link secrets or arbitrary proxy requests go there. Protect the shell separately with a restrictive CSP including `frame-src https://content.example.net`, `frame-ancestors 'none'` and no inline scripts. Verify [frame navigation limits](https://developer.mozilla.org/en-US/docs/Web/HTTP/Reference/Headers/Content-Security-Policy/frame-src) per browser.
2. A permitted viewer obtains a random opaque ticket for one publication, pending proposal or private editor preview. Store its digest, session and/or link, exact target and expiry. A live link resolves the current revision once. A snapshot must match its fixed number. A preview requires draft rights. Require the author’s active session for a working copy and expire the preview on any state change. Authorize the entry point and each subresource at `/v/{ticket}/{path}` against the ticket, original grant, current account, membership, trash, withdrawal, expiry and revocation. A restricted link always needs a matching session and current audience. A public link must still be enabled. Check snapshot targets on each read. A live ticket can retain its original revision only until its current expiry. Reject a draft ticket after its decision. Do not serve blobs by hash.
3. Treat a content URL as a transferable short-lived capability. Redact paths in proxies and logs, use `Referrer-Policy: no-referrer`, `Cache-Control: private, no-store` and `X-Content-Type-Options: nosniff`. Start with 15 minutes and renew the existing ticket from the shell while the authorized view is open, capped by session or link expiry. Do not extend an older live-link revision after a new publication. Already loaded code may continue. Offer reload when additional assets expire. A revocation cannot recall delivered bytes.
4. Keep one iframe mounted across layout changes with `sandbox="allow-scripts allow-forms"` and no same-origin, popup, modal, download or top-navigation permissions. Send [CSP sandbox](https://developer.mozilla.org/en-US/docs/Web/HTTP/Reference/Headers/Content-Security-Policy/sandbox) headers on active documents, even on direct loads. Allow [frame ancestors](https://developer.mozilla.org/en-US/docs/Web/HTTP/Reference/Headers/Content-Security-Policy/frame-ancestors) only from the management origin. Start with `default-src 'none'`, deny base changes, nested frames, objects and workers. Apply [`form-action 'none'`](https://developer.mozilla.org/en-US/docs/Web/HTTP/Reference/Headers/Content-Security-Policy/form-action) on every active document. Enable local submit handlers while denying outbound form submission. Permit inline styles and scripts plus the exact ticket URL prefix `https://content.example.net/v/{ticket}/` for code, images, media, fonts and data. Explicitly name the origin and path because the sandbox uses an opaque origin. Permit `data:` for images only. Keep `blob:` URLs, eval, network form submission and remote fetches disabled. Local handlers should call `preventDefault()` and calculate in memory.
5. Opaque sandbox origins need [credential-free CORS](https://developer.mozilla.org/en-US/docs/Web/HTTP/Guides/CORS) for modules, fonts and bundled JSON. Use `Access-Control-Allow-Origin: *` with no allow-credentials header only on ticket-authorized asset reads. Never trust `Origin: null` as identity. Do not grant wildcard CORS to management endpoints. Never let arbitrary page messages trigger management actions. Cross-origin state and reading position cannot always be reconstructed by the parent. Retain the frame and test reflow with real content. Relative HTML links navigate inside the frame and may add entries to browser history. The shell cannot see those internal locations. Keep its canonical page URL stable. Explicit **Back to folder** leaves the page, while reload returns to the package entry point.
6. Document the sandbox contract in authoring tools. Lint packages without running them. Return warnings in the receipt and review UI for remote dependencies, storage APIs, forms with external actions, popups, native dialogs and downloads. Include affected paths and remediation. Linting cannot prove safety.
7. Treat active content as untrusted even in review. Keep confirmation controls outside the frame. Show source before running code. Avoid claiming full leak prevention because a script can attempt navigation or display sensitive data. Before external use, test isolation, direct HTML and SVG loads, sandbox escape attempts, malicious redirects, caches, capability leakage, delayed assets after revocation and unauthorized API calls across supported browsers.

**Prototype check.** In Chromium 153 with intercepted test origins, a scripts-only sandbox blocked the local submit event. The proposed sandbox with `allow-forms` plus CSP `form-action 'none'` let the calculator handle submit while the browser blocked a separate network POST. This verifies the narrow test case. Repeat with real response headers, relative HTML documents and other browsers before relying on the profile.
