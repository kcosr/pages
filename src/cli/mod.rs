//! Unprivileged Pages CLI. It never opens a database or a server config.
mod callback;
mod client;
mod credentials;
mod journal;
mod oauth;
mod package;

use crate::{Error, Result, contracts, title_key};
use clap::{Args, Subcommand, ValueEnum};
use client::{Client, Connection, Endpoint};
use package::Package;
use serde_json::{Value, json};
use std::path::PathBuf;
use uuid::Uuid;

const MAX_RESPONSE: usize = 8 * 1024 * 1024;

#[derive(Args)]
pub struct Pagination {
    /// Page size from 1 through 100.
    #[arg(long)]
    limit: Option<u32>,
    /// Cursor issued with the same filters and credential.
    #[arg(long)]
    cursor: Option<String>,
}

#[derive(Args)]
pub struct Destination {
    /// Project UUID. Defaults to the profile project or My pages.
    #[arg(long)]
    project: Option<Uuid>,
    /// Existing folder path within the selected project, e.g. /Field guides.
    #[arg(long, conflicts_with = "parent")]
    folder: Option<String>,
    /// Existing folder UUID, also available on an item-only grant.
    #[arg(long)]
    parent: Option<Uuid>,
}

#[derive(Args)]
pub struct VersionSource {
    /// A complete HTML document or directory with index.html.
    path: PathBuf,
    /// Note for this version, visible to authorized readers.
    #[arg(long)]
    message: Option<String>,
    /// Reuse only with the identical request.
    #[arg(long)]
    operation_id: Option<Uuid>,
}

#[derive(Subcommand)]
pub enum Folder {
    /// Create one folder under an existing parent.
    Create {
        #[command(flatten)]
        connection: Connection,
        #[command(flatten)]
        destination: Destination,
        #[arg(long)]
        name: String,
        #[arg(long)]
        operation_id: Option<Uuid>,
    },
}

#[derive(Clone, ValueEnum)]
pub enum Kind {
    All,
    Folder,
    Page,
}

