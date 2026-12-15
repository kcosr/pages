# Operate Pages through Agent Access Broker

Use the **MCP HTTP import** with a dedicated catalog credential and one execution credential per person. This configuration was exercised with Agent Access Broker and `agent-access` at `5bd3d1b2247358531639fbce150072ddc7235ec0`. Pages uses its own PostgreSQL database. Keep Broker’s store, signing keys, user directory and deployment identity separate.

Broker authenticates the agent, checks its action grant and execution context, then supplies the selected person’s upstream Pages bearer. Pages checks the bearer owner’s current account, project selection, permissions, revision and review policy. A Broker grant covers an entire action. Enforce project and item boundaries in Pages. A Microsoft browser session grants no direct authority to an agent. A shared upstream token would attribute every proposal to the same owner.

## 1. Protect the private listener

Add two settings to the existing `pages.toml`. Use a host distinct from the management and content hosts and a free, dedicated loopback port.

```toml
broker_origin = "https://pages-agent.example.org"
broker_bind = "127.0.0.1:3010"
```

- Configure an authenticated private reverse proxy for that origin. Permit only the intended Broker workload, using a private network and verified client identity. Forward only `POST /mcp` to the loopback listener. Keep public API, browser and viewer routes on their own listeners.
- Configure `PAGES_BROKER_PROXY_KEY_FILE` in Pages with a random secret of at least 32 printable bytes. Use a value independent of `PAGES_PROXY_KEY_FILE`. Strip incoming `X-Pages-Proxy-Key` at the proxy and set it from that private secret on the protected hop. Preserve the exact configured Host and the upstream Authorization bearer. Reject or strip identity and forwarding headers. Do not select the private listener based on any caller-provided user, route or role header.
- Use verified TLS from Broker to the proxy. Exclude bearer, proxy key, request bodies, uploaded data and cookies from logs. Pages accepts local HTTP without proxy keys only for isolated development. Keep the host boundary private in that case.
- Run `pages --config pages.toml config check` using the runtime environment and restart the service. Check the private listener with a dedicated test identity. Unauthenticated requests, direct tokens at the private listener and Broker tokens at the management listener must fail. Do the origin, management sign-in, viewer and health checks independently.

## 2. Register and review the import

Enable the approved endpoint in Broker. Preserve existing approved endpoints when adding this service. The following excerpt only covers the import controls.

```toml
[imports]
enabled = true
allowed_kinds = ["mcp_http"]
allowed_endpoints = ["https://pages-agent.example.org/mcp"]
```

Use the Broker administrator UI or authenticated admin API. For browser sessions, follow Broker’s Origin, CSRF and request-ID requirements. The isolated [integration fixture](../../tests/broker_fixture.py) shows exact API requests with disposable credentials. Its local test settings are unsuitable for deployment.

1. In Pages as an administrator, choose **Account and tokens → New token → Broker → Discovery only**. Give the credential a short expiry and a descriptive label. It lists the complete catalog and cannot invoke tools.
2. Create a draft import at `POST /v1/admin/imports`. The example selects a separate discovery slot and personal token execution.

```json
{
  "service": "pages",
  "displayName": "Pages",
  "adapterKind": "mcp_http",
  "endpoint": "https://pages-agent.example.org/mcp",
  "connectionSettings": {},
  "executionBindings": [{
    "ownerMode": "per_user",
    "mechanism": "static_token",
    "delivery": {"kind": "bearer"},
    "status": "configured"
  }],
  "discovery": {"kind": "slot"}
}
```

3. For each change use `expectedVersion` from the latest `service.version` and `expectedCatalogRevision` from `catalogRevision`. Supply the administrator’s dedicated discovery token through `PUT /v1/admin/imports/pages/credentials/discovery`. Use a secret input, never a token in a shell argument. Run `POST /v1/admin/imports/pages/discover`. Pages supports the `2025-11-25` profile. A newer-version probe can receive HTTP 400 before the tested client negotiates that profile.
4. Compare returned input and output schemas with the [agent catalog](../../tests/mcp-fixtures/agent-contracts.json). Review every selected action. Keep the service ID `pages` and use each tool’s exact name as its action ID. For example, a selection has the shape `{"source":{"toolName":"update_page"},"action":"update_page","readOnly":false}`.
5. Send `POST /v1/admin/imports/pages/accept` with the current versions, `manifestHash` from the reviewed preview and the selected `selections`. Enable via `POST /v1/admin/imports/pages/status` with fresh versions and `status` set to `enabled`.
6. Create narrow grants for approved subjects and execution contexts. Choose `per_user` credentials, an allowed service of `pages` and appropriate read or write capability on the invoking identity. Confirm both the grant and the incoming credential authorize the selected actions. Deny unknown subjects by default.

