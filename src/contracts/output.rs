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
        "active_version":nullable("integer"), "role":text(),"allowed_actions":array(text()),
        "changed_at":text(),"path":array(object(&["id","kind","title"],json!({"id":id(),"kind":text(),"title":text()}))),
        "match_reason":text(), "excerpt":nullable("string")
    }).as_object().unwrap().clone());
    i["required"].as_array_mut().unwrap().extend(
        [
            "active_version",
            "changed_at",
            "role",
            "allowed_actions",
            "path",
        ]
        .map(Value::from),
    );
    i
}

pub(super) fn page() -> Value {
    let mut item = item();
    item["properties"]["activation_no"] = number();
    item["required"]
        .as_array_mut()
        .unwrap()
        .push(json!("activation_no"));
    item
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

pub(super) fn version() -> Value {
    object(
        &[
            "version_no",
            "submission_id",
            "author",
            "credential",
            "agent",
            "submitted_at",
            "message",
            "withdrawn",
            "manifest_hash",
            "status",
            "activation_no",
            "active_version",
        ],
        json!({
            "version_no":number(), "submission_id":id(), "author":text(), "credential":text(),
            "agent":{"type":"boolean"}, "submitted_at":text(), "message":nullable("string"),
            "withdrawn":{"type":"boolean"}, "manifest_hash":text(),
            "status":{"enum":["saved","active","previous"]},
            "activation_no":number(), "active_version":nullable("integer")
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
        &[
            "page_id",
            "submission_id",
            "status",
            "version_no",
            "activation_no",
            "base_version",
            "base_activation",
            "can_activate",
            "active_version",
            "manifest_hash",
            "version_url",
            "viewer_url",
            "author",
            "credential",
            "agent",
        ],
        json!({
            "page_id":id(),"submission_id":id(),"status":{"enum":["saved","active","previous","discarded"]},
            "message":nullable("string"),"project_id":nullable("string"),"parent_id":nullable("string"),
            "title":text(),"submitted_at":text(),"author":text(),"credential":text(),"agent":{"type":"boolean"},
            "withdrawn":{"type":"boolean"},"manifest_hash":text(),"version_no":number(),"activation_no":number(),
            "base_version":nullable("integer"),"base_activation":number(),"active_version":nullable("integer"),
            "live_withdrawn":{"type":"boolean"},"expected_version":number(),
            "can_edit":{"type":"boolean"},"can_activate":{"type":"boolean"},
            "can_discard":{"type":"boolean"},"can_manage_policy":{"type":"boolean"},
            "can_withdraw":{"type":"boolean"},"can_trash":{"type":"boolean"},
            "viewer_url":nullable("string"),"version_url":text()
        }),
    )
}

pub(super) fn receipt(statuses: &[&str]) -> Value {
    let mut s = submission();
    s["properties"]["operation_id"] = id();
    s["properties"]["upload_id"] = id();
    s["properties"]["warnings"] = array(text());
    s["properties"]["status"] = json!({"enum":statuses});
    s["required"]
        .as_array_mut()
        .unwrap()
        .extend(["operation_id", "warnings"].map(Value::from));
    s
}

pub(super) fn operation() -> Value {
    // Receipts include all write kinds and the post-purge tombstone.
    json!({"type":"object","anyOf":[receipt(&["saved","active"]),folder(),upload(),
        object(&["status"],json!({"status":{"const":"removed"}}))]})
}
