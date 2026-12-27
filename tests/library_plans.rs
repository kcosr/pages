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
        oauth: None,
        multi_user: true,
        admin: false,
        scopes: vec![],
        projects: vec![],
        login_at: jiff::Timestamp::now().into(),
    };
    let app = App::test(pg.runtime.clone());
    // The same 50k active pages and 1,001 overlapping group memberships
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
         INSERT INTO page_text(page_id,version_no,body,folded) VALUES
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
            "50,000 active descendants, {prefix} SQL {} ms, temp blocks {}",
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
    // Small-project member (personal project only, no grants in the 50k project).
    let plan = search_plan::search_plan(&pg.runtime, actor.user_id, "re").await;
    eprintln!(
        "sparse small-project member, re SQL {} ms, temp blocks {}",
        plan[0]["Execution Time"], plan[0]["Plan"]["Temp Written Blocks"]
    );
    let empty_broad = measure(&app, &actor, "search_pages", json!({"q":"re","limit":50})).await;
    assert!(empty_broad["items"].as_array().unwrap().is_empty());
    // Item-only recipient with a single direct page grant in the 50k project.
    sqlx::query("INSERT INTO item_grants(item_id,principal_id,role) VALUES($1,$2,'viewer')")
        .bind(id(9))
        .bind(actor.user_id)
        .execute(&pg.runtime)
        .await
        .unwrap();
    let plan = search_plan::search_plan(&pg.runtime, actor.user_id, "re").await;
    eprintln!(
        "sparse item-only recipient (1 page), re SQL {} ms, temp blocks {}",
        plan[0]["Execution Time"], plan[0]["Plan"]["Temp Written Blocks"]
    );
    let sparse_broad = measure(&app, &actor, "search_pages", json!({"q":"re","limit":50})).await;
    assert!(sparse_broad["items"].as_array().unwrap().is_empty());
    // Item-only recipient with a single granted folder (Branch 42, 100 pages) among 50k.
    let branch42: Uuid = sqlx::query_scalar("SELECT id FROM items WHERE title='Branch 42'")
        .fetch_one(&pg.owner)
        .await
        .unwrap();
    sqlx::query("INSERT INTO item_grants(item_id,principal_id,role) VALUES($1,$2,'viewer')")
        .bind(branch42)
        .bind(actor.user_id)
        .execute(&pg.runtime)
        .await
        .unwrap();
    let plan = search_plan::search_plan(&pg.runtime, actor.user_id, "re").await;
    eprintln!(
        "sparse item-only recipient (1 folder), re SQL {} ms, temp blocks {}",
        plan[0]["Execution Time"], plan[0]["Plan"]["Temp Written Blocks"]
    );
    let sparse_folder = measure(&app, &actor, "search_pages", json!({"q":"re","limit":50})).await;
    assert_eq!(sparse_folder["items"].as_array().unwrap().len(), 50);
    assert!(sparse_folder["next_cursor"].is_string());

    // Broad item-only recipient (>64 granted folders in a small rank-0 project)
    // must not scan the unrelated 50k rank-0 project on a common prefix ("re").
    sqlx::query("DELETE FROM item_grants WHERE principal_id=$1")
        .bind(actor.user_id)
        .execute(&pg.runtime)
        .await
        .unwrap();
    let other_project = Uuid::new_v4();
    sqlx::query("INSERT INTO projects(id,name,owner_id,shared) VALUES($1,'Other',$2,true)")
        .bind(other_project)
        .bind(id(1))
        .execute(&pg.runtime)
        .await
        .unwrap();
    for i in 0..65 {
        let fid = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO items(id,project_id,parent_id,kind,title,title_key,created_by,listed)
             VALUES($1,$2,NULL,'folder',$3,$4,$5,true)",
        )
        .bind(fid)
        .bind(other_project)
        .bind(format!("Note {i:02}"))
        .bind(format!("note {i:02}"))
        .bind(id(1))
        .execute(&pg.runtime)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO item_grants(item_id,principal_id,role)
             VALUES($1,$2,'viewer')",
        )
        .bind(fid)
        .bind(actor.user_id)
        .execute(&pg.runtime)
        .await
        .unwrap();
    }
    sqlx::raw_sql("ANALYZE items, item_grants")
        .execute(&pg.owner)
        .await
        .unwrap();
    let plan = search_plan::search_plan(&pg.runtime, actor.user_id, "re").await;
    fn collect_executed_item_scans(node: &Value, out: &mut Vec<(String, String, u64, u64)>) {
        let loops = node["Actual Loops"].as_u64().unwrap_or(0);
        if loops > 0 && node["Relation Name"].as_str() == Some("items") {
            let kind = node["Node Type"].as_str().unwrap_or("").to_owned();
            let index = node["Index Name"].as_str().unwrap_or("").to_owned();
            let rows = node["Actual Rows"].as_u64().unwrap_or(0);
            out.push((kind, index, loops, rows));
        }
        if let Some(children) = node["Plans"].as_array() {
            for child in children {
                collect_executed_item_scans(child, out);
            }
        }
    }
    let mut scans = Vec::new();
    collect_executed_item_scans(&plan[0]["Plan"], &mut scans);
    let project_prefix_scans: usize = scans
        .iter()
        .filter(|(_, idx, _, _)| idx == "project_title_prefix")
        .count();
    assert!(
        project_prefix_scans >= 2,
        "expected both project_hits and broad_item_hits to execute project_title_prefix, got {scans:?}"
    );
    assert!(
        !scans
            .iter()
            .any(|(kind, idx, _, _)| idx == "item_title_prefix" || kind == "Seq Scan"),
        "broad item-only search must not execute item_title_prefix or Seq Scan on items: {scans:?}"
    );
    let total_prefix_rows: u64 = scans
        .iter()
        .filter(|(_, idx, _, _)| idx == "project_title_prefix")
        .map(|(_, _, loops, rows)| loops * rows)
        .sum();
    assert_eq!(
        total_prefix_rows, 0,
        "broad item-only search must not scan unrelated 50k project rows: {scans:?}"
    );
    eprintln!(
        "broad item-only recipient (65 folders in other project), re SQL {} ms, temp blocks {}, executed item scans {scans:?}",
        plan[0]["Execution Time"], plan[0]["Plan"]["Temp Written Blocks"]
    );
    let broad_isolated = measure(&app, &actor, "search_pages", json!({"q":"re","limit":50})).await;
    assert!(broad_isolated["items"].as_array().unwrap().is_empty());

    // Put all 65 non-overlapping grants inside the 50k project. Choose late
    // branches so a broad prefix encounters inaccessible titles *before* its
    // first hit, even though 6,500 pages are visible in this project.
    sqlx::query("DELETE FROM item_grants WHERE principal_id=$1")
        .bind(actor.user_id)
        .execute(&pg.runtime)
        .await
        .unwrap();
    let grants = sqlx::query(
        "INSERT INTO item_grants(item_id,principal_id,role)
         SELECT md5('branch'||n)::uuid,$1,'viewer' FROM generate_series(435,499) n",
    )
    .bind(actor.user_id)
    .execute(&pg.runtime)
    .await
    .unwrap();
    assert_eq!(grants.rows_affected(), 65);
    let project_role: i32 = sqlx::query_scalar("SELECT item_role($1,$2,NULL)")
        .bind(actor.user_id)
        .bind(id(6))
        .fetch_one(&pg.runtime)
        .await
        .unwrap();
    assert_eq!(project_role, 0);
    sqlx::raw_sql("ANALYZE item_grants")
        .execute(&pg.owner)
        .await
        .unwrap();
    // EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON) uses the production listing
    // and search SQL, with room for one extra row to detect pagination.
    let plan = search_plan::search_plan(&pg.runtime, actor.user_id, "re").await;
    let root = &plan[0]["Plan"];
    let mut scans = Vec::new();
    collect_executed_item_scans(root, &mut scans);
    eprintln!(
        "broad item-only recipient (65 folders in 50k project), re SQL {} ms, shared hits {}, shared reads {}, temp blocks {}, executed item scans {scans:?}",
        plan[0]["Execution Time"],
        root["Shared Hit Blocks"],
        root["Shared Read Blocks"],
        root["Temp Written Blocks"]
    );
    // Walking the path of each earlier title used over 74,000 primary-key
    // probes. Leave room for planner variation while guarding against that.
    let probes: u64 = scans
        .iter()
        .filter(|(_, idx, _, _)| idx == "items_pkey")
        .map(|(_, _, loops, _)| loops)
        .sum();
    assert!(
        probes < 6_500,
        "unexpected ancestor lookups for a single result page: {scans:?}"
    );
    let visible = measure(&app, &actor, "search_pages", json!({"q":"re","limit":50})).await;
    let items = visible["items"].as_array().unwrap();
    // The fixture derives IDs from report numbers independently of access
    // and ranking. All visible report numbers have five digits.
    let expected: Vec<Uuid> = sqlx::query_scalar(
        "SELECT md5('report'||n)::uuid FROM generate_series(43500,43549) n ORDER BY n",
    )
    .fetch_all(&pg.runtime)
    .await
    .unwrap();
    assert_eq!(items.len(), expected.len());
    for (row, expected_id) in items.iter().zip(expected) {
        assert_eq!(row["id"], json!(expected_id));
        assert_eq!(row["path"].as_array().unwrap().len(), 1);
        assert_eq!(row["path"][0]["title"], "Branch 435");
        assert!(row["project_id"].is_null());
    }
    assert!(visible["next_cursor"].is_string());

    // Exceed the bounded parent cache. The wide level fills it before the
    // recursion reaches 'Deep'. Its child must still be found by walking
    // ancestors, while an ungranted sibling and out-of-scope hits stay hidden.
    sqlx::raw_sql(
        "INSERT INTO items(id,project_id,parent_id,kind,listed,title,title_key,created_by)
         SELECT md5('wide'||n)::uuid,project_id,id,'folder',true,'Wide '||n,'wide '||n,created_by
         FROM items,generate_series(0,4095) n WHERE id=md5('branch435')::uuid;
         INSERT INTO items(id,project_id,parent_id,kind,listed,title,title_key,created_by)
         SELECT md5(label)::uuid,project_id,id,'folder',true,label,lower(label),created_by
         FROM items JOIN (VALUES ('wide0','Deep'),('branch435','XY sibling'),('branch1','XY hidden'))
            AS added(parent,label) ON id=md5(parent)::uuid;
         INSERT INTO items(id,project_id,parent_id,kind,listed,title,title_key,created_by)
         SELECT md5('leaf')::uuid,project_id,id,'folder',true,'XY leaf','xy leaf',created_by
         FROM items WHERE id=md5('Deep')::uuid;",
    )
    .execute(&pg.runtime)
    .await
    .unwrap();
    let (deep, leaf, sibling): (Uuid, Uuid, Uuid) =
        sqlx::query_as("SELECT md5('Deep')::uuid,md5('leaf')::uuid,md5('XY sibling')::uuid")
            .fetch_one(&pg.runtime)
            .await
            .unwrap();
    let overflow = measure(&app, &actor, "search_pages", json!({"q":"xy"})).await;
    assert_eq!(overflow["items"].as_array().unwrap().len(), 2);
    assert_eq!(overflow["items"][0]["id"], json!(leaf));
    assert_eq!(overflow["items"][1]["id"], json!(sibling));
    assert!(overflow["next_cursor"].is_null());
    let scoped = measure(
        &app,
        &actor,
        "search_pages",
        json!({"q":"xy","scope":"folder","folder_id":deep}),
    )
    .await;
    assert_eq!(scoped["items"].as_array().unwrap().len(), 1);
    assert_eq!(scoped["items"][0]["id"], json!(leaf));
    assert!(scoped["next_cursor"].is_null());
}
