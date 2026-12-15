//! Opt-in integration with the shipped agent-access CLI, its stdio transport,
//! HTTP MCP and a disposable managed Broker. Never connect to an existing service.
mod cli_support;
use axum::{
    Json,
    body::to_bytes,
    extract::Request,
    middleware::{self, Next},
    response::IntoResponse,
};
use cli_support::{PROJECT, Site, credential};
use serde_json::{Value, json};
use std::{
    path::Path,
    process::Stdio,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::Command,
};
use uuid::Uuid;

// Simulate a server upgrade on the last discovery only. All authorization,
// execution, storage and data come from the served application throughout.
fn simulate_upgrade(router: axum::Router, changed: Arc<AtomicBool>) -> axum::Router {
    router.layer(middleware::from_fn(move |req: Request, next: Next| {
        let changed = changed.clone();
        async move {
            let response = next.run(req).await;
            if !changed.load(Ordering::Acquire) || response.status() != 200 {
                return response;
            }
            let body = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
            let mut rpc: Value = serde_json::from_slice(&body).unwrap();
            if let Some(tools) = rpc["result"]["tools"].as_array_mut() {
                let tool = tools
                    .iter_mut()
                    .find(|t| t["name"] == "list_projects")
                    .unwrap();
                tool["inputSchema"]["properties"]["edition"] = json!({"type":"string"});
            }
            Json(rpc).into_response()
        }
    }))
}

#[tokio::test]
#[ignore = "set PAGES_TEST_BROKER_BIN to a directory with agent-access and agent-access-broker, then run --ignored"]
async fn real_broker_import_uses_personal_credentials_and_preserves_review() {
    let binaries = std::fs::canonicalize(
        std::env::var_os("PAGES_TEST_BROKER_BIN").expect("set PAGES_TEST_BROKER_BIN"),
    )
    .unwrap();
    let upgraded = Arc::new(AtomicBool::new(false));
    let site = Site::with_broker(|r| simulate_upgrade(r, upgraded.clone())).await;
    let replacement = credential(
        &site.pg.runtime,
        1,
        "broker",
        &["browse", "source", "submit"],
    )
    .await;
    let limited = credential(&site.pg.runtime, 2, "broker", &["submit"]).await;
    sqlx::query("UPDATE site SET direct_agents=false, index_text=true")
        .execute(&site.pg.owner)
        .await
        .unwrap();
    let denied = site
        .client
        .get(format!("{}/api/v1/projects", site.public))
        .bearer_auth(&site.direct)
        .send()
        .await
        .unwrap();
    assert_eq!(denied.status(), 401);
    let create = json!({"operation_id":Uuid::new_v4(), "title":"Blocked", "project_id":PROJECT,
        "files":[{"path":"index.html","text":"<p>Blocked</p>"}]});
    for token in [&site.direct, &site.first, &site.discovery] {
        let rest = site
            .client
            .post(format!("{}/api/v1/pages", site.public))
            .bearer_auth(token)
            .json(&create)
            .send()
            .await
            .unwrap();
        assert_eq!(rest.status(), 401);
        let call = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"create_page","arguments":create}});
        assert_eq!(
            site.rpc(&site.public, token, call)
                .send()
                .await
                .unwrap()
                .status(),
            401
        );
    }
    let blocked: i64 = sqlx::query_scalar("SELECT count(*) FROM items WHERE title='Blocked'")
        .fetch_one(&site.pg.runtime)
        .await
        .unwrap();
    assert_eq!(blocked, 0);
    let first_id = site.token_id(&site.first).await;
    let limited_id = site.token_id(&limited).await;
    let input = json!({"endpoint":format!("{}/mcp",site.managed),"first":site.first,"second":site.second,"replacement":replacement,
                  "first_id":first_id,"replacement_id":site.token_id(&replacement).await,
                  "limited":limited,"limited_id":limited_id,"second_id":site.token_id(&site.second).await,
                  "discovery":site.discovery,"project_id":PROJECT,"second_project_id":site.second_project});
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/broker_fixture.py");
    let mut child = Command::new("python3")
        .args(["-I", "-B"])
        .arg(script)
        .arg(binaries)
        .arg(env!("CARGO_BIN_EXE_pages"))
        .env_remove("DATABASE_URL")
        .env_remove("PAGES_TOKEN")
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap();
    let mut stream = child.stdin.take().unwrap();
    let mut messages = BufReader::new(child.stdout.take().unwrap()).lines();
    stream
        .write_all(format!("{input}\n").as_bytes())
        .await
        .unwrap();
    let proposal: Value =
        serde_json::from_str(&messages.next_line().await.unwrap().expect("pending update"))
            .unwrap();
    let expected: Uuid = pages::parse(&proposal["submission_id"]).unwrap();
    site.publish_as_owner(expected).await;
    site.share_with_group(&site.second, pages::parse(&proposal["page_id"]).unwrap())
        .await;
    stream.write_all(b"ready\n").await.unwrap();
    assert_eq!(
        messages.next_line().await.unwrap().as_deref(),
        Some("remove")
    );
    site.remove_group_membership().await;
    stream.write_all(b"ready\n").await.unwrap();
    assert_eq!(
        messages.next_line().await.unwrap().as_deref(),
        Some("rotate")
    );
    // Both connections have used the new check action. Ada verified her
    // replacement while the old one was still usable. Sam kept the old binding.
    let revoked = sqlx::query(
        "UPDATE credentials SET revoked_at=now(),revocation_reason='rotation'
         WHERE id IN ($1,$2) AND revoked_at IS NULL AND last_used_at IS NOT NULL",
    )
    .bind(first_id)
    .bind(limited_id)
    .execute(&site.pg.runtime)
    .await
    .unwrap();
    assert_eq!(revoked.rows_affected(), 2);
    let old = json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
        "params":{"name":"check_connection","arguments":{"token_id":first_id}}});
    assert_eq!(
        site.rpc(&site.managed, &site.first, old)
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    stream.write_all(b"ready\n").await.unwrap();
    assert_eq!(
        messages.next_line().await.unwrap().as_deref(),
        Some("upgrade")
    );
    upgraded.store(true, Ordering::Release);
    stream.write_all(b"ready\n").await.unwrap();
    drop(stream);
    let result = messages.next_line().await.unwrap();
    assert!(child.wait().await.unwrap().success());
    let receipt: Value = serde_json::from_str(&result.unwrap()).unwrap();
    let submission: Uuid = pages::parse(&receipt["submission_id"]).unwrap();
    assert_eq!(submission, expected);
    let (author,state,no):(Uuid,String,i64)=sqlx::query_as("SELECT c.user_id,s.state::text,h.live_no
          FROM submissions s JOIN credentials c ON s.submitted_by=c.id JOIN page_heads h ON s.page_id=h.page_id
          WHERE s.id=$1 AND c.ingress='broker'").bind(submission).fetch_one(&site.pg.runtime).await.unwrap();
    assert_eq!(
        (author, state.as_str(), no),
        (Uuid::from_u128(1), "published", 2)
    );
}
