//! Exercise real runtime grants, PostgreSQL visibility and confirmed mutations.
#[path = "support/postgres.rs"]
mod fixture;

use chrono::Utc;
use fixture::Postgres;
use pages::{Actor, App, Error, library};
use serde_json::{Value, json};
use uuid::Uuid;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn person(who: u128) -> Actor {
    Actor {
        user_id: id(who),
        credential_id: if who == 1 { id(4) } else { id(17) },
        session: true,
        ingress: None,
        multi_user: true,
        admin: who == 1,
        scopes: Vec::new(),
        projects: Vec::new(),
        discovery: false,
        login_at: Utc::now(),
    }
}

async fn setup() -> (Postgres, App) {
    let pg = Postgres::new().await;
    sqlx::query("UPDATE site SET multi_user=true,index_text=true")
        .execute(&pg.owner)
        .await
        .unwrap();
    sqlx::raw_sql(include_str!("support/content.sql"))
        .execute(&pg.runtime)
        .await
        .unwrap();
    sqlx::query("INSERT INTO credentials(id,user_id,kind,label,secret_hash,security_version,csrf_hash,expires_at)
        VALUES($1,$2,'session','Sam',sha256('sam'::bytea),1,sha256('sam csrf'::bytea),now()+interval '1 hour')")
        .bind(id(17)).bind(id(2)).execute(&pg.runtime).await.unwrap();
    let app = App::test(pg.runtime.clone());
    (pg, app)
}

async fn invoke(app: &App, who: &Actor, op: &str, data: Value) -> Result<Value, Error> {
    let mut tx = app.pool.begin().await.unwrap();
    let result = library::run(app, &mut tx, who, op, &data).await;
    if result.is_ok() {
        tx.commit().await.unwrap();
    } else {
        tx.rollback().await.unwrap();
    }
    result
}

async fn call(app: &App, who: &Actor, op: &str, data: Value) -> Value {
    invoke(app, who, op, data)
        .await
        .unwrap_or_else(|e| panic!("{op} failed: {e}"))
}

async fn confirmed(app: &App, op: &str, mut data: Value) -> Value {
    let actor = person(1);
    let preview = match op {
        "restore_trash" => "restore_preview",
        "trash" => "trash_preview",
        "move" => "move_preview",
        "empty_trash" => "empty_preview",
        _ => panic!("unsupported test operation"),
    };
    let impact = call(app, &actor, preview, data.clone()).await;
    assert!(impact["confirmation"].is_string());
    data["confirmation"] = impact["confirmation"].clone();
    call(app, &actor, op, data).await
}

#[tokio::test]
async fn item_grants_cut_off_private_ancestors_and_follow_revocation() {
    let (pg, app) = setup().await;
    let sam = person(2);
    let projects = call(&app, &sam, "list_projects", json!({})).await;
    assert_eq!(projects["items"].as_array().unwrap().len(), 2);
    assert!(!projects.to_string().contains(&id(6).to_string()));
    let shared = call(&app, &sam, "list_items", json!({"shared":true})).await;
    assert_eq!(shared["items"][0]["title"], "Guides");
    assert_eq!(shared["items"][0]["path"], json!([]));
    assert_eq!(shared["items"][0]["project_id"], Value::Null);
    let folder = call(&app, &sam, "list_items", json!({"parent_id":id(8)})).await;
    assert_eq!(folder["project"], Value::Null);
    assert_eq!(folder["path"][0]["title"], "Guides");
    assert_eq!(folder["items"][0]["role"], "manager");
    assert_eq!(folder["items"][0]["path"], folder["path"]);
    assert_eq!(folder["items"][0]["title"], "Atlas");
    assert!(!folder.to_string().contains(&id(6).to_string()));
    assert_eq!(
        invoke(&app, &sam, "get_page", json!({"page_id":id(10)}))
            .await
            .unwrap_err()
            .code,
        "not_found"
    );
    let added = call(
        &app,
        &sam,
        "create_folder",
        json!({"parent_id":id(8),"title":"Inside"}),
    )
    .await;
    assert!(added["project_id"].is_null());
    sqlx::query("INSERT INTO item_grants(item_id,principal_id,role) VALUES($1,$2,'viewer')")
        .bind(id(9))
        .bind(id(2))
        .execute(&pg.runtime)
        .await
        .unwrap();
    let details = call(&app, &sam, "item_access", json!({"item_id":id(9)})).await;
    assert_eq!(details["role"], "manager");
    assert_eq!(details["sources"].as_array().unwrap().len(), 2);
    let search = call(&app, &sam, "search_pages", json!({"q":"At"})).await;
    assert_eq!(search["items"].as_array().unwrap().len(), 1);
    assert_eq!(search["items"][0]["path"], folder["path"]);
    sqlx::query("DELETE FROM local_members")
        .execute(&pg.runtime)
        .await
        .unwrap();
    let access = call(&app, &sam, "get_page", json!({"page_id":id(9)})).await;
    assert_eq!(access["path"], json!([]));
    assert!(access["parent_id"].is_null());
    assert_eq!(access["role"], "viewer");
    let shared = call(&app, &sam, "list_items", json!({"shared":true})).await;
    assert_eq!(shared["items"][0]["title"], "Atlas");
    sqlx::query("DELETE FROM item_grants")
        .execute(&pg.runtime)
        .await
        .unwrap();
    for (op, params) in [
        ("recent", json!({})),
        ("search_pages", json!({"q":"At"})),
        ("list_items", json!({"shared":true})),
    ] {
        let result = call(&app, &sam, op, params).await;
        assert_eq!(result["items"], json!([]), "{op}");
    }
    assert!(
        invoke(&app, &sam, "get_page", json!({"page_id":id(9)}))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn search_tiers_cursor_filters_and_live_text() {
    let (pg, app) = setup().await;
    let ada = person(1);
    let sam = person(2);
    for title in [
        "AI",
        "AI stars",
        "AI_100%",
        "AI models",
        "Star atlas",
        "A% wildcard",
        "Café Straße",
    ] {
        call(
            &app,
            &ada,
            "create_folder",
            json!({"parent_id":id(8),"title":title}),
        )
        .await;
    }
    sqlx::query("UPDATE page_text SET body='Tracking rare zirconium in an orbit' WHERE page_id=$1")
        .bind(id(9))
        .execute(&pg.runtime)
        .await
        .unwrap();
    sqlx::query("INSERT INTO page_text(page_id,revision_no,body) VALUES($1,1,'Secret zirconium')")
        .bind(id(10))
        .execute(&pg.runtime)
        .await
        .unwrap();
    for (q, title, reason) in [
        ("AI", "AI", "exact"),
        ("stars AI", "AI stars", "words"),
        ("a%", "A% wildcard", "prefix"),
        ("ai_", "AI_100%", "prefix"),
        ("CAFE\u{301} STRASSE", "Café Straße", "exact"),
        ("las", "Atlas", "substring"),
    ] {
        let result = call(&app, &sam, "search_pages", json!({"q":q})).await;
        assert_eq!(result["items"][0]["title"], title, "{result}");
        assert_eq!(result["items"][0]["match_reason"], reason);
    }
    let first = call(
        &app,
        &sam,
        "search_pages",
        json!({"q":"ai","scope":"folder","folder_id":id(8),"limit":2}),
    )
    .await;
    assert!(first["next_cursor"].is_string());
    let second=call(&app,&sam,"search_pages",json!({"q":"AI","scope":"folder","folder_id":id(8),"limit":2,"cursor":first["next_cursor"]})).await;
    assert!(second["next_cursor"].is_null());
    assert_eq!(second["items"].as_array().unwrap().len(), 2);
    assert_ne!(first["items"][0], second["items"][0]);
    assert!(
        invoke(
            &app,
            &ada,
            "search_pages",
            json!({"q":"ai","scope":"folder","folder_id":id(8),"cursor":first["next_cursor"]})
        )
        .await
        .is_err()
    );
    assert!(
        invoke(
            &app,
            &sam,
            "search_pages",
            json!({"q":"different","cursor":first["next_cursor"]})
        )
        .await
        .is_err()
    );
    let top = call(&app, &sam, "search_pages", json!({"q":"zirconium"})).await;
    assert_eq!(top["items"], json!([]));
    let content = call(
        &app,
        &sam,
        "search_pages",
        json!({"q":"zirconium","include_text":true}),
    )
    .await;
    assert_eq!(content["items"].as_array().unwrap().len(), 1);
    assert_eq!(content["items"][0]["match_reason"], "body");
    assert!(
        content["items"][0]["excerpt"]
            .as_str()
            .unwrap()
            .contains("zirconium")
    );
    assert!(!content.to_string().contains("Secret"));
    sqlx::query(
        "INSERT INTO withdrawals(package_id,withdrawn_by,reason) VALUES($1,$2,'withdrawn')",
    )
    .bind(id(11))
    .bind(id(1))
    .execute(&pg.runtime)
    .await
    .unwrap();
    for q in ["Atlas", "zirconium"] {
        let result = call(
            &app,
            &sam,
            "search_pages",
            json!({"q":q,"include_text":true,"kind":"page"}),
        )
        .await;
        assert_eq!(result["items"], json!([]));
    }
    sqlx::query("UPDATE site SET index_text=false")
        .execute(&pg.runtime)
        .await
        .unwrap();
    let result = call(
        &app,
        &ada,
        "search_pages",
        json!({"q":"zirconium","include_text":true}),
    )
    .await;
    assert_eq!(result["items"], json!([]));
}

#[tokio::test]
async fn nested_trash_and_owner_only_permanent_removal() {
    let (pg, app) = setup().await;
    let ada = person(1);
    let first = confirmed(&app, "trash", json!({"item_id":id(9),"expected_version":1})).await;
    let second = confirmed(&app, "trash", json!({"item_id":id(8),"expected_version":1})).await;
    assert!(
        invoke(&app, &ada, "get_page", json!({"page_id":id(9)}))
            .await
            .is_err()
    );
    let trash = call(&app, &ada, "trash_list", json!({"project_id":id(6)})).await;
    assert_eq!(trash["items"].as_array().unwrap().len(), 2);
    assert_eq!(trash["items"][0]["count"], 1);
    let restore = json!({"batch_id":first["batch_id"],"parent_id":id(8)});
    assert!(
        invoke(&app, &ada, "restore_preview", restore.clone())
            .await
            .is_err()
    );
    call(
        &app,
        &ada,
        "create_folder",
        json!({"project_id":id(6),"title":"Guides"}),
    )
    .await;
    assert_eq!(
        invoke(
            &app,
            &ada,
            "restore_preview",
            json!({"batch_id":second["batch_id"]})
        )
        .await
        .unwrap_err()
        .code,
        "title_unavailable"
    );
    confirmed(
        &app,
        "restore_trash",
        json!({"batch_id":second["batch_id"],"title":"My guides"}),
    )
    .await;
    assert!(
        invoke(&app, &ada, "get_page", json!({"page_id":id(9)}))
            .await
            .is_err()
    );
    confirmed(&app, "restore_trash", restore).await;
    let page = call(&app, &ada, "get_page", json!({"page_id":id(9)})).await;
    assert_eq!(page["path"][1]["title"], "My guides");
    assert_eq!(page["live_no"], 1);
    let content = call(
        &app,
        &ada,
        "search_pages",
        json!({"q":"common","include_text":true}),
    )
    .await;
    assert_eq!(content["items"][0]["match_reason"], "body");
    let revoked: bool =
        sqlx::query_scalar("SELECT revoked_at IS NOT NULL FROM share_links WHERE id=$1")
            .bind(id(13))
            .fetch_one(&pg.runtime)
            .await
            .unwrap();
    assert!(revoked);
    confirmed(&app, "trash", json!({"item_id":id(8),"expected_version":3})).await;
    assert!(
        invoke(&app, &ada, "empty_preview", json!({"project_id":id(6)}))
            .await
            .is_err()
    );
    sqlx::query("UPDATE site SET allow_empty_trash=true")
        .execute(&pg.runtime)
        .await
        .unwrap();
    let mut expired = ada.clone();
    expired.login_at -= chrono::Duration::minutes(7);
    assert!(
        invoke(&app, &expired, "empty_preview", json!({"project_id":id(6)}))
            .await
            .is_err()
    );
    let impact = call(&app, &ada, "empty_preview", json!({"project_id":id(6)})).await;
    assert_eq!(impact["count"], 2);
    assert_eq!(impact["history_count"], 1);
    assert!(impact["bytes"].as_i64().unwrap() > 0);
    let response = confirmed(&app, "empty_trash", json!({"project_id":id(6)})).await;
    assert_eq!(response["removed"], 2);
    let kept = call(&app, &ada, "get_page", json!({"page_id":id(10)})).await;
    assert_eq!(kept["title"], "Separate");
}

#[tokio::test]
async fn move_previews_detect_changes_cycles_and_transfer_permissions() {
    let (pg, app) = setup().await;
    let ada = person(1);
    let sam = person(2);
    let child = call(
        &app,
        &ada,
        "create_folder",
        json!({"parent_id":id(8),"title":"Nested"}),
    )
    .await;
    let conflict = invoke(
        &app,
        &ada,
        "move_preview",
        json!({"item_id":id(8),"expected_version":1,"parent_id":child["id"]}),
    )
    .await
    .unwrap_err();
    assert_eq!(conflict.code, "folder_cycle");
    let request = json!({"item_id":id(9),"expected_version":1,"parent_id":child["id"]});
    let impact = call(&app, &sam, "move_preview", request.clone()).await;
    assert_eq!(impact["audience_changed"], false);
    sqlx::query("UPDATE projects SET access_version=access_version+1 WHERE id=$1")
        .bind(id(6))
        .execute(&pg.runtime)
        .await
        .unwrap();
    let mut stale = request.clone();
    stale["confirmation"] = impact["confirmation"].clone();
    assert_eq!(
        invoke(&app, &sam, "move", stale).await.unwrap_err().code,
        "preview_stale"
    );
    sqlx::query("INSERT INTO item_grants(item_id,principal_id,role) VALUES($1,$2,'viewer')")
        .bind(child["id"].as_str().unwrap().parse::<Uuid>().unwrap())
        .bind(id(2))
        .execute(&pg.runtime)
        .await
        .unwrap();
    assert_eq!(
        invoke(&app, &sam, "move_preview", request.clone())
            .await
            .unwrap_err()
            .code,
        "owner_required"
    );
    let moved = confirmed(&app, "move", request).await;
    assert_eq!(moved["version"], 2);
    let transfer = json!({"item_id":id(8),"expected_version":1,"project_id":id(7)});
    let impact = call(&app, &ada, "move_preview", transfer.clone()).await;
    assert_eq!(impact["history_count"], 1);
    assert_eq!(impact["link_count"], 1);
    assert_eq!(impact["grant_count"], 2);
    assert_eq!(impact["transfer"], true);
    let result = confirmed(&app, "move", transfer).await;
    assert_eq!(result["project_id"], json!(id(7)));
    assert_eq!(result["source_project_id"], json!(id(6)));
    let page = call(&app, &sam, "get_page", json!({"page_id":id(9)})).await;
    assert_eq!(page["role"], "viewer");
    assert_eq!(page["live_no"], 1);
    assert_eq!(page["path"][0]["title"], "Team library");
    let mut credential = ada.clone();
    credential.session = false;
    credential.projects = vec![id(6)];
    credential.scopes = vec!["browse".to_owned(), "organize".to_owned()];
    assert!(
        invoke(&app, &credential, "get_page", json!({"page_id":id(9)}))
            .await
            .is_err()
    );
    assert!(
        invoke(
            &app,
            &credential,
            "trash_preview",
            json!({"item_id":id(10),"expected_version":1})
        )
        .await
        .is_err()
    );
}

async fn publish_operation(app: &App, actor: &Actor, op: &str, request: Value) -> Value {
    let package = pages::publishing::prepare(app, actor, op, &request)
        .await
        .unwrap();
    let mut tx = app.pool.begin().await.unwrap();
    let response = pages::publishing::run(app, &mut tx, actor, op, &request, package)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    response
}

async fn assert_hits(app: &App, actor: &Actor, query: &str, count: usize) {
    let hits = call(
        app,
        actor,
        "search_pages",
        json!({"q":query,"include_text":true}),
    )
    .await;
    assert_eq!(
        hits["items"].as_array().unwrap().len(),
        count,
        "{query} {hits}"
    );
}

#[tokio::test]
async fn index_tracks_human_publication_and_excludes_private_proposals() {
    let (pg, app) = setup().await;
    let ada = person(1);
    let sam = person(2);
    let agent = Actor {
        session: false,
        ingress: Some("direct".into()),
        credential_id: id(5),
        scopes: ["browse", "submit", "publish"].map(str::to_owned).to_vec(),
        projects: vec![id(6)],
        ..ada.clone()
    };
    let files = |text: &str| {
        json!([
            {"path":"index.html","text":format!("<main>{text}</main><script>monsoon</script><div hidden>tornado</div>")},
            {"path":"chapter.html","text":"<p>secondvolume</p>"}
        ])
    };
    let created=publish_operation(&app,&agent,"create_page",json!({
        "operation_id":Uuid::new_v4(),"project_id":id(6),"title":"Orbit predictions","files":files("periapsis")
    })).await;
    assert_eq!(created["status"], "published");
    for query in ["monsoon", "tornado"] {
        assert_hits(&app, &ada, query, 0).await;
    }
    for query in ["periapsis", "secondvolume"] {
        assert_hits(&app, &ada, query, 1).await;
        assert_hits(&app, &sam, query, 0).await;
    }

    let propose = |word: &str| {
        json!({"operation_id":Uuid::new_v4(),"page_id":created["page_id"],
        "expected_revision":1,"files":files(word)})
    };
    for (word, action) in [("darkmatter", "reject"), ("apoapsis", "publish")] {
        let draft = publish_operation(&app, &agent, "update_page", propose(word)).await;
        assert_eq!(draft["status"], "pending");
        assert_hits(&app, &ada, "periapsis", 1).await;
        assert_hits(&app, &ada, word, 0).await;
        let preview = publish_operation(
            &app,
            &ada,
            "review",
            json!({"submission_id":draft["submission_id"]}),
        )
        .await;
        publish_operation(
            &app,
            &ada,
            action,
            json!({
                "operation_id":Uuid::new_v4(),"submission_id":draft["submission_id"],
                "preconditions":preview["preconditions"],"note":"Reviewed text"
            }),
        )
        .await;
    }
    assert_hits(&app, &ada, "darkmatter", 0).await;
    assert_hits(&app, &ada, "periapsis", 0).await;
    assert_hits(&app, &ada, "apoapsis", 1).await;

    let private=publish_operation(&app,&agent,"create_page",json!({
        "operation_id":Uuid::new_v4(),"parent_id":id(8),"title":"Celestial Forecast","files":files("neutrino")
    })).await;
    assert_eq!(private["status"], "pending");
    for actor in [&ada, &sam] {
        assert_hits(&app, actor, "neutrino", 0).await;
        assert_hits(&app, actor, "celestial", 0).await;
    }
    call(
        &app,
        &sam,
        "create_folder",
        json!({"parent_id":id(8),"title":"Celestial Forecast"}),
    )
    .await;
    let old_version: i64 = sqlx::query_scalar("SELECT version FROM items WHERE id=$1")
        .bind(serde_json::from_value::<Uuid>(private["page_id"].clone()).unwrap())
        .fetch_one(&pg.runtime)
        .await
        .unwrap();
    call(
        &app,
        &sam,
        "rename_item",
        json!({
            "item_id":private["page_id"],"title":"Forecast 2","expected_version":old_version
        }),
    )
    .await;

    sqlx::raw_sql("UPDATE site SET index_text=false,index_generation=index_generation+1; DELETE FROM page_text")
        .execute(&pg.runtime).await.unwrap();
    library::rebuild(&pg.runtime).await.unwrap();
    assert_hits(&app, &ada, "apoapsis", 0).await;
    sqlx::query("UPDATE site SET index_text=true,index_generation=index_generation+1")
        .execute(&pg.runtime)
        .await
        .unwrap();
    library::rebuild(&pg.runtime).await.unwrap();
    library::rebuild(&pg.runtime).await.unwrap();
    for query in ["periapsis", "neutrino", "darkmatter", "monsoon", "tornado"] {
        assert_hits(&app, &ada, query, 0).await;
    }
    assert_hits(&app, &ada, "apoapsis", 1).await;
    let preview = publish_operation(
        &app,
        &ada,
        "withdraw_preview",
        json!({
           "page_id":created["page_id"],"revision":2
        }),
    )
    .await;
    publish_operation(
        &app,
        &ada,
        "withdraw",
        json!({
           "operation_id":Uuid::new_v4(),"page_id":created["page_id"],"revision":2,
           "reason":"Test index removal","preconditions":preview["preconditions"]
        }),
    )
    .await;
    library::rebuild(&pg.runtime).await.unwrap();
    assert_hits(&app, &ada, "apoapsis", 0).await;
    assert_hits(&app, &ada, "predictions", 0).await;
}

#[tokio::test]
async fn concurrent_opens_do_not_fail_over_recent_history() {
    let (_pg, app) = setup().await;
    let actor = person(2);
    let mut earlier = app.pool.begin().await.unwrap();
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ")
        .execute(&mut *earlier)
        .await
        .unwrap();
    // Keep the first browser request's snapshot open while the second finishes.
    sqlx::query("SELECT 1 FROM recent_items WHERE user_id=$1")
        .bind(actor.user_id)
        .fetch_one(&mut *earlier)
        .await
        .unwrap();
    let open = json!({"page_id": id(9)});
    call(&app, &actor, "get_page", open.clone()).await;
    let result = library::run(&app, &mut earlier, &actor, "get_page", &open)
        .await
        .unwrap();
    assert_eq!(result["id"], json!(id(9)));
    earlier.commit().await.unwrap();
    let recent = call(&app, &actor, "recent", json!({})).await;
    assert_eq!(recent["items"].as_array().unwrap().len(), 1);
}