| Workflow | Read-only actions | Write-capable actions |
| --- | --- | --- |
| Verify a personal credential | `check_connection` | |
| Browse | `list_projects`, `list_items`, `search_pages`, `get_page` | |
| Read previous publications | `list_revisions`, `read_page_files` | |
| Submit and recover | `get_submission`, `get_operation` | `create_page`, `update_page` |
| Transfer packages above 48 KiB | `get_upload` | `start_upload`, `put_upload_chunk`, `seal_upload` |
| Optional organization | `get_operation` | `create_folder` |
| Optional restore | `list_revisions`, `get_submission`, `get_operation` | `restore_revision` |

Select only the actions a workflow needs. Include `get_operation` for retries. Choosing a project by name or resolving a folder path requires browse actions. Pages excludes human decisions, sharing, moving, deleting and administration from the import. See the [operation map](../reference/agents.md) for upstream token scopes.

## 3. Connect each person

Each person creates a **Broker** route credential in Pages for the required projects and saves it under their own Pages connection on Broker’s Credentials screen. Use the token profile and verify it. Through the personal API, use `PUT /v1/credentials/connections/pages` followed by `POST /v1/credentials/connections/pages/verify`. Never assign the discovery credential to this connection. If you require managed automation, disable **direct** agent access in Pages settings after verification. This blocks direct token issuance and use at both REST and MCP, including existing credentials.

The following Pages client profile points to the person’s existing `agent-access` configuration. Supply the Pages profile with `--profile` or `PAGES_PROFILE`.

```toml
via = "broker"

[broker]
service = "pages"
config = "/home/example/.config/agent-access/client.toml"
```

Only if the accepted Broker IDs differ, set `[broker.actions]` with entries like `list_projects = "approved_projects"`. The keys are Pages tool names, the values are reviewed Broker action IDs. Every action must map to a different ID. An omitted mapping uses the original tool name.

The referenced `agent-access` configuration can use a separate Broker bearer file. Grant only the required service and execution contexts. Keep it private to the agent’s operating system identity.

```toml
[service]
url = "https://broker.example.org"

[identity]
header = "Authorization"
scheme = "Bearer"
disabled = false
token_file = "/run/secrets/broker-agent"
```

## 4. Verify the route

Use a trusted `agent-access` executable on PATH. Clear direct Pages settings. For an existing import, discover and accept the read-only `check_connection` action and grant it to the intended callers. On the new token’s row in **Account and tokens**, choose **Test connection**. Set `TOKEN_ID` to the public UUID from the displayed command. Keep the bearer secret in Broker.

```sh
unset PAGES_URL PAGES_TOKEN PAGES_TOKEN_FILE
export PAGES_PROFILE="$HOME/.config/pages/managed.toml"
pages check-connection --via broker --token-id "$TOKEN_ID" --json
```

Expect `{"verified":true,"ingress":"broker"}` on stdout and a Broker request ID on stderr. Pages compares the authenticated credential to the exact UUID supplied. A different token for the same person fails too. On a mismatch, check the personal binding before revoking the previous token. The CLI also rejects a reply for the wrong route.

Any personal agent scope is sufficient. This check grants no project access and requires no Browse permission. A browser session or a catalog credential cannot run it. For a scoped Broker MCP client, call `check_connection` with `{"inputs":{"token_id":"<public UUID>"}}` as the arguments. The generic Broker invocation takes `{"token_id":"<public UUID>"}` as its input.

Next check [the user workflow](../guide/broker.md) with a fully scoped account, then with an account restricted to a different project.

```sh
pages projects --json
pages publish ./log --name "Observation log" --draft-only --json
pages receipt --operation "$OPERATION_ID" --json
pages status --submission "$SUBMISSION_ID" --json
```

Use the IDs printed by the publication for the last two commands. Confirm the library, review URL, token label, pending status and unchanged live revision. Confirm that the other person cannot retrieve the first person’s private page. Check a denial, a disconnected personal credential and an offline Broker. No operation should switch to direct access.

Three additional clients reach the same import.

| Client | Invocation |
| --- | --- |
| Scoped HTTP MCP | Connect to `https://broker.example.org/mcp/pages` with Broker credentials. For `tools/call` use `{"name":"list_projects","arguments":{"inputs":{}}}`. Respect the session ID sent by Broker. |
| Scoped stdio | Start `agent-access --config "$CLIENT_CONFIG" mcp serve --service pages` and use the same tool arguments |
| Generic invocation | Run `agent-access --config "$CLIENT_CONFIG" invoke pages.list_projects --input-file "$INPUT"` with a private JSON file containing `{}`, or use Broker’s `POST /v1/invoke/pages/list_projects` |

