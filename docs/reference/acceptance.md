# Historical verification at 57330f1

This record covers the December 15 build through migration 006. It predates migration 007 and later changes to the editor and viewer. Follow the [verification procedure](verification.md) for the current revision.

## Build identity

- Tested `pages/versions` at `57330f12a7637e5a9dd5c125e82322105e37a74a`, based on `5876477b03928d4969051abebdc6ee9a7ff2f535`. Git tree `cb970d20923ef6e23758777590d745c7f2cb8cc4`.
- Ran `RUST_TEST_THREADS=2 scripts/verify --release` from 2026-12-15T15:47:01Z to 2026-12-15T15:57:51Z. An independent clone was clean at the start and finish. The command exited with status 0.
- Used Linux x86-64 with rustc 1.99.1 (58cf8f9c3 2026-10-13), cargo 1.99.1 (5f94df478 2026-08-27), Node v24.18.0, npm 11.16.0, Playwright 1.63.0 and PostgreSQL 16.16.
- Checked formatting, Clippy with warnings denied, locked builds, 165 regular Rust tests, 7 web unit tests and 53 Playwright tests. The live browser suites and performance tests ran separately after the default Rust suite. All passed.

## Integration results

| Exercise | Verified outcome |
| --- | --- |
| Local owner | Installed from scratch, saved the example through the CLI, activated it and verified its files. Checked that a private working draft stays with its author. |
| Versions | Previewed inactive versions, activated a version, reactivated an earlier version without creating another copy and checked the next save. A stale activation failed. Withdrawal blocked affected files and links. |
| Agents | Created inactive versions over HTTP, MCP and CLI. Read files by version number. Exercised separate activation using the original credential, inherited policy, team ceiling, current project access and activation counter. |
| Team | Verified signed previews for Owner changes, protection for the last active Owner and recovery after multiple Owners leave. Enabled multiple users on a populated installation. Tested local groups, sharing grants, restricted links, public links and permission removal. Checked that only administrators can see service diagnostics. Two processes shared a PostgreSQL database without session affinity. |
| Microsoft | Signed fixture tests exercised group claims and application Graph separately. Only the deployment operator can confirm live tenant behavior and consent. |
| Browser | Ran HTTPS viewer scenarios on Chromium, Firefox and Linux WebKit. Exercised both link types, referrer checks, content ticket revocation and media seeks. |
| OAuth | Used the CLI and the official MCP SDK. Tested approval, denial, secret handling, two client types, resource separation, uploads across refresh, concurrent reuse, disconnect and revocation. Manual API tokens are optional and disabled on new installations. |
| Guide | Repeated all 12 capture scenarios, the two-account reader exercise and the CLI and MCP walkthrough. See [figure comparisons](guide-review.md). |
| Database | Verified 001–006, synthetic upgrade and rollback, concurrent submission and collection, restoration, access revocation, and manifest integrity. |

### Measurements

See [the workload and earlier results](performance.md) for the machine, dataset, test definitions and variability. The table shows milliseconds in the final run. Browser search starts when the debounced request begins. HTTP measures the full request. All response and recovery checks passed.

| Measurement | Requests | Median | p95 |
| --- | ---: | ---: | ---: |
| HTTP empty root | 20 | 7.04 | 11.71 |
| HTTP empty prefix | 20 | 16.05 | 18.33 |
| HTTP 25 MiB upload, save and activate | 3 | 1733.64 | 1846.43 |
| HTTP single group folder | 20 | 7.96 | 10.24 |
| BROWSER folder | 20 | 33.30 | 59.40 |
| BROWSER selective | 20 | 51.20 | 52.20 |
| BROWSER broad | 20 | 56.00 | 56.60 |
| HTTP overlap 1 | 20 | 10.58 | 14.15 |
| HTTP overlap 50 | 20 | 11.74 | 12.01 |
| HTTP overlap 100 | 20 | 12.85 | 13.04 |
| HTTP deep folder | 20 | 10.36 | 10.61 |
| HTTP selective | 20 | 24.04 | 25.07 |
| HTTP broad | 20 | 26.53 | 26.93 |
| HTTP text | 20 | 21.07 | 21.71 |
| HTTP parallel save | 20 | 266.90 | 312.62 |
| HTTP parallel version detail | 20 | 31.64 | 54.26 |
| HTTP parallel activation | 20 | 42.99 | 87.09 |
| HTTP parallel folder | 160 | 21.35 | 28.32 |
| HTTP first index | 1 | 46.35 | 46.35 |
| HTTP first view | 1 | 155.18 | 155.18 |
| HTTP warm index | 20 | 21.89 | 25.63 |
| HTTP warm views | 20 | 70.00 | 73.52 |

