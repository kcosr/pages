# Verify a Pages build

Start with a clean checkout on Linux. The suites create their own databases, accounts, certificates, ports and browser profiles. Run as an ordinary user. Leave production connection settings, keys and tokens out of the environment.

## Prerequisites

- Install Git with SSH signing support, OpenSSH's `ssh-keygen`, a C toolchain, Rust 1.99.1 with rustfmt and Clippy, Node 24.18, npm 11, Python 3, OpenSSL and the GNU archive and checksum tools.
- Provide PostgreSQL 16 or later with `postgres`, `initdb`, `pg_ctl`, `pg_trgm` and `pg_stat_statements`. The tests create disposable clusters. Give the account local loopback access, a short writable temporary directory and several GiB of temporary storage. The separate [operator instructions](../operators/postgres.md) also use `psql` for manual provisioning.
- Use the locked Playwright distribution for browser tests. Install the engines and supporting system libraries on your test host. The default suite needs Chromium. The complete run adds Firefox and WebKit.

```sh
export PAGES_TEST_PG_BIN=/opt/postgresql/bin
export PATH="$PAGES_TEST_PG_BIN:$PATH"
npm ci --prefix web
web/node_modules/.bin/playwright install chromium firefox webkit
```

## Repeat the checks

```sh
scripts/verify
```

The default command reinstalls dependencies, checks formatting, compiles the embedded UI and runs frontend, Rust and PostgreSQL tests. The live browser runs cover personal and team settings, an HTTPS sandbox, the [two-reader exercise](../../web/test/reader.mjs) and the [CLI, MCP and browser journey](../../tests/guide/journey.mjs).

The [installation test](../../tests/quickstart.rs) uses private connection files, the noninteractive `--password-file` option and temporary listener ports. The [interactive quick start](../../README.md) has a human preview and activate [the example](../../examples/webb/). The automated test also exercises the optional agent activation path. It uses `pages login --scope browse,submit,activate --no-browser`, completes consent and has the owner explicitly allow agent activation in the personal project. It verifies that `create-page` saves inactive v1, `activate-version` switches the page to v1 and the content host returns the original package bytes. Personal API tokens stay disabled.

For a focused check after the initial build, use `scripts/check 02` for PostgreSQL and cross-instance activation conflicts, `scripts/check 04` for CLI saves and receipts, `scripts/check 05` for the viewer, `scripts/check 07` for version history, activation policy and rollback, or `scripts/check 12` for OAuth, CLI and consent. [The script](../../scripts/check) lists the exact tests for each milestone. Keep the compiled client current by running `npm run build --prefix web` before focused Rust checks. A watch build is available through `npm run dev --prefix web`. Rebuild and restart Pages after web changes to update the embedded bundle.

### Full acceptance

Install [cargo-audit](https://crates.io/crates/cargo-audit) with `cargo install cargo-audit --locked`. The [advisory checks](../release.md#security-and-privacy-review) need network access. Release verification runs them before building.

Each concurrent database test starts its own PostgreSQL cluster. If PostgreSQL reports that it cannot resize a shared memory segment, check free space with `df -h /dev/shm` and lower `RUST_TEST_THREADS`. This changes how many tests run at once. It preserves the concurrent clients and processes inside each test.

```sh
export RUST_TEST_THREADS=2
set -o pipefail
scripts/verify --release 2>&1 | tee ../pages-acceptance.log
git status --short
```

This runs the default scope with optimized binaries and three browser engines. Check [OAuth](../operators/oauth.md) across CLI, HTTP and MCP. It exercises every illustrated task and the [performance and recovery workload](performance.md). The test-only tenant command checks the script locally. No real directory is contacted. A signed local issuer and a controlled Graph service exercise both membership sources. The deployment operator still needs to run the [live Microsoft procedure](../operators/entra.md) with permission from the tenant owner.

The normal Rust test summary marks the performance case as ignored. Verify it runs explicitly later in the release log. Check for successful browser scenarios, review all flagged visual differences and read the performance output. The [build report](../../scripts/build-info) at the end lists Git revision and tree, build tools, hashes of the locked manifests, binary, migrations and embedded assets. Keep this report with the test results. A successful run leaves a clean checkout. The binary is `target/release/pages` in the default Cargo target directory.

## Maintain the illustrated guide

The [task list](../../tests/guide/tasks.mjs) identifies each article and required control. Change the Markdown in `docs/guide` and the matching browser steps together. Use synthetic labels and input. The helper checks visibility and applies numbered overlays during capture only. The document checker verifies the GitHub links, Help routes, headings, alt text and captions and checks the actual PNGs for metadata and clipped or overlapping markers.

```sh
npm run guide:check --prefix web
npm run guide:capture --prefix web -- --list
npm run guide:capture --prefix web -- --check versions
PAGES_TEST_RELEASE=1 npm run guide:capture --prefix web -- versions
```

Omit the article ID to exercise every task and the reader journey. The `--check` option keeps images in memory. Without it the command replaces the illustrations for the selected article. Inspect changes at reading size and in the zoom dialog. Confirm that callouts match the instructions and no live information is visible. Synthetic identifiers and event times can change. Rebuild the web client and binary after accepting new figures. The reader test opens each chapter without a GitHub session, verifies the exact number of figures, decodes the images and exercises zoom with the keyboard at phone width.

## Interpret the results

Include the clean commit, tool versions, benchmark results, advisory decisions and limitations in the release PR. Keep full logs in a private location. The [historical report](acceptance.md) illustrates the earlier workload. Rerun the current suite on every release candidate.

Before deployment, review proxy policy and logging, database access, key permissions, actual tenant consent, backups and recovery ownership on the destination host. Follow the [installation](../operators/installation.md) and [recovery](../operators/postgres.md) runbooks.
