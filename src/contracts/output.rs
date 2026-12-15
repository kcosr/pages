//! The wire contract lists required fields. Additional presentation fields
//! (e.g. access explanations) may be present for an authorized reader.
use serde_json::{Value, json};

fn object(required: &[&str], properties: Value) -> Value {
    json!({"type":"object", "properties":properties, "required":required})
}
fn id() -> Value {
    json!({"type":"string","format":"uuid"})
}
fn text() -> Value {
    json!({"type":"string"})
}
fn number() -> Value {
    json!({"type":"integer"})
}
fn nullable(t: &str) -> Value {
    json!({"type":[t,"null"]})
}
fn array(item: Value) -> Value {
    json!({"type":"array","items":item})
}

// MCP clients validate structuredContent on both success and failure.
// Keep the root an object as required by the tools specification.
pub(super) fn wire(success: Value) -> Value {
    let error = object(
        &["code", "message", "status", "retryable", "request_id"],
        json!({"code":text(),"message":text(),"status":number(),
            "retryable":{"type":"boolean"},"request_id":id()}),
    );
    json!({"type":"object","anyOf":[success,object(&["error"],json!({"error":error}))]})
}

pub(super) fn folder() -> Value {
    object(
        &["id", "title", "kind", "version", "parent_id", "project_id"],
        json!({
            "id":id(),"kind":text(),"title":text(),"version":number(),
            "project_id":nullable("string"),"parent_id":nullable("string")
        }),
    )
}

pub(super) fn item() -> Value {
    let mut i = folder();
    i["properties"].as_object_mut().unwrap().extend(json!({
        "live_no":nullable("integer"), "role":text(),"allowed_actions":array(text()),
        "changed_at":text(),"path":array(object(&["id","kind","title"],json!({"id":id(),"kind":text(),"title":text()}))),
        "match_reason":text(), "excerpt":nullable("string")
    }).as_object().unwrap().clone());
    i["required"]
        .as_array_mut()
        .unwrap()
        .extend(["live_no", "changed_at", "role", "allowed_actions", "path"].map(Value::from));
    i
}

pub(super) fn project() -> Value {
    object(
        &[
            "id",
            "kind",
            "name",
            "owner_id",
            "role",
            "access_version",
            "tree_version",
            "allowed_actions",
        ],
        json!({
            "id":id(),"kind":{"enum":["personal","shared"]},"name":text(),
            "owner_id":id(),"role":text(),"access_version":number(),"tree_version":number(),
            "allowed_actions":array(text())
        }),
    )
}

pub(super) fn list(row: Value) -> Value {
    object(
        &["items", "next_cursor"],
        json!({"items":array(row),"next_cursor":nullable("string")}),
    )
}

pub(super) fn publication() -> Value {
    object(
        &[
            "revision",
            "submission_id",
            "author",
            "publisher",
            "published_at",
            "message",
            "withdrawn",
            "restore_revision",
            "manifest_hash",
        ],
        json!({
            "revision":number(),"author":text(),"publisher":text(),"manifest_hash":text(),"restore_revision":nullable("integer"), "published_at":text(),"submission_id":id(),
            "message":nullable("string"),"withdrawn":{"type":"boolean"}
        }),
    )
}

pub(super) fn files() -> Value {
    let info = json!({"path":text(),"sha256":text(),"size":number(),"media_type":text()});
    let mut range = info.clone();
    range["offset"] = number();
    range["data_base64"] = text();
    range["next_offset"] = nullable("integer");
    json!({"type":"object","oneOf":[
        object(&["manifest_hash","files"],json!({"manifest_hash":text(),"files":array(object(&["path","size","sha256","media_type"],info))})),
        object(&["path","size","sha256","media_type","offset","data_base64","next_offset"],range)
    ]})
}

pub(super) fn upload() -> Value {
    object(
        &[
            "upload_id",
            "chunk_size",
            "total_bytes",
            "expires_at",
            "received_chunks",
            "manifest_hash",
            "sealed",
        ],
        json!({
            "upload_id":id(),"chunk_size":number(),"total_bytes":number(),"expires_at":text(),
            "project_id":nullable("string"), "received_chunks":array(number()),"manifest_hash":text(),"sealed":{"type":"boolean"}
        }),
    )
}

pub(super) fn submission() -> Value {
    object(
        &["page_id", "submission_id", "status"],
        json!({
            "page_id":id(),"submission_id":id(),"status":text(),"message":nullable("string"),
            "project_id":nullable("string"),"parent_id":nullable("string"),"title":text(),"submitted_at":text(),
            "author":text(),"credential":text(),"decision_note":nullable("string"),"can_review":{"type":"boolean"},
            "can_edit":{"type":"boolean"},"withdrawn":{"type":"boolean"},
            "review_reason":nullable("string"),"manifest_hash":text(),
            "base_revision":nullable("integer"),"published_revision":nullable("integer"),
            "live_revision":nullable("integer"),"viewer_url":nullable("string"),"review_url":nullable("string")
        }),
    )
}
pub(super) fn receipt() -> Value {
    let mut s = submission();
    s["properties"]["operation_id"] = id();
    s["properties"]["upload_id"] = id();
    s["properties"]["warnings"] = array(text());
    s["properties"]["status"] = json!({"enum":["pending","published"]});
    s["required"] = json!([
        "operation_id",
        "manifest_hash",
        "base_revision",
        "review_reason",
        "warnings",
        "page_id",
        "submission_id",
        "status",
        "live_revision",
        "published_revision",
        "viewer_url",
        "review_url"
    ]);
    s
}

pub(super) fn operation() -> Value {
    // Receipts include all write kinds and the post-purge tombstone.
    json!({"type":"object","anyOf":[receipt(),folder(),upload(),
        object(&["status"],json!({"status":{"const":"removed"}}))]})
}