The following counters and abbreviated plan summaries come from the isolated fixture. The three plan queries use the same visibility checks as ordinary search.

```text
DB uploads: calls=1081 exec_ms=4208.52 hits=370042 reads=40449 temp_writes=0
WAL three uploads 84358968 bytes
WAL 50k library 339909920 bytes
EXPLAIN qu: 15.961 ms, temp_blocks=0, Seq Scan on item_grants [2002 rows], Index Scan on item_title_prefix [0 rows], Index Scan on item_title_prefix [0 rows], Index Scan on item_title_prefix [1 rows], Index Scan on page_text_pkey [1 rows]
EXPLAIN re: 16.022 ms, temp_blocks=0, Seq Scan on item_grants [2002 rows], Index Scan on project_title_prefix [0 rows], Index Scan on project_title_prefix [52 rows], Index Scan on page_text_pkey [1 rows]
EXPLAIN zirconium: 5.9 ms, temp_blocks=0, Seq Scan on item_grants [2002 rows], Index Scan on item_title_prefix [0 rows], Index Scan on item_title_prefix [0 rows], Index Scan on item_title_prefix [0 rows], Bitmap Index Scan on item_title_trgm [0 rows], Bitmap Index Scan on item_title_trgm [0 rows], Bitmap Heap Scan on page_text [3 rows], Bitmap Index Scan on published_words [3 rows], Index Scan on page_text_pkey [1 rows]
DB browser: calls=476 exec_ms=4088.24 hits=344724 reads=5513 temp_writes=0
DB overlap 1: calls=120 exec_ms=179.65 hits=10917 reads=52 temp_writes=0
DB overlap 50: calls=120 exec_ms=190.13 hits=10960 reads=0 temp_writes=0
DB overlap 100: calls=120 exec_ms=200.84 hits=10960 reads=0 temp_writes=0
DB broad: calls=100 exec_ms=282.68 hits=120840 reads=0 temp_writes=0
POOL checked out p50=4 max=8 saturated=222/941
DB parallel: calls=2260 exec_ms=7608.90 hits=147261 reads=49674 temp_writes=0
WAL concurrent 290304 bytes
CACHE first view: hits=0 misses=51 bytes=26214400 entries=51
DB first view: calls=111 exec_ms=335.81 hits=9918 reads=3431 temp_writes=0
POOL checked out p50=6 max=6 saturated=0/708
CACHE warm views: hits=1020 misses=0 bytes=26214400 entries=51
DB warm views: calls=1200 exec_ms=4533.81 hits=121954 reads=17 temp_writes=0
BACKUP 737765140 bytes elapsed 2.113642009s
RESTORE unpack=1.564066036s through_start=1.673013786s through_check=1.827768371s
```

## Artifact checksums

These SHA-256 values identify the tested files. The bundle line hashes the sorted manifest of individual embedded assets, as computed by [the build report](../../scripts/build-info).

```text
d6694de273be310ab97551e0c333e021d3b4b655950a4988421b72012aa7e026  Cargo.toml
03e0dbddf51a6d21d37105c7644b9efb597c4f6170cdf577ed15326abd373d92  Cargo.lock
7ff68e752eb91ec71765eaa0f91ca9ea542081b3ae1f02cf369a59dd4d98ff9f  web/package.json
2010b915e0c83e89702e970fa1e4aa7a092e95219c3c2d9cd93c53ff55d0f418  web/package-lock.json
83eea0b4ba8db864bd511fde27bedfe7264df7a86ff8ba65cda3b4d000504eac  target/release/pages
2f9a8b6c88c4bcf3006bb25ddd30ec19e6a08752ca0244002b1ad705ebae6eba  migrations/001_installation.sql
cef85df9f5c89757361d70204265847bdd7907c1f33f8fbd18d29328ddab638a  migrations/002_identity.sql
925135100da1eeefbfba65dfe3bec92cfa4be9b6c09417242f53d06b15a33c9e  migrations/003_library.sql
644114b11d0af5aaa345b5ecd81470fa6ad605a4a3cf4aebb7a8ca757d56aaa3  migrations/004_publishing.sql
6f8140c5a9346cac572b7243b8cd9c7bd44721a8dd57c35f9e71619bb3b58fa9  migrations/005_delivery.sql
65eced6bc5e4b89b09d6e481c060c017b7f6fc32634c8c1942bdd5d0703b24c2  migrations/006_authority.sql
Bundle manifest e919c7b421ee76c73bcd974dee56461b7cebd99426678f8bbc1d40425e7436bf
```
