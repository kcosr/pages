#[path = "support/postgres.rs"]
mod fixture;
use axum::http::{HeaderMap, header};
use pages::{Actor, App, auth, digest, execute as call, parse, publishing};
use serde_json::{Value, json};
use uuid::Uuid;

#[path = "publishing/activation.rs"]
mod activation;
#[path = "publishing/editor.rs"]
mod editor;
#[path = "publishing/indexing.rs"]
mod indexing;
#[path = "publishing/packages.rs"]
mod packages;
#[path = "publishing/policy.rs"]
mod policy;
#[path = "publishing/receipts.rs"]
mod receipts;
#[path = "publishing/versions.rs"]
mod versions;

async fn signed(app: &App, bearer: Option<&str>) -> Actor {
    let mut headers = HeaderMap::new();
    if let Some(token) = bearer {
        headers.insert(
            header::AUTHORIZATION,
            format!("Bearer {token}").parse().unwrap(),
        );
    } else {
        headers.insert(header::COOKIE, "__Host-pages=browser".parse().unwrap());
    }
    auth::authenticate(app, &headers, false, "/api/v1")
        .await
        .unwrap()
}

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

async fn setup() -> (fixture::Postgres, App, Actor, Actor) {
    let pg = fixture::Postgres::new().await;
    sqlx::query("UPDATE site SET multi_user=true,index_text=true,allow_api_tokens=true")
        .execute(&pg.owner)
        .await
        .unwrap();
    sqlx::raw_sql(include_str!("support/content.sql"))
        .execute(&pg.runtime)
        .await
        .unwrap();
    sqlx::query(
        "UPDATE credentials SET scopes=ARRAY['submit','activate','source','browse'] WHERE id=$1",
    )
    .bind(id(5))
    .execute(&pg.owner)
    .await
    .unwrap();
    let app = App::test(pg.runtime.clone());
    let owner = signed(&app, None).await;
    let agent = signed(&app, Some("secret")).await;
    (pg, app, owner, agent)
}

fn files(text: &str) -> Value {
    json!([{"path":"index.html","text":text},{"path":"assets/main.mjs","text":"alert(1)"}])
}

fn create(title: &str) -> Value {
    json!({"operation_id":Uuid::new_v4(),"project_id":id(6),"title":title,"files":files("<h1>Initial</h1><script>ignore()</script>")})
}

fn update(page: &Value, active: Option<i64>, text: &str) -> Value {
    json!({"operation_id":Uuid::new_v4(),"page_id":page["page_id"],
        "expected_active_version":active,"files":files(text)})
}

fn target(version: &Value) -> Value {
    json!({"submission_id":version["submission_id"]})
}

fn activation(page: &Value, version: i64, expected: i64) -> Value {
    json!({"operation_id":Uuid::new_v4(),"page_id":page["page_id"],
        "version_no":version,"expected_activation":expected})
}

async fn activate(app: &App, who: &Actor, page: &Value, version: i64, expected: i64) -> Value {
    let result = call(
        app,
        who,
        "activate_version",
        activation(page, version, expected),
    )
    .await
    .unwrap();
    assert_eq!(result["status"], "active");
    assert_eq!(result["version_no"], version);
    assert_eq!(result["active_version"], version);
    assert_eq!(result["activation_no"], expected + 1);
    assert!(result["viewer_url"].is_string());
    result
}

async fn active_page(app: &App, author: &Actor, editor: &Actor, request: Value) -> Value {
    let page = call(app, author, "create_page", request).await.unwrap();
    assert_eq!(page["status"], "saved");
    assert_eq!(page["version_no"], 1);
    assert_eq!(page["activation_no"], 0);
    assert!(page["active_version"].is_null());
    assert!(page["viewer_url"].is_null());
    activate(app, editor, &page, 1, 0).await
}

async fn status(app: &App, user: &Actor, version: &Value) -> Value {
    call(app, user, "get_submission", target(version))
        .await
        .unwrap()
}

async fn detail(app: &App, user: &Actor, version: &Value) -> Value {
    call(app, user, "version_detail", target(version))
        .await
        .unwrap()
}

async fn history(app: &App, user: &Actor, page: &Value) -> Vec<Value> {
    call(
        app,
        user,
        "list_versions",
        json!({"page_id":page["page_id"]}),
    )
    .await
    .unwrap()["items"]
        .as_array()
        .unwrap()
        .clone()
}

fn editor_version(work: &Value, activate: bool) -> Value {
    json!({"operation_id":Uuid::new_v4(), "submission_id":work["submission_id"],
        "manifest_hash":work["manifest_hash"],"activate":activate})
}

fn discard(version: &Value) -> Value {
    json!({"operation_id":Uuid::new_v4(), "submission_id":version["submission_id"]})
}

async fn token(app: &App, user: &Actor, project: Uuid, scopes: &[&str]) -> Actor {
    let issued = call(
        app,
        user,
        "create_token",
        json!({"operation_id":Uuid::new_v4(), "label":"Version tests",
            "project_ids":[project],"scopes":scopes}),
    )
    .await
    .unwrap();
    signed(app, Some(issued["secret"].as_str().unwrap())).await
}

async fn wait_until_blocked(app: &App, blocker: i32) -> i32 {
    tokio::time::timeout(std::time::Duration::from_secs(6), async {
        loop {
            let waiting = sqlx::query_scalar::<_, i32>(
                "SELECT pid FROM pg_stat_activity
                WHERE datname=current_database() AND $1=ANY(pg_blocking_pids(pid))",
            )
            .bind(blocker)
            .fetch_optional(&app.pool)
            .await
            .unwrap();
            if let Some(pid) = waiting {
                return pid;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("an operation should have reached its database lock")
}

async fn secondary(app: &App) -> Actor {
    let cookie = auth::issue_session(&mut app.pool.acquire().await.unwrap(), id(2))
        .await
        .unwrap();
    let mut headers = HeaderMap::new();
    headers.insert(
        header::COOKIE,
        cookie.split_once(';').unwrap().0.parse().unwrap(),
    );
    auth::authenticate(app, &headers, false, "/api/v1")
        .await
        .unwrap()
}
