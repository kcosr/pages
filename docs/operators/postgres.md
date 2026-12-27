# PostgreSQL installation and recovery

Pages keeps its library, access rules, immutable packages, saved versions, activation history, operation receipts and audit events in one PostgreSQL database. Use a dedicated writable PostgreSQL 16 or later database with UTF-8 encoding. Install the server package that provides the trusted `pg_trgm` extension. The first migration creates the extension in the private `pages` schema.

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
| `pages_runtime` | Non-superuser service identity. Runs normal requests and verification. It can read the migration ledger during verification. It has no role memberships, schema creation rights, ledger write privileges or direct authority to change installation mode or delete content permanently. |
| `pages_maintenance` | Non-login owner of the [constrained transfer, purge and blob routines](../../migrations/006_authority.sql). Its temporary schema creation grant is revoked by the migration. |

Keep each role free from additional grants or memberships. Apply a narrow client address allowlist in PostgreSQL, use SCRAM for password authentication, and require TLS for all TCP connections. Use the same writable endpoint on every instance. A stale replica cannot authorize a request.

## Run test and production on the same host

You can run two independent Pages installations on one host. Use **separate PostgreSQL clusters** when test and production need independent database credentials. Give each cluster its own port or socket directory, role setup, passwords, network access rules and backup policy. A shared host still shares operating system and storage resources.

If both installations have the same trusted operators and database access boundary, you can instead create two databases in one cluster. Provision the fixed roles once. As the provisioning administrator, use these commands in place of the single `createdb` command above.

```sh
createdb --owner=pages_owner --encoding=UTF8 --template=template0 pages_test
createdb --owner=pages_owner --encoding=UTF8 --template=template0 pages_prod
psql -X -v ON_ERROR_STOP=1 -d postgres <<'SQL'
REVOKE ALL ON DATABASE pages_test, pages_prod FROM PUBLIC;
GRANT CONNECT ON DATABASE pages_test, pages_prod TO pages_runtime;
SQL
```

For each installation, configure the owner URL in its protected operator environment and the runtime URL in its service environment. The owner and runtime URL paths for test must both end in `/pages_test` before any query string. Use `/pages_prod` for production. For example, the test runtime URL might be `postgresql://pages_runtime@database.example.com:5432/pages_test?sslmode=verify-full&sslrootcert=/run/pages-test/ca.pem`.

Run migration, verification and initial owner setup separately for each database. Before each operation confirm the target with `SELECT current_database(), current_user;` through a protected connection. Use separate application configuration directories, cursor and proxy keys, management and content host names, and listener ports. Browsers can send the same host cookie to multiple ports. Distinct management host names prevent test sign-ins from replacing production sessions.

**Shared cluster roles have shared passwords.** The fixed `pages_runtime` login above can connect to both databases, and `pages_owner` owns both. Changing the URL path with those credentials can reach the other database. A compromise of one deployment could therefore expose both. Credential rotation affects both installations. Physical backup and restore cover the whole cluster. Use independent clusters if either environment must be isolated from the other.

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

An empty authority host such as `@/pages` fails validation. TCP requires `sslmode=verify-full` including on loopback. Use `sslrootcert` for a private CA and `sslcert` and `sslkey` together for client certificates. Unset `PGHOSTADDR` for TCP connections. Pages rejects this override because it can change the destination even when the URL specifies a host. Avoid other PostgreSQL environment overrides. Additional startup options are rejected.

Use either the protected file variable or its direct counterpart for each connection. Set file permissions to `0600` or `0400` and give access only to the account that runs that command.

```sh
PAGES_OWNER_DATABASE_URL_FILE=/run/pages-admin/owner-url pages db migrate
DATABASE_URL_FILE=/run/pages/runtime-url pages db verify
```

The direct variables are `PAGES_OWNER_DATABASE_URL` and `DATABASE_URL`. Run migrations while all Pages writers and restart controllers are stopped. A transaction advisory lock serializes migration commands. An application instance does not automatically install missing migrations. The owner applies the embedded [ordered migrations](../../migrations/) and records the version, SHA-256 of each script, unique operation ID, completion time and catalog fingerprint in one transaction. An interrupted installation can be checked by repeating the same command. A successful repeat preserves the ledger.

Verification checks the runtime identity, writable endpoint, PostgreSQL version, encoding, migration sequence and checksums, schema objects, extension, indexes, triggers, grants and single-user invariants. Bootstrap creates the first owner and personal library. Fresh installations default to single-user mode with public links, personal API tokens and Empty Trash disabled. Saving a version never activates it automatically. By default a person must activate it. The owner can allow agents to activate their own saved versions, subject to their credential scopes, current access and the installation switch for shared projects. Continue with [the application setup](../../README.md).

