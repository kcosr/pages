# Local implementation references

[Pages design](../DESIGN.md) · [Access](access.md) · [Publishing](publishing.md) · [Storage](storage.md)

Source review on 15 December 2026. Source paths below identify files from the reviewed worktrees. Use the recorded commits if a worktree is retired. These are reference designs and possible extraction points. Pages has no dependency on those installations or their databases.

## Agent Dispatch

Reviewed Dispatch main (`agent-dispatch/agent-dispatch/README.md`) at `4f468108ba847f32ace519a0b662af2c76a070b9`. It is TypeScript with SQLite. Reuse the user experience, contracts and test scenarios in Pages. Keep policy and storage implementation native to the Pages service.

| Reference | Recommendation for Pages |
| --- | --- |
| Project role sources (`agent-dispatch/agent-dispatch/src/db/access/projects.ts`), effective groups (`agent-dispatch/agent-dispatch/src/db/access/context.ts`), role capabilities (`agent-dispatch/agent-dispatch/src/model/access.ts`) | Use personal and shared projects, direct and group grants, highest role and explainable access. Add narrower item sharing. Omit blanket administrator and all-project access. |
| Access popover (`agent-dispatch/agent-dispatch/web/pages/admin/UserProjectAccess.tsx`), move preview (`agent-dispatch/agent-dispatch/src/engine/operations/jobMove.ts`), members (`agent-dispatch/agent-dispatch/web/pages/members/MembersPage.tsx`) | Surface every reason someone has access. Preview audience and history changes, then recheck under lock. |
| Authentication (`agent-dispatch/agent-dispatch/src/http/auth.ts`), token creation (`agent-dispatch/agent-dispatch/src/db/access/tokens.ts`), Microsoft callback (`agent-dispatch/agent-dispatch/src/http/microsoftRoutes.ts`), sign-in persistence (`agent-dispatch/agent-dispatch/src/db/access/signIn.ts`) | Separate session and token paths. Reject mixed credentials, bind a one-time callback to its browser and recheck current identity after external I/O. Add per-project token scopes. |
| Directory refresh (`agent-dispatch/agent-dispatch/src/engine/directoryRefresh.ts`), database fencing (`agent-dispatch/agent-dispatch/src/db/access/directory.ts`), Microsoft client (`agent-dispatch/agent-dispatch/src/auth/microsoft.ts`) | Preserve local versus external evidence, sequence updates and directory blocks. Use targeted group checks for Graph. Expire sign-in group claims according to the configured lifetime. |
| MCP contract (`agent-dispatch/agent-dispatch/docs/mcp.md`), adapter (`agent-dispatch/agent-dispatch/src/http/mcp.ts#L437`), activation (`agent-dispatch/agent-dispatch/src/api/routes.ts#L278`), draft revision check (`agent-dispatch/agent-dispatch/src/db/catalog/jobs.ts#L247`) | Job tools return a review URL and activation needs a session. Apply that pattern to Pages. Dispatch also has ordinary write routes (`agent-dispatch/agent-dispatch/src/http/routes/jobs.ts#L124`). Enforce Pages gating centrally across every route and restore. |
| Diff utility (`agent-dispatch/agent-dispatch/web/lib/lineDiff.ts`), diff tests (`agent-dispatch/agent-dispatch/test/unit/web-line-diff.test.ts`), client snippets (`agent-dispatch/agent-dispatch/web/pages/account/mcpClients.ts`), draft review UI (`agent-dispatch/agent-dispatch/web/pages/jobs/versions.tsx`) | The bounded text diff and client configuration templates are small TypeScript extraction candidates. Check reuse rights and dependencies first. Keep the custom page shell. |
| Browser tests (`agent-dispatch/agent-dispatch/test/browser/job-drafts.spec.ts`), MCP integration tests (`agent-dispatch/agent-dispatch/test/integration/service-mcp.test.ts`), Microsoft fixture (`agent-dispatch/agent-dispatch/test/helpers/fakeMicrosoft.ts`) | Translate stale-review, credential revocation, token misuse, callback replay and group changes into Pages tests. |
| Guide authoring (`agent-dispatch/agent-dispatch/help/README.md`), capture command (`agent-dispatch/agent-dispatch/scripts/capture-help-screenshots.mjs`), browser scenarios (`agent-dispatch/agent-dispatch/test/browser/help-guides.spec.ts#L545`) | Follow the pattern of bundled Markdown and explicit screenshot generation against real browser fixtures. Add numbered circles and highlights tied to the actual controls. Verify committed documentation without rewriting it. |

