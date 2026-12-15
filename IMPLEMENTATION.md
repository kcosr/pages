# Implementation and review record

Base commit `550f0cec4e94` records the approved design. Each milestone is identified by its Git branch. For its exact revision run `git rev-parse pages/01-foundation` with the applicable branch name. Each branch starts at the preceding tip. Work on independent modules is concurrent in one checkout, with one shared contract. Integration checks are retained for the final build.

| Step | Scope and local evidence | Additional checks |
| --- | --- | --- |
| 01 | Locked Rust dependencies and CLI, strict configuration, React shell, generated operation schema, annotated browser sign-in and guide checks | Repeat embedded help and guide checks on the live service |
| 02 | 001–006 migrations, runtime and owner privileges, SCRAM and verified TLS, PostgreSQL 16.16. `cargo test --locked --test postgres` passed initial schema, editor, transfer and purge cases. | Retain concurrency, backup and restore checks. |

## Foundation review

`npm run build --prefix web`, `cargo test --lib --test mcp_contract --locked`, `cargo build --locked` and `pages --help` passed. Chromium captured three sign-in targets in the compiled shell with an isolated API fixture. `node tests/guide/check.mjs` passed. Neon requested CLI configuration and secret handling checks, fixture data, browser gates, registry bounds and visible renewal errors. Added `tests/config.rs`, the isolated cluster harness, sample libraries and two interactive fixture packages. `cargo test --locked --test config` passed. Recheck browser, operation metadata and server integration at the cumulative gate. Fable was unavailable at this review due to a usage limit.

## Integration and corrective reviews

The initial local checkpoints were `95a4300` for 01 and `4bdf36d` for 02. The first shared build was `12ea2ca` on top of 02. Contributors integrated the dependent service, operations, browser, CLI and docs together in one checkout. Review and correction checkpoints follow in order. The initial two local snapshots were missing files needed for standalone verification. Do not install those snapshots. They are preserved in history. All installation migrations are 001 through 006, with synthetic 007 only in the migration test.

- **Clean verification of 12ea2ca** passed in an independent `git clone --no-hardlinks` using `PAGES_TEST_PG_BIN=$HOME/.local/share/postgresql-16.16/bin RUST_TEST_THREADS=4 scripts/verify`. Versions were PostgreSQL 16.16 (target and test version), Node 24.18, Rust 1.99.1 and the pinned web lockfile. The opt-in Broker suite runs separately.
- **01–04 recheck** covered both Neon and Fable. The actual watch build uses the application origins. Configuration, bounded registry schemas, mixed credentials, operator resets, privilege isolation, transaction retries, synthetic upgrade, backup, GC race and CLI operation replay were added to the suite. `cargo test --locked --test identity` passed four cases, including an outstanding write blocked by concurrent disable.
- **05–10 review** identified frame loss on transient failures, media seeks, owner cleanup of unpublished pages, review truncation, stale decision checks, disabled grantees, directory privacy, link and ownership confirmations, audit detail and MCP interoperability. Corrections are tested again in the final run.
- **11 scope agreed with Kevin, 15 December 2026**. No Microsoft tenant is available. Use signed tokens, a controlled Graph service and real Pages listeners here. The deployment agent on the other machine owns consent and real tenant verification for steps 11 and 16. Exercise both group sources with two users, a nested group, removal, account disable, a restricted link, an unattended agent and local recovery. Follow [Entra setup and verification](docs/operators/entra.md) and the guarded [tenant exercise](tests/microsoft/tenant.mjs). No live directory or deployment is part of this handoff.
- **12**. Real Agent Access Broker at `5bd3d1b2247358531639fbce150072ddc7235ec0` was built separately. `PAGES_TEST_BROKER_BIN=/path/to/broker/binaries PAGES_TEST_BROKER_BENCH=1 cargo test --locked --test broker_live -- --ignored --nocapture` passed. The [Broker runbook](docs/operators/broker.md) records package timings and the actual two-person setup.