For an existing database with the matching 001–006 baseline, follow the upgrade procedure below. [Migration 007](../../migrations/007_private_discards.sql) puts previously stranded pages with only discarded private drafts in Trash. It retains their files until an Owner confirms Empty Trash. Repeat the migration command safely if interrupted. An earlier development database with different baseline checksums requires a separate database for this build. Keep the old database and its matching binary together until any required data migration has been planned and tested.

**If verification fails**, stop before enabling traffic. Confirm the connection role, endpoint and application build. For catalog or checksum drift, compare the recorded installation and matching release in a private restore. Preserve evidence of manual changes. Do not edit checksums, rebuild the ledger or silently recreate a populated schema.

## Run and maintain

- Budget the configured pool on every instance, including overlapping instances during a rollout. The service defaults to eight connections per instance. Leave capacity for operators and monitoring. Connection acquisition is bounded to ten seconds. Connections use a five-second lock timeout, 30-second statement and idle-in-transaction timeouts, a five-minute idle lifetime and a 30-minute maximum lifetime. Verify equivalent settings on any managed endpoint or pooler.
- Keep the database role and TLS verification intact during rotation. Test a new connection with `pages db verify`, then restart instances with the new URL or certificate. Verify each instance before retiring the old credentials.
- Monitor pool waits, statement and lock timeouts, refused writes, disk and WAL growth, activation conflicts, upload expiry, dead rows, autovacuum and index health. Check both service readiness and the writable database. A successful process liveness probe alone does not establish database availability.
- A connection loss after COMMIT was sent has an uncertain outcome. Check the operation receipt with the original user and operation UUID on the writable database. Submit the identical operation with the same key if needed. A fresh UUID can duplicate work.
- Upload data lives in unlogged tables. Crash recovery or failover can clear incomplete uploads. Check the durable receipt first, then stage the original package again when needed. The committed files and their references are logged.
- Empty Trash requires explicit installation enablement, a freshly authenticated owner and a short-lived confirmation for the exact batches. It removes content references and leaves audit evidence and redacted retry records. Physical storage reclamation is separate. In a short runtime transaction at `READ COMMITTED`, `SELECT pages.collect_blobs(100)` returns the number of deleted blobs. Bound each invocation to 1–1,000 candidates. The routine skips locked blobs, checks active upload manifests and retained packages twice and observes a one-hour grace period. Retained references protect bytes shared between projects. Normal PostgreSQL vacuuming makes space reusable. Background blob collection clears the collecting process’s in-memory asset byte cache when blobs are deleted. Other serving instances drop cached copies on LRU eviction or restart and never serve them once live database authorization no longer resolves to the removed package.

## Run multiple instances

Point all instances at one writable database. Match the public origins, proxy keys, cursor key and package limits across instances. Use distinct loopback listener addresses on a shared host. Keep the owner URL and recovery keys with the operator. The service needs only its runtime database credential.

Size the connection budget for the **maximum simultaneous** instance count. Two instances with pools of eight can use 16 connections. A replacement started before its predecessor drains raises that total to 24. Leave additional capacity for monitoring, migrations, recovery and PostgreSQL reserved slots. Review the actual pressure on the intended database using an authorized monitoring connection.

```sql
SELECT application_name, usename, state, wait_event_type, count(*) AS connections
FROM pg_stat_activity
WHERE datname = current_database() AND application_name = 'pages'
GROUP BY application_name, usename, state, wait_event_type
ORDER BY usename, state, wait_event_type;
```

1. Before adding each instance to the proxy, check `/live` and `/ready` on its private health listener. The former checks the process. The latter checks the writable primary and schema version. Startup performs the full catalog verification.
2. Alternate requests without sticky sessions. Test a signed-in user, a paginated listing, a staged upload and an authorized frame. Save an inactive test version on one instance and preview it on another. Confirm activation changes the page on both. Reactivate an earlier version and check that the activation counter advances even though the active version number falls. Revoke a test permission through one instance and check the same frame through another. Both should reject the revoked access.
3. Remove a draining instance from the proxy before sending SIGTERM. Give active requests the service's 30-second drain window. Check operation receipts if any client lost its reply. Use the original operation ID and payload for a retry.
4. If the database becomes unavailable or read-only, remove unready instances from routing. Check the primary and any failover activity before restoring traffic. Keep the same public origins and shared application keys. Repeat `pages db verify`, a signed-in read and a denied read against the recovered service. Review any writes whose outcomes are uncertain. Recheck staged uploads if the database restarted uncleanly.

## Upgrade, backup and rollback

