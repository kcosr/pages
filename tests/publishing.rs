#[path = "support/postgres.rs"]
mod fixture;
use axum::http::{HeaderMap, header};
use pages::{Actor, App, auth, digest, execute as call, parse, publishing};
use serde_json::{Value, json};
use uuid::Uuid;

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
#[path = "publishing/reviews.rs"]
mod reviews;
#[path = "publishing/revisions.rs"]
mod revisions;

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
        "UPDATE credentials SET scopes=ARRAY['submit','publish','source','browse'] WHERE id=$1",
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

fn update(page: &Value, revision: Option<i64>, text: &str) -> Value {
    json!({"operation_id":Uuid::new_v4(),"page_id":page["page_id"],"expected_revision":revision,"files":files(text)})
}

async fn review(app: &App, owner: &Actor, submission: &Value) -> Value {
    call(
        app,
        owner,
        "review",
        json!({"submission_id":submission["submission_id"]}),
    )
    .await
    .unwrap()
}

fn decision(review: &Value) -> Value {
    json!({"operation_id":Uuid::new_v4(),"submission_id":review["submission_id"],"preconditions":review["preconditions"]})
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
