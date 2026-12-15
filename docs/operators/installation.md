# Install and run Pages

Start with a dedicated PostgreSQL database and one local owner. The service embeds the web client, the illustrated guide, SQL migrations and the CLI. It needs no Node.js process at runtime. The management shell and the published files use different origins, including for local development.

## Build and bootstrap

Use a Unix host with a C toolchain, Rust 1.99.1, Node 24.18 and npm 11. Build from the checkout using the committed lockfiles. Copy the executable to the desired runtime directory or place it on your PATH.

```sh
npm ci --prefix web
npm run build --prefix web
cargo build --release --locked
export PATH="$PWD/target/release:$PATH"
pages --version
```

1. [Create the database and roles](postgres.md). Prepare two private connection URL files, readable only by the appropriate operating system account. The runtime never needs the owner URL. Use a fresh, private configuration directory and the supplied [local file](local.toml). The commands assume the repository root and a fresh configuration. Preserve an existing installation’s secrets.
2. Apply migrations with all writers stopped. Bootstrap the single owner from an interactive terminal. There is no first-visitor registration.
3. Start the service using the runtime role. The global `--config PATH` option or `PAGES_CONFIG` selects the TOML file. The default is `pages.toml` in the working directory.

```sh
umask 077
cp docs/operators/local.toml pages.toml
PAGES_OWNER_DATABASE_URL_FILE=/run/pages-admin/owner-url pages db migrate
PAGES_OWNER_DATABASE_URL_FILE=/run/pages-admin/owner-url pages admin bootstrap --login owner --name Owner
export DATABASE_URL_FILE=/run/pages/runtime-url
export PAGES_CURSOR_KEY_FILE=/run/pages/cursor-key
pages config check
pages db verify
pages serve
```

Have the service account's secret manager generate the cursor key before startup, for example with `openssl rand -hex 32` in a private directory. Store the same value on every replica. For noninteractive bootstrap, use `--password-file` pointing to an owner-only temporary file and remove it after successful use. Use at least 12 characters. Avoid secrets in command arguments, shell history, logs and packages.

