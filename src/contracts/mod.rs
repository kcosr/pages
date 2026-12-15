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
        let class = if actor.session {
            "session"
        } else if actor.oauth.is_some() {
            "oauth"
        } else {
            "agent"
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
        let output_schema = output::wire($output);
        Tool {
            name: stringify!($name),
            method,
            path: $path,
            description: $about,
            scope: $scope,
            minimum_role: $role,
            write,
            // Only activation changes the package readers receive.
            destructive: stringify!($name) == "activate_version",
            credential_classes: &["session", "agent", "oauth"],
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
            "Search authorized titles. Set include_text to search indexed active content when enabled."
        ),
        entry!(
            get_page,
            GET,
            "/pages/{page_id}",
            "browse",
            "viewer",
            schema::<Page>(),
            out::page(),
            "Read a listed page’s active_version and activation_no. Before first activation this returns 404. Use get_submission or list_versions with the IDs from creation."
        ),
        entry!(
            list_versions,
            GET,
            "/pages/{page_id}/versions",
            "source",
            "editor",
            schema::<Versions>(),
            out::list(out::version()),
            "List the page’s numbered versions, including inactive ones. Use version_no to read the files."
        ),
        entry!(
            read_page_files,
            GET,
            "/pages/{page_id}/files",
            "source",
            "editor",
            schema::<Files>(),
            out::files(),
            "List a manifest or read a file by path and offset. Specify version_no from list_versions."
        ),
        entry!(
            start_upload,
            POST,
            "/uploads",
            "submit",
            "editor",
            schema::<StartUpload>(),
            out::upload(),
            "Reserve an upload using a sorted manifest of paths, sizes and lowercase SHA-256 digests."
        ),
        entry!(
            get_upload,
            GET,
            "/uploads/{upload_id}",
            "submit",
            "editor",
            schema::<Upload>(),
            out::upload(),
            "Inspect this credential's upload and received chunk indexes."
        ),
        entry!(
            put_upload_chunk,
            PUT,
            "/uploads/{upload_id}/chunks/{index}",
            "submit",
            "editor",
            schema::<Chunk>(),
            out::upload(),
            "Write a zero-based chunk of concatenated manifest bytes as base64. Repeat only identical bytes."
        ),
        entry!(
            seal_upload,
            POST,
            "/uploads/{upload_id}/seal",
            "submit",
            "editor",
            schema::<Seal>(),
            out::upload(),
            "Verify the staged package for one new version."
        ),
        entry!(
            create_page,
            POST,
            "/pages",
            "submit",
            "editor",
            package_schema::<Create>(false),
            out::receipt(&["saved"]),
            "Create a page with an inactive first version from files or a sealed upload. Activation is separate."
        ),
        entry!(
            create_version,
            POST,
            "/pages/{page_id}/versions",
            "submit",
            "editor",
            package_schema::<Update>(true),
            out::receipt(&["saved"]),
            "Save a complete inactive version. Set expected_active_version to the active version number or null if none."
        ),
        entry!(
            activate_version,
            POST,
            "/pages/{page_id}/activations",
            "activate",
            "editor",
            schema::<Activate>(),
            out::receipt(&["active"]),
            "Make your saved version active if permitted. Use the current activation_no for expected_activation, including 0 before the first activation."
        ),
        entry!(
            get_submission,
            GET,
            "/submissions/{submission_id}",
            "submit",
            "editor",
            schema::<Submission>(),
            out::submission(),
            "Check the current status and activation counter of a saved version by submission ID."
        ),
        entry!(
            get_operation,
            GET,
            "/operations/{operation_id}",
            "submit|organize",
            "editor",
            schema::<Operation>(),
            out::operation(),
            "Look up the original receipt by operation ID before retrying an uncertain write."
        ),
        entry!(
            create_folder,
            POST,
            "/folders",
            "organize",
            "editor",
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
    json!({"version":1,"credentials":["session","agent","oauth"],"operations":tools()})
}

/// Describe the result of this operation without implying that saving changes the active version.
pub fn summary(data: &Value) -> String {
    match data["status"].as_str() {
        Some("saved") => format!("Saved v{} without activation.", data["version_no"]),
        Some("active") => format!("Activated v{}.", data["version_no"]),
        Some("previous") => format!("Version {} was previously active.", data["version_no"]),
        Some("discarded") => "Version discarded.".to_owned(),
        Some("removed") => "Removed.".to_owned(),
        _ if data["items"].is_array() => {
            format!("{} results.", data["items"].as_array().unwrap().len())
        }
        _ if data["upload_id"].is_string() => "Upload request completed.".to_owned(),
        _ => "Pages request completed.".to_owned(),
    }
}
