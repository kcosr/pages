# PostgreSQL installation and recovery

Pages keeps its library, access rules, immutable page packages, revision history, review decisions, operation receipts and audit events in one PostgreSQL database. Use a dedicated writable PostgreSQL 16 or later database with UTF-8 encoding. Install the server package that provides the trusted `pg_trgm` extension. The first migration creates the extension in the private `pages` schema.

## Provision the database

The example uses the standard PostgreSQL administration tools on a host where the provisioning administrator can connect to the intended cluster. Run it from the repository root. Review the target and the [role definitions](roles.sql) before creating the roles. They are cluster-wide.

```sh
psql -X -v ON_ERROR_STOP=1 -d postgres -f docs/operators/roles.sql
createdb --owner=pages_owner --encoding=UTF8 --template=template0 pages
psql -X -v ON_ERROR_STOP=1 -d postgres
```

At the interactive prompt, limit connections to the intended roles and set independent passwords through the protected password prompts. Adapt the login setup for certificate or local peer authentication when applicable.

```sql
REVOKE ALL ON DATABASE pages FROM PUBLIC;
GRANT CONNECT ON DATABASE pages TO pages_runtime;
SET password_encryption = 'scram-sha-256';
\password pages_owner
\password pages_runtime
\q
```

| Role | Purpose |
| --- | --- |
| `pages_owner` | Non-superuser database owner. Runs installation, migration and operator recovery. Can explicitly select the maintenance role during installation. Keep its login outside the service environment. |
| `pages_runtime` | Non-superuser service identity. Runs normal requests and verification. It has no role memberships, schema creation rights, migration ledger access or direct authority to change installation mode or delete content permanently. |
| `pages_maintenance` | Non-login owner of the [constrained transfer, purge and blob routines](../../migrations/006_authority.sql). Its temporary schema creation grant is revoked by the migration. |

Keep each role free from additional grants or memberships. Apply a narrow client address allowlist in PostgreSQL, use SCRAM for password authentication, and require TLS for all TCP connections. Use the same writable endpoint on every instance. A stale replica cannot authorize a request.

## Connect and verify

Store the two URLs separately. Examples below omit passwords. If using passwords, percent-encode the password component inside each protected URL. Keep the full URL out of command arguments, shell history and logs.

```text
postgresql://pages_owner@database.example.com:5432/pages?sslmode=verify-full&sslrootcert=/run/pages/ca.pem
postgresql://pages_runtime@database.example.com:5432/pages?sslmode=verify-full&sslrootcert=/run/pages/ca.pem
```

For a local Unix-domain socket, supply a host name in the authority and the absolute socket directory as the `host` query parameter. The socket path selects the transport. Keep the socket directory and server authentication rules under administrator control.

```text
postgresql://pages_runtime@localhost/pages?host=/run/postgresql&sslmode=disable
```

An empty authority host such as `@/pages` fails validation. TCP requires `sslmode=verify-full` including on loopback. Use `sslrootcert` for a private CA and `sslcert` and `sslkey` together for client certificates. Avoid ambient PostgreSQL environment overrides. Additional startup options are rejected.

Use either the protected file variable or its direct counterpart for each connection. Set file permissions to `0600` or `0400` and give access only to the account that runs that command.

```sh
PAGES_OWNER_DATABASE_URL_FILE=/run/pages-admin/owner-url pages db migrate
DATABASE_URL_FILE=/run/pages/runtime-url pages db verify
```

The direct variables are `PAGES_OWNER_DATABASE_URL` and `DATABASE_URL`. Run migrations while all Pages writers and restart controllers are stopped. A transaction advisory lock serializes migration commands. An application instance does not automatically install missing migrations. The owner applies the embedded [ordered migrations](../../migrations/) and records the version, SHA-256 of each script, unique operation ID, completion time and catalog fingerprint in one transaction. An interrupted installation can be checked by repeating the same command. A successful repeat preserves the ledger.

Verification checks the runtime identity, writable endpoint, PostgreSQL version, encoding, migration sequence and checksums, schema objects, extension, indexes, triggers, grants and single-user invariants. A fresh installation starts with one private library to bootstrap, multiple users disabled, review required for agent updates, and public links and Empty Trash disabled. Continue with [the application setup](../../README.md).

**If verification fails**, stop before enabling traffic. Confirm the connection role, endpoint and application build. For catalog or checksum drift, compare the recorded installation and matching release in a private restore. Preserve evidence of manual changes. Do not edit checksums, rebuild the ledger or silently recreate a populated schema.

## Run and maintain

