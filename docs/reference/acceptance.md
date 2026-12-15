# Release verification for Pages

The [implementation record](../../IMPLEMENTATION.md) describes the earlier milestones and deployment boundary. The [verification procedure](verification.md) explains how to repeat this check.

## Build identity

- Tested `pages/16-acceptance` at `9935ed1ef8f558b2913aa8f49aec431187a90ab9`, based on `547feec0295ed806e771876b35abdc8f6c240e25`. Git tree `c84fb46a5776ec10c075eb1df2a42d5e1ce7216b`.
- Ran `RUST_TEST_THREADS=4 scripts/verify --release` from 2026-12-15T08:32:39Z to 2026-12-15T08:41:17Z. An independent clone was clean at the start and finish. The command exited with status 0.
- Used Linux x86-64 with rustc 1.99.1 (58cf8f9c3 2026-10-13), cargo 1.99.1 (5f94df478 2026-08-27), Node v24.18.0, npm 11.16.0, Playwright 1.63.0 and PostgreSQL 16.16. The two Broker executables came from `5bd3d1b2247358531639fbce150072ddc7235ec0`.
- Checked formatting, Clippy with warnings denied, locked builds, 126 regular Rust tests, 7 web unit tests and 22 Playwright tests. The real Broker and performance tests ran separately after the default Rust suite. All passed.

## Integration results

| Exercise | Verified outcome |
| --- | --- |
| Local owner | Installed from scratch, published the example through the CLI and verified each file, then exercised private navigation, review and recovery. |
| Team | Enabled multiple users on a populated installation. Tested local groups, sharing grants, restricted links, public links and permission removal. Checked that only administrators can see service diagnostics. Two processes shared a PostgreSQL database without session affinity. |
| Microsoft | Signed fixture tests exercised group claims and application Graph separately. Only the deployment operator can confirm live tenant behavior and consent. |
| Browser | Ran HTTPS viewer scenarios on Chromium, Firefox and Linux WebKit. Exercised both link types, referrer checks, content ticket revocation and media seeks. |
| Agent | Used the CLI, the official MCP SDK, the web review screen and the real optional Broker. Verified the exact credential before and after rotation. See managed transfers below. |
| Guide | Repeated all 12 capture scenarios, the two-account reader exercise and the publication journey. See [figure comparisons](guide-review.md). |
| Database | Verified 001–006, synthetic upgrade and rollback, concurrent submission and collection, restoration, access revocation, and manifest integrity. |

### Managed transfers

```text
Single HTML: 14 bytes, 0 chunks, 0.12s
Multi-image guide: 196138 bytes, 4 chunks, 0.58s
Near package limit: 26214399 bytes, 534 chunks, 17.20s
```

### Measurements

See [the workload and earlier results](performance.md) for the machine, dataset, test definitions and variability. The table shows milliseconds in the final run. Browser search starts when the debounced request begins. HTTP measures the full request. All response and recovery checks passed.

| Measurement | Requests | Median | p95 |
| --- | ---: | ---: | ---: |
| HTTP empty root | 20 | 13.08 | 16.39 |
| HTTP empty prefix | 20 | 10.03 | 10.39 |
| HTTP 25 MiB upload+publish | 3 | 1599.30 | 1715.74 |
| HTTP single group folder | 20 | 21.54 | 26.84 |
| BROWSER folder | 20 | 68.10 | 82.60 |
| BROWSER selective | 20 | 30.30 | 32.80 |
| BROWSER broad | 20 | 225.30 | 239.70 |
| HTTP overlap 1 | 20 | 24.00 | 31.23 |
| HTTP overlap 50 | 20 | 30.06 | 30.37 |
| HTTP overlap 100 | 20 | 44.85 | 45.45 |
| HTTP deep folder | 20 | 23.50 | 23.99 |
| HTTP selective | 20 | 13.19 | 13.59 |
| HTTP broad | 20 | 204.98 | 207.02 |
| HTTP text | 20 | 13.96 | 14.36 |
| HTTP parallel submit | 20 | 203.89 | 311.10 |
| HTTP parallel review | 20 | 43.08 | 102.21 |
| HTTP parallel publish | 20 | 64.58 | 133.24 |
| HTTP parallel folder | 160 | 50.60 | 67.22 |
| HTTP first index | 1 | 43.84 | 43.84 |
| HTTP first view | 1 | 139.12 | 139.12 |
| HTTP warm index | 20 | 21.33 | 24.55 |
| HTTP warm views | 20 | 80.38 | 83.53 |

