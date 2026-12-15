//! Closed, versioned agent surface. REST, CLI, MCP and the generated browser
//! client all take method, route, permission and wire shapes from this table.
pub mod input;
mod json;
mod output;
pub use json::parse_json;

use crate::{Actor, Error, Result};
use serde::Serialize;
use serde_json::{Value, json};
use std::sync::LazyLock;

#[derive(Serialize)]
pub struct Tool {
    pub name: &'static str,
    pub method: &'static str,
    pub path: &'static str,
    pub description: &'static str,
    pub scope: &'static str,
    pub minimum_role: &'static str,
    pub write: bool,
    pub destructive: bool,
    pub credential_classes: &'static [&'static str],
    pub idempotency: &'static str,
    pub input_schema: Value,
    pub output_schema: Value,
    #[serde(skip)]
    input: jsonschema::Validator,
    #[serde(skip)]
    output: jsonschema::Validator,
}

impl Tool {
    pub fn visible_to(&self, actor: &Actor) -> bool {
        if actor.discovery {
            // A catalog import can inspect every schema, never invoke it.
            return true;
        }
        let class = match (actor.session, actor.ingress.as_deref()) {
            (true, _) => "session",
            (false, Some("direct")) => "direct_agent",
            (false, Some("broker")) => "broker_agent",
            _ => return false,
        };
        self.credential_classes.contains(&class)
            && self
                .scope
                .split('|')
                .any(|choice| choice.split('+').all(|scope| actor.has(scope)))
    }

    /// Validate without returning rejected file contents or private form data.
    pub fn validate(&self, input: &Value) -> Result<()> {
        if !self.input.is_valid(input) {
            return Err(Error::bad(format!(
                "Invalid fields for {}. Check required fields, types and package alternatives.",
                self.name
            )));
        }
        Ok(())
    }

    pub fn valid_output(&self, value: &Value) -> bool {
        self.output.is_valid(value)
    }
}

