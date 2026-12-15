# Verify a Pages build

Start with a clean checkout on Linux. The suites create their own databases, accounts, certificates, ports and browser profiles. Run as an ordinary user. Leave production connection settings, keys and tokens out of the environment.

## Prerequisites

- Install Git, a C toolchain, Rust 1.99.1 with rustfmt and Clippy, Node 24.18, npm 11, Python 3, OpenSSL and the GNU archive and checksum tools.
- Provide the PostgreSQL 16 server tools including `pg_ctl`, `initdb`, `pg_basebackup` and `psql`. Install `pg_trgm` and `pg_stat_statements`. The tests never use an existing server. Give the account local loopback access, a short writable temporary directory and several GiB of temporary storage.
- Use the locked Playwright distribution for browser tests. Install the engines and supporting system libraries on your test host. The default suite needs Chromium. The complete run adds Firefox and WebKit.
- For a full run, supply the two [Agent Access Broker executables](../operators/broker.md) from the same revision. The test creates its own private Broker, two users and tool catalog.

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

The default command reinstalls dependencies, checks formatting, compiles the embedded UI and runs frontend, Rust and PostgreSQL tests. It also runs the [README installation test](../../tests/quickstart.rs) with private connection files, the noninteractive `--password-file` option and temporary listener ports. It checks all the files published from [the example](../../examples/webb/). The live browser runs cover the personal and team settings, an HTTPS sandbox, the [two-reader exercise](../../web/test/reader.mjs) and the [CLI, MCP and browser journey](../../tests/guide/journey.mjs).

To run a smaller group after the initial build, use `scripts/check 04` for publication, for example. [The script](../../scripts/check) gives the exact tests for each numbered milestone. Keep the compiled client current by running `npm run build --prefix web` before focused Rust checks. A watch build is available through `npm run dev --prefix web`. Rebuild and restart Pages after web changes to update the embedded bundle.

### Full acceptance

```sh
export PAGES_TEST_BROKER_BIN=/opt/agent-access/bin
export RUST_TEST_THREADS=4
set -o pipefail
scripts/verify --release 2>&1 | tee ../pages-acceptance.log
git status --short
```

This runs the default scope with optimized binaries, three browser engines and the real managed route, including the near-limit transfer. It exercises every illustrated task and the [performance and recovery workload](performance.md). The test-only tenant command checks the script locally. No real directory is contacted. A signed local issuer and a controlled Graph service exercise both membership sources. The deployment operator still needs to run the [live Microsoft procedure](../operators/entra.md) with permission from the tenant owner.

The normal Rust test summary marks the Broker and performance cases as ignored. Both must run explicitly later in the release log. Check for successful browser scenarios, review all flagged visual differences and read the performance output. The [build report](../../scripts/build-info) at the end lists Git revision and tree, build tools, hashes of the locked manifests, binary, migrations, embedded assets and separate Broker executables. Keep this report with the test results. A successful run leaves a clean checkout. The binary is `target/release/pages` in the default Cargo target directory.

## Maintain the illustrated guide

The [task list](../../tests/guide/tasks.mjs) identifies each article and required control. Change the Markdown in `docs/guide` and the matching browser steps together. Use synthetic labels and input. The helper checks visibility and applies numbered overlays during capture only. The document checker verifies the GitHub links, Help routes, headings, alt text and captions and checks the actual PNGs for metadata and clipped or overlapping markers.

```sh
npm run guide:check --prefix web
npm run guide:capture --prefix web -- --list
npm run guide:capture --prefix web -- --check review
PAGES_TEST_RELEASE=1 npm run guide:capture --prefix web -- review
```

Omit the article ID to exercise every task and the reader journey. The `--check` option keeps images in memory. Without it the command replaces the illustrations for the selected article. Inspect changes at reading size and in the zoom dialog. Confirm that callouts match the instructions and no live information is visible. Synthetic identifiers and event times can change. Rebuild the web client and binary after accepting new figures. The reader test opens each chapter without a GitHub session, verifies the exact number of figures, decodes the images and exercises zoom with the keyboard at phone width.

## Interpret the results

Keep the clean checkout revision, tool versions, benchmark output, outstanding limitations and review decisions with the [implementation record](../../IMPLEMENTATION.md). Run `npm audit --prefix web` and `cargo audit` separately with current advisory data. Check the resolved dependency tree with `cargo tree --locked`. An advisory against a package in the lockfile may involve an optional driver or a cryptographic operation the application never uses.

Before deployment, review proxy policy and logging, database access, key permissions, actual tenant consent, backups and recovery ownership on the destination host. Follow the [installation](../operators/installation.md) and [recovery](../operators/postgres.md) runbooks.
