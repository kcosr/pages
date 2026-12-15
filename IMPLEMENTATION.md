# Pages implementation and verification

[Repeat the checks](docs/reference/verification.md) · [Install](docs/operators/installation.md) · [User guide](docs/guide/start.md) · [Performance](docs/reference/performance.md)

## Delivery structure

The design baseline is `550f0cec4e94ec548f45dee1772c6e812fb628cf` on `main`. The implementation is the cumulative branch `pages/16-acceptance`. Review that branch against the baseline to see the whole application.

Parallel work on the shared Rust service, management shell, SQL, tests and guides landed together. The numbered branches mark ordered verification points. A feature can appear before its own test milestone. The initial, unpublished snapshots `95a4300` and `4bdf36d` lacked files needed to build independently. Their integrated successor `12ea2ca` and the corrective changes remain in the history. Only the clean, retested tips below were selected for the stack.

## Integrated run · 16

**Development acceptance passed on 15 December 2026.** The clean build of `pages/16-acceptance` at `9935ed1ef8f558b2913aa8f49aec431187a90ab9` descends from `547feec0295ed806e771876b35abdc8f6c240e25`. On PostgreSQL 16.16 with migrations 001–006, `RUST_TEST_THREADS=4 scripts/verify --release` ran from 08:32:39 to 08:41:17 UTC. [The release report](docs/reference/acceptance.md) identifies the source, test profiles, dependency versions, executable, embedded assets, migrations and performance results. The later handoff commit contains documentation only.

The suite passed 126 regular Rust tests, 7 web unit tests and 22 Playwright tests, then exercised the optimized service, all illustrated tasks, the real managed route and the performance and recovery workload. The executable reported 88 registered operations. All 17 tools matched the reviewed schemas for route, method, scope, minimum role and credential class. We compared the report's hashes with the tested files and web bundle manifest.

With 50,000 titles, Chromium showed folder rows in 82.6 ms at p95. Selective and broad search took 32.8 and 239.7 ms at p95 after debounce. Other [shared-host runs](docs/reference/performance.md) varied. Measure again on the target network.