#[derive(Subcommand)]
pub enum Command {
    /// Sign in with your browser and choose projects for this CLI. Unset static token settings first.
    Login {
        #[command(flatten)]
        endpoint: Endpoint,
        /// Repeat or separate with commas. Activation requires both submit and activate.
        #[arg(long, value_delimiter=',', default_value="browse,submit", value_parser=["browse","source","submit","activate","organize"])]
        scope: Vec<String>,
        /// Print the authorization URL without opening a browser. Open it on this computer.
        #[arg(long)]
        no_browser: bool,
    },
    /// Revoke the CLI login at this origin and remove its saved credentials.
    Logout {
        #[command(flatten)]
        endpoint: Endpoint,
    },
    /// List accessible project roots.
    Projects {
        #[command(flatten)]
        connection: Connection,
        #[command(flatten)]
        pagination: Pagination,
    },
    /// Browse a folder or project root.
    List {
        #[command(flatten)]
        connection: Connection,
        #[command(flatten)]
        pagination: Pagination,
        #[command(flatten)]
        destination: Destination,
        /// Show items shared directly with me.
        #[arg(long,conflicts_with_all=["project","folder","parent"])]
        shared: bool,
    },
    /// Search titles and optionally active content.
    Search {
        #[command(flatten)]
        connection: Connection,
        #[command(flatten)]
        pagination: Pagination,
        query: String,
        #[arg(long)]
        project: Option<Uuid>,
        /// Restrict the search to a folder ID.
        #[arg(long)]
        folder: Option<Uuid>,
        #[arg(long, value_enum, default_value = "all")]
        kind: Kind,
        #[arg(long)]
        include_text: bool,
    },
    /// Show a page's authorized metadata.
    Get {
        #[command(flatten)]
        connection: Connection,
        /// Stable page UUID.
        #[arg(long)]
        page: Uuid,
    },
    /// Inspect a manifest or read a bounded range in a file at an exact version.
    Files {
        #[command(flatten)]
        connection: Connection,
        /// Stable page UUID.
        #[arg(long)]
        page: Uuid,
        /// Number of the version to inspect.
        #[arg(long, value_parser = clap::value_parser!(u64).range(1..))]
        version: u64,
        /// File within the package. Omit this option to list the manifest.
        #[arg(long)]
        path: Option<String>,
        /// Byte offset from the beginning of the file.
        #[arg(long, requires = "path")]
        offset: Option<u64>,
        /// Maximum bytes to return, from 1 through 49152.
        #[arg(long, requires = "path")]
        limit: Option<u32>,
    },
    /// List the numbered versions of a page, including inactive versions.
    ListVersions {
        #[command(flatten)]
        connection: Connection,
        /// Stable page UUID.
        #[arg(long)]
        page: Uuid,
        #[command(flatten)]
        pagination: Pagination,
    },
    /// Create a page with its first version. Readers see it only after activation.
    CreatePage {
        #[command(flatten)]
        connection: Connection,
        #[command(flatten)]
        destination: Destination,
        #[command(flatten)]
        source: VersionSource,
        /// New page title.
        #[arg(long)]
        name: String,
    },
    /// Save an inactive version of an existing page.
    CreateVersion {
        #[command(flatten)]
        connection: Connection,
        #[command(flatten)]
        source: VersionSource,
        /// Stable page UUID.
        #[arg(long)]
        page: Uuid,
        /// Active version number from get, or "none" before the first activation.
        #[arg(long, value_name = "N|none")]
        expected_active_version: String,
    },
    /// Make a version saved by this credential active when policy allows.
    ActivateVersion {
        #[command(flatten)]
        connection: Connection,
        /// Stable page UUID.
        #[arg(long)]
        page: Uuid,
        /// Number of the saved version.
        #[arg(long, value_parser = clap::value_parser!(u64).range(1..))]
        version: u64,
        /// Current activation_no from the save result or get. Use 0 for the first activation.
        #[arg(long)]
        expected_activation: u64,
        /// Use a fresh UUID for activation. Reuse only for the identical operation.
        #[arg(long)]
        operation_id: Option<Uuid>,
    },
    /// Check a version's current status by submission ID.
    Status {
        #[command(flatten)]
        connection: Connection,
        #[arg(long)]
        submission: Uuid,
    },
    /// Retrieve the original receipt for a submitted operation.
    Receipt {
        #[command(flatten)]
        connection: Connection,
        #[arg(long)]
        operation: Uuid,
    },
    /// Manage library folders.
    #[command(subcommand)]
    Folder(Folder),
}

fn compact(mut input: Value) -> Value {
    input.as_object_mut().unwrap().retain(|_, v| !v.is_null());
    input
}

impl Pagination {
    fn add(self, mut input: Value) -> Value {
        if let Some(l) = self.limit {
            input["limit"] = json!(l)
        }
        if let Some(c) = self.cursor {
            input["cursor"] = json!(c)
        }
        input
    }
}

impl Destination {
    async fn resolve(self, client: &Client) -> Result<Value> {
        if let Some(parent) = self.parent {
            return Ok(compact(
                json!({"parent_id":parent,"project_id":self.project}),
            ));
        }
        let project = match self.project.or(client.project) {
            Some(id) => id,
            None => {
                let project = find(client, "list_projects", json!({}), |item| {
                    item["kind"] == "personal"
                })
                .await?;
                project.ok_or_else(|| {
                    Error::bad("No accessible personal project. Choose a project with --project.")
                })?
            }
        };
        let mut input = json!({"project_id":project});
        if let Some(path) = self.folder
            && path != "/"
        {
            let mut count = 0;
            for part in path.strip_prefix('/').unwrap_or(&path).split('/') {
                count += 1;
                if matches!(part, "" | "." | "..") || count > 64 {
                    return Err(Error::bad(
                        "Choose an existing folder path without empty or relative segments.",
                    ));
                }
                let key = title_key(part)?;
                let id = find(client, "list_items", input.clone(), |v| {
                    v["kind"] == "folder"
                        && v["title"]
                            .as_str()
                            .is_some_and(|title| title_key(title).ok().as_ref() == Some(&key))
                })
                .await?
                .ok_or_else(Error::missing)?;
                input["parent_id"] = json!(id);
            }
        }
        Ok(input)
    }
}

