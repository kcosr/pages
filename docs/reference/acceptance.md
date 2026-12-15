# Release verification for Pages

The [implementation record](../../IMPLEMENTATION.md) describes the earlier milestones and deployment boundary. The [verification procedure](verification.md) explains how to repeat this check.

## Build identity

- Tested `pages/oauth` at `2228e5e7446eb53808eca93a77f4fe7d63f0ed8a`, based on `48099a971ded3b2e243433261c3991a2a214c8af`. Git tree `f97984661622486e6eaacfa36671225f53a57343`.
- Ran `RUST_TEST_THREADS=4 scripts/verify --release` from 2026-12-15T09:31:03Z to 2026-12-15T09:40:44Z. An independent clone was clean at the start and finish. The command exited with status 0.
- Used Linux x86-64 with rustc 1.99.1 (58cf8f9c3 2026-10-13), cargo 1.99.1 (5f94df478 2026-08-27), Node v24.18.0, npm 11.16.0, Playwright 1.63.0 and PostgreSQL 16.16.
- Checked formatting, Clippy with warnings denied, locked builds, 136 regular Rust tests, 7 web unit tests and 31 Playwright tests. The live browser suites and performance tests ran separately after the default Rust suite. All passed.

## Integration results

| Exercise | Verified outcome |
| --- | --- |
| Local owner | Installed from scratch, published the example through the CLI and verified each file, then exercised private navigation, review and recovery. |
| Team | Enabled multiple users on a populated installation. Tested local groups, sharing grants, restricted links, public links and permission removal. Checked that only administrators can see service diagnostics. Two processes shared a PostgreSQL database without session affinity. |
| Microsoft | Signed fixture tests exercised group claims and application Graph separately. Only the deployment operator can confirm live tenant behavior and consent. |
| Browser | Ran HTTPS viewer scenarios on Chromium, Firefox and Linux WebKit. Exercised both link types, referrer checks, content ticket revocation and media seeks. |
| OAuth | Used the CLI and the official MCP SDK. Tested approval, denial, secret handling, two client types, resource separation, uploads across refresh, concurrent reuse, disconnect and revocation. Manual API tokens are optional and disabled on new installations. |
| Guide | Repeated all 12 capture scenarios, the two-account reader exercise and the publication journey. See [figure comparisons](guide-review.md). |
| Database | Verified 001–006, synthetic upgrade and rollback, concurrent submission and collection, restoration, access revocation, and manifest integrity. |

### Measurements

See [the workload and earlier results](performance.md) for the machine, dataset, test definitions and variability. The table shows milliseconds in the final run. Browser search starts when the debounced request begins. HTTP measures the full request. All response and recovery checks passed.

| Measurement | Requests | Median | p95 |
| --- | ---: | ---: | ---: |
| HTTP empty root | 20 | 12.73 | 17.03 |
| HTTP empty prefix | 20 | 9.55 | 9.70 |
| HTTP 25 MiB upload+publish | 3 | 1585.22 | 1699.12 |
| HTTP single group folder | 20 | 20.98 | 26.30 |
| BROWSER folder | 20 | 74.50 | 83.60 |
| BROWSER selective | 20 | 30.60 | 228.60 |
| BROWSER broad | 20 | 228.20 | 256.40 |
| HTTP overlap 1 | 20 | 23.73 | 30.93 |
| HTTP overlap 50 | 20 | 29.97 | 30.69 |
| HTTP overlap 100 | 20 | 44.65 | 45.27 |
| HTTP deep folder | 20 | 23.23 | 23.99 |
| HTTP selective | 20 | 13.05 | 13.51 |
| HTTP broad | 20 | 209.06 | 212.36 |
| HTTP text | 20 | 14.00 | 15.04 |
| HTTP parallel submit | 20 | 193.84 | 334.72 |
| HTTP parallel review | 20 | 43.38 | 103.25 |
| HTTP parallel publish | 20 | 64.91 | 127.80 |
| HTTP parallel folder | 160 | 52.16 | 68.54 |
| HTTP first index | 1 | 46.02 | 46.02 |
| HTTP first view | 1 | 156.16 | 156.16 |
| HTTP warm index | 20 | 22.65 | 28.20 |
| HTTP warm views | 20 | 89.16 | 102.14 |