An independent clone from private GitHub passed `git fsck --full`, `npm ci --prefix web` and `npm run guide:check --prefix web`. GitHub rendered the README image and all 103 expected chapter figures with alt text. The release test checked 252 markers. [The visual comparison](docs/reference/guide-review.md) flags all 59 changed figures for human inspection. The [reader exercise](web/test/reader.mjs) ran against the bundled guide with two accounts and a narrow screen. See the [deployment boundary](#acceptance-and-deployment-boundary) before a production decision.

## Reproducible milestone evidence

Each row passed on 15 December 2026 in an independent `git clone --no-hardlinks`. The working tree was clean before and after each detached checkout. The PostgreSQL deployment target and test version here are **16.16**. The release schema is **001–006** throughout. The database rehearsal applies a synthetic 007 to populated data, checks it and restores the stopped baseline. There is no prior shipped release.

| Branch | Base | Checked tip | Finish UTC | Passed scope |
| --- | --- | --- | --- | --- |
| `pages/01-foundation` | `550f0cec4e94` | `90508cb3e7a0` | 07:36:50 | Contracts, protected configuration, shell, 20 browser checks, bundled Help and start capture |
| `pages/02-postgres` | `90508cb3e7a0` | `131f8e374ba2` | 07:38:12 | Schema, real PostgreSQL, lost replies, upgrade and rollback, two processes, two database names |
| `pages/03-identity` | `131f8e374ba2` | `cb869a183cf5` | 07:38:38 | Credential and session boundaries, operator reset and concurrent account disable |
| `pages/04-publishing` | `cb869a183cf5` | `db95eaff7c40` | 07:39:16 | Single and multi-file packages, durable receipts, CLI replay after rotation and publication walkthrough |
| `pages/05-viewer` | `db95eaff7c40` | `6e9cf56a3ec2` | 07:39:55 | Three-engine HTTPS viewer, four viewport sizes, media and lifecycle |
| `pages/06-library` | `6e9cf56a3ec2` | `1cdaeea428c3` | 07:40:54 | Search, folder navigation, authorization, move, Trash, restore and browser workflow |
| `pages/07-review` | `1cdaeea428c3` | `879d51c59efc` | 07:41:56 | Publication policy, competing reviews, revision and withdrawal |
| `pages/08-mcp` | `879d51c59efc` | `9e2f53b04535` | 07:42:40 | Direct MCP, official client through human review and original receipt retrieval |
| `pages/09-projects` | `9e2f53b04535` | `65832f2c808b` | 07:43:15 | Teams, membership, project roles, group audit and illustrated tasks |
| `pages/10-links` | `65832f2c808b` | `983035fab9ea` | 07:44:19 | Link creation, restrictions, public settings and revocation |
| `pages/11-entra` | `983035fab9ea` | `b9f3606f27dd` | 07:44:56 | Signed Microsoft flows, two membership sources, live-check script in offline mode and annotated sign-in |
| `pages/12-broker` | `b9f3606f27dd` | `422c98b43d4b` | 07:45:56 | Managed ingress, dispatch failures, actual Broker and three transfer sizes |
| `pages/13-content-search` | `422c98b43d4b` | `71ce9647a0fc` | 07:46:53 | Authorized 50,000-title and content plans, Unicode extraction, retry and search walkthrough |
| `pages/14-editor` | `71ce9647a0fc` | `69e086ed9c0d` | 07:47:31 | Private editing, stale working copies, two competing sessions, restart and preview |
| `pages/15-lifecycle` | `69e086ed9c0d` | `547feec0295e` | 07:48:06 | Transfer, rollback, recovery CLI, two-person control, purge and collection |

For each tip, run `scripts/check NN` using the two-digit number above. [The script](scripts/check) lists the exact commands at each revision. The initial checkout ran `npm ci --prefix web`. The first gate includes the web and Rust builds. Before each subsequent gate the runner executed `npm run build --prefix web` and `cargo build --locked`. The SDK update at 08 also reinstalled the locked web dependencies. Set `PAGES_TEST_PG_BIN`, `PAGES_TEST_BROKER_BIN` and `RUST_TEST_THREADS=4` as described in [verification](docs/reference/verification.md). The Chromium, Firefox and WebKit distributions came from Playwright. On this Linux host WebKit used a wrapper supplying its shared libraries. Safari on Apple devices remains untested.

## What changed during review

Neon and Claude Fable reviewed each scope, then revisited the corrections with the clean-run evidence. The implementer ran the tests. The reviewers assessed code and results independently.

- **01–04.** Added missing checkout inputs and registry entries, rejected insecure configuration, verified bounded agent schemas, locked credential changes and recorded ingress. The server rechecks passwords under lock and an incorrect current password leaves the session open. CLI replay checks the operation before restaging a large package after token rotation. The pre-implementation [navigation](design/baselines/page-library.png) and [long article](design/baselines/page-library-scroll.png) views are retained beside the [current reader](docs/reader.png).
- **05–07.** Preserve a running page through navigation and transient errors. Shut it down after authorization loss. Serve byte ranges. Fix title and scope filtering, disabled grants, closed unpublished items, comparisons past the excerpt boundary and unrelated changes invalidating reviews.
- **08–10.** Verify a real MCP client, record access changes, restrict directory search, show inherited roles and require impact confirmation for transfers and both link types. Owners explicitly choose an expiry or no expiry. The UI suggests a 30-day snapshot. Switching off public links revokes outstanding tickets.
- **11–12.** Fence Graph observations, coordinate access versions, preserve independent grants on claims expiry and return a reauthentication link when appropriate. Validate real Broker actions, client error handling, secret isolation, two personal credentials, grant removal, drift quarantine, service outage and refusal of direct REST and MCP when disabled.
- **13–15.** Fold Unicode consistently for body search and retain original excerpts. Coordinate indexing across replicas, surface failed pages and retry. The editor compares the base, working copy and latest files before replacing an old draft, with explicit choices for changed files. Recovery shows impact and expiry. Operator enrollment, rotation and disablement are audited.

**Managed verification.** Agent Access Broker revision `5bd3d1b2247358531639fbce150072ddc7235ec0` supplied both test executables. `PAGES_TEST_BROKER_BENCH=1 cargo test --locked --test broker_live -- --ignored --nocapture` passed at 12. The three debug trials in that run took 0.16 s for 14 bytes, 0.75 s for 196,138 bytes over four chunks and 21.00 s for 26,214,399 bytes over 534 chunks. The [Broker runbook](docs/operators/broker.md) describes the setup.

## Acceptance and deployment boundary

**Microsoft tenant decision, 15 December 2026.** Kevin confirmed that no live test tenant is available. The deployment agent on the destination machine owns consent, Conditional Access and both live membership modes for 11 and 16. Verify two real users, a nested group, removal, account disable, a restricted link, an unattended agent and local administrator recovery with [the Entra procedure](docs/operators/entra.md) and [the guarded tenant exercise](tests/microsoft/tenant.mjs). The local tests use signed OIDC and controlled Graph responses.

The implementation and pilot runs use loopback services and fresh databases. The destination host's proxy, tenant, capacity, managed failover and backup service require separate operational checks. The [measurement report](docs/reference/performance.md) includes the observed browser latency variation and fixes tested on this shared host. Arrange a dedicated security review before offering the service outside a trusted pilot. The browser walkthrough and visual inspection were performed by automation and agents. A human guide walkthrough and Apple Safari verification remain unconfirmed.

## Dependency review

`npm audit --prefix web` reported zero advisories after updating the test client to `@modelcontextprotocol/sdk` 1.32.2. `cargo audit` reported two version findings and a maintenance warning on 15 December. These are retained for dependency monitoring.

- [RUSTSEC-2026-0459](https://rustsec.org/advisories/RUSTSEC-2026-0459) concerns the bundled SQLite engine. `libsqlite3-sys` appears in the lockfile through optional SQLx support. `cargo tree --locked -i libsqlite3-sys` found no enabled dependency. Pages uses PostgreSQL.
- [RUSTSEC-2023-0071](https://rustsec.org/advisories/RUSTSEC-2023-0071) concerns private key operations. `rsa` 0.9.10 enters the enabled graph through `openidconnect` 4.1.0. [The Microsoft provider](src/microsoft/provider.rs) uses that library for verification with public keys. Its private client assertions are signed by `ring`. Recheck before any change to signing or decryption.
- [RUSTSEC-2026-0543](https://rustsec.org/advisories/RUSTSEC-2026-0543) identifies `chrono` as unmaintained. Several upstream APIs use it for timestamps. Track upstream support and retest expiry and clock-boundary behavior during upgrades.

## Cumulative corrections at 16

The later audits requested explicit regression evidence. The following additions extend the earlier scopes. The release verifier repeats them from one checkout.

- **Identity and durability.** The current `scripts/check 03` includes the accounts capture, source limits, independent sign-ins under pressure and correct-password recovery from a full login window. Both operator reset commands clear the affected counter. `cargo test --locked --test postgres committed_receipt_survives_missing_reply` now drops the real commit response through the fixture TLS relay. The service returns a retryable unknown outcome. A fresh receipt lookup and exact replay find one folder and one audit event. This check and the revised 03 command passed locally.
- **Directory and links.** The picker requires ownership of a specific item or shared project. Only administrators can query without such a target. Because even a new user can own a personal item, PostgreSQL limits lookups across replicas to 30 per session per minute and 120 per person per ten minutes. [The sharing tests](tests/sharing.rs) exercise these limits. The live personal and team browser tests inspected request URLs, queries, referrers and sanitized server output for link secrets. An issued document and its JSON asset loaded before revocation and were denied afterward. Both tests passed. The independent UI reader also exercised the same published address with a second account, including revoked access and mobile recovery.
- **Playback.** Chromium, Firefox and Linux WebKit verified PCM audio and a synthetic VP8 WebM. The test inspected decoded frames across seeks. WebKit buffered these small files with status 200, while Chromium and Firefox issued ranges during native playback. Explicit range reads returned 206 with the expected bytes and Content-Range in all three.
- **Search and identity freshness.** Added out-of-order browser response delivery and changes to group membership while paging. The signed Microsoft worker fixture starts in single-user mode with its provider supplied by the harness, then observes team and Graph enablement and refreshes the account. In an installation, restart replicas with their protected Microsoft files before enabling Microsoft sign-in.
- **Visual review.** The implementation team recaptured the 12 release articles in Chromium with `PAGES_TEST_RELEASE=1 npm run guide:capture --prefix web` and the document check passed. Two review agents visually inspected all 100 figures and 244 markers in groups of 48 and 52. They found no exposed credentials or clipped controls. The implementation lead also checked the flagged revoked-links image, the search and sign-in controls, the reader and both original baselines. The revoke markers surround the intended snapshot and live rows. Synthetic dates and IDs vary. We clarified the restore-conflict caption, selected audience and folder-search timing. These were automated and agent visual checks. No human usability study was conducted.

### Final review corrections

The first integrated run at `b15de68e579d95188afb06791973e3c4f059f76b` passed `RUST_TEST_THREADS=4 scripts/verify --release` on 15 December 2026 at 08:05:55 UTC. Neon accepted that implementation. Fable identified four gaps. The follow-up includes all four changes.

- [Service diagnostics](docs/guide/accounts.md#check-the-running-service) require an administrator session. Tests check the fingerprint against the executable, verify the installed schema, deny ordinary and agent access, and inspect both Microsoft modes without causing a refresh.
- [Test connection](docs/guide/broker.md#verify-your-agents-route) generates an agent-side command for a specific personal credential. The real Broker test first requested the new ID while the old credential was still connected. That failed as intended. After rotation it accepted the replacement and rejected the old ID while both credentials remained valid.
- [The error reference](docs/reference/errors.md) documents recovery steps for Pages, the CLI and MCP. The operation map includes all 17 agent tools.
- [The UI kit evaluation](design/reuse.md#management-ui) records the choice of native dialogs and custom controls. The review also caught a confirmation hidden behind the search dialog on narrow screens. A browser regression checks that a single visible message appears inside the current dialog and returns focus on dismissal.

After these changes, the release capture ran again for accounts, Broker, teams, sharing, search, recovery and Microsoft. Two agents inspected the 66 recaptured figures in groups of 27 and 39. The token example now separates rotation from retiring an unused credential. The additional three figures bring the guide to 103. `npm run guide:check --prefix web` passed.

The integrated run at `cfb2da0cc8458c55794db835ee0cdb06b9ded048` passed at 08:28:52 UTC. Comparing the publishing screenshots revealed that a duplicate save notice could move the review buttons. The editor now announces the save once in its persistent status. The browser test checks this when opening review immediately. The three publishing figures were recaptured and inspected. [The agent reference](docs/reference/agents.md#who-reviews-an-agents-update) explains who can make a decision and where a working draft stays private.

An additional check ran `pages config check` with temporary synthetic settings for loopback HTTP, HTTPS and HTTPS with a private Broker listener. All 28 combinations of [direct and file-based credentials](docs/operators/installation.md#server-credentials) were accepted. All 30 negative cases were rejected, covering missing values, duplicate sources, files with overly broad permissions and attempted TOML interpolation. No test secret appeared in command output.

### Final audit

Neon and Claude Fable signed off on implementation milestones 01–16 at `9935ed1ef8f558b2913aa8f49aec431187a90ab9` after reviewing the code and verification evidence. The local rebuild matched the independent clone's executable and web bundle hashes. Neither reviewer identified a remaining development defect. Fable requested a separate human decision on the illustrated guide. The [plan](PLAN.md#final-acceptance-on-the-same-build) keeps that check open, with the [flagged comparisons](docs/reference/guide-review.md) available for inspection.
