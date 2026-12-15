# Pages

Publish an HTML file or a folder of web assets and get a stable link. Pages keeps the library, source files and revision history in PostgreSQL. Readers can run an interactive report while you review the next version.

[Open your first page](docs/guide/start.md) · [Install Pages](docs/operators/installation.md) · [Connect an agent](docs/reference/agents.md)

![The Pages library beside an interactive field guide with a Hubble and Webb comparison slider](docs/reader.png)

Start with a private library and one local owner. Browse by folder, filter titles, or [search published text](docs/guide/search.md). Hide the library for a full-height view. [Edit a page](docs/guide/editing.md), [review an update](docs/guide/review.md) or restore a previous revision. Agents use the CLI, HTTP or MCP. By default, an agent with publishing permission can publish new personal pages immediately. Updates wait for a human decision.

## Run locally

Use Rust 1.99.1, Node 24.18 with npm 11 and PostgreSQL 16 or later. [Provision an empty database](docs/operators/postgres.md) with the two separate connection files below. Run these commands from a fresh checkout.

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

Open [localhost on port 3000](http://localhost:3000) and sign in as **owner** with the password you chose. Select **New page** to start writing. For a persistent installation, [save the key and configure HTTPS](docs/operators/installation.md).

## Publish the example

From another shell in the checkout, [authorize the Pages CLI](docs/guide/oauth.md) in your browser. Check **My pages**, review the requested permissions, then choose **Allow access**. Return to the terminal and publish the example.

```sh
export PAGES_URL=http://localhost:3000
target/release/pages login --scope browse,submit,publish
target/release/pages publish examples/webb --name "Through Webb’s eyes" --json
```

Open the returned `viewer_url`. If your policy requires review, open **Drafts** and preview the package before publishing. The [sample](examples/webb/) includes its own JavaScript, styles and images. See [package support and image credits](docs/reference/example.md).

## Go further

- **Users** can [organize pages](docs/guide/library.md), [share with people or by link](docs/guide/sharing.md) and [recover deleted work](docs/guide/recovery.md).
- **Operators** can [enable teams](docs/operators/installation.md), configure [Microsoft Entra and optional Graph](docs/operators/entra.md), [register OAuth clients](docs/operators/oauth.md) or [restore a backup](docs/operators/postgres.md).
- **Developers** can explore the [package format](docs/reference/packages.md), [design](DESIGN.md) and [plan](PLAN.md), [repeat the checks](docs/reference/verification.md) or inspect the [results](IMPLEMENTATION.md) and [performance measurements](docs/reference/performance.md).
