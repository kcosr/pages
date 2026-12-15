//! A real query plan for the indexed library plus application-level page timings.
//! Run with --nocapture for measurements. The benchmark uses only the disposable
//! database. Wall-clock performance is reported, never used as a correctness check.
#[path = "support/postgres.rs"]
mod fixture;
use pages::{Actor, App, library};
use serde_json::{Value, json};
use std::time::Instant;
use uuid::Uuid;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

async fn measure(app: &App, actor: &Actor, op: &str, query: Value) -> Value {
    let mut timings = Vec::new();
    let mut result = Value::Null;
    for _ in 0..20 {
        let start = Instant::now();
        let mut tx = app.pool.begin().await.unwrap();
        result = library::run(app, &mut tx, actor, op, &query).await.unwrap();
        tx.commit().await.unwrap();
        timings.push(start.elapsed().as_micros());
    }
    timings.sort_unstable();
    eprintln!(
        "{op} {query} 20 samples, p50 {} µs, p95 {} µs, max {} µs",
        timings[9], timings[18], timings[19]
    );
    result
}

#[tokio::test]
async fn large_authorized_library_uses_title_indexes() {
    let pg = fixture::Postgres::new().await;
    sqlx::query("UPDATE site SET multi_user=true")
        .execute(&pg.owner)
        .await
        .unwrap();
    sqlx::raw_sql(include_str!("support/content.sql"))
        .execute(&pg.runtime)
        .await
        .unwrap();
    let actor = Actor {
        user_id: id(2),
        credential_id: id(17),
        session: true,
        ingress: None,
        multi_user: true,
        admin: false,
        scopes: vec![],
        projects: vec![],
        discovery: false,
        login_at: chrono::Utc::now(),
    };
    let app = App::test(pg.runtime.clone());
    // 500 branches below one group-shared folder, each with 100 indexed titles.
    // A private sibling intentionally matches the most selective query.
    sqlx::raw_sql(
        "
        INSERT INTO items(id,project_id,parent_id,kind,listed,title,title_key,created_by)
        SELECT md5('branch'||n)::uuid,project_id,id,'folder',true,
            'Branch '||n,'branch '||n,created_by
        FROM items,generate_series(0,499) n WHERE title='Guides';
        INSERT INTO items(project_id,parent_id,kind,listed,title,title_key,created_by)
        SELECT project_id,id,'folder',true,label,lower(label),created_by FROM (
            SELECT i.*,CASE WHEN i.title='Branch 42' AND n=17 THEN 'Quasar XYZ'
                          ELSE 'Report '||i.title||' '||n END AS label
            FROM items i,generate_series(1,100) n WHERE i.title LIKE 'Branch %'
        ) x;
        INSERT INTO items(project_id,parent_id,kind,listed,title,title_key,created_by)
        SELECT project_id,NULL,'folder',true,'Quasar XYZ','quasar xyz',created_by
        FROM items WHERE title='Guides';
    ",
    )
    .execute(&pg.runtime)
    .await
    .unwrap();
    sqlx::raw_sql("ANALYZE items; ANALYZE projects; ANALYZE item_grants")
        .execute(&pg.owner)
        .await
        .unwrap();
    let source = include_str!("../src/library/search.sql");
    let plan_sql = format!(
        "EXPLAIN (ANALYZE, FORMAT JSON) {}",
        include_str!("../src/library/items.sql").replace("/* source */", source)
    );
    for prefix in ["qu", "re"] {
        let plan: Value = sqlx::query_scalar(&plan_sql)
            .bind(actor.user_id)
            .bind(Option::<Vec<Uuid>>::None)
            .bind(prefix)
            .bind(Option::<Uuid>::None)
            .bind(51_i64)
            .bind(Option::<i32>::None)
            .bind(Option::<i32>::None)
            .bind(Option::<String>::None)
            .bind(Option::<Uuid>::None)
            .bind(Option::<chrono::DateTime<chrono::Utc>>::None)
            .bind(Option::<Uuid>::None)
            .bind(format!("{prefix}%"))
            .bind(false)
            .bind(Option::<String>::None)
            .bind(false)
            .bind(false)
            .bind(Option::<String>::None)
            .fetch_one(&pg.runtime)
            .await
            .unwrap();
        if prefix == "qu" {
            assert!(
                plan.to_string().contains("item_title_prefix"),
                "short selective title prefix must be indexed"
            );
        }
        eprintln!(
            "50,000 indexed descendants, {prefix} SQL {} ms",
            plan[0]["Execution Time"]
        );
    }
    let prefix = "qu";
    let selective = measure(&app, &actor, "search_pages", json!({"q":prefix})).await;
    assert_eq!(selective["items"].as_array().unwrap().len(), 1);
    assert_eq!(selective["items"][0]["title"], "Quasar XYZ");
    assert_eq!(selective["items"][0]["path"][1]["title"], "Branch 42");
    let broad = measure(&app, &actor, "search_pages", json!({"q":"re","limit":50})).await;
    assert_eq!(broad["items"].as_array().unwrap().len(), 50);
    assert!(broad["next_cursor"].is_string());
    let folder = measure(
        &app,
        &actor,
        "list_items",
        json!({"parent_id":id(8),"limit":50}),
    )
    .await;
    assert_eq!(folder["items"].as_array().unwrap().len(), 50);
    assert!(folder["next_cursor"].is_string());
    sqlx::query("DELETE FROM local_members WHERE user_id=$1")
        .bind(actor.user_id)
        .execute(&pg.runtime)
        .await
        .unwrap();
    let missing = measure(&app, &actor, "search_pages", json!({"q":prefix})).await;
    assert!(missing["items"].as_array().unwrap().is_empty());
}