async fn find(
    client: &Client,
    name: &str,
    mut input: Value,
    accept: impl Fn(&Value) -> bool,
) -> Result<Option<Uuid>> {
    input["limit"] = json!(100);
    for _ in 0..1000 {
        let page = client.call(name, input.clone()).await?;
        let items = page["items"].as_array().ok_or_else(Error::internal)?;
        if let Some(row) = items.iter().find(|v| accept(v)) {
            return Ok(Some(crate::parse(&row["id"])?));
        }
        let Some(cursor) = page["next_cursor"].as_str() else {
            return Ok(None);
        };
        input["cursor"] = json!(cursor);
    }
    Err(Error::bad(
        "Folder lookup exceeded the page limit. Use the destination ID.",
    ))
}

async fn write(
    client: &Client,
    name: &str,
    key: Option<Uuid>,
    mut input: Value,
    package: Option<Package>,
) -> Result<Value> {
    let id = key.unwrap_or_else(Uuid::new_v4);
    input["operation_id"] = json!(id);
    let expected_manifest = package.as_ref().map(|p| p.hash.clone());
    let journal =
        journal::Pending::save(id, name, &input, expected_manifest.as_deref(), &client.url)?;
    eprintln!("Operation {id}");
    let receipt = if journal.resume || key.is_some() {
        match client
            .call("get_operation", json!({"operation_id":id}))
            .await
        {
            Ok(result) => Some(result),
            Err(e) if e.status.as_u16() == 404 => None,
            Err(e) => return Err(e),
        }
    } else {
        None
    };
    if let Some(package) = package {
        // The owner can still read the final receipt after credential rotation.
        // Reconstruct the original input and ask the service to compare its
        // request hash. Never open another upload to replay a consumed handle.
        if let Some(original) = &receipt
            && original["manifest_hash"] != package.hash
        {
            journal.complete()?;
            return Err(Error::conflict(
                "operation_mismatch",
                "The operation ID belongs to a different request or package.",
            ));
        }
        if let Some(upload) = receipt.as_ref().and_then(|v| v.get("upload_id")) {
            input["upload_id"] = upload.clone();
        } else {
            package.attach(client, id, &mut input).await?
        }
    }
    // A receipt known before dispatch cannot prove the new input matched.
    let result = client.request(name, input, receipt.is_none()).await;
    if let Ok(reply) = &result
        && (reply.get("operation_id").is_some_and(|v| v != &json!(id))
            || expected_manifest
                .as_ref()
                .is_some_and(|hash| reply["manifest_hash"] != *hash))
    {
        return Err(client::unavailable(true));
    }
    if result.is_ok() || receipt.is_some() {
        journal.complete()?;
    }
    result
}

impl VersionSource {
    async fn save(self, client: &Client, name: &str, mut input: Value) -> Result<Value> {
        let package = Package::read(&self.path)?;
        if let Some(message) = self.message {
            input["message"] = json!(message)
        }
        write(client, name, self.operation_id, input, Some(package)).await
    }
}

