//! Change manual token policy through an authenticated administrator session.
//! Preserve every other installation setting. Return the state before the edit.
use reqwest::Client;
use serde_json::{Value, json};
use uuid::Uuid;

pub async fn set(
    client: &Client,
    api: &str,
    origin: &str,
    cookie: &str,
    csrf: &str,
    enabled: bool,
) -> Value {
    let path = format!("{api}/admin/settings");
    let state: Value = client
        .get(&path)
        .header("cookie", cookie)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(state["allow_api_tokens"], !enabled);
    client
        .put(&path)
        .header("origin", origin)
        .header("cookie", cookie)
        .header("x-csrf-token", csrf)
        .json(&json!({
            "operation_id":Uuid::new_v4(),"access_version":state["access_version"],
            "allow_api_tokens":enabled,"index_text":state["index_text"],
            "public_links":state["public_links"],"allow_empty_trash":state["allow_empty_trash"]
        }))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    state
}