Dispatch also calls Broker (`agent-dispatch/agent-dispatch/src/sources/brokerCaller.ts`) from jobs. Pages can initially be an upstream tool service. It does not need to store Broker refresh credentials or provide an agent execution engine.

## Agent Access Broker

| Local source | Revision reviewed | Relevance |
| --- | --- | --- |
| Main (`shared-access-runtime/agent-access-broker/README.md`) | `5bd3d1b2247358531639fbce150072ddc7235ec0` | Stable checkout. The PostgreSQL work below was still in review. |
| Managed PostgreSQL, #167 (`shared-access-runtime/worktrees/broker-managed-postgresql/agent-access-broker/docs/database.md`) | `fe361ac8a5e7bd5531d70e12f414ee39faa10d1a` | Schema 001. Includes main through #168. |
| Request snapshots, #169 (`shared-access-runtime/worktrees/broker-request-snapshots/agent-access-broker/docs/database.md`) | `8245031c65bb79943b3658d524ac0049692d3408` | Latest local PostgreSQL work. Descends from #167 and adds revisions 002 and 003, including request snapshot coverage. |

The following paths use **#169**. Its database and access snapshots are specific to Broker. A Pages content snapshot has a different lifetime and authorization model.

| Source | What to use |
| --- | --- |
| PostgreSQL operations (`shared-access-runtime/worktrees/broker-request-snapshots/agent-access-broker/docs/postgresql-commands.md`), ledger (`shared-access-runtime/worktrees/broker-request-snapshots/agent-access-broker/crates/agent-access-core/src/postgresql/schema/ledger.rs`), transaction driver (`shared-access-runtime/worktrees/broker-request-snapshots/agent-access-broker/crates/agent-access-core/src/postgresql/driver/transaction.rs`) | Adopt explicit migrations, checksums, role separation, schema verification and uncertain-commit handling. Use SQLx for Pages. Leave Broker's custom `tokio-postgres` driver, lease machinery, SQLite import and build approvals in Broker. |
| Test process (`shared-access-runtime/worktrees/broker-request-snapshots/agent-access-broker/scripts/local_postgresql.py`), Rust harness (`shared-access-runtime/worktrees/broker-request-snapshots/agent-access-broker/crates/agent-access-core/src/postgresql/test_support.rs`) | Adapt private temporary PostgreSQL, clean environment, synthetic TLS, SCRAM, split roles and teardown. Exclude Broker-specific schema and configuration. |
| OIDC validation (`shared-access-runtime/worktrees/broker-request-snapshots/agent-access-broker/crates/agent-access-core/src/microsoft_oidc.rs`), ID tokens (`shared-access-runtime/worktrees/broker-request-snapshots/agent-access-broker/crates/agent-access-broker-host/src/oidc_id_token.rs`), Graph helpers (`shared-access-runtime/worktrees/broker-request-snapshots/agent-access-broker/crates/agent-access-core/src/microsoft_oidc/directory.rs`) | Assess extracting `validate_microsoft_oidc_identity`, `classify_microsoft_groups` and request validation with tests. Broker uses `openidconnect`. Keep independent client registration, keys, membership policy and database. Preserve the MIT notice (`shared-access-runtime/worktrees/broker-request-snapshots/agent-access-broker/LICENSE`) for reused code. |
| OIDC fixtures (`shared-access-runtime/worktrees/broker-request-snapshots/agent-access-broker/crates/agent-access-broker-host/src/tests/microsoft_oidc.rs`), Graph tests (`shared-access-runtime/worktrees/broker-request-snapshots/agent-access-broker/crates/agent-access-broker-host/src/tests/microsoft_directory.rs`) | Reuse signed token, key rotation, overage, callback replay, stale response and incomplete membership cases. The OAuth provider stub (`shared-access-runtime/worktrees/broker-managed-postgresql/oauth-provider-stub/README.md`) at `49283d250414` lacks OIDC discovery, JWKS and ID token coverage. |
| Imported services (`shared-access-runtime/worktrees/broker-request-snapshots/agent-access-broker/docs/imported-services.md`), MCP (`shared-access-runtime/worktrees/broker-request-snapshots/agent-access-broker/docs/mcp.md`), upstream adapter (`shared-access-runtime/worktrees/broker-request-snapshots/agent-access-broker/crates/agent-access-mcp-upstream/src/lib.rs`), integration tests (`shared-access-runtime/worktrees/broker-request-snapshots/agent-access-broker/crates/agent-access-broker-host/src/tests/imports_mcp.rs`) | Use the existing MCP importer directly. It supports `2026-07-28` and `2025-11-25`, reviewed action grants and personal credentials. Test discovery, transport negotiation, denied actions, missing credentials, tool refresh, draft receipts and revocation in flight. |

