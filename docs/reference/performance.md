# Local performance and recovery measurements

Use this workload to check a change against the [pilot latency budgets](../../design/storage.md#performance-gates). Run it on the intended host and network before sizing a deployment. The commands exercise the current version and activation model. The recorded release measurements below come from an earlier build on a shared development host.

## Reproduce the workload

The [isolated PostgreSQL fixture](../operators/postgres.md) needs PostgreSQL 16 or later including `pg_trgm` and `pg_stat_statements`, OpenSSL, tar, a writable temporary directory with several GiB free, and loopback access. It initializes a new cluster, builds its own CA and enables statement tracking in that cluster only. The test supplies its own synthetic accounts. It ignores any deployment database URL.

From the repository root, install the locked web dependencies and Chromium, build the web assets and run both tests. Adjust the first path to the installed PostgreSQL server tools.

```sh
export PAGES_TEST_PG_BIN="$HOME/.local/share/postgresql-16.16/bin"
npm ci --prefix web
(cd web && npx playwright install chromium)
npm run build --prefix web
cargo test --locked --test library_plans -- --nocapture
PAGES_PERF_BROWSER=1 cargo test --locked --release --jobs 8 \
  --test performance -- --ignored --nocapture
```

Omit `PAGES_PERF_BROWSER` to skip the Chromium portion. Add `PAGES_PERF_EXPLAIN=1` for complete PostgreSQL JSON plans of the synthetic searches. The [plan test](../../tests/library_plans.rs) verifies indexed execution and access isolation. The [HTTP workload](../../tests/performance.rs) fails on bad responses, missing results, asset mismatches or recovery errors. Timing measurements are descriptive. Percentiles use nearest rank.

## Current workload

The release test runs the management and content HTTP routers on separate local listeners, with four Tokio workers, one eight-connection runtime pool and a separate cluster administrator connection for counters. PostgreSQL uses verified TLS, 12 MiB shared buffers, a 40-connection limit and JIT off. The clients use authenticated sessions or a scoped agent credential. HTTP timing includes routing, authorization, transactions and reading responses. Login, package generation, client pre-hashing, periodic maintenance, proxies, WAN and identity-provider calls are outside the timing.

1. Measure a new reader’s empty personal root and a zero-hit title search.
2. Allow agent activation in the fixture’s personal project. Upload three distinct 25 MiB packages as the owner’s agent. Each contains HTML and 50 CSS assets with deterministic high-entropy comments. Measure upload, sealing, saving v1 and explicit activation. Check that the save leaves the page inactive and only one of the three pages becomes visible to the reader after a grant.
3. Seed [50,000 active pages](../../tests/performance/library.sql) below a shared folder with 500 branches. Each starts with version 1 and activation 1. Their identical small files share one blob. The fixture dates those old submissions before the rate-limit window, retains normal constraints and triggers, then runs `VACUUM ANALYZE`. A separate branch extends 12 folders deep. A private sibling duplicates the rare title.
4. Browse through one group, then [add 1,000 overlapping groups](../../tests/performance/groups.sql). Each also grants one branch. This gives the reader 1,001 memberships with 2,002 item grants and no project membership in the owner’s personal project. The default folder query returns the first 50 of 100 children.
5. During 160 folder reads with eight requests in flight, update 20 pages with four changes in flight. For each page, the agent saves v2. The human owner reads the inactive version details and explicitly activates it with the current activation counter. Measure each step separately. Verify all 20 pages have v2 active.
6. Restart PostgreSQL, reconnect and measure the first view and 20 subsequent fresh views. Each starts with a ticket and HTML request, then downloads all 50 CSS files with up to six requests at once. The client checks every byte. Operating-system file caches stay warm. The first view is cold at the database and connection level only.
7. Stop the private cluster, encrypt a physical backup, restore into an empty directory, invalidate restored access and verify package hashes, file counts and active versions.

**Release measurements.** The [integrated run](acceptance.md#measurements) at `57330f12a763` exercised the full workload on PostgreSQL 16.16. Browser p95 was 59.40 ms for folders, 52.20 ms for selective search and 56.60 ms for broad search. The browser search clock starts after debounce. The report includes HTTP results, cache counters, database plans, encrypted backup and restore timings. Repeat this test on the destination host before sizing it.

### Prefix search with folder grants in the 50,000-page project

The [plan test](../../tests/library_plans.rs) grants a reader access to branches 435 through 499 of the same 500-branch project. The reader has no project role. Of the 49,999 titles matching `re`, the reader can see 6,500. Many inaccessible titles sort before the first match. The test checks the 50 ordered IDs for Report 43500 through Report 43549, verifies that the private parent and project ID stay hidden and checks for a next-page cursor.

Each row shows one `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)` execution and 20 separately timed calls to the library service on an isolated PostgreSQL 16.16 cluster. Service timing includes the transaction in the unoptimized test build. It excludes HTTP and browser rendering.

| Reader access for `re` | SQL (ms) | Service p50 (ms) | Service p95 (ms) |
| --- | ---: | ---: | ---: |
| 65 late branches, previous per-title ancestor checks | 483.5 | 449.2 | 454.0 |
| 65 late branches, cached folder IDs | 30.5 | 40.7 | 42.5 |
| One branch and an unrelated page | 5.7 | 18.1 | 18.4 |
| All branches through overlapping groups | 19.5 | 24.0 | 24.2 |
| 65 folders in another project, zero hits | 3.5 | 14.4 | 16.3 |

For the 65 late branches, shared buffer hits fell from 343,902 to 8,891 and shared reads from 1,592 to 1,416. Neither plan wrote temporary blocks. The earlier plan checked ancestors for 37,282 candidates. The [current query](../../src/library/search.sql) filters the ordered project title index using directly visible items and visible parent IDs computed once per query. It still probes children directly for up to 64 visible folders.

The query expands at most 4,097 folders to detect when the 4,096-folder budget is exceeded. It checks uncached paths individually in that case. A separate case adds 4,096 child folders and verifies that a deeper result remains accessible in both library and folder search. Broad prefixes with many inaccessible titles and more than 4,096 granted or inherited folders can still require repeated path checks. Measure that distribution separately if it is common in a deployment.

## Historical release baseline

The measurements in the rest of this document predate separate saves and activations. The measured build combined initial submission and publication, then used a review decision for updates. The historical tables retain the operation names and timings from those trials. Run the current workload for comparable measurements of saves, version details, activation, database growth and recovery on the versioned schema.

Measured 15 December 2026 on an AMD EPYC 7543P with 32 logical CPUs and 125 GiB RAM visible to the container. CPU and memory had no additional cgroup quota. Other builds and tests shared the host. Linux 4.18.0-553.173.1.el8_10.x86_64 used fuse-overlayfs for temporary storage. Versions were Rust 1.99.1, Node 24.18.0, Chromium 153.0.8010.12 and PostgreSQL 16.16.

### HTTP service results

All requests and result checks passed. Times are milliseconds. With three upload samples, the nearest-rank p95 is the slowest observed upload. The cold row records a single restart. Neither offers a stable estimate of tail latency.

| Operation | Samples | p50 | p95 | Maximum |
| --- | ---: | ---: | ---: | ---: |
| Empty personal root | 20 | 13.0 | 16.5 | 25.1 |
| Empty prefix search | 20 | 10.0 | 12.8 | 13.2 |
| 25 MiB upload through publication | 3 | 1,591.8 | 1,748.9 | 1,748.9 |
| Folder, one group, 50 rows | 20 | 22.4 | 57.1 | 123.0 |
| Folder, overlapping groups, 1 row | 20 | 24.0 | 30.8 | 32.2 |
| Folder, overlapping groups, 50 rows | 20 | 30.3 | 30.9 | 31.5 |
| Folder, overlapping groups, 100 rows | 20 | 45.0 | 45.7 | 45.7 |
| Deep folder | 20 | 23.6 | 24.5 | 24.6 |
| Rare prefix `qu` | 20 | 13.1 | 13.7 | 14.3 |
| Broad prefix `re`, 49,999 matches | 20 | 209.5 | 217.4 | 218.8 |
| Live text `zirconium`, one accessible hit | 20 | 13.8 | 14.7 | 15.0 |
| Concurrent submission | 20 | 193.1 | 298.8 | 393.3 |
| Concurrent review | 20 | 72.7 | 94.2 | 120.7 |
| Concurrent publication | 20 | 71.6 | 131.4 | 132.5 |
| Concurrent folder, 50 rows | 160 | 50.9 | 78.4 | 177.1 |
| First ticket and HTML | 1 | 44.8 | — | 44.8 |
| First ticket, HTML and 50 assets | 1 | 148.1 | — | 148.1 |
| Warm ticket and HTML | 20 | 21.6 | 25.3 | 25.8 |
| Warm ticket, HTML and 50 assets | 20 | 84.5 | 87.8 | 89.9 |

The folder API stayed within its 100 ms p95 budget, including concurrent publication. Staging each large package took 722–761 ms, sealing took 619–730 ms, and the final submission took 207–228 ms.

### Browser response times

The [Chromium script](../../tests/performance/browser.mjs) operates the built UI at 1280 × 840 with reduced motion. It measures from a folder button click or the start of a settled search request through the first full animation frame after visible rows appear. Search excludes the input debounce. The test checks for 50 folder rows, one selective search result and 50 broad search results, with no browser exceptions or failed responses.

Each trial took 20 samples per interaction. The first set corresponds to the HTTP table above. The repeat used the updated search toolbar and measured request queueing, response headers, download and paint separately.

| Interaction | Budget | First p50 | First p95 | Repeat p50 | Repeat p95 |
| --- | ---: | ---: | ---: | ---: | ---: |
| Folder selection to usable rows | 200 ms | 75.4 ms | 82.5 ms | 96.2 ms | 229.9 ms |
| Rare prefix after debounce | 300 ms | 65.5 ms | 481.2 ms | 65.2 ms | 238.0 ms |
| Broad prefix after debounce | 300 ms | 261.1 ms | 569.2 ms | 256.2 ms | 278.3 ms |

**The browser budgets were not consistently met.** An early trace found that the hidden sidebar issued an extra project-root listing on all 20 folder clicks. After deferring the hidden tree, both trials recorded exactly 20 selected folder requests and zero extra listing requests before paint.

A test-only `Server-Timing` header isolates the application handler. Its p95 was 42.9 ms for folders, 17.5 ms for rare search and 218.7 ms for broad search in the first trial. Search spent about 320 and 329 ms at p95 in the remainder of the browser request. In the repeat, the browser waited at most 0.6 ms at p95 before sending either search, and response headers arrived within 4 ms at p95 beyond the handler time. Response bodies still occasionally took 232–352 ms after headers. The stage percentiles describe separate distributions and cannot be added together.

For a paired diagnostic, add `PAGES_PERF_NODELAY=1` alongside `PAGES_PERF_BROWSER=1`. A second local listener enables `TCP_NODELAY` for that trial alone. Folder p95 was 439 ms with either setting. Rare and broad search p95 changed from 429 and 353 ms to 446 and 471 ms. The comparison gave no reason to change the listener defaults. Other builds and browser suites shared the host. Repeat browser measurements on the pilot network with a dedicated client to separate host scheduling from transfer and rendering delays.

A final check with the default listener and that trial’s guide build again passed all response and recovery checks. The browser p95s were 221 ms for folders, 162 ms for rare search and 324 ms for broad search. The corresponding server handlers measured 55, 21 and 226 ms. Concurrent folder HTTP p95 was 74 ms. The complete warm 25 MiB view reached 156 ms at p95.

### Query count, plans and pool pressure

`pg_stat_statements` counters cover the runtime database role, including transaction commands, authorization, savepoints, recent visits and any connection checks. The test resets them between series. Counts describe top-level calls. Database execution totals can exceed elapsed time when queries overlap.

- Each 20-request run for 1, 50 or 100 rows made exactly 200 calls. The default shared-folder request averaged 27.2 ms of PostgreSQL execution across its ten calls. Search took 100–101 calls per 20 requests. The three 25 MiB uploads used 1,871 calls.
- A separate ticket request made 11 calls. A single HTML GET made one. A complete view used 62 calls, exactly 11 for the ticket plus one for each of the 51 files. Twenty warm views made 1,240 calls. Every asset was authorized on its own request.
- The mixed workload made 3,108 calls totaling 9.26 seconds of database execution, with 1,439,246 shared buffer hits, 48,632 reads and zero temporary blocks written. Sampling pool size minus idle connections every 2 ms found all eight connections busy in 503 of 959 samples. Warm views used a median of six connections and a maximum of six. These samples show occupancy. They do not measure individual acquisition waits.

The benchmark runs `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)` with the same candidate and authorization SQL as the service. All three plans scanned the 2,002 item grants. The [plan regression test](../../tests/library_plans.rs) separately verifies removal of access to the selected hits and their excerpts.

| Search | Observed plan | Execution |
| --- | --- | ---: |
| `qu` | `item_title_prefix` index scan returned two candidates, one visible | 6.07 ms |
| `re` | Sequential scans of 49,999 matching titles, the 50,519-item table and 50,005 page heads | 259.38 ms |
| `zirconium` | Bitmap index scan on `published_words` returned three candidates, one visible | 6.84 ms |

The broad prefix matched almost the entire collection. It wrote 619 temporary blocks per execution, about 4.8 MiB. The other two plans had no temporary writes. For a deployment with frequent broad searches, monitor temporary storage and concurrent pool use before adjusting work memory.

### Recovery rehearsal

The cluster generated 84,346,776 bytes of write-ahead log during the three large uploads, 303,219,624 bytes for the initial publication seed and 263,448 bytes during concurrent reads and publication. These are changes in the cluster WAL insert position, including any concurrent work in that isolated cluster.

After a clean stop, the [fixture backup helper](../../tests/support/backup.rs) streamed a physical tar archive to an anonymous temporary file, authenticated each 1 MiB chunk and the final end marker with AES-256-GCM and synchronized the file. The key existed only in the test process. The archive held 668,613,100 bytes and took 1.90 seconds to write.

Restoring into a new directory took 1.51 seconds through authentication and unpacking, 1.77 seconds through PostgreSQL startup and **2.31 seconds through verification**. Verification checked both database roles, ran the [post-restore revocations](../operators/revoke-restored.sql), confirmed all 20 new revisions, checked zero active credentials and tickets, and recomputed the hashes and combined size of all 51 files in one package. This single local rehearsal excludes off-host transfer, operator response, key recovery and application restart. See the [operator procedure](../operators/postgres.md) for deployment backups.
