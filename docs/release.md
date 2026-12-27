# Releasing Pages

A Pages release names a source commit, including the web client source and database migrations. It has no effect on the active versions of documents in a library. Publication, repository visibility and deployment are separate operations.

## Everyday changes

Describe user-visible and operational changes in [Unreleased](../CHANGELOG.md#unreleased). Link the relevant pull request and call out changes to installation, granted access, database compatibility or recovery. Keep dated sections intact. Leave product versions for the release PR.

Use the pinned [Node](../.node-version) and [Rust](../rust-toolchain.toml) versions. Run these from the repository root.

```sh
scripts/release.mjs check
node --test scripts/release.test.mjs
scripts/verify
```

The first two commands need no database. The helper tests use Git and `ssh-keygen` to sign a local tag with a disposable key. Web builds check the product version in both manifests and both lockfiles. The CLI, MCP server and administrator diagnostics report the version in `Cargo.toml`. The [verification guide](reference/verification.md) covers the database and browser prerequisites for the full suite.

## Security and privacy review

Install [cargo-audit](https://crates.io/crates/cargo-audit) and run the dependency scan from a checkout with network access.

```sh
cargo install cargo-audit --locked
scripts/release-advisories.mjs
```

Release verification, publish preview and publication use the same scan. It requires an updated RustSec database and checks the Rust lockfile. Because RustSec matches package sources, the helper also checks the name and version of each Git dependency against crates.io advisories using the same database. Review the pinned changes separately for issues specific to that commit. The npm scan queries the registry online and includes development, optional and peer dependencies.

Both scans check dependency counts against the lockfiles. Failed scans, Rust vulnerabilities, unsoundness reports and npm advisories at any severity stop the release. Review maintenance warnings and check repository security advisories and Dependabot alerts separately if available.

The Microsoft sign-in library is pinned to an upstream revision containing the [RSA fix](https://github.com/ramosbugs/openidconnect-rs/pull/259). Switch to a published version once it includes that fix. Record maintenance warnings and follow-up work in the release PR. Pages uses Jiff for timestamps. Track the remaining [Chrono warning](https://rustsec.org/advisories/RUSTSEC-2026-0543.html) in [OpenID Connect](https://github.com/ramosbugs/openidconnect-rs/pull/264) and [OAuth2](https://github.com/ramosbugs/oauth2-rs/pull/355) with `cargo tree --locked --target all -i chrono`.

A package scan cannot verify a deployment. Check the [operational guidance](../SECURITY.md) separately.

Before making a repository public, review the entire Git history, identities, branch and tag names, pull requests, issue discussions, workflow logs, source archives and third-party credits. Scan both the checkout and history for secrets. Inspect images and metadata, especially sign-in, administration, link and token screenshots. Use disposable fixtures. Rotate any exposed credential before addressing history. Resolve publication rights and licensing before distribution.

Arrange a monitored private reporting channel before publication. When the repository becomes public, [enable private vulnerability reporting](https://docs.github.com/en/code-security/security-advisories/working-with-repository-security-advisories/configuring-private-vulnerability-reporting-for-a-repository) and verify that **Report a vulnerability** is available. If that channel is unavailable, include a monitored private contact in [SECURITY.md](../SECURITY.md) before going public.

## Prepare the release

Use a clean branch based on freshly fetched main. The first release can date the existing unpublished 0.1.0 version. Later releases require a higher stable X.Y.Z. During 0.x, use a minor increment for features or breaking changes and patch for fixes. From 1.0 onward, reserve major increments for breaking changes.

```sh
git fetch origin main --tags
git switch -c release/0.1.0 origin/main
scripts/release.mjs prepare 0.1.0 --dry-run
scripts/release.mjs prepare 0.1.0
git diff
```

Preparation updates the named packages and lockfiles, dates the pending notes in UTC and leaves an empty Unreleased section. For later releases, substitute `patch`, `minor`, `major` or the target version. Review the diff and commit it. Run verification from the clean commit so the build report identifies the exact source.

```sh
RUST_TEST_THREADS=2 scripts/verify --release
```

Open a release PR. Include the tested commit, test results, advisory review, migration and rollback considerations and any steps requiring a real deployment. Keep logs and machine-specific evidence outside the repository.

## Publish source

Publish only with owner approval. Fetch and fast-forward the clean main checkout after merging. Compare its Git tree with the reviewed release. If an unrelated change landed, reconcile the notes and review the new commit before tagging. Confirm the exact target and version, then rerun verification and read the preview.

```sh
git fetch origin main --tags
git merge --ff-only origin/main
git log -1 --format='%H %T %s%nAuthor %an <%ae>%nCommitter %cn <%ce>'
RUST_TEST_THREADS=2 scripts/verify --release
scripts/release.mjs publish 0.1.0 --dry-run
scripts/release.mjs publish 0.1.0
```

The GitHub CLI must be authenticated for `kcosr/pages`. The helper checks the effective fetch and push URLs for origin, the remote main commit, the release notes, existing tags and the GitHub release. It pushes a single annotated tag using the authenticated account’s GitHub no-reply identity, then creates a source release from the dated notes. The preview creates neither. Inspect both GitHub source archives against the tag, including file contents and executable bits.

The helper honors Git’s tag signing configuration and verifies signed tags locally before publication. If signing is enabled, confirm that the signing key is suitable for public use and that `git verify-tag` can verify it on the release host.

If a push failed, inspect the local tag and retry at the same commit. If the tag was pushed and publication stopped, fetch main and tags. Retry with the same GitHub account. The helper checks the tag’s target, no-reply identity and message before creating the release. If main has advanced, use `git switch --detach v0.1.0` in a clean checkout and retry the preview and publish steps there. The tagged commit must remain on main. A matching published release is left alone. Never move a published tag.

## Build and install

Build any distributable binary from the final tag using the [installation guide](operators/installation.md). Run `scripts/build-info` immediately after building to record the source, checksums and tool versions. Verify the binary version with `pages --version`. Follow the [backup and migration procedure](operators/postgres.md#upgrade-backup-and-rollback) for a separately authorized deployment. Compare the running executable with [administrator diagnostics](operators/installation.md#replicas-and-operations).