### Microsoft configuration

Match Broker's Microsoft settings (`shared-access-runtime/worktrees/broker-request-snapshots/agent-access-broker/docs/configuration.md#L1178`) for sign-in group lifetime, Graph cadence, login flow limits and mapped first-login admission. For Graph-off deployments use the behavior of Broker with membership renewal disabled (`shared-access-runtime/worktrees/broker-request-snapshots/agent-access-broker/docs/operator-guide.md#microsoft-membership-renewal`). Pages excludes offline scopes and user refresh credentials entirely. With Graph on, synchronize in the background using app credentials. The [Pages design](access.md#microsoft-settings) specifies its targeted group queries and source-change rules.

### Routing alternatives

| Option | Assessment |
| --- | --- |
| Direct HTTP, CLI and MCP | Simplest personal setup. Pages owns tokens and authorization. |
| Imported MCP | Recommended managed route. Broker owns invocation policy and upstream credential custody. Pages enforces per-project and per-item rights and final publication. |
| Imported OAuth (`shared-access-runtime/worktrees/broker-request-snapshots/agent-access-broker/docs/imported-oauth.md`) | Later option when an upstream delegated OAuth resource and audience exist. An Entra browser session alone cannot satisfy this contract. |
| OpenAPI import (`shared-access-runtime/worktrees/broker-request-snapshots/agent-access-broker/docs/imported-openapi.md`) or HTTP gateway (`shared-access-runtime/worktrees/broker-request-snapshots/agent-access-broker/docs/http-gateway-setup.md`) | Consider for clients requiring native HTTP through Broker. A gateway uses its own listener and has no corresponding executable MCP tools. Avoid exposing duplicate write routes in the initial deployment. |
| Access-key resolution (`shared-access-runtime/worktrees/broker-request-snapshots/agent-access-broker/docs/http-api.md#L4723`) or application introspection (`shared-access-runtime/worktrees/broker-request-snapshots/agent-access-broker/docs/applications.md#L555`) | Key resolution would require a trusted caller, explicit identity mapping, expiry and revocation handling. It gives no per-action MCP decision. Application introspection supplies no usable user identity for Pages login. |
| Native provider SDK (`shared-access-runtime/worktrees/broker-request-snapshots/agent-access-broker/docs/provider-sdk.md#L2487`) | Consider only if Broker itself must model project resources. Adds a compiled provider, containment logic and a second policy surface to maintain. |

## Inference Usage Reporter

Database helper (`shared-access-runtime/inference-usage-reporter/server/db.ts`) at `36d127d2fe614e31760e7b63010e8e90fb38233b` and administrator setup (`shared-access-runtime/inference-usage-reporter/README.md#administrator-setup`) provide a smaller deployment precedent for `DATABASE_URL`, pooling, transactional updates and scoped locking. Borrow the pattern. Provision a separate Pages database and role.

## Management UI

Reviewed `workbench-ui/workbench-ui` at `ab34eb65978f43bf6ce77be19ee2717096cb6b74`. Pages keeps its own React controls and the mockup’s compact toolbar, retractable library and full-height viewer. The kit supports individual imports. Its `scripts/vendor.mjs` copies the complete source, styles and fonts into each consumer for versioning and verification. The current controls offer little reason to maintain that copy.

- **Dialogs and focus.** The kit’s `Modal` and `useFocusTrap` coordinate nested overlays. Pages uses native `showModal()` and restores focus to the opener in [Dialog](../web/src/app/ui.tsx). [Browser tests](../web/test/browser.mjs) check Tab, Escape and focus return over a running page.
- **Menus.** The kit’s `Menu` in `src/components/Popover.tsx` supports anchored placement and arrow keys. [Management](../web/src/app/Shell.tsx) and [item actions](../web/src/library/Manage.tsx) use labeled dialogs with ordinary buttons, so touch and keyboard users get the same choices across screen sizes.
- **Notices.** The kit’s `ToastProvider` supports follow-up actions. Pages keeps retry controls and sign-in prompts beside the affected task. [ShellLayout](../web/src/app/ui.tsx) puts a single brief status message inside the active dialog so [mobile users can read and dismiss it](../web/test/resilience.spec.ts).

## Recommendation on code sharing

Use Broker over its supported protocol first. Prototype extraction of narrowly scoped Rust identity helpers and synthetic tests before adding shared dependencies. Avoid a Pages build that requires sibling worktrees. If a general UI component needs work, change it in [workbench-ui](https://github.com/kcosr/workbench-ui), follow its vendoring script and keep application semantics in Pages. No sibling source was modified or copied into this design.