From the local machine open [http://localhost:3000](http://localhost:3000). Use that exact hostname. The example serves content at `http://127.0.0.1:3001` and health endpoints at `http://127.0.0.1:3002`. Browser sessions use Secure, HttpOnly, host-only cookies. Use HTTPS outside loopback. [Sign in](../guide/start.md) and [publish the supplied example](../../README.md#publish-the-example). Confirm the index, images, JavaScript and chapter links work. An empty library is expected before the first publication.

## Settings and keys

| Field in `pages.toml` | Meaning |
| --- | --- |
| `management_origin`, `content_origin` | Canonical HTTPS origins with distinct hostnames, no path and no trailing slash. Use different registrable domains for the two services. |
| `management_bind`, `content_bind`, `health_bind` | Separate private loopback socket addresses on the host, each with a fixed port. |
| `broker_origin`, `broker_bind` | Optional matched pair on a third hostname, behind an authenticated private ingress. See [Broker](broker.md). |
| `pool_size` | Connections to the writable database per replica, 2–128. The default is 8. |
| `max_file_bytes`, `max_package_bytes` | Optional lower installation limits. Defaults and upper bounds are 10 MiB per file and 25 MiB per package. |

### Server credentials

Pages reads fixed environment variable names directly from the process that starts it. The TOML file has no secret fields or `${VARIABLE}` expansion. For each required setting below, supply exactly one of the two variables. Set the first to the secret itself or the second to the path of a private regular file containing it. Pages rejects both being set together. Restrict secret files to their owner, for example with mode `0600`.

| Value in environment | Path in environment | Used for |
| --- | --- | --- |
| `DATABASE_URL` | `DATABASE_URL_FILE` | Runtime PostgreSQL URL with the runtime username, password if needed, host, database and connection options. |
| `PAGES_OWNER_DATABASE_URL` | `PAGES_OWNER_DATABASE_URL_FILE` | Migrations, bootstrap and privileged operator commands. Keep these out of the serving process. |
| `PAGES_CURSOR_KEY` | `PAGES_CURSOR_KEY_FILE` | Signing key of at least 32 bytes for pagination, confirmations and sensitive request fingerprints. |
| `PAGES_PROXY_KEY` | `PAGES_PROXY_KEY_FILE` | Random printable secret of at least 32 bytes to authenticate the TLS proxy for HTTPS management and content origins. |
| `PAGES_BROKER_PROXY_KEY` | `PAGES_BROKER_PROXY_KEY_FILE` | Separate secret for incoming requests on the private HTTPS Broker listener. Keep it off public listeners. |

For a local owner with HTTP loopback listeners, the serving process needs the runtime URL and cursor key. [Microsoft certificate and key settings](entra.md#prepare-the-service) and the [independent recovery operator key](recovery.md) accept file paths only. A personal `PAGES_TOKEN` belongs to the agent's CLI environment.

Restart all instances after changing configuration or secrets. Public link policy, agent publishing rules, directory settings, index settings and Empty Trash live in PostgreSQL. Administrator changes take effect across replicas. Keep the initial defaults until you have verified the isolation and audience you need.

## One host, two installations

Choose the database in the path of each PostgreSQL URL. Give each environment its own configuration file, service account, protected secrets directory, database backups, origins and ports. Example values for the two services follow. These names are illustrative and require DNS and certificates you control.

| Setting | Test | Production |
| --- | --- | --- |
| Database path on each owner and runtime URL | `/pages_test` | `/pages_prod` |
| Management origin | `https://pages-test.example.com` | `https://pages.example.com` |
| Content origin | `https://pages-test.example.net` | `https://pages.example.net` |
| Loopback management / content / health ports | 3100 / 3101 / 3102 | 3000 / 3001 / 3002 |
| Configuration | `/etc/pages-test/pages.toml` | `/etc/pages-prod/pages.toml` |
| Secret directory | `/run/pages-test` | `/run/pages-prod` |

For example, the production runtime URL can be `postgresql://pages_runtime@db.example.org:5432/pages_prod?sslmode=verify-full`. Use the test path and the test database port on the other service. A database name separates data. The PostgreSQL role names are fixed and role passwords span an entire cluster. Use independent PostgreSQL clusters on the same machine for credential isolation. See [PostgreSQL setup](postgres.md) for shared-cluster considerations. Bootstrap and migrate each database independently. Distinct browser hostnames matter because cookies span ports on the same host.

## HTTPS and the reverse proxy

Terminate TLS at a proxy on the same host. A minimal production TOML example follows.

```toml
management_origin = "https://pages.example.com"
content_origin = "https://pages.example.net"
management_bind = "127.0.0.1:3000"
content_bind = "127.0.0.1:3001"
health_bind = "127.0.0.1:3002"
pool_size = 8
```

Create two HTTPS virtual hosts with their own exact names, valid certificates and a rejecting default host. For example, use a location like this inside the management host on nginx. The included private file sets `proxy_set_header X-Pages-Proxy-Key` to the **actual** shared key. Overwrite any client-supplied value. Protect that file and avoid dumping the effective configuration into logs.

```nginx
location / {
    access_log off;
    client_max_body_size 25m;
    proxy_request_buffering off;
    proxy_http_version 1.1;
    proxy_set_header Host pages.example.com;
    proxy_set_header X-Pages-Client-IP $remote_addr;
    proxy_set_header Forwarded "";
    proxy_set_header X-Forwarded-Host "";
    include /run/pages/management-proxy-header.conf;
    proxy_pass http://127.0.0.1:3000;
}
```

For the content host use its own literal Host and port 3001, forwarding only GET and HEAD under `/v/`. Keep the proxy key on that upstream too. Pass Range, Origin, CSP, Referrer-Policy, CORS and cache headers through unchanged. Disable caching and logging of paths, queries, request bodies, headers and upstream error URLs at all layers, including load balancers and tracing. Access logs alone do not cover error logs. Do not inject user identity or trust browser-supplied routing headers. If an upstream load balancer is present, use an authenticated, allowlisted source of client addresses. The proxy-provided client IP is used only to rate-limit sign-in, Microsoft redirects and link redemption. Never accept it from the public request. Configure proxy timeouts and per-source admission limits as well. Keep the health listener private. If you use managed agents, [set up the separate private listener](broker.md).

## Local sign-in limits

Each local login has a shared five-minute window for ten ordinary attempts. Once it fills, Pages queues up to four attempts per process and checks one password at a time after a one-second delay. A successful check or an operator password reset clears the affected login’s window. Other accounts keep their ordinary verification capacity. No database connection is held during that delay.

Behind the HTTPS proxy, Pages allows at most one pending delayed attempt per trusted client address. The separate source limit still applies. A full queue, a failed delayed attempt or an exhausted source budget can return HTTP 429. If many people see that response together, verify that the proxy overwrites the client IP field correctly.

## Enable teams and Microsoft sign-in

Single-user mode has no team management or directory processing. To switch permanently, verify a backup, then run the following once against that installation.

```sh
PAGES_OWNER_DATABASE_URL_FILE=/run/pages-admin/owner-url pages admin enable-multi-user --confirm
```

Reload the browser. The existing library, URLs, token scopes and history stay in place. New users start with their own private library. Follow the [teams guide](../guide/teams.md) to add local users, groups and shared projects. For Microsoft accounts, install [the certificate and flow keys](entra.md) and restart **every replica after enabling teams** before turning on Microsoft in Settings. A process started in single-user mode skips Microsoft credentials completely. Graph is optional. With Graph off, Pages uses the group claims at sign-in. Neither mode stores a Microsoft user refresh token.

## Replicas and operations

Use identical application versions, public origins, keys and settings on all replicas of one installation. Point every pool at the same writable database. Load-balance the two hostnames independently without session affinity. Budget connection limits for all processes, operators and any rolling overlap. Schedule one operator migration during maintenance. Stop all writers for migrations and incompatible upgrades. Verify schema and role grants before admitting traffic.

- Check **Settings → Diagnostics** as an administrator or request `GET /api/v1/admin/diagnostics` with the same session. Match the executing binary's SHA-256 to `scripts/build-info` and compare the installed and required migrations. The fingerprint may be unavailable if the process cannot read its executable. The report describes the responding instance only. It checks local Microsoft registration, counts failed Graph observations and indicates whether the Broker listener is configured. It makes no external calls. Check live dependencies separately through the [Microsoft](entra.md) and [Broker](broker.md) procedures.
- Check `/live` for process liveness and `/ready` for database-backed readiness. Both are on the private health port. Remove unready instances from rotation. SIGTERM or Ctrl+C stops admission and allows up to 30 seconds for requests to drain.
- Inspect `/metrics` on the same listener for JSON summaries of connection usage and acquisition time, review backlog, stale access evidence, search failures, staged bytes, retained content and unreferenced blobs. The storage summary scans package metadata on demand. Poll sparingly and use the cheap readiness probe for traffic checks.
- Correlate JSON logs using the response’s `X-Request-Id` and the caller’s operation UUID. Monitor repeated denials, search times, pool waits, pending age, Graph failures, indexing errors, storage growth, WAL and disk space. Use the [activity log](../guide/accounts.md) to trace decisions. Preserve logs securely.
- Cleanup uses shared PostgreSQL locks. Uploads and flow state are transient. After an uncertain publication check the operation receipt before retrying. For a lagging text index, inspect **Settings**, resolve persistent errors and run `pages admin rebuild-search` as the runtime role.
- For backups, restore, verification and rollback follow [PostgreSQL recovery](postgres.md). Keep the matching executable and deployment secrets separately. Test in an isolated copy before directing any traffic to restored data.

## Recover access or respond to exposure

For the single owner run `pages admin reset-owner-password` with the owner connection. For a local administrator after team enablement use `pages admin reset-admin-password --login LOGIN`. Password replacement invalidates that identity’s credentials. Review outstanding links separately. See [operator recovery](recovery.md) for a departed project owner.

For leaked content, restrict traffic if necessary and ask the owner to [withdraw the affected package](../guide/review.md) and revoke links. Revoke exposed agent credentials as security incidents. Trace affected readers, rotate secrets in the files and check other packages and retained backups. Revocation cannot recall copies already delivered. For a compromised deployment key, drain all replicas, rotate both ends of the relevant trust relationship, restart and retest. Rotating the cursor key invalidates outstanding pagination and confirmation tokens and can invalidate retries of password-bearing operations. Verify the outcome before repeating them. Use the [Microsoft key procedure](entra.md) for outstanding login flows and the [Broker procedure](broker.md) for managed credentials.
