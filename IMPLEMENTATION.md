# Pages implementation and verification

[Repeat the checks](docs/reference/verification.md) · [Install](docs/operators/installation.md) · [User guide](docs/guide/start.md) · [Performance](docs/reference/performance.md)

## Current version model

The versions workstream replaces the original publishing workflow, roles and permissions in the historical record below. Start with the [current design](DESIGN.md#versions-and-activation), [annotated walkthrough](docs/guide/versions.md) and [agent reference](docs/reference/agents.md). The pre-release migrations changed in place. Use a fresh database for this version and preserve earlier databases separately. Earlier release results describe only their recorded commits.

## Versions release verification

The [release report](docs/reference/acceptance.md) records the tested tree, environment, checksums and measurements. The implementation starts at `99781f5` on top of the performance work at `5876477`. The first review led to corrections to saved-page access for other Editors, working draft isolation, version field names, ownership confirmation, personal project recovery, single-user storage, Trash and activation controls. The [folder grant benchmark](docs/reference/performance.md#prefix-search-with-folder-grants-in-the-50000-page-project) covers the 65-folder case within a single large project.

Neon and Claude rechecked the implementation against the requested behavior and closed their code findings at `57330f1`. They reviewed the code and test coverage. The following runs were performed separately.

An independent checkout of `57330f12a7637e5a9dd5c125e82322105e37a74a` passed `RUST_TEST_THREADS=2 scripts/verify --release` on PostgreSQL 16.16. The checkout was clean before and after the run. An earlier attempt with four threads exhausted shared memory during PostgreSQL initialization. The rerun kept every test and assertion. The local and independent builds produced identical executable and embedded asset hashes.

- **Behavior.** 165 regular Rust tests, seven web unit tests and 53 Playwright tests passed. Four live UI scenarios exercised the optimized service, including Chromium, Firefox and Linux WebKit. The browser, official SDK and CLI checks cover inactive files, activation and recovery. Concurrent activations and rollback were tested across two instances.
- **Guide.** All 12 chapters and the combined journey ran. A local GitHub Flavored Markdown render of the README and 12 guide chapters resolved all 116 images with alt text. The guide contains 115 annotated images and 290 markers. The [comparison report](docs/reference/guide-review.md) flags 78 images. Human review of those differences and a reader walkthrough remain open.
- **Local trial.** A new single-user database kept the previous demo intact. The CLI read v1, active v2 and inactive v3. A Chromium check at 320, 390, 768 and 1,800 pixels wide previewed v3, canceled activation and opened history. The calculator still returned 45 seconds on v2 and 60 seconds on v3.
- **Performance.** The 50,000-title exercise measured Chromium p95 of 59.40 ms for folder navigation, 52.20 ms for selective search and 56.60 ms for broad search after debounce. The workload included independent saves and activations, encrypted backup, restore and package validation.
- **Configuration.** The service registers 97 operations, including 16 MCP tools. A separate run of `pages config check` covered 31 isolated local and HTTPS cases. Environment and file sources, incomplete configuration, permission checks, duplicate sources and unsupported settings were exercised. None of the generated credentials appeared in the output.

## Delivery structure

The implementation builds on design commit `550f0cec4e94ec548f45dee1772c6e812fb628cf`. The original 16 milestones culminated in `9935ed1ef8f558b2913aa8f49aec431187a90ab9`. Both reviewers signed off on that build. The [OAuth work](docs/operators/oauth.md) replaces the original milestone 12 and updates administration, identity, publishing, testing and documentation. Use a fresh database for this pre-release baseline. The migration runner rejects earlier development databases with different checksums.

Parallel work on the shared Rust service, management shell, SQL, tests and guides landed together. The numbered branches mark ordered verification points. A feature can appear before its own test milestone. The initial, unpublished snapshots `95a4300` and `4bdf36d` lacked files needed to build independently. Their integrated successor `12ea2ca` and the corrective changes remain in the history. Only the clean, retested tips below were selected for the stack.

## Historical integrated run · 16

On 15 December 2026, an independent clone of `2228e5e7446eb53808eca93a77f4fe7d63f0ed8a` passed `RUST_TEST_THREADS=4 scripts/verify --release` on PostgreSQL 16.16. The checkout was clean before and after verification. The documentation commit records these results. The local and independent builds produced matching executable and web bundle hashes.

The suite ran 136 regular Rust tests, seven web unit tests and 31 Playwright tests, then exercised the optimized service in four live browser suites. The automated checks replayed all 12 illustrated chapters and the CLI, MCP and review workflow. The separate performance and recovery workload used 50,000 titles. In Chromium the 95th percentile was 83.60 ms from folder click to display. Search took 228.60 ms for selective queries and 256.40 ms for broad queries at the 95th percentile, measured after the input debounce. [Shared-host measurements](docs/reference/performance.md) vary between runs. Repeat them on the intended deployment network.

The executable reports 94 operations including 16 MCP tools. A separate `pages config check` exercise with synthetic credentials passed 31 cases. They covered all supported runtime secret combinations for loopback HTTP and HTTPS, missing and duplicate sources, loose file permissions, unsafe TOML interpolation and obsolete settings. No generated credential appeared in the command output.

## OAuth and agent authorization

Pages accepts REST and MCP clients on its management origin. A user signs in locally or with Microsoft and approves a specific application, resource, scope set and project selection. The CLI uses a pre-registered public client with a loopback callback. Administrators can register and disable apps. A separate administrator switch permits personal API tokens and starts off. The [client setup](docs/guide/oauth.md) and [operator procedure](docs/operators/oauth.md) describe this model.

The following checks run on isolated databases. The first round found that the official SDK validates structured error responses against each MCP tool's advertised output schema. The 16 tool schemas now include typed errors alongside success results. The HTTP client uses the success shape and handles error statuses separately.

- `cargo test --locked --test authorization` exercises discovery, browser and code binding, strict redirect matching, PKCE, client authentication, token rotation, concurrent replay, revocation, resource separation, lifetime and permission checks. An upload remains accessible across a refresh, while a new independent grant cannot take it over.
- `cargo test --locked --test oauth_live` runs the official MCP SDK and Chromium against a real Pages listener. `cargo test --locked --test quickstart --test cli` covers login and logout, publication of the Webb example, interrupted refresh and CLI recovery. `cargo test --locked --test identity` covers the default API token policy and its administrator switch.
- `scripts/check 12` includes the focused tests and annotated consent walkthrough. Run `RUST_TEST_THREADS=4 scripts/verify --release` for the complete workflow.

## Reproducible milestone evidence

These historical checkpoints preceded the OAuth redesign. Each row passed on 15 December 2026 in an independent `git clone --no-hardlinks`. The working tree was clean before and after each detached checkout. The PostgreSQL deployment target and test version here are **16.16**. The migration sequence is **001–006**. Pre-release definitions were updated in place. The database rehearsal applies a synthetic 007 to populated data, checks it and restores the stopped baseline. There is no prior shipped release.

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
| Superseded milestone 12 | `b9f3606f27dd` | `422c98b43d4b` | 07:45:56 | Historical only. Use the OAuth verification above for the current implementation. |
| `pages/13-content-search` | `422c98b43d4b` | `71ce9647a0fc` | 07:46:53 | Authorized 50,000-title and content plans, Unicode extraction, retry and search walkthrough |
| `pages/14-editor` | `71ce9647a0fc` | `69e086ed9c0d` | 07:47:31 | Private editing, stale working copies, two competing sessions, restart and preview |
| `pages/15-lifecycle` | `69e086ed9c0d` | `547feec0295e` | 07:48:06 | Transfer, rollback, recovery CLI, two-person control, purge and collection |

For each tip, run `scripts/check NN` using the two-digit number above. [The script](scripts/check) lists the exact commands at each revision. The initial checkout ran `npm ci --prefix web`. The first gate includes the web and Rust builds. Before each subsequent gate the runner executed `npm run build --prefix web` and `cargo build --locked`. The SDK update at 08 also reinstalled the locked web dependencies. Set `PAGES_TEST_PG_BIN` and `RUST_TEST_THREADS=4` as described in [verification](docs/reference/verification.md). The Chromium, Firefox and WebKit distributions came from Playwright. On this Linux host WebKit used a wrapper supplying its shared libraries. Safari on Apple devices remains untested.

## What changed during review

Neon and Claude Fable reviewed each scope, then revisited the corrections with the clean-run evidence. The implementer ran the tests. The reviewers assessed code and results independently.

- **01–04.** Added missing checkout inputs and registry entries, rejected insecure configuration, verified bounded agent schemas, locked credential changes and recorded authentication methods. The server rechecks passwords under lock and an incorrect current password leaves the session open. CLI replay checks the operation before restaging a large package after token rotation. The pre-implementation [navigation](design/baselines/page-library.png) and [long article](design/baselines/page-library-scroll.png) views are retained beside the [current reader](docs/reader.png).
- **05–07.** Preserve a running page through navigation and transient errors. Shut it down after authorization loss. Serve byte ranges. Fix title and scope filtering, disabled grants, closed unpublished items, comparisons past the excerpt boundary and unrelated changes invalidating reviews.
- **08–10.** Verify a real MCP client, record access changes, restrict directory search, show inherited roles and require impact confirmation for transfers and both link types. Owners explicitly choose an expiry or no expiry. The UI suggests a 30-day snapshot. Switching off public links revokes outstanding tickets.
- **11–12.** Fence Graph observations, coordinate access versions, preserve independent grants on claims expiry and return a reauthentication link when appropriate.
- **13–15.** Fold Unicode consistently for body search and retain original excerpts. Coordinate indexing across replicas, surface failed pages and retry. The editor compares the base, working copy and latest files before replacing an old draft, with explicit choices for changed files. Recovery shows impact and expiry. Operator enrollment, rotation and disablement are audited.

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
- **Visual review.** Agents inspected all 105 images from that build and 258 markers. No unmasked credential or clipped control was found. The repeat capture flagged 67 images with changed pixels. The historical comparison is in the OAuth delivery commit. The [reader exercise](web/test/reader.mjs) uses two signed-in accounts and a phone-width display. A human walkthrough and visual approval remain open.

### Final review corrections

The administration page reports build identity, database readiness and Microsoft state. The [error reference](docs/reference/errors.md) covers HTTP, MCP, CLI and authorization. The [UI evaluation](design/reuse.md) records the reasoning behind the current controls. The [guide](docs/guide/versions.md) describes who can publish a submission and how a private working draft differs from a pending proposal.

### OAuth review corrections

Neon and Claude Fable checked the implementation against the revised milestone 12. The first pass identified four replay, lock ordering and cookie issues plus CLI recovery, a missing anonymous request limit and membership coverage. The corrected implementation caps anonymous pending authorizations at 1,024 per installation, clears cookies after decisions, locks both credentials in order on disconnect and retains consumed code digests until the grant deadline. Altered parameters cannot mask a spent secret. A second review found that one source could fill the entire queue. One anonymous source can start 30 requests per minute. IPv6 addresses in the same /64 share a limit. Signed-in users have independent limits of ten starts per minute and 32 pending requests. The two-process test fills the anonymous queue from four sources and still completes a signed-in authorization. The CLI permits another attempt after a refused connection or explicit rejection. An ambiguous refresh requires new consent because the old secret may already have been spent.

Administrator registration is deliberate. It limits callbacks and maximum permissions to apps approved by the operator. Clients that require dynamic registration cannot connect. Use a pre-registered public or confidential client as described in the [operator guide](docs/operators/oauth.md).

The release rehearsal at `79ebcff` exposed a race in the illustrated publishing test. The CLI could finish before Chromium loaded its callback. The test now checks that navigation reaches the expected callback as well as checking the CLI result before opening the review screen.

### Final audit

On 15 December 2026, Neon and Claude Fable signed off on the implementation at `2228e5e7446eb53808eca93a77f4fe7d63f0ed8a`. Both reviewed the code and the clean release run's evidence. The following documentation commit records that review and the results without changing the application or its build inputs.

Human acceptance of illustrations and a reader walkthrough are still open. See the [acceptance criteria](PLAN.md#final-acceptance-on-the-same-build) and [figure comparisons](docs/reference/guide-review.md).