1. Drain all Pages instances. Stop workers and prevent automatic restarts. Record the current binary, PostgreSQL major version, extension version, configuration and role definitions. Run `pages db verify` with the existing binary.
2. Take a consistent encrypted backup and prove that it restores in isolation. For a dedicated cluster, a clean PostgreSQL shutdown followed by a protected physical backup of the complete data directory, external tablespaces and WAL is an option. A managed physical snapshot must provide equivalent consistency. Retain PostgreSQL settings, credentials and deployment keys in separately protected recovery storage. Do not copy files from a running cluster as a stopped backup.
3. For an upgrade supported by the installed migration ledger, start the database and run the new binary's owner migration and runtime verification while Pages remains stopped. Validate representative library reads, authorization and a test save and activation before routing traffic. If the new build fails, restore the matched pre-upgrade backup and previous binary in isolation. Preserve the failed database for investigation. A database rollback loses writes accepted after the backup point.
4. Restore the complete backup to an isolated instance with a compatible PostgreSQL installation. Restrict connectivity to operators. Confirm the expected server, database, schema and release before connecting any application. Verify the restored ledger with the matching binary. Treat catalog changes from a PostgreSQL major upgrade as a separate migration that must be rehearsed.
5. Before reopening any restored database, run the [offline revocation script](revoke-restored.sql) as `pages_owner`. Use the standard PostgreSQL client environment or a protected service profile to select the restored endpoint. This command assumes that profile points to the isolated database.

   ```sh
   psql -X -v ON_ERROR_STOP=1 -U pages_owner -d pages -f docs/operators/revoke-restored.sql
   ```

   The script clears uploads, tickets, login flows, OAuth requests and token pairs, pending purge handles and directory evidence. It disables custom OAuth clients and leaves the built-in CLI registration in its restored enabled or disabled state. It revokes restored sessions, OAuth grants, API tokens and links, advances versions and records the recovery event. Reconcile user disablement, passwords, memberships, grants, ownership and directory settings against current records. Review [OAuth client registrations](oauth.md#revoke-and-recover), disabled clients and the personal API token setting before allowing fresh authorizations. Review changes since the backup. Rotate compromised credentials and keys, refresh directory membership when applicable and issue new tokens and links deliberately.
6. Run `pages db verify` and repeat authorized and denied reads, including a revoked link and a revoked OAuth credential. Compare hashes and file bytes from active, previously active and inactive versions. Check that the head matches the last activation event, including for a page rolled back to an older version. Verify project Owners, activation policies, working draft privacy, Trash and object visibility under several principals. Restore traffic only after those checks pass. Keep encrypted backups under the retention policy even when operational Trash has been emptied.

## Test the database layer

The [PostgreSQL integration tests](../../tests/postgres.rs) start independent loopback clusters with private TLS roots and synthetic SCRAM credentials. Install PostgreSQL 16+ server tools including `initdb`, `postgres`, `pg_ctl`, `pg_trgm`, OpenSSL, `tar`, `kill` and the Rust toolchain. Run as an ordinary user with a private writable temporary directory and loopback access. Set `PAGES_TEST_PG_BIN` to the absolute server tools directory when needed.

```sh
export PAGES_TEST_PG_BIN=/path/to/postgresql/bin
cargo test --locked --test postgres
cargo test --locked --lib postgres::
cargo test --locked --test recovery
cargo test --locked --test audit
cargo test --locked --test instances
```

The [test-only upgrade manifest](../../src/postgres/upgrade_test.rs) exercises the production migration runner against a populated database. The suite covers migration and CLI role separation, verified TLS and local sockets, the [relational checks](../../design/checks.sql), runtime denials, a lost commit reply, rollback after a synthetic forward migration, stopped physical restore, staged uploads, transfer, purging and concurrent blob collection. It forces two activation attempts to wait on a locked page and verifies a single activation event, audit entry and receipt.

The [multi-instance rehearsal](../../tests/instances.rs) starts actual service processes with four database connections each. Its two-database test bootstraps `pages_test` and `pages_prod` through explicit URLs on one private cluster and verifies independent application credentials, sessions and libraries. Concurrent requests for two different versions of one page produce one success and one `activation_conflict`. After reactivation of the original version, a stale counter still fails and an exact retry returns the original receipt without another activation.

The rehearsal also covers revocation, a database outage during a write, graceful shutdown and the loss of a worker during indexing. It takes an authenticated encrypted backup with the synthetic cluster stopped and restores it to a separate cluster with fresh TLS credentials. It invalidates restored credentials, tickets and links, checks stored hashes and repeats signed-in reads, saving and activation. The test supplies proxy headers on loopback and uses a temporary in-memory backup key. Rehearse the real proxy, managed failover, protected backup storage and operator key custody separately.
