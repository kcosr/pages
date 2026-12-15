# Error codes and troubleshooting

If a write lost its response, **[check the original operation](#recover-a-write) before submitting again**. Choose your client to interpret an [HTTP response](#http), [MCP result](#mcp) or [CLI exit](#cli).

Look up codes by topic in [authentication and requests](#requests-and-authentication), [OAuth](#oauth), [library and publishing](#library-sharing-and-publishing), [uploads and storage](#uploads-and-storage), [Microsoft sign-in](#microsoft-sign-in-and-directory-refresh) or [administration and service health](#administration-and-service-health).

## Recover a write

1. Keep the original operation UUID, files, destination, flags and preconditions. The request ID traces one attempt. The operation ID identifies the change across attempts.
2. Use the same account and an authorized credential for the resource to look up the receipt. Run `pages receipt --operation "$OPERATION_ID" --json`, send `GET /api/v1/operations/{operation_id}` or call `get_operation`.
3. If a receipt exists, use its result. A `saved` receipt confirms creation of an inactive version. An `active` receipt records a switch to that version at a particular `activation_no`. A receipt can show `removed` after permanent deletion.
4. A missing receipt can mean that access changed. Verify the account, token resource, scopes and current permissions. If still authorized and the receipt is absent, retry the exact original request with the same operation ID. Stop if the result stays uncertain. Resolve the first attempt before using a new UUID for a changed request.

**Saving and activating are separate agent writes.** Keep both UUIDs. Check the current state with `pages status --submission "$SUBMISSION_ID" --json` or `get_submission`. A saved version may now be `active`, `previous` or `discarded`. Replaying a successful activation returns its original receipt even if someone has since rolled back. It never switches the page again.

The CLI keeps unresolved writes under `$XDG_STATE_HOME/pages/pending` or `$HOME/.local/state/pages/pending`. Keep those records during recovery. A replacement token with sufficient permissions for the same person can recover a final submission receipt. Active uploads and their reservation and seal receipts require the original credential.

A receipt omits secrets, link URLs, tickets and confirmations. Revoke and replace a lost token or sharing link. For an action without an operation ID, such as requesting a preview, check the current state and obtain a fresh preview.

| Code | HTTP | How to respond |
| --- | --- | --- |
| `commit_unknown` | 503 | Pages lost confirmation from PostgreSQL. Follow the receipt procedure above. |
| `operation_mismatch` | 409 | A previous request used this ID with different input. Compare its receipt and the local pending record. Preserve the original request when recovering it. |
| `retry_transaction` | 503 | A transaction was interrupted or conflicted. The operation handler already tries up to three times. Wait before retrying with the same ID. |

## Read an error response

### HTTP

Read the response status and the JSON `error` object. Branch on `code`. The message can vary by operation. Save `request_id` and the `X-Request-Id` header when available. The examples below show separate responses with illustrative request IDs and headers omitted.

```http
HTTP/1.1 503 Service Unavailable

{"error":{"code":"commit_unknown","message":"Check the receipt. If absent, repeat the same request with its original operation ID.","request_id":"624878b8-7024-4055-9a62-ea6ab1408201","retryable":true}}

HTTP/1.1 429 Too Many Requests

{"error":{"code":"rate_limited","message":"Too many attempts. Wait a few minutes before trying again.","request_id":"624878b8-7024-4055-9a62-ea6ab1408202","retryable":true}}

HTTP/1.1 409 Conflict

{"error":{"code":"title_unavailable","message":"Choose a different name in this folder.","request_id":"624878b8-7024-4055-9a62-ea6ab1408203","retryable":false}}

HTTP/1.1 409 Conflict

{"error":{"code":"activation_conflict","message":"The active version changed or the target is already active. Refresh before activating.","request_id":"624878b8-7024-4055-9a62-ea6ab1408208","retryable":false}}

HTTP/1.1 409 Conflict

{"error":{"code":"upload_expired","message":"The upload expired. Start a new upload.","request_id":"624878b8-7024-4055-9a62-ea6ab1408204","retryable":false}}

HTTP/1.1 403 Forbidden

{"error":{"code":"reauthenticate","message":"Sign in again and repeat this action within five minutes.","request_id":"624878b8-7024-4055-9a62-ea6ab1408205","retryable":false}}

HTTP/1.1 403 Forbidden

{"error":{"code":"owner_required","message":"This move changes inherited access. Ask the project owner to review it.","request_id":"624878b8-7024-4055-9a62-ea6ab1408206","retryable":false}}

HTTP/1.1 413 Payload Too Large

{"error":{"code":"package_too_large","message":"Inline files exceed 48 KiB. Use an upload instead.","request_id":"624878b8-7024-4055-9a62-ea6ab1408207","retryable":false}}
```

Pages sets `retryable` for 429, 503 and 504. Check the particular code first. Storage quotas require space and some service errors require an operator. For transient failures, pause between attempts, increase the delay with some randomness and cap the number of attempts. For writes, always apply the recovery rules above.

### MCP

Check the HTTP status, then the top-level JSON-RPC `error`, then `result.isError`. A failed tool can return HTTP 200 with `isError: true`. Read `result.structuredContent.error` for the same fields plus numeric `status`. Its request ID is generated separately from the HTTP trace ID. Save both. The JSON-RPC `id` pairs the reply with the call.

| JSON-RPC code | How to respond |
| --- | --- |
| `-32700` | Correct the JSON, including duplicate keys. |
| `-32600` | Send one JSON-RPC 2.0 object with a method. For a request, use a numeric ID or a string of at most 256 bytes without control characters. |
| `-32601` | Use a supported method such as `initialize`, `ping`, `tools/list` or `tools/call`. |
| `-32602` | Check the method parameters and call a tool visible in `tools/list`. For version negotiation, read `error.data.supported` and initialize with `2025-11-25`. |

The initialized notification receives HTTP 202. Tool argument validation errors appear in the tool result. See the [MCP headers and request examples](agents.md#use-mcp-directly).

### CLI

Agent commands with `--json` write one success result to stdout. On failure, stderr can include diagnostics and an error object with `code`, `message` and `retryable`. Flag parsing can produce plain text. Operator commands such as `pages db verify` report runtime failures as text and exit 1.

| Agent exit | Meaning |
| --- | --- |
| 0 | Success, including a saved version that is still inactive |
| 2 | Usage error or status 400, 413 or 415 |
| 3 | Status 401, 403 or 404 |
| 4 | Status 409 |
| 5 | Other failures including throttling, local I/O and service failures |
| 6 | Write outcome uncertain |

The CLI preserves reported Pages 4xx errors. Network failures, invalid replies and upstream 5xx responses can become `unavailable` for reads or `uncertain_outcome` for writes. For an operation with a UUID the CLI can query the receipt before reporting uncertainty. The following client codes use equivalent statuses for exit handling.

| Code | Status | How to respond |
| --- | --- | --- |
| `uncertain_outcome` | 503 | Check the original receipt. For a transfer, inspect `get_upload` before resending identical bytes. |
| `request_failed` | 4xx | A rejection lacked a usable code. Check the route and proxy response. |
| `manifest_mismatch` | 409 | The server's sealed manifest differs from the local snapshot. Stop, verify files, hashes and destination, then stage a clean package. |
| `io_error` | 500 | Check the reported I/O error, file ownership, permissions and available disk space on the affected machine. |

## Requests and authentication

| Code | HTTP | How to respond |
| --- | --- | --- |
| `invalid_request` | 400 | Confirm the route in `pages contracts`. Check required fields, UUIDs, values and duplicate keys against the [agent schemas](../../tests/mcp-fixtures/agent-contracts.json). Send mutation fields in the JSON body. For MCP, check the protocol header and omit session IDs. |
| `unauthorized` | 401 | Check the bearer, expiry and revocation. Use one bearer with no cookies. OAuth access tokens must match the REST or MCP resource. A site can disable personal API tokens. |
| `forbidden` | 403 | Check credential scope, project selection, current role and site policy. For browser writes, reload to renew the session's CSRF token and verify the configured origin. |
| `not_found` | 404 | Confirm the path, ID and current access. Pages also hides inaccessible resources. Agents can look up submissions on behalf of their own account. To read another author's numbered versions, use `source` with current edit access. Private working drafts remain inaccessible to agents. Check a sharing link for expiry or revocation. |
| `password_incorrect` | 403 | Check the current password before changing it. |
| `reauthenticate` | 403 | Sign in again. Review and complete the sensitive action within five minutes. |
| `method_not_allowed` | 405 | Check the verb in the [operation map](agents.md#operation-map). Use POST for MCP. |
| `not_acceptable` | 406 | Include both `application/json` and `text/event-stream` in the MCP Accept header. |
| `unsupported_media_type` | 415 | Send UTF-8 `application/json` for API objects and uncompressed MCP requests. Raw upload bytes require `application/octet-stream`. |
| `too_large` | 413 | Reduce the request body. MCP and ordinary API JSON writes are capped at 1 MiB. Use a staged upload for larger packages. |
| `rate_limited` | 429 | Wait a few minutes before trying again. |
| `sign_in_busy` | 429 | Too many Microsoft sign-ins are pending. Wait before starting another sign-in. |

For OAuth, verify the issuer, resource and project selection. Check the [authorization and token exchange](../operators/oauth.md#authorize-a-client). If the CLI cannot sign in, clear any personal API token settings and retry `pages login`. A disconnected grant requires fresh consent.

## OAuth

Authorization, token and revocation responses use OAuth error names. For example, the token endpoint can return HTTP 400 with `{"error":"invalid_grant"}`. A browser denial returns to the registered callback with `error=access_denied`. Check the issuer and state before interpreting the result. The [OAuth runbook](../operators/oauth.md) gives the request fields, lifetimes and registration rules.

| OAuth error | How to respond |
| --- | --- |
| `access_denied` | The person declined authorization. Stop and let them decide whether to start again. |
| `invalid_client` | HTTP 401 at a token endpoint. Check the registered ID, enabled state and client authentication. Use the confidential client’s secret only on the server. |
| `unsupported_response_type` | Send `response_type=code` to the authorization endpoint. Use query parameters for the callback. |
| `unsupported_grant_type` | Use `authorization_code` for the first exchange or `refresh_token` to rotate a token pair. |
| `invalid_scope` | Request distinct space-separated scopes allowed by the registration. The choices are `browse`, `source`, `submit`, `activate` and `organize`. Include `submit` whenever requesting `activate`. |
| `invalid_target` | Use the exact management origin followed by `/api/v1` for REST or `/mcp` for MCP throughout the grant. |
| `invalid_grant` | A code or refresh token may have expired, been revoked or already been used. Check the callback and PKCE verifier, then start a new authorization. A confirmed replay of a code or rotated refresh token revokes the connection. |
| `temporarily_unavailable` | HTTP 429 when a [request limit](../operators/oauth.md#check-the-installation) is reached. Sign in to Pages first to use your own allowance if the anonymous queue is busy. If already signed in, wait for your limit to reset or finish an existing request. |
| `server_error` | Check site readiness. Reconnect if a code or refresh token may have been consumed. |

For OAuth `invalid_request`, check duplicate or missing fields, S256 PKCE, the registered callback and the form encoding. The CLI translates a rejected grant to `unauthorized`, a denied connection to `forbidden` and malformed requests to `invalid_request`. Retry a refused connection or throttled request after the service recovers. If a response was lost and the CLI cannot tell whether the token rotated, run `pages login` again and check **Connected apps** for any unused grant. If logout cannot confirm revocation, the saved connection remains available for a logout retry.

## Library, sharing and publishing

For conflicts, reload the current state and compare it with your planned change. Check the audience and the content before retrying. Use a fresh operation ID if you change the request. See the [library](library.md), [sharing](sharing.md) and [viewer](viewer.md) references.

**Which number changed?** Run `pages get --page "$PAGE_ID" --json` for active page metadata. For a page awaiting its first activation, check the saved version's status. Use `pages list-versions --page "$PAGE_ID" --json` with `source` access to inspect history. The [version and activation model](../../design/publishing.md#versions-and-activation) distinguishes three checks.

| Action | Precondition | Example after someone activates v1, then v2, then v1 again |
| --- | --- | --- |
| Save a new version | Current active number, `expected_active_version` | `--expected-active-version 1`. Use `none` before first activation. |
| Activate a version | Current activation counter, `expected_activation` | `--expected-activation 3`. An agent's version must also have been saved against counter 3. |
| Rename or move | Item's current `version` | Reload the item. Its concurrency value is independent of the active version and activation counter. |

| Code | HTTP | How to respond |
| --- | --- | --- |
| `title_unavailable` | 409 | Choose a different sibling name. A reserved name may belong to an item you cannot see. If this happens on first activation, rename the saved page and try again. |
| `already_exists` | 409 | Check for an existing entry before creating another. |
| `version_conflict` | 409 | Reload the affected item or record and apply your edit to its current version. |
| `reference_changed` | 409 | Reload related records and select an available target. |
| `access_conflict` | 409 | Reload the project's `access_version`. Review membership, grants, ownership and agent activation rules before saving. |
| `last_active_owner` | 409 | Keep at least one active person as Owner of a shared project. Add an active replacement before or while removing the last Owner. Groups can grant Viewer or Editor access. |
| `preview_stale` | 409 | Generate a new preview, check its impact and confirm again. |
| `owner_required` | 403 | The move changes inherited access or effective agent activation policy. Ask a project Owner to inspect and perform the move. |
| `folder_cycle` | 409 | Choose a destination outside the folder and its descendants. |
| `same_folder` | 409 | Choose a different destination or leave the item where it is. |
| `transfer_blocked` | 409 | Resolve never-activated versions, working drafts, active uploads and nested Trash batches in the subtree before transferring it. |
| `trash_empty` | 409 | Refresh Trash. There is nothing left to empty. |
| `active_version_conflict` | 409 | Preserve your changes, compare them with the active version and reapply them. A working draft can also be stale after a rollback. Save the reconciled draft against the current page before creating a version. |
| `version_changed` | 409 | Reload the specific working draft or version and verify its state and manifest hash. Check whether another session replaced the draft before saving or discarding. |
| `activation_conflict` | 409 | Check whether the target is already active. If the counter changed, compare the selected version with the current page. An agent cannot activate a version based on an earlier counter, even after a rollback. Ask an editor to decide or save reconciled content as a new version. |
| `activation_denied` | 403 | Agents may activate only a never-activated version saved by the same credential. Check `submit` and `activate`, current edit access and the nearest page, folder or project rule. Shared projects also require the site setting to allow agent activation. A person with edit access can activate an eligible version or roll back. |
| `author_blocked` | 403 | A disabled or blocked author or a security revocation of the submitting credential prevents first activation. Resolve the block or have an authorized editor inspect the content and save a new version. Routine sign-out or token rotation leaves human activation available. |
| `active_version_changed` | 409 | Reload the viewer to open the current active version. |
| `version_unavailable` | 409 | Select an available version that has been active for the snapshot link. |
| `package_changed` | 409 | Reload the page and verify the selected package and target before retrying. |
| `package_withdrawn` | 409 | Select a safe version or save a corrected package. Withdrawal applies to identical packages on the same page, including copies under other numbers. |
| `index_changed` | 409 | Search indexing changed during the operation. Refresh and try again. |

## Uploads and storage

Check the [package rules and upload sequence](packages.md). Reservations last 30 minutes. Preserve the manifest and original bytes until the final submission is confirmed.

| Code | HTTP | How to respond |
| --- | --- | --- |
| `package_too_large` | 413 | Use 1 to 256 files, at most 10 MiB per file and 25 MiB total. Stage packages over 48 KiB. Each chunk can carry up to 48 KiB of decoded data. |
| `package_limit` | 413 | Reduce the file or package to the installation's configured limit. |
| `upload_busy` | 429 | All transfer slots are busy. Wait and reduce simultaneous uploads. |
| `upload_quota` | 429 | Finish outstanding uploads or wait for expiry. Each person can have 16 outstanding uploads totaling up to 256 MiB across credentials. |
| `upload_timeout` | 408 | The byte stream stalled. Restart the same transfer with the same upload ID and identical bytes while it remains valid. |
| `upload_expired` | 409 | Check the final submission receipt. Once you confirm nothing committed, start a new upload. Use a fresh operation UUID when saving with the replacement upload. |
| `chunk_conflict` | 409 | The same index already holds different bytes. Verify the original inputs and start a new upload. |
| `upload_incomplete` | 409 | Check `get_upload`, send missing chunks and seal again. |
| `upload_unsealed` | 409 | Seal the complete upload and verify its manifest before submitting. |
| `upload_consumed` | 409 | The upload has already been submitted. Retrieve the original operation receipt. |
| `submission_rate` | 429 | The account reached 120 submissions per minute. Wait for capacity and slow the sending job. |
| `project_quota` | 429 | The project would exceed 2 GiB of retained logical package files. Ask the owner to review storage. Drafts and Trash count. Emptying Trash permanently removes its contents. |

## Microsoft sign-in and directory refresh

Interactive Microsoft sign-in failures can redirect to `/?auth_error=microsoft`. Start a fresh sign-in and leave the previous callback URL private. Administrators can check the directory status and [Microsoft Entra setup](../operators/entra.md). The table includes directory observations stored as `last_error_code`. Rows marked *Status only* describe local directory state.

| Code | HTTP | How to respond |
| --- | --- | --- |
| `microsoft_sign_in_required` | 403 | The account holder should sign back in to Pages with Microsoft to refresh access, then retry the agent operation. |
| `microsoft_token_invalid` | 401 | Start a fresh Microsoft sign-in. If verification still fails, check tenant, application registration and server time. |
| `microsoft_configuration_required` | 503 | Configure the certificate, private key and flow key on the server. |
| `microsoft_configuration_changed` | 503 | A local administrator should verify the updated certificate and save Microsoft settings. |
| `microsoft_client_authentication` | 503 | Verify the certificate and corresponding private key used to sign the client assertion. |
| `microsoft_discovery_invalid` | 503 | Verify the tenant and Microsoft discovery endpoints against the registration. |
| `microsoft_access_denied` | 503 | Microsoft rejected the upstream request. Check client credentials, Graph permissions and administrator consent. |
| `microsoft_unavailable` | 503 | Check outbound connectivity and Microsoft service availability. Try again after the dependency recovers. |
| `directory_changed` | 409 | Reload Microsoft settings and review the new configuration before continuing. |
| `refresh_unavailable` | 409 | Check the user's status and next eligible directory refresh time. |
| `directory_throttled` | 503 | Microsoft throttled the request or asked Pages to wait. Respect the next scheduled refresh. |
| `directory_incomplete` | 503 | A directory result was partial, invalid or too large. Check Graph access and wait for a complete refresh. |
| `directory_object_missing` | 503 | Verify the configured tenant and object IDs. A confirmed missing user can instead appear as blocked in directory status. |
| `directory_group_invalid` | 400 as `invalid_request` | Choose an enabled security group with visible membership in the configured tenant. |
| `directory_blocked` | Status only | Check whether the Microsoft account was disabled or removed before requesting a refresh. |
| `groups_absent` | Status only | Check that group claims are configured or use Graph refresh. |
| `groups_invalid` | Status only | Inspect the group claim configuration and sign in again for a complete observation. |
| `groups_overage` | Status only | Microsoft omitted the list because of group overage. Configure Graph refresh to obtain complete membership. |

## Administration and service health

| Code | HTTP or equivalent | How to respond |
| --- | --- | --- |
| `settings_changed` | 409 | Reload site settings and compare changes before saving again. Use the current `policy_version` for the shared project activation setting or `access_version` for general site settings. |
| `last_administrator` | 409 | Keep an active local recovery administrator. Set up and verify another local administrator before removing access. |
| `resume_unavailable` | 409 | Verify the owner's account and suspended personal library before resuming sharing. |
| `recovery_closed` | 409 | Inspect the existing recovery decision. |
| `recovery_stale` | 409 | Review the current owner, proposed recipient and project state. Request a fresh recovery if still needed. |
| `operator_unchanged` | 409 | Check the operator binding. Follow the [recovery procedure](../operators/recovery.md) with a fresh enrollment or replacement key. |
| `database_incompatible` | 503 | Check the reported reason and [PostgreSQL requirements and migrations](../operators/postgres.md) before bringing the service online. |
| `unavailable` | 503 | Check the management origin, proxy, service readiness and database connectivity. For the CLI, check access to the OAuth endpoints as well. |
| `internal` | 500 | Record the request ID and contact the operator. Check the receipt before retrying a write. |

Some responses contain only an HTTP status. Check the URL and method on a bare 404 or 405. An asset request returning 416 needs a valid byte range. Check the size in `Content-Range` or request the full asset. A 503 from `/ready` warrants a check of the [service and dependencies](../operators/installation.md).

When asking for help, include the timestamp, command or operation name, route, status, error code, request IDs and any operation UUID. Keep bearer values, passwords, cookies, callback URLs, sharing links and page contents private.
