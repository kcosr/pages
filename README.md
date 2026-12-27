# Pages

**A self-hosted library for interactive HTML.** Give a report, field guide or small web tool a stable address. You or an agent can save a new version and try it while readers keep using the current one.

[Open your first page](docs/guide/start.md) · [Install Pages](docs/operators/installation.md) · [Connect an agent](docs/reference/agents.md) · [Security](SECURITY.md) · [Changelog](CHANGELOG.md)

![The Pages library and an interactive field guide with a Hubble and Webb comparison slider](docs/reader.png)

Start with a private library for one person. Browse folders, [search page text](docs/guide/search.md) or hide the sidebar and let the page fill the window. When you want to share, give people access to a page, invite them into a project or [send a link](docs/guide/sharing.md) that follows updates or stays on one version.

## Review changes before they go live

An agent can submit an HTML file or an entire folder through the CLI, HTTP or MCP. Each submission creates an inactive version. Compare the files, check who can see the page and run a preview. Choose **Activate** to switch readers over. You can bring back an earlier version at the same address.

![Version details showing a proposed calculator change from 15 to 20 seconds, the file comparison and Preview](docs/guide/images/versions/compare.png)

*In the [review walkthrough](docs/guide/versions.md), check the agent’s summary (1), inspect the change to the exposure time (2) and preview the calculator (3). Readers still see v1.*

By default, a person activates each version. Owners can [permit agent activation](docs/guide/publishing.md#let-an-agent-activate-a-version) in specific places. Published HTML runs in a [sandboxed viewer](docs/reference/viewer.md) on a separate origin.

## Run locally

One Rust executable includes the server, web client, illustrated help and CLI. PostgreSQL stores the library, files, versions and permissions. Building requires Rust 1.99.1, a C compiler, Node 24.18 and npm 11.

[Provision an empty PostgreSQL 16+ database](docs/operators/postgres.md) and prepare the two connection files below. From the checkout, build the service and create the first owner.

```sh
npm ci --prefix web
npm run build --prefix web
cargo build --locked --release
export PATH="$PWD/target/release:$PATH"
cp docs/operators/local.toml pages.toml

PAGES_OWNER_DATABASE_URL_FILE=/run/pages-admin/owner-url pages db migrate
PAGES_OWNER_DATABASE_URL_FILE=/run/pages-admin/owner-url pages admin bootstrap

export DATABASE_URL_FILE=/run/pages/runtime-url
export PAGES_CURSOR_KEY="$(openssl rand -hex 32)"
pages config check
pages db verify
pages serve
```

Open [http://localhost:3000](http://localhost:3000) and sign in as **owner** with the password you chose. Select **New page** to start writing. For a persistent installation, [save the cursor key and configure HTTPS](docs/operators/installation.md).

## Try the field guide

From another shell in the checkout, [authorize the CLI](docs/guide/oauth.md) in your browser. Select **My pages** and choose **Allow access**.

```sh
export PAGES_URL=http://localhost:3000
target/release/pages login --scope browse,submit
target/release/pages create-page examples/webb --name "Through Webb’s eyes" --json
```

Open the returned `version_url` and select **Preview**. Drag the divider between the Hubble and Webb images, then choose **Activate** and confirm **Activate v1**. See the [sample files](examples/webb/), [image credits and update instructions](docs/reference/example.md).

## Documentation

- **Readers and editors** · [Organize pages](docs/guide/library.md) · [Edit a private draft](docs/guide/editing.md) · [Restore deleted work](docs/guide/recovery.md)
- **Operators** · [Teams and configuration](docs/operators/installation.md) · [Microsoft Entra](docs/operators/entra.md) · [OAuth](docs/operators/oauth.md) · [Backups and upgrades](docs/operators/postgres.md#upgrade-backup-and-rollback)
- **Developers** · [Package format](docs/reference/packages.md) · [Design](DESIGN.md) · [Verification](docs/reference/verification.md) · [Performance](docs/reference/performance.md) · [Release process](docs/release.md)

## License

Pages is available under the [MIT License](LICENSE). The [telescope images in the example and screenshots](docs/reference/example.md#image-credits) retain their original terms.
