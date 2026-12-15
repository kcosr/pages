//! A real query plan for the indexed library plus application-level page timings.
//! Run with --nocapture for measurements. The benchmark uses only the disposable
//! database. Wall-clock performance is reported, never used as a correctness check.
#[path = "support/postgres.rs"]
mod fixture;
#[path = "support/search_plan.rs"]
mod search_plan;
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
async fn large_authorized_library_uses_title_and_body_indexes() {
    let pg = fixture::Postgres::new().await;
    sqlx::query("UPDATE site SET multi_user=true,index_text=true")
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
    // The same 50k published pages and 1,001 overlapping group memberships
    // as the HTTP benchmark. A private sibling matches each selective query.
    sqlx::raw_sql(include_str!("performance/library.sql"))
        .execute(&pg.runtime)
        .await
        .unwrap();
    sqlx::raw_sql(include_str!("performance/groups.sql"))
        .execute(&pg.runtime)
        .await
        .unwrap();
    sqlx::raw_sql(
        "UPDATE page_text SET body='Visible zirconium samples',folded='visible zirconium samples'
            WHERE page_id='00000000-0000-0000-0000-000000000009';
         INSERT INTO page_text(page_id,revision_no,body,folded) VALUES
            ('00000000-0000-0000-0000-00000000000a',1,'Secret zirconium stock','secret zirconium stock')",
    ).execute(&pg.runtime).await.unwrap();
    sqlx::raw_sql("VACUUM ANALYZE")
        .execute(&pg.owner)
        .await
        .unwrap();
    for prefix in ["qu", "re", "zirconium"] {
        let plan = search_plan::search_plan(&pg.runtime, actor.user_id, prefix).await;
        if prefix == "qu" {
            assert!(
                plan.to_string().contains("item_title_prefix"),
                "short selective title prefix must be indexed"
            );
        }
        if prefix == "zirconium" {
            assert!(
                plan.to_string().contains("published_words"),
                "selective body search must use the GIN index"
            );
            assert!(
                plan.to_string().contains("item_grants"),
                "plan must resolve group grants"
            );
        }
        eprintln!(
            "50,000 published descendants, {prefix} SQL {} ms, temp blocks {}",
            plan[0]["Execution Time"], plan[0]["Plan"]["Temp Written Blocks"]
        );
    }
    let prefix = "qu";
    let selective = measure(&app, &actor, "search_pages", json!({"q":prefix})).await;
    assert_eq!(selective["items"].as_array().unwrap().len(), 1);
    assert_eq!(selective["items"][0]["title"], "Quasar XYZ");
    assert_eq!(selective["items"][0]["path"][1]["title"], "Branch 1");
    let query = json!({"q":"zirconium","include_text":true});
    let content = measure(&app, &actor, "search_pages", query.clone()).await;
    assert_eq!(content["items"].as_array().unwrap().len(), 1);
    let authorized = &content["items"][0];
    assert_eq!(authorized["id"], json!(id(9)));
    assert_eq!(authorized["match_reason"], "body");
    assert!(
        authorized["excerpt"]
            .as_str()
            .unwrap()
            .contains("Visible zirconium")
    );
    assert!(!content.to_string().contains("Secret"));
    assert!(!content.to_string().contains(&id(10).to_string()));
    assert!(content["next_cursor"].is_null());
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
    let removed = measure(&app, &actor, "search_pages", query).await;
    assert_eq!(removed, json!({"items":[],"next_cursor":null}));
}
