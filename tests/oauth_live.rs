//! The installed MCP SDK and a real browser use the management listener only.
//! No session, client registration, grant or token is seeded.
#[path = "support/postgres.rs"]
mod fixture;

use pages::{App, Config, auth, secret, server};
use serde_json::json;
use std::{env, process::Stdio, time::Duration};
use tokio::{io::AsyncWriteExt, net::TcpListener, process::Command, time::timeout};
use uuid::Uuid;

#[tokio::test]
async fn official_mcp_sdk_uses_browser_consent_and_scoped_rotating_credentials() {
    let pg = fixture::Postgres::new().await;
    sqlx::query("UPDATE site SET multi_user=true")
        .execute(&pg.owner)
        .await
        .unwrap();
    let admin_password = secret();
    let reader_password = secret();
    let mut db = pg.runtime.acquire().await.unwrap();
    auth::create_user(
        &mut db,
        "ada",
        "Ada",
        &auth::hash_password(&admin_password).await.unwrap(),
        true,
    )
    .await
    .unwrap();
    let reader = auth::create_user(
        &mut db,
        "mira",
        "Mira Chen",
        &auth::hash_password(&reader_password).await.unwrap(),
        false,
    )
    .await
    .unwrap();
    let personal: Uuid =
        sqlx::query_scalar("SELECT id FROM projects WHERE owner_id=$1 AND NOT shared")
            .bind(reader)
            .fetch_one(&mut *db)
            .await
            .unwrap();
    let shared: Uuid = sqlx::query_scalar(
        "INSERT INTO projects(name,owner_id,shared) VALUES('Observatory',$1,true) RETURNING id",
    )
    .bind(reader)
    .fetch_one(&mut *db)
    .await
    .unwrap();
    drop(db);

    let web = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://localhost:{}", web.local_addr().unwrap().port());
    let mut cfg = Config::test();
    cfg.management_origin = origin.clone();
    let app = App::test_config(pg.runtime.clone(), cfg);
    let service =
        tokio::spawn(async move { axum::serve(web, server::management(app)).await.unwrap() });

    let mut node = Command::new("node");
    node.env_clear()
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(["--dns-result-order=ipv4first", "tests/oauth_live.mjs"])
        .stdin(Stdio::piped())
        .kill_on_drop(true);
    for key in ["PATH", "HOME", "PLAYWRIGHT_BROWSERS_PATH"] {
        if let Some(value) = env::var_os(key) {
            node.env(key, value);
        }
    }
    let mut child = node.spawn().expect("node is required for the SDK test");
    let config = json!({
        "origin": origin,
        "adminPassword": admin_password,
        "readerPassword": reader_password,
        "personal": personal,
        "shared": shared,
    });
    child
        .stdin
        .take()
        .unwrap()
        .write_all(config.to_string().as_bytes())
        .await
        .unwrap();
    let status = timeout(Duration::from_secs(150), child.wait())
        .await
        .expect("OAuth browser test timed out")
        .unwrap();
    service.abort();
    assert!(status.success(), "OAuth browser test failed");
}