The following counters and abbreviated plan summaries come from the isolated fixture. The three plan queries use the same visibility checks as ordinary search.

```text
WAL three uploads 84346776 bytes
WAL 50k library 303222176 bytes
EXPLAIN qu: 6.068 ms, temp_blocks=0, Seq Scan on item_grants [2002 rows], Index Scan on item_title_prefix [2 rows], Index Scan on page_text_pkey [1 rows]
EXPLAIN re: 252.137 ms, temp_blocks=619, Seq Scan on item_grants [2002 rows], Seq Scan on items [49999 rows], Seq Scan on items [50519 rows], Seq Scan on page_heads [50005 rows], Index Scan on page_text_pkey [1 rows]
EXPLAIN zirconium: 5.669 ms, temp_blocks=0, Seq Scan on item_grants [2002 rows], Index Scan on item_title_prefix [0 rows], Index Scan on item_title_prefix [0 rows], Bitmap Index Scan on item_title_trgm [0 rows], Bitmap Index Scan on item_title_trgm [0 rows], Bitmap Heap Scan on page_text [3 rows], Bitmap Index Scan on published_words [3 rows], Index Scan on page_text_pkey [1 rows]
DB overlap 1: calls=200 exec_ms=433.80 hits=21849 reads=123 temp_writes=0
DB overlap 50: calls=200 exec_ms=541.87 hits=186570 reads=30 temp_writes=0
DB overlap 100: calls=200 exec_ms=826.93 hits=639328 reads=32 temp_writes=0
POOL checked out p50=8 max=8 saturated=498/967
WAL concurrent 252376 bytes
DB first view: calls=62 exec_ms=331.52 hits=8954 reads=3432 temp_writes=0
POOL checked out p50=6 max=6 saturated=0/805
DB warm views: calls=1240 exec_ms=6091.96 hits=126616 reads=66969 temp_writes=0
BACKUP 668633580 bytes elapsed 1.707351069s
RESTORE unpack=1.48955102s through_start=1.597949197s through_check=1.752680059s
```

## Artifact checksums

These SHA-256 values identify the tested files. The bundle line hashes the sorted manifest of individual embedded assets, as computed by [the build report](../../scripts/build-info). The two agent executables are test dependencies.

```text
4f09623c1c6dc5fcadb1cc6dde600d4b1f7db00ac326444c4a6b830ef4d4eccf  Cargo.toml
3ed2139878ed61f8f85038780ba5eb63e828b4d760215617db678d0173bda605  Cargo.lock
7ff68e752eb91ec71765eaa0f91ca9ea542081b3ae1f02cf369a59dd4d98ff9f  web/package.json
2010b915e0c83e89702e970fa1e4aa7a092e95219c3c2d9cd93c53ff55d0f418  web/package-lock.json
36fd82178593a245d228935eb56400e4271e3e2974b5aefc43dc6228fbda0445  target/release/pages
a457fb23e170918b2cf85c17aa9c7b3163390a22418870fd96f933d174869d1e  migrations/001_installation.sql
cef85df9f5c89757361d70204265847bdd7907c1f33f8fbd18d29328ddab638a  migrations/002_identity.sql
d0844e517d02f3d780d36ecd15082f84a57565a69dbf530592b5404b9ee368ad  migrations/003_library.sql
3623f9220b5711fd57643ac6338ca1b745eda0cd831d54448085a15712ca883e  migrations/004_publishing.sql
cb64bcfb60197ffd1bdc6ed104297630626e60ab575c4dd3e880474e1ba078e3  migrations/005_delivery.sql
5c42ba346e221893720e9b7f32232c788b066e786af0448990752ee3ea9eac2c  migrations/006_authority.sql
Bundle manifest b4e83082ffc2afccda50f6f218f0e601bb6037ffde2005bbbd65a9b13b1308fc
4866dcdb1192df058a5cf3eee6954f10bdcef62e7215aa63c6fd98538f9652e3  agent-access
8ef23016dece100162b49a135b07a61c7052a35f0cbdd314c12ecc00c36927fd  agent-access-broker
```