impl Command {
    fn json(&self) -> bool {
        use Command::*;
        match self {
            Login { endpoint, .. } | Logout { endpoint } => endpoint.json,
            Projects { connection, .. }
            | List { connection, .. }
            | Search { connection, .. }
            | Get { connection, .. }
            | Files { connection, .. }
            | ListVersions { connection, .. }
            | CreatePage { connection, .. }
            | CreateVersion { connection, .. }
            | ActivateVersion { connection, .. }
            | Status { connection, .. }
            | Receipt { connection, .. }
            | Folder(self::Folder::Create { connection, .. }) => connection.endpoint.json,
        }
    }
    async fn perform(self) -> Result<Value> {
        use Command::*;
        match self {
            Login {
                endpoint,
                scope,
                no_browser,
            } => oauth::login(endpoint, scope, no_browser).await,
            Logout { endpoint } => oauth::logout(endpoint).await,
            Projects {
                connection,
                pagination,
            } => {
                let input = pagination.add(json!({}));
                connection
                    .connect()
                    .await?
                    .call("list_projects", input)
                    .await
            }
            List {
                connection,
                destination,
                pagination,
                shared,
            } => {
                let client = connection.connect().await?;
                let input = if shared {
                    json!({"shared":true})
                } else {
                    destination.resolve(&client).await?
                };
                client.call("list_items", pagination.add(input)).await
            }
            Search {
                connection,
                pagination,
                query,
                project,
                folder,
                kind,
                include_text,
            } => {
                let scope = if folder.is_some() {
                    "folder"
                } else if project.is_some() {
                    "project"
                } else {
                    "library"
                };
                let input = compact(json!({
                    "q":query, "project_id":project, "folder_id":folder,
                    "scope":scope, "kind":kind.to_possible_value().unwrap().get_name(),
                    "include_text":include_text
                }));
                connection
                    .connect()
                    .await?
                    .call("search_pages", pagination.add(input))
                    .await
            }
            Get { connection, page } => {
                connection
                    .connect()
                    .await?
                    .call("get_page", json!({"page_id": page}))
                    .await
            }
            Files {
                connection,
                page,
                version,
                path,
                offset,
                limit,
            } => {
                let input = compact(json!({
                    "page_id":page, "version_no":version, "path":path, "offset":offset, "limit":limit
                }));
                connection
                    .connect()
                    .await?
                    .call("read_page_files", input)
                    .await
            }
            ListVersions {
                connection,
                page,
                pagination,
            } => {
                let input = pagination.add(json!({"page_id":page}));
                connection
                    .connect()
                    .await?
                    .call("list_versions", input)
                    .await
            }
            CreatePage {
                connection,
                destination,
                source,
                name,
            } => {
                let client = connection.connect().await?;
                let mut input = destination.resolve(&client).await?;
                input["title"] = json!(name);
                source.save(&client, "create_page", input).await
            }
            CreateVersion {
                connection,
                source,
                page,
                expected_active_version,
            } => {
                let expected = match expected_active_version.as_str() {
                    "none" => None,
                    value => Some(value.parse::<u64>().ok().filter(|n| *n > 0).ok_or_else(
                        || Error::bad("Choose a positive --expected-active-version or none."),
                    )?),
                };
                let input = json!({"page_id":page, "expected_active_version":expected});
                source
                    .save(&connection.connect().await?, "create_version", input)
                    .await
            }
            ActivateVersion {
                connection,
                page,
                version,
                expected_activation,
                operation_id,
            } => {
                let input = json!({"page_id":page, "version_no":version,"expected_activation":expected_activation});
                write(
                    &connection.connect().await?,
                    "activate_version",
                    operation_id,
                    input,
                    None,
                )
                .await
            }
            Status {
                connection,
                submission,
            } => {
                let input = json!({"submission_id":submission});
                connection
                    .connect()
                    .await?
                    .call("get_submission", input)
                    .await
            }
            Receipt {
                connection,
                operation,
            } => {
                let input = json!({"operation_id":operation});
                connection
                    .connect()
                    .await?
                    .call("get_operation", input)
                    .await
            }
            Folder(self::Folder::Create {
                connection,
                destination,
                name,
                operation_id,
            }) => {
                let client = connection.connect().await?;
                let mut input = destination.resolve(&client).await?;
                input["title"] = json!(name);
                write(&client, "create_folder", operation_id, input, None).await
            }
        }
    }
}

pub async fn run(command: Command) -> i32 {
    let json = command.json();
    match command.perform().await {
        Ok(result) => {
            if json {
                println!("{result}")
            } else if let Some(logged_in) = result["logged_in"].as_bool() {
                let origin = result["origin"].as_str().unwrap_or_default();
                if logged_in {
                    println!(
                        "Signed in to {origin} with scopes {}.",
                        result["scope"].as_str().unwrap_or_default()
                    )
                } else {
                    println!("Signed out of {origin}.")
                }
            } else {
                if result["status"].is_string() {
                    println!("{}", contracts::summary(&result))
                }
                println!("{result:#}");
            }
            0
        }
        Err(e) => {
            if json {
                eprintln!(
                    "{}",
                    json!({"error":{"code":e.code,"message":e.message,"retryable":e.retryable}})
                )
            } else {
                eprintln!("{e}")
            }
            if e.code == "uncertain_outcome" {
                return 6;
            }
            match e.status.as_u16() {
                400 | 413 | 415 => 2,
                401 | 403 | 404 => 3,
                409 => 4,
                _ => 5,
            }
        }
    }
}
