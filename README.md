# Pages

**Pages is a self-hosted web app for publishing and sharing interactive HTML pages.** It keeps the reports, guides, and small tools you or your AI agents create in one searchable library.

For example, a connected agent can turn a spreadsheet into a weekly sales report and save it to Pages for review. You filter the chart by region, check the totals, then publish the report and share it with your team. When the agent submits next week’s update, you decide when it goes live. Everyone keeps the same bookmark.

[Open a page](docs/guide/start.md) · [Run locally](#run-locally) · [Try the example](#try-the-field-guide) · [Connect an AI agent](docs/reference/agents.md)

![The Pages library and an interactive field guide with a Hubble and Webb comparison slider](docs/reader.png)

*In the [sample field guide](examples/webb/), drag the divider to compare Hubble and Webb images of the same galaxies.*

## Build your library

- **Create a page.** [Write HTML in the browser](docs/guide/editing.md), upload one file, or [import a folder](docs/guide/publishing.md) with its own CSS, JavaScript, images, and data.
- **Organize your work.** Start with a private library for one person. Browse folders and [search by title](docs/guide/search.md). Administrators can also enable search within pages.
- **Choose who can read it.** In [team mode](docs/guide/teams.md), share a project, folder, or page. [Live links](docs/guide/sharing.md) follow updates, while snapshots stay on one version. Public links are off by default.

Each page can contain up to 25 MiB of files. JavaScript runs in a [sandbox](docs/reference/viewer.md) in the reader’s browser. Include any data the page needs in the upload, since the sandbox blocks requests to external APIs. Pages doesn’t run server-side code from your files.

## Review changes before they go live

1. **An agent saves a version.** It submits files through the CLI, HTTP API, or MCP. Readers keep using the current version.
2. **You review the update.** Compare the files, check who will see the page, and choose **Preview** to try it.
3. **You publish the update.** Select **Activate** to put the new version at the same address. You can switch back to an earlier version from the page history.

![Version details showing a proposed calculator change from 15 to 20 seconds, the file comparison and Preview](docs/guide/images/versions/compare.png)

*In the [Night photography walkthrough](docs/guide/versions.md), read the agent’s summary (1), check the change from 15 to 20 seconds per photo (2), and preview the calculator (3).*

By default, only people can activate versions. Owners can [let agents activate their own updates](docs/guide/publishing.md#let-an-agent-activate-a-version) in selected locations. Shared projects also require administrator approval. Agents cannot change sharing settings or roll back a page.

You can [authorize the built-in CLI](docs/guide/oauth.md) on a fresh installation. For MCP, an administrator [registers each client](docs/operators/oauth.md#register-a-client) once.

## Run locally

One Rust executable includes the server, web client, illustrated help, and CLI. Building requires Rust 1.99.1, a C compiler, Node 24.18, and npm 11. The commands below also use OpenSSL.

[Provision an empty PostgreSQL 16+ database](docs/operators/postgres.md). Store the owner and runtime connection URLs in [separate private files](docs/operators/postgres.md#connect-and-verify). The commands below use `/run/pages-admin/owner-url` and `/run/pages/runtime-url`. From the repository root, build the service and create the first owner.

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

In another shell at the repository root, run the commands below. When the browser opens, select **My pages** and choose **Allow access** to [authorize the CLI](docs/guide/oauth.md).

```sh
export PAGES_URL=http://localhost:3000
target/release/pages login --scope browse,submit
target/release/pages create-page examples/webb --name "Through Webb’s eyes" --json
```

Open the returned `version_url` and select **Preview**. Drag the divider between the Hubble and Webb images. Close the preview, choose **Activate**, and confirm **Activate v1**. You can now open **Through Webb’s eyes** from **My pages**. See the [sample files](examples/webb/), [image credits and update instructions](docs/reference/example.md).

To try the calculator from the [version review](#review-changes-before-they-go-live), [import the folder](docs/guide/publishing.md#upload-from-the-browser) at [`tests/fixtures/field-guide`](tests/fixtures/field-guide/) as **Night photography**. Set **Photos** to `3` and select **Calculate**. The result should be **45 seconds**.

## Documentation

- **Readers and editors** · [Organize pages](docs/guide/library.md) · [Edit a private draft](docs/guide/editing.md) · [Restore deleted work](docs/guide/recovery.md)
- **Agents** · [Publish a page](docs/guide/publishing.md) · [CLI, HTTP and MCP reference](docs/reference/agents.md)
- **Operators** · [Teams and configuration](docs/operators/installation.md) · [Microsoft Entra](docs/operators/entra.md) · [OAuth](docs/operators/oauth.md) · [Backups and upgrades](docs/operators/postgres.md#upgrade-backup-and-rollback)
- **Developers** · [Package format](docs/reference/packages.md) · [Design](DESIGN.md) · [Verification](docs/reference/verification.md) · [Performance](docs/reference/performance.md) · [Release process](docs/release.md)
- **Project** · [Security](SECURITY.md) · [Changelog](CHANGELOG.md)

## License

Pages is available under the [MIT License](LICENSE). The [telescope images in the example and screenshots](docs/reference/example.md#image-credits) retain their original terms.
