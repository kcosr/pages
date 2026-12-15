//! One closed input type per agent operation. Path variables belong to the
//! object here. The REST client moves them to the URL before serialization.
use schemars::{JsonSchema, generate::SchemaSettings};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

macro_rules! input {
    ($name:ident { $($(#[$attr:meta])* $field:ident : $ty:ty),* $(,)? }) => {
        #[derive(JsonSchema, Deserialize, Serialize)]
        #[serde(deny_unknown_fields)]
        pub struct $name { $($(#[$attr])* pub $field: $ty),* }
    }
}

#[derive(JsonSchema, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    Library,
    Project,
    Folder,
}

#[derive(JsonSchema, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    All,
    Folder,
    Page,
}

input!(ListProjects { limit: Option<u32>, cursor: Option<String> });
input!(ListItems {
    project_id: Option<Uuid>, parent_id: Option<Uuid>, shared: Option<bool>,
    limit: Option<u32>, cursor: Option<String>
});
input!(Search {
    q: String, scope: Option<Scope>, project_id: Option<Uuid>, folder_id: Option<Uuid>,
    kind: Option<Kind>, include_text: Option<bool>, limit: Option<u32>, cursor: Option<String>
});
input!(Page { page_id: Uuid });
input!(Revisions { page_id: Uuid, limit: Option<u32>, cursor: Option<String> });
input!(Files {
    page_id: Uuid, revision: u64, path: Option<String>, offset: Option<u64>, limit: Option<u32>
});
input!(Folder {
    operation_id: Uuid, project_id: Option<Uuid>, parent_id: Option<Uuid>, title: String
});
input!(ManifestEntry {
    path: String,
    size: u64,
    #[schemars(regex(pattern = "^[a-f0-9]{64}$"))]
    sha256: String
});
input!(StartUpload {
    operation_id: Uuid, project_id: Option<Uuid>, parent_id: Option<Uuid>, target_page_id: Option<Uuid>,
    #[schemars(length(min = 1, max = 256))] manifest: Vec<ManifestEntry>
});
input!(Upload { upload_id: Uuid });
input!(Chunk {
    upload_id: Uuid,
    index: u32,
    data_base64: String
});
input!(Seal {
    operation_id: Uuid,
    upload_id: Uuid
});
input!(Submission {
    submission_id: Uuid
});
input!(Operation { operation_id: Uuid });

#[derive(JsonSchema, Deserialize, Serialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum File {
    Text { path: String, text: String },
    Binary { path: String, data_base64: String },
}

input!(Create {
    operation_id: Uuid, project_id: Option<Uuid>, parent_id: Option<Uuid>, title: String,
    files: Option<Vec<File>>, upload_id: Option<Uuid>, draft_only: Option<bool>,
    message: Option<String>
});
input!(Update {
    operation_id: Uuid, page_id: Uuid, expected_revision: Option<u64>,
    files: Option<Vec<File>>, upload_id: Option<Uuid>, draft_only: Option<bool>,
    message: Option<String>
});
input!(Restore {
    operation_id: Uuid, page_id: Uuid, revision: u64, expected_revision: u64,
    draft_only: Option<bool>, message: Option<String>
});

pub(super) fn schema<T: JsonSchema>() -> Value {
    let settings = SchemaSettings::draft2020_12().with(|s| s.inline_subschemas = true);
    let mut s = json!(settings.into_generator().into_root_schema_for::<T>());
    let object = s.as_object_mut().unwrap();
    object.remove("$schema");
    object.remove("title");
    s
}

// Serde Option distinguishes an omitted field from a mandatory-null field
// only with an additional presence check. Encode that here for all clients.
pub(super) fn package_schema<T: JsonSchema>(update: bool) -> Value {
    let mut s = schema::<T>();
    s["properties"]["files"] = json!({
        "type": "array", "minItems": 1, "maxItems": 256, "items": schema::<File>(),
        "description": "Full package, up to 48 KiB decoded. Use files or upload_id exclusively."
    });
    s["properties"]["upload_id"] = schema::<Uuid>();
    s["oneOf"] = json!([{"required":["files"]}, {"required":["upload_id"]}]);
    if update {
        s["required"]
            .as_array_mut()
            .unwrap()
            .push(json!("expected_revision"));
        s["properties"]["expected_revision"]["description"] =
            json!("Required live revision. Use null only before the first publication.");
    }
    s
}