- Budget the configured pool on every instance, including overlapping instances during a rollout. The service defaults to eight connections per instance. Leave capacity for operators and monitoring. Connection acquisition is bounded to ten seconds. Connections use a five-second lock timeout, 30-second statement and idle-in-transaction timeouts, a five-minute idle lifetime and a 30-minute maximum lifetime. Verify equivalent settings on any managed endpoint or pooler.
- Keep the database role and TLS verification intact during rotation. Test a new connection with `pages db verify`, then restart instances with the new URL or certificate. Verify each instance before retiring the old credentials.
- Monitor pool waits, statement and lock timeouts, refused writes, disk and WAL growth, failed review operations, upload expiry, dead rows, autovacuum and index health. Check both service readiness and the writable database. A successful process liveness probe alone does not establish database availability.
- A connection loss after COMMIT was sent has an uncertain outcome. Check the operation receipt with the original user and operation UUID on the writable database. Submit the identical operation with the same key if needed. A fresh UUID can duplicate work.
- Upload data lives in unlogged tables. Crash recovery or failover can clear incomplete uploads. Check the durable receipt first, then stage the original package again when needed. The committed files and their references are logged.
- Empty Trash requires explicit installation enablement, a freshly authenticated owner and a short-lived confirmation for the exact batches. It removes content references and leaves audit evidence and redacted retry records. Physical storage reclamation is separate. In a short runtime transaction at `READ COMMITTED`, `SELECT pages.collect_blobs(100)` returns the number of deleted blobs. Bound each invocation to 1–1,000 candidates. The routine skips locked blobs, checks active upload manifests and retained packages twice and observes a one-hour grace period. Retained references protect bytes shared between projects. Normal PostgreSQL vacuuming makes space reusable.

## Upgrade, backup and rollback

1. Drain all Pages instances. Stop workers and prevent automatic restarts. Record the current binary, PostgreSQL major version, extension version, configuration and role definitions. Run `pages db verify` with the existing binary.
2. Take a consistent encrypted backup and prove that it restores in isolation. For a dedicated cluster, a clean PostgreSQL shutdown followed by a protected physical backup of the complete data directory, external tablespaces and WAL is an option. A managed physical snapshot must provide equivalent consistency. Retain PostgreSQL settings, credentials and deployment keys in separately protected recovery storage. Do not copy files from a running cluster as a stopped backup.
3. For an upgrade, start the database, run the new binary's owner migration and runtime verification while Pages remains stopped, then validate representative library reads, authorization and a test publication before routing traffic. If the new version fails, restore the matched pre-upgrade backup and previous binary in isolation. Preserve the failed database for investigation. A rollback loses writes accepted after the backup point.
4. Restore the complete backup to an isolated instance with a compatible PostgreSQL installation. Restrict connectivity to operators. Confirm the expected server, database, schema and release before connecting any application. Verify the restored ledger with the matching binary. Treat catalog changes from a PostgreSQL major upgrade as a separate migration that must be rehearsed.
5. Before reopening any restored database, run the [offline revocation script](revoke-restored.sql) as `pages_owner`. Use the standard PostgreSQL client environment or a protected service profile to select the restored endpoint. This command assumes that profile points to the isolated database.

   ```sh
   psql -X -v ON_ERROR_STOP=1 -U pages_owner -d pages -f docs/operators/revoke-restored.sql
   ```

   The script clears uploads, tickets, login flows, pending purge handles and directory evidence. It revokes restored sessions, API tokens and links, advances versions and records the recovery event. Reconcile user disablement, passwords, memberships, grants, ownership and directory settings against current records. Review changes since the backup. Rotate compromised credentials and keys, refresh directory membership when applicable and issue new tokens and links deliberately.
6. Run `pages db verify` and repeat authorized and denied reads, including a revoked link. Inspect a sample of current and historical manifests, compare hashes and verify file bytes. Check review state, Trash and object visibility under several principals. Restore traffic only after those checks pass. Keep encrypted backups under the retention policy even when operational Trash has been emptied.

## Test the database layer

The [PostgreSQL integration tests](../../tests/postgres.rs) start independent loopback clusters with private TLS roots and synthetic SCRAM credentials. Install PostgreSQL 16+ server tools including `initdb`, `postgres`, `pg_ctl`, `pg_trgm`, OpenSSL, and the Rust toolchain. Run as an ordinary user with a private writable temporary directory and loopback access. Set `PAGES_TEST_PG_BIN` to the absolute server tools directory when needed.

```sh
export PAGES_TEST_PG_BIN=/path/to/postgresql/bin
cargo test --locked --test postgres
cargo test --locked --lib postgres::
```

The [test-only upgrade manifest](../../src/postgres/upgrade_test.rs) exercises the production migration runner against a populated database. The suite covers migration and CLI role separation, verified TLS and local sockets, the [relational checks](../../design/checks.sql), runtime denials, concurrent decisions, a lost commit reply, rollback after a synthetic forward migration, stopped physical restore, staged uploads, transfer, purging and concurrent blob collection. The restore test uses temporary synthetic data. Rehearse backup encryption, deployment-specific recovery and key rotation separately.
