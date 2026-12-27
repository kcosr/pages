# Changelog

The [release guide](docs/release.md) describes versioning and verification. Entries here describe the Pages software. Documents published in Pages have their own version history.

## [Unreleased]

## [0.1.0] - 2026-12-27

### Upgrade notes

- For an existing installation, [back up PostgreSQL and stop all writers](docs/operators/postgres.md#upgrade-backup-and-rollback) before running `pages db migrate`. For installations with the matching 001–006 schema, migration 007 moves pages with only discarded private drafts to Trash. Their files remain until an Owner confirms Empty Trash.
- Unset `PGHOSTADDR` for PostgreSQL TCP connections. Pages now rejects this environment override to keep the destination consistent with the configured host.
- Restart each Pages instance after rotating PostgreSQL CA or client certificate files. SQLx caches TLS settings for the life of the connection pool. Follow the [credential rotation procedure](docs/operators/postgres.md#run-and-maintain).

### Added

- Release the Pages software under the [MIT License](LICENSE). See the [image credits](docs/reference/example.md#image-credits) for the third-party telescope images.
- Publish HTML files or folders with local assets. Read interactive pages in an isolated viewer, organize them in folders and search titles or indexed content.
- Edit private drafts, compare numbered versions, preview changes and reactivate an earlier version at the same address.
- Connect agents over the CLI, HTTP or MCP. Review agent submissions before activation or delegate activation in selected locations.
- Start with a local owner, then add shared projects, named grants, live or snapshot links and optional Microsoft Entra sign-in.
- Follow the illustrated guide in the app or [start with the field guide](docs/reference/example.md).

### Fixed

- Show the exact UTC expiry stored for a share link when previewing a timestamp with more than six fractional digits.
- Update the web build to Vite 8.2.6, which includes the [development server security fix](https://github.com/advisories/GHSA-p4f5-76q4-ffq7).
- Update the Microsoft sign-in dependency to use [RSA 0.10](https://rustsec.org/advisories/RUSTSEC-2023-0071.html). Upgrade SQLx to 0.9.1 and update the [optional SQLite dependency](https://rustsec.org/advisories/RUSTSEC-2026-0459.html) in the lockfile. Pages continues to use PostgreSQL.

### Changed

- Check the server and web versions together and review dependency advisories during release verification and publication. [#1](https://github.com/kcosr/pages/pull/1)