For generic invocation inspect `result.upstreamMcp.structuredContent`. For scoped MCP this envelope sits in the MCP result’s `structuredContent`. Check the decision, `isError` and Pages receipt. An `applied_unverified` Broker result may represent a pending draft. Record the Pages operation UUID and the Broker request IDs shown on stderr. Do not infer publication from delivery or a client-supplied identity header.

## 5. Maintain and troubleshoot

- **Catalog changes.** Manually discover after an upgrade. Compare schemas, behavior and read/write classifications. Broker quarantines missing or changed actions after a complete refresh. Review affected grants and accept changes explicitly. Refresh conflicting versions and review the new preview before acceptance. Repeat this process after rolling back.
- **Credential rotation.** Finish uploads. Create a replacement token while the old one is still valid, update the personal binding in Broker, and run the [route check](#4-verify-the-route) with the replacement UUID. Revoke the old credential after the check succeeds. A replacement with current access under the same owner can read prior receipts. For discovery rotation, replace the dedicated slot, repeat discovery and review any changes. A suspected compromise requires immediate revocation and an explicit review of pending submissions.
- **No result after dispatch.** Preserve `operation_id`. Look up `get_operation` through the original route. Check `get_submission` for current status. An uncertain dispatch is never retried automatically with a new key. If no receipt exists, confirm access before repeating exactly the same input and original key. Handle `operation_mismatch` as a conflict. If the Broker is down, keep browser access available and wait for managed access to recover.
- **Transfer limits.** An encoded full chunk already occupies 65,536 characters before its JSON envelope. Allow request and response overhead, the full catalog and a 256-entry manifest. Each action has its own 90-second CLI deadline. The CLI uses at most three concurrent chunks, private temporary input files and bounded admission backoff. Reserve enough action quota for the requested throughput. A 25 MiB transfer needs 534 chunk calls plus reservation, status, sealing and submission. A lower installation file or package limit still applies.
- **Missing tools or denied access.** Check the accepted manifest, quarantined actions, user grant, execution context, incoming token class, selected personal credential, Pages account, project list and current role. Look for expired credentials or required Microsoft sign-in. Never resolve the problem by adding a shared upstream bearer.

## Isolated verification

Supply matching `agent-access` and `agent-access-broker` binaries, Python 3 and local PostgreSQL tools. The opt-in test starts disposable loopback services with synthetic users, separate Broker storage and a fresh Pages database. It uses the real import and command-line clients. A test-only schema change during the final refresh exercises quarantine.

```sh
export PAGES_TEST_PG_BIN=/opt/postgresql/bin
export PAGES_TEST_BROKER_BIN=/opt/agent-access/bin
PAGES_TEST_BROKER_BENCH=1 cargo test --locked --test broker_live -- --ignored --nocapture
```

Omit `PAGES_TEST_BROKER_BENCH` for the shorter test. The fixture checks the following outcomes on the tested Broker revision.

- Real HTTP and stdio clients list and invoke accepted actions. A full catalog import has 17 actions. Both clients verify the expected token UUID. The first user creates a private page and submits a pending update. The second user cannot see that page or its submission and receipt.
- Before rotation, the replacement UUID fails verification. After changing the personal binding, the replacement succeeds and the original UUID fails even while both tokens are valid. The second user can check a submit-only credential without Browse and loses this ability when the credential is revoked.
- A separate authenticated browser session publishes v2. The managed client sees the new status and the original pending receipt. Search reflects the new version, a temporary team grant and its removal.
- A replacement personal token recovers the same completed operation. Changing its input returns a conflict. Revocation, grant removal, disconnection, a quarantined schema change and an offline Broker all block the affected calls. Disabling direct access also blocks direct REST and MCP publications with each token class.

The times below measure three local debug runs of the CLI publication command. Each used three concurrent chunks at most, verified the published manifest and byte count afterwards, and left no input files in the temporary directory. The large case adds synthetic text assets to the same guide to reach one byte below the 25 MiB ceiling.

| Package | Bytes | Chunk calls | Run 1 | Run 2 | Run 3 |
| --- | ---: | ---: | ---: | ---: | ---: |
| Single HTML | 14 | 0 | 0.23 s | 0.16 s | 0.18 s |
| Multi-image guide | 196,138 | 4 | 1.24 s | 0.76 s | 1.78 s |
| Near package limit | 26,214,399 | 534 | 31.67 s | 23.77 s | 29.81 s |

These loopback measurements used the pinned debug binaries, a disposable managed store, a dedicated Broker invocation limit of 2,000 per minute, and PostgreSQL 16 for Pages. They exclude setup, discovery and production proxy latency. Measure again with the intended network, limits and credential service.