macro_rules! entry {
    ($name:ident, $method:ident, $path:literal, $scope:literal, $role:literal, $input:expr, $output:expr, $about:literal) => {{
        let method = stringify!($method);
        let write = method != "GET";
        let input_schema = $input;
        let output_schema = $output;
        Tool {
            name: stringify!($name),
            method,
            path: $path,
            description: $about,
            scope: $scope,
            minimum_role: $role,
            write,
            // These can replace a live package if policy permits immediately.
            destructive: matches!(stringify!($name), "update_page" | "restore_revision"),
            credential_classes: &["session", "direct_agent", "broker_agent"],
            idempotency: match method {
                "GET" => "read",
                "PUT" => "upload_id+index",
                _ => "operation_id",
            },
            input: jsonschema::options()
                .should_validate_formats(true)
                .build(&input_schema)
                .expect("invalid built-in operation schema"),
            output: jsonschema::validator_for(&output_schema)
                .expect("invalid built-in result schema"),
            input_schema,
            output_schema,
        }
    }};
}
static TOOLS: LazyLock<Vec<Tool>> = LazyLock::new(|| {
    use input::*;
    use output as out;
    vec![
        Tool {
            credential_classes: &["direct_agent", "broker_agent"],
            ..entry!(
                check_connection,
                GET,
                "/connection",
                "browse|source|submit|publish|publish_shared|organize",
                "self",
                schema::<CheckConnection>(),
                out::connection(),
                "Verify that this request used the expected personal agent credential. Supply its public token UUID, never its secret."
            )
        },
        entry!(
            list_projects,
            GET,
            "/projects",
            "browse",
            "viewer",
            schema::<ListProjects>(),
            out::list(out::project()),
            "List accessible projects, including My pages. Continue with next_cursor."
        ),
        entry!(
            list_items,
            GET,
            "/items",
            "browse",
            "viewer",
            schema::<ListItems>(),
            out::list(out::item()),
            "Browse a project root by project_id, a folder by parent_id, or direct shares with shared=true."
        ),
        entry!(
            search_pages,
            GET,
            "/search",
            "browse",
            "viewer",
            schema::<Search>(),
            out::list(out::item()),
            "Search authorized titles. Set include_text to search indexed published text when enabled."
        ),
        entry!(
            get_page,
            GET,
            "/pages/{page_id}",
            "browse",
            "viewer",
            schema::<Page>(),
            out::item(),
            "Read visible metadata and current revision by stable page ID."
        ),
        entry!(
            list_revisions,
            GET,
            "/pages/{page_id}/revisions",
            "source",
            "contributor",
            schema::<Revisions>(),
            out::list(out::publication()),
            "List publication history for this page."
        ),
        entry!(
            read_page_files,
            GET,
            "/pages/{page_id}/files",
            "source",
            "contributor",
            schema::<Files>(),
            out::files(),
            "List a published manifest or read a file by path and byte offset at one revision."
        ),
        entry!(
            start_upload,
            POST,
            "/uploads",
            "submit",
            "contributor",
            schema::<StartUpload>(),
            out::upload(),
            "Reserve an upload using a sorted manifest of paths, sizes and lowercase SHA-256 digests."
        ),
        entry!(
            get_upload,
            GET,
            "/uploads/{upload_id}",
            "submit",
            "contributor",
            schema::<Upload>(),
            out::upload(),
            "Inspect this credential's upload and received chunk indexes."
        ),
        entry!(
            put_upload_chunk,
            PUT,
            "/uploads/{upload_id}/chunks/{index}",
            "submit",
            "contributor",
            schema::<Chunk>(),
            out::upload(),
            "Write a zero-based chunk of concatenated manifest bytes as base64. Repeat only identical bytes."
        ),
        entry!(
            seal_upload,
            POST,
            "/uploads/{upload_id}/seal",
            "submit",
            "contributor",
            schema::<Seal>(),
            out::upload(),
            "Verify the staged package for a single submission."
        ),
        entry!(
            create_page,
            POST,
            "/pages",
            "submit",
            "contributor",
            package_schema::<Create>(false),
            out::receipt(),
            "Create a page from files or a sealed upload. Check status before reporting publication."
        ),
        entry!(
            update_page,
            POST,
            "/pages/{page_id}/submissions",
            "submit",
            "contributor",
            package_schema::<Update>(true),
            out::receipt(),
            "Submit a complete replacement. Pending drafts leave the live revision unchanged."
        ),
        entry!(
            restore_revision,
            POST,
            "/pages/{page_id}/restores",
            "source+submit",
            "manager",
            schema::<Restore>(),
            out::receipt(),
            "Propose an earlier publication as a new revision, subject to the current review policy."
        ),
        entry!(
            get_submission,
            GET,
            "/submissions/{submission_id}",
            "submit",
            "contributor",
            schema::<Submission>(),
            out::submission(),
            "Check current status of an authorized submission."
        ),
        entry!(
            get_operation,
            GET,
            "/operations/{operation_id}",
            "submit|organize",
            "contributor",
            schema::<Operation>(),
            out::operation(),
            "Look up the original receipt by operation ID before retrying an uncertain write."
        ),
        entry!(
            create_folder,
            POST,
            "/folders",
            "organize",
            "manager",
            schema::<Folder>(),
            out::folder(),
            "Create one folder under an authorized project root or folder."
        ),
    ]
});
pub fn tools() -> &'static [Tool] {
    &TOOLS
}
pub fn tool(name: &str) -> Option<&'static Tool> {
    tools().iter().find(|t| t.name == name)
}
pub fn snapshot() -> Value {
    json!({"version":1,"credentials":["session","direct_agent","broker_agent"],"operations":tools()})
}

/// Keep machine-readable status in structuredContent, never infer it from a
/// broker receipt or the mere success of a transport.
pub fn summary(data: &Value) -> String {
    match data["status"].as_str() {
        Some("pending") => "Draft submitted. Open the review URL to publish.".to_owned(),
        Some("published") => format!("Published v{}", data["published_revision"]),
        Some("rejected") => "Draft rejected.".to_owned(),
        Some("superseded") => "Draft superseded.".to_owned(),
        Some("removed") => "Removed.".to_owned(),
        _ if data["verified"] == true && data["ingress"] == "broker" => {
            "Personal agent credential verified through Broker.".to_owned()
        }
        _ if data["verified"] == true && data["ingress"] == "direct" => {
            "Personal agent credential verified through the direct route.".to_owned()
        }
        _ if data["items"].is_array() => {
            format!("{} results.", data["items"].as_array().unwrap().len())
        }
        _ if data["upload_id"].is_string() => "Upload request completed.".to_owned(),
        _ => "Pages request completed.".to_owned(),
    }
}