The following counters and abbreviated plan summaries come from the isolated fixture. The three plan queries use the same visibility checks as ordinary search.

```text
WAL three uploads 84346872 bytes
WAL 50k library 303344296 bytes
EXPLAIN qu: 6.004 ms, temp_blocks=0, Seq Scan on item_grants [2002 rows], Index Scan on item_title_prefix [2 rows], Index Scan on page_text_pkey [1 rows]
EXPLAIN re: 257.379 ms, temp_blocks=619, Seq Scan on item_grants [2002 rows], Seq Scan on items [49999 rows], Seq Scan on items [50519 rows], Seq Scan on page_heads [50005 rows], Index Scan on page_text_pkey [1 rows]
EXPLAIN zirconium: 5.624 ms, temp_blocks=0, Seq Scan on item_grants [2002 rows], Index Scan on item_title_prefix [0 rows], Index Scan on item_title_prefix [0 rows], Bitmap Index Scan on item_title_trgm [0 rows], Bitmap Index Scan on item_title_trgm [0 rows], Bitmap Heap Scan on page_text [3 rows], Bitmap Index Scan on published_words [3 rows], Index Scan on page_text_pkey [1 rows]
DB overlap 1: calls=200 exec_ms=430.11 hits=22075 reads=117 temp_writes=0
DB overlap 50: calls=200 exec_ms=541.30 hits=186786 reads=34 temp_writes=0
DB overlap 100: calls=200 exec_ms=826.14 hits=639553 reads=27 temp_writes=0
POOL checked out p50=8 max=8 saturated=519/973
WAL concurrent 256712 bytes
DB first view: calls=62 exec_ms=329.93 hits=8975 reads=3432 temp_writes=0
POOL checked out p50=6 max=6 saturated=0/907
DB warm views: calls=1240 exec_ms=6360.92 hits=127488 reads=67022 temp_writes=0
BACKUP 669022720 bytes elapsed 1.73583318s
RESTORE unpack=1.534248166s through_start=1.642907701s through_check=1.806328026s
```

## Artifact checksums

These SHA-256 values identify the tested files. The bundle line hashes the sorted manifest of individual embedded assets, as computed by [the build report](../../scripts/build-info).

```text
d6694de273be310ab97551e0c333e021d3b4b655950a4988421b72012aa7e026  Cargo.toml
03e0dbddf51a6d21d37105c7644b9efb597c4f6170cdf577ed15326abd373d92  Cargo.lock
7ff68e752eb91ec71765eaa0f91ca9ea542081b3ae1f02cf369a59dd4d98ff9f  web/package.json
2010b915e0c83e89702e970fa1e4aa7a092e95219c3c2d9cd93c53ff55d0f418  web/package-lock.json
e583a6628fed615d10ce5f2f0a78b09a19bd7fe018659d9cbceff8a7c69f522c  target/release/pages
7b5daa54099ac6c58ab2674416c6144c50b00b442c01a5bc0c4d61eda320879a  migrations/001_installation.sql
cef85df9f5c89757361d70204265847bdd7907c1f33f8fbd18d29328ddab638a  migrations/002_identity.sql
7fb75183d3b5abb5ddfa7b5cbbe5d681ab325c2ee918ce6b250a4f25ee3c9448  migrations/003_library.sql
3623f9220b5711fd57643ac6338ca1b745eda0cd831d54448085a15712ca883e  migrations/004_publishing.sql
cb64bcfb60197ffd1bdc6ed104297630626e60ab575c4dd3e880474e1ba078e3  migrations/005_delivery.sql
b04c5e9d9b0a8a8bc94d92fca869f93e19c475af0fda7e1498cbc004cbc6ae02  migrations/006_authority.sql
Bundle manifest c7eea47e9f8958497f8bae0cee6a6bf0c36ef6228b098a24f4475acfc1dab457
```
