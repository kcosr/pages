//! Exercise real runtime grants, PostgreSQL visibility and confirmed mutations.
#[path = "support/postgres.rs"]
mod fixture;

use fixture::Postgres;
use jiff::Timestamp;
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
        oauth: None,
        multi_user: true,
        admin: who == 1,
        scopes: Vec::new(),
        projects: Vec::new(),
        login_at: Timestamp::now().into(),
    }
}

async fn setup() -> (Postgres, App) {
    let pg = Postgres::new().await;
    sqlx::query("UPDATE site SET multi_user=true,index_text=true,allow_api_tokens=true")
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
    assert_eq!(folder["items"][0]["role"], "editor");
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
    assert_eq!(details["role"], "editor");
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
async fn search_cursor_rechecks_group_roles_and_skips_revoked_excerpts() {
    let (pg, app) = setup().await;
    let ada = person(1);
    let sam = person(2);
    for title in ["Asterism 1", "Asterism 2"] {
        call(
            &app,
            &ada,
            "create_folder",
            json!({"parent_id":id(8),"title":title}),
        )
        .await;
    }
    // Two title hits are followed by two content hits. Only the last
    // page is available independently of the group grant on Guides.
    sqlx::query(
        "UPDATE page_text SET body='Group asterism observations',
                 folded='group asterism observations' WHERE page_id=$1",
    )
    .bind(id(9))
    .execute(&pg.runtime)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO page_text(page_id,version_no,body,folded)
                 VALUES($1,1,'Direct asterism notes','direct asterism notes')",
    )
    .bind(id(10))
    .execute(&pg.runtime)
    .await
    .unwrap();
    sqlx::query("INSERT INTO item_grants(item_id,principal_id,role) VALUES($1,$2,'viewer')")
        .bind(id(10))
        .bind(sam.user_id)
        .execute(&pg.runtime)
        .await
        .unwrap();
    let query =
        |cursor: &Value| json!({"q":"asterism","include_text":true,"limit":1,"cursor":cursor});
    let first = call(&app, &sam, "search_pages", query(&Value::Null)).await;
    let row = &first["items"][0];
    assert_eq!(row["title"], "Asterism 1");
    assert_eq!(row["role"], "editor");
    assert!(
        row["allowed_actions"]
            .as_array()
            .unwrap()
            .contains(&json!("move"))
    );
    assert!(first["next_cursor"].is_string());

    sqlx::query("UPDATE item_grants SET role='viewer' WHERE item_id=$1 AND principal_id=$2")
        .bind(id(8))
        .bind(id(3))
        .execute(&pg.runtime)
        .await
        .unwrap();
    let second = call(&app, &sam, "search_pages", query(&first["next_cursor"])).await;
    let row = &second["items"][0];
    assert_eq!(row["title"], "Asterism 2");
    assert_eq!(row["role"], "viewer");
    assert_eq!(row["allowed_actions"], json!(["browse"]));
    assert!(second["next_cursor"].is_string());

    // Reuse exactly the same cursor on either side of a membership change.
    let continuation = query(&second["next_cursor"]);
    let before = call(&app, &sam, "search_pages", continuation.clone()).await;
    assert_eq!(before["items"][0]["id"], json!(id(9)));
    assert_eq!(before["items"][0]["allowed_actions"], json!(["view"]));
    assert!(
        before["items"][0]["excerpt"]
            .as_str()
            .unwrap()
            .contains("Group")
    );
    assert!(before["next_cursor"].is_string());
    sqlx::query("DELETE FROM local_members WHERE group_id=$1 AND user_id=$2")
        .bind(id(3))
        .bind(sam.user_id)
        .execute(&pg.runtime)
        .await
        .unwrap();
    let after = call(&app, &sam, "search_pages", continuation.clone()).await;
    assert_eq!(after["items"].as_array().unwrap().len(), 1);
    assert_eq!(after["items"][0]["id"], json!(id(10)));
    assert!(
        after["items"][0]["excerpt"]
            .as_str()
            .unwrap()
            .contains("Direct")
    );
    assert!(after["next_cursor"].is_null());
    for hidden in ["Group", "Atlas", "Guides", &id(9).to_string()] {
        assert!(!after.to_string().contains(hidden));
    }
    sqlx::query("DELETE FROM item_grants WHERE item_id=$1 AND principal_id=$2")
        .bind(id(10))
        .bind(sam.user_id)
        .execute(&pg.runtime)
        .await
        .unwrap();
    let none = call(&app, &sam, "search_pages", continuation).await;
    assert_eq!(none, json!({"items":[],"next_cursor":null}));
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
    sqlx::query(
        "UPDATE page_text SET body='Tracking rare zirconium in an orbit',
        folded='tracking rare zirconium in an orbit' WHERE page_id=$1",
    )
    .bind(id(9))
    .execute(&pg.runtime)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO page_text(page_id,version_no,body,folded)
        VALUES($1,1,'Secret zirconium','secret zirconium')",
    )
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
    sqlx::query(
        "INSERT INTO page_text_errors(page_id,version_no,generation,attempts,last_attempt_at,retry_at,reason)
         VALUES ($1,1,1,1,now(),now()+interval '1 hour','extraction')",
    )
    .bind(id(9)).execute(&pg.runtime).await.unwrap();
    let first = confirmed(&app, "trash", json!({"item_id":id(9),"expected_version":1})).await;
    let pending: i64 = sqlx::query_scalar("SELECT count(*) FROM page_text_errors")
        .fetch_one(&pg.runtime)
        .await
        .unwrap();
    assert_eq!(pending, 0);
    let second = confirmed(&app, "trash", json!({"item_id":id(8),"expected_version":1})).await;
    assert!(
        invoke(&app, &ada, "get_page", json!({"page_id":id(9)}))
            .await
            .is_err()
    );
    let trash = call(&app, &ada, "trash_list", json!({"project_id":id(6)})).await;
    assert_eq!(trash["items"].as_array().unwrap().len(), 2);
    assert_eq!(trash["items"][0]["count"], 1);
    let mut request = json!({"project_id":id(6),"limit":1});
    for batch in trash["items"].as_array().unwrap() {
        let page = call(&app, &ada, "trash_list", request.clone()).await;
        assert_eq!(page["items"], json!([batch]));
        request["cursor"] = page["next_cursor"].clone();
    }
    assert!(request["cursor"].is_null());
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
    assert_eq!(page["active_version"], 1);
    assert_hits(&app, &ada, "Atlas", 1).await;
    assert_hits(&app, &ada, "common", 0).await;
    library::rebuild(&pg.runtime).await.unwrap();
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
async fn empty_trash_rechecks_five_minute_session_at_preview_and_commit() {
    let (pg, app) = setup().await;
    let ada = person(1);
    let root = json!({"project_id":id(6)});
    confirmed(&app, "trash", json!({"item_id":id(9),"expected_version":1})).await;
    sqlx::query("UPDATE site SET allow_empty_trash=true")
        .execute(&pg.runtime)
        .await
        .unwrap();
    let impact = call(&app, &ada, "empty_preview", root.clone()).await;
    let handle = json!({"project_id":id(6),"confirmation":impact["confirmation"]});
    // A real confirmation remains unexpired when the session ages past five minutes.
    let mut expired = ada.clone();
    expired.login_at = (expired.login_at.to_jiff() - jiff::SignedDuration::from_mins(6)).into();
    sqlx::query("UPDATE credentials SET authenticated_at=$2 WHERE id=$1")
        .bind(ada.credential_id)
        .bind(expired.login_at)
        .execute(&pg.runtime)
        .await
        .unwrap();
    for (op, request) in [("empty_preview", root.clone()), ("empty_trash", handle)] {
        let denied = invoke(&app, &expired, op, request.clone())
            .await
            .unwrap_err();
        assert_eq!(denied.code, "reauthenticate");
        // Even a previously authenticated, stale copy of the Actor cannot
        // bypass PostgreSQL's independent freshness check.
        let denied = invoke(&app, &ada, op, request).await.unwrap_err();
        assert_eq!(denied.code, "forbidden");
    }
    let kept = call(&app, &ada, "trash_list", root).await;
    assert_eq!(kept["items"][0]["id"], json!(id(9)));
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
    assert_eq!(page["active_version"], 1);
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

async fn version_actors(app: &App) -> (Actor, Actor) {
    let mut session = axum::http::HeaderMap::new();
    session.insert("cookie", "__Host-pages=browser".parse().unwrap());
    let mut token = axum::http::HeaderMap::new();
    token.insert("authorization", "Bearer secret".parse().unwrap());
    let owner = pages::auth::authenticate(app, &session, false, "/api/v1")
        .await
        .unwrap();
    let agent = pages::auth::authenticate(app, &token, false, "/api/v1")
        .await
        .unwrap();
    (owner, agent)
}

async fn version_operation(app: &App, actor: &Actor, op: &str, request: Value) -> Value {
    pages::execute(app, actor, op, request)
        .await
        .unwrap_or_else(|e| panic!("{op} failed: {e}"))
}

async fn activate(app: &App, actor: &Actor, page: &Value, version: i64, expected: i64) {
    let receipt=version_operation(app,actor,"activate_version",json!({
        "operation_id": Uuid::new_v4(),"page_id":page,"version_no":version,"expected_activation":expected
    })).await;
    assert_eq!(receipt["status"], "active");
    assert_eq!(receipt["active_version"], version);
    assert_eq!(receipt["activation_no"], expected + 1);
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
async fn index_tracks_activations_and_excludes_saved_and_discarded_versions() {
    let (pg, app) = setup().await;
    let (ada, agent) = version_actors(&app).await;
    let sam = person(2);
    let files = |text: &str| {
        json!([
            {"path":"index.html","text":format!("<main>{text}</main><script>monsoon</script><div hidden>tornado</div>")},
            {"path":"chapter.html","text":"<p>secondvolume</p>"}
        ])
    };
    let first = format!(
        "periapsis {} Visit Sørensen Straße tonight",
        "observation ".repeat(80)
    );
    let input = json!({
        "operation_id":Uuid::new_v4(),"project_id":id(6),"title":"Orbit predictions","files":files(&first)
    });
    let created = version_operation(&app, &agent, "create_page", input).await;
    assert_eq!(created["status"], "saved");
    assert_hits(&app, &ada, "STRASSE", 0).await;
    activate(&app, &ada, &created["page_id"], 1, 0).await;
    let folded = call(
        &app,
        &ada,
        "search_pages",
        json!({"q":"STRASSE","include_text":true}),
    )
    .await;
    let excerpt = folded["items"][0]["excerpt"].as_str().unwrap();
    assert!(excerpt.contains("Straße"), "{excerpt}");
    assert!(excerpt.chars().count() <= 320);
    assert_hits(&app, &sam, "STRASSE", 0).await;
    for query in ["monsoon", "tornado"] {
        assert_hits(&app, &ada, query, 0).await;
    }
    for query in ["periapsis", "secondvolume"] {
        assert_hits(&app, &ada, query, 1).await;
        assert_hits(&app, &sam, query, 0).await;
    }

    let propose = |word: &str| {
        json!({"operation_id":Uuid::new_v4(),"page_id":created["page_id"],
        "expected_active_version":1,"files":files(word)})
    };
    for (word, number) in [("darkmatter", 2), ("apoapsis", 3)] {
        let saved = version_operation(&app, &agent, "create_version", propose(word)).await;
        assert_eq!(saved["status"], "saved");
        assert_eq!(saved["version_no"], number);
        assert_hits(&app, &ada, "periapsis", 1).await;
        assert_hits(&app, &ada, word, 0).await;
        if number == 2 {
            let discarded = version_operation(
                &app,
                &ada,
                "discard_version",
                json!({
                    "operation_id":Uuid::new_v4(),"submission_id":saved["submission_id"]
                }),
            )
            .await;
            assert_eq!(discarded["status"], "discarded");
        } else {
            activate(&app, &ada, &created["page_id"], number, 1).await;
        }
    }
    assert_hits(&app, &ada, "darkmatter", 0).await;
    assert_hits(&app, &ada, "STRASSE", 0).await;
    assert_hits(&app, &ada, "periapsis", 0).await;
    assert_hits(&app, &ada, "apoapsis", 1).await;

    // Reactivation must re-project the selected package even when its number
    // is lower than the preceding version. Discarded bytes stay unsearchable.
    activate(&app, &ada, &created["page_id"], 1, 2).await;
    assert_hits(&app, &ada, "STRASSE", 1).await;
    assert_hits(&app, &ada, "darkmatter", 0).await;
    assert_hits(&app, &ada, "apoapsis", 0).await;
    activate(&app, &ada, &created["page_id"], 3, 3).await;
    assert_hits(&app, &ada, "apoapsis", 1).await;
    let private=version_operation(&app,&agent,"create_page",json!({
        "operation_id":Uuid::new_v4(),"parent_id":id(8),"title":"Celestial Forecast","files":files("neutrino")
    })).await;
    assert_eq!(private["status"], "saved");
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
    let preview = version_operation(
        &app,
        &ada,
        "withdraw_preview",
        json!({
           "page_id":created["page_id"],"version_no":3
        }),
    )
    .await;
    version_operation(
        &app,
        &ada,
        "withdraw",
        json!({
           "operation_id":Uuid::new_v4(),"page_id":created["page_id"],"version_no":3,
           "reason":"Test index removal","preconditions":preview["preconditions"]
        }),
    )
    .await;
    library::rebuild(&pg.runtime).await.unwrap();
    assert_hits(&app, &ada, "apoapsis", 0).await;
    assert_hits(&app, &ada, "predictions", 0).await;
}

#[tokio::test]
async fn recent_cursor_preserves_microseconds_and_breaks_ties_by_id() {
    let (pg, app) = setup().await;
    let ada = person(1);
    sqlx::query(
        "INSERT INTO recent_items(user_id,item_id,opened_at) VALUES
            ($1,$2,'2026-03-14 12:00:00.123456+00'),
            ($1,$3,'2026-03-14 12:00:00.123455+00'),
            ($1,$4,'2026-03-14 12:00:00.123456+00')",
    )
    .bind(ada.user_id)
    .bind(id(8))
    .bind(id(9))
    .bind(id(10))
    .execute(&pg.runtime)
    .await
    .unwrap();
    let mut request = json!({"limit":1});
    for expected in [10, 8, 9] {
        let page = call(&app, &ada, "recent", request.clone()).await;
        assert_eq!(page["items"].as_array().unwrap().len(), 1);
        assert_eq!(page["items"][0]["id"], json!(id(expected)));
        request["cursor"] = page["next_cursor"].clone();
    }
    assert!(request["cursor"].is_null());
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

#[tokio::test]
async fn disabled_grants_do_not_change_an_editors_move_audience() {
    let (pg, app) = setup().await;
    let sam = person(2);
    let folder = call(
        &app,
        &sam,
        "create_folder",
        json!({"parent_id":id(8),"title":"Destination"}),
    )
    .await;
    let child: Uuid = serde_json::from_value(folder["id"].clone()).unwrap();
    sqlx::query("INSERT INTO principals(id,kind,display_name,disabled_at) VALUES($1,'group','Former group',now())")
        .bind(id(18)).execute(&pg.runtime).await.unwrap();
    sqlx::query("INSERT INTO groups(id,source) VALUES($1,'local')")
        .bind(id(18))
        .execute(&pg.runtime)
        .await
        .unwrap();
    sqlx::query("INSERT INTO item_grants(item_id,principal_id,role) VALUES($1,$2,'viewer')")
        .bind(child)
        .bind(id(18))
        .execute(&pg.runtime)
        .await
        .unwrap();
    let mut request = json!({"item_id":id(9),"expected_version":1,"parent_id":child});
    let preview = call(&app, &sam, "move_preview", request.clone()).await;
    assert_eq!(preview["audience_changed"], false);
    request["confirmation"] = preview["confirmation"].clone();
    sqlx::query("UPDATE principals SET disabled_at=NULL WHERE id=$1")
        .bind(id(18))
        .execute(&pg.runtime)
        .await
        .unwrap();
    assert_eq!(
        invoke(&app, &sam, "move", request.clone())
            .await
            .unwrap_err()
            .code,
        "owner_required"
    );
    sqlx::query("UPDATE principals SET disabled_at=now() WHERE id=$1")
        .bind(id(18))
        .execute(&pg.runtime)
        .await
        .unwrap();
    let moved = call(&app, &sam, "move", request).await;
    assert_eq!(moved["parent_id"], folder["id"]);
}

#[tokio::test]
async fn owner_can_trash_and_restore_a_saved_version_without_reserving_a_title() {
    let (pg, app) = setup().await;
    let (ada, agent) = version_actors(&app).await;
    let sam = person(2);
    let draft = version_operation(
        &app,
        &agent,
        "create_page",
        json!({
            "operation_id":Uuid::new_v4(),"parent_id":id(8),"title":"Dawn",
            "files":[{"path":"index.html","text":"Inactive version"}]
        }),
    )
    .await;
    assert_eq!(draft["status"], "saved");
    let target = json!({"submission_id":draft["submission_id"]});
    let item: Uuid = serde_json::from_value(draft["page_id"].clone()).unwrap();
    let version: i64 = sqlx::query_scalar("SELECT version FROM items WHERE id=$1")
        .bind(item)
        .fetch_one(&pg.runtime)
        .await
        .unwrap();
    let request = json!({"item_id":item,"expected_version":version});
    assert_eq!(
        invoke(&app, &sam, "trash_preview", request.clone())
            .await
            .unwrap_err()
            .code,
        "not_found"
    );
    let preview = call(&app, &ada, "trash_preview", request.clone()).await;
    assert_eq!(preview["items"][0]["title"], "Dawn");
    let trashed = confirmed(&app, "trash", request).await;
    let list = call(&app, &ada, "trash_list", json!({})).await;
    assert_eq!(list["items"][0]["id"], draft["page_id"]);
    let folder = call(
        &app,
        &ada,
        "create_folder",
        json!({"parent_id":id(8),"title":"Dawn"}),
    )
    .await;
    confirmed(
        &app,
        "restore_trash",
        json!({"batch_id":trashed["batch_id"],"parent_id":id(8)}),
    )
    .await;
    let result = call(&app, &sam, "search_pages", json!({"q":"Dawn"})).await;
    assert_eq!(result["items"].as_array().unwrap().len(), 1);
    assert_eq!(result["items"][0]["id"], folder["id"]);
    let restored = version_operation(&app, &ada, "version_detail", target).await;
    assert_eq!(restored["status"], "saved");
    assert!(restored["active_version"].is_null());
    let conflict = pages::execute(
        &app,
        &ada,
        "activate_version",
        json!({
            "operation_id":Uuid::new_v4(),"page_id":item,"version_no":1,"expected_activation":0
        }),
    )
    .await
    .unwrap_err();
    assert_eq!(conflict.code, "title_unavailable");
}

#[tokio::test]
async fn withdrawn_heads_allow_browser_history_for_editors_and_owners() {
    let (pg, app) = setup().await;
    let ada = person(1);
    let sam = person(2);
    sqlx::query("INSERT INTO withdrawals(package_id,withdrawn_by,reason) VALUES($1,$2,'Closed')")
        .bind(id(11))
        .bind(ada.user_id)
        .execute(&pg.runtime)
        .await
        .unwrap();
    let address = json!({"page_id":id(9)});
    let metadata = call(&app, &ada, "get_page", address.clone()).await;
    assert_eq!(metadata["active_version"], 1);
    assert_eq!(metadata["live_withdrawn"], true);
    let actions = metadata["allowed_actions"].as_array().unwrap();
    assert!(actions.contains(&json!("history")));
    assert!(actions.contains(&json!("withdraw")));
    assert!(!actions.contains(&json!("view")));
    let machine = Actor {
        session: false,
        projects: vec![id(6)],
        scopes: vec!["browse".into(), "source".into()],
        ..ada
    };
    assert_eq!(
        invoke(&app, &machine, "get_page", address.clone())
            .await
            .unwrap_err()
            .code,
        "not_found"
    );
    sqlx::query("UPDATE item_grants SET role='viewer'")
        .execute(&pg.runtime)
        .await
        .unwrap();
    assert_eq!(
        invoke(&app, &sam, "get_page", address.clone())
            .await
            .unwrap_err()
            .code,
        "not_found"
    );
    sqlx::query("UPDATE item_grants SET role='editor'")
        .execute(&pg.runtime)
        .await
        .unwrap();
    let allowed = call(&app, &sam, "get_page", address).await;
    assert_eq!(allowed["live_withdrawn"], true);
    assert!(allowed["project_id"].is_null());
    assert_hits(&app, &sam, "Atlas", 0).await;
    let recent = call(&app, &sam, "recent", json!({})).await;
    assert_eq!(recent["items"], json!([]));
}

#[tokio::test]
async fn transfer_rechecks_destination_capacity_after_preview() {
    let (pg, app) = setup().await;
    let ada = person(1);
    let transfer = json!({"item_id":id(8),"expected_version":1,"project_id":id(7)});
    let moved = confirmed(&app, "move", transfer).await;
    let mut back = json!({"item_id":id(8),"expected_version":moved["version"],"project_id":id(6)});
    let preview = call(&app, &ada, "move_preview", back.clone()).await;
    // Retain 2 GiB of logical files using one deduplicated 1 MiB blob.
    sqlx::raw_sql("BEGIN;
        INSERT INTO blobs(digest,bytes) SELECT sha256(b),b FROM (SELECT repeat('a',1048576)::bytea b) input;
        INSERT INTO packages(id,page_id,manifest_hash)
            SELECT md5('quota'||n)::uuid,id,sha256(('quota'||n)::bytea)
            FROM generate_series(1,128) n CROSS JOIN items WHERE title='Separate';
        INSERT INTO package_files(package_id,path,media_type,digest)
            SELECT p.id,CASE WHEN n=1 THEN 'index.html' ELSE p.id::text||n||'.html' END,
                'text/html',b.digest FROM packages p CROSS JOIN blobs b CROSS JOIN generate_series(1,16) n
            WHERE NOT p.sealed AND octet_length(b.bytes)=1048576;
        UPDATE packages SET sealed=true WHERE NOT sealed;
        COMMIT;").execute(&pg.runtime).await.unwrap();
    assert_eq!(
        invoke(&app, &ada, "move_preview", back.clone())
            .await
            .unwrap_err()
            .code,
        "project_quota"
    );
    back["confirmation"] = preview["confirmation"].clone();
    assert_eq!(
        invoke(&app, &ada, "move", back).await.unwrap_err().code,
        "project_quota"
    );
    let stayed = call(&app, &ada, "get_page", json!({"page_id":id(9)})).await;
    assert_eq!(stayed["project_id"], json!(id(7)));
}

#[tokio::test]
async fn folder_listing_paginates_folders_before_pages_and_rechecks_access() {
    let (pg, app) = setup().await;
    let ada = person(1);
    let sam = person(2);
    call(
        &app,
        &ada,
        "create_folder",
        json!({"parent_id":id(8),"title":"Alpha"}),
    )
    .await;
    call(
        &app,
        &ada,
        "create_folder",
        json!({"parent_id":id(8),"title":"Beta"}),
    )
    .await;
    let mut cursor = Value::Null;
    let mut seen = Vec::new();
    loop {
        let mut req = json!({"parent_id":id(8),"limit":1});
        if !cursor.is_null() {
            req["cursor"] = cursor;
        }
        let page = call(&app, &sam, "list_items", req).await;
        assert_eq!(page["project"], Value::Null);
        assert_eq!(
            page["path"],
            json!([{"id":id(8),"kind":"folder","title":"Guides"}])
        );
        for row in page["items"].as_array().unwrap() {
            assert_eq!(row["path"], page["path"]);
            assert!(row["project_id"].is_null());
            assert_eq!(row["parent_id"], json!(id(8)));
            seen.push((
                row["kind"].as_str().unwrap().to_owned(),
                row["title"].as_str().unwrap().to_owned(),
            ));
        }
        cursor = page["next_cursor"].clone();
        if cursor.is_null() {
            break;
        }
    }
    assert_eq!(
        seen,
        vec![
            ("folder".into(), "Alpha".into()),
            ("folder".into(), "Beta".into()),
            ("page".into(), "Atlas".into()),
        ]
    );
    // Project root pagination also walks folders before pages.
    let first = call(
        &app,
        &ada,
        "list_items",
        json!({"project_id":id(6),"limit":1}),
    )
    .await;
    assert_eq!(first["items"][0]["title"], "Guides");
    assert!(first["next_cursor"].is_string());
    let second = call(
        &app,
        &ada,
        "list_items",
        json!({"project_id":id(6),"limit":1,"cursor":first["next_cursor"]}),
    )
    .await;
    assert_eq!(second["items"][0]["title"], "Separate");
    assert!(second["next_cursor"].is_null());
    // Revoking Sam's group membership invalidates even a valid cursor on next read.
    let sam_first = call(
        &app,
        &sam,
        "list_items",
        json!({"parent_id":id(8),"limit":1}),
    )
    .await;
    sqlx::query("DELETE FROM local_members WHERE group_id=$1 AND user_id=$2")
        .bind(id(3))
        .bind(sam.user_id)
        .execute(&pg.runtime)
        .await
        .unwrap();
    assert_eq!(
        invoke(
            &app,
            &sam,
            "list_items",
            json!({"parent_id":id(8),"limit":1,"cursor":sam_first["next_cursor"]})
        )
        .await
        .unwrap_err()
        .code,
        "not_found"
    );
}

#[tokio::test]
async fn folder_listing_scopes_withdrawal_check_to_selected_candidates() {
    let (pg, app) = setup().await;
    let sam = person(2);
    // Insert 1,000 withdrawn publications in an unrelated project.
    sqlx::raw_sql(
        "BEGIN;
         INSERT INTO items(id,project_id,parent_id,kind,listed,title,title_key,created_by)
         SELECT md5('wd_page'||n)::uuid,'00000000-0000-0000-0000-000000000007',NULL,'page',true,
                'Withdrawn '||n,'withdrawn '||n,'00000000-0000-0000-0000-000000000001'
         FROM generate_series(1,1000) n;
         INSERT INTO page_heads(page_id)
         SELECT md5('wd_page'||n)::uuid FROM generate_series(1,1000) n;
         INSERT INTO packages(id,page_id,manifest_hash)
         SELECT md5('wd_pkg'||n)::uuid,md5('wd_page'||n)::uuid,sha256(('wd_pkg'||n)::bytea)
         FROM generate_series(1,1000) n;
         INSERT INTO package_files(package_id,path,media_type,digest)
         SELECT md5('wd_pkg'||n)::uuid,'index.html','text/html',sha256('<h1>Common content</h1>'::bytea)
         FROM generate_series(1,1000) n;
         UPDATE packages SET sealed=true WHERE NOT sealed;
         INSERT INTO submissions(id,page_id,package_id,submitted_by,version_no,state)
         SELECT md5('wd_sub'||n)::uuid,md5('wd_page'||n)::uuid,md5('wd_pkg'||n)::uuid,
                '00000000-0000-0000-0000-000000000005',1,'activated'
         FROM generate_series(1,1000) n;
         INSERT INTO publications(page_id,version_no,submission_id)
         SELECT md5('wd_page'||n)::uuid,1,md5('wd_sub'||n)::uuid FROM generate_series(1,1000) n;
         INSERT INTO activations(page_id,activation_no,version_no,activated_by)
         SELECT md5('wd_page'||n)::uuid,1,1,'00000000-0000-0000-0000-000000000004'
         FROM generate_series(1,1000) n;
         UPDATE page_heads SET active_version=1,activation_no=1 WHERE active_version IS NULL;
         INSERT INTO withdrawals(package_id,withdrawn_by,reason)
         SELECT md5('wd_pkg'||n)::uuid,'00000000-0000-0000-0000-000000000001','cleanup'
         FROM generate_series(1,1000) n;
         COMMIT;",
    )
    .execute(&pg.runtime)
    .await
    .unwrap();
    sqlx::raw_sql("ANALYZE").execute(&pg.owner).await.unwrap();
    let sql = format!(
        "EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON) {}",
        include_str!("../src/library/children.sql")
            .replace("/* parent predicate */", "i.parent_id = $4")
            .replace("/* cursor predicate */", "")
    );
    let plan: Value = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .bind(sam.user_id)
        .bind(Option::<Vec<Uuid>>::None)
        .bind(Option::<Uuid>::None)
        .bind(Some(id(8)))
        .bind(51_i64)
        .fetch_one(&pg.runtime)
        .await
        .unwrap();
    fn check_withdrawals(node: &Value, found: &mut bool) {
        if node["Relation Name"].as_str() == Some("withdrawals") {
            *found = true;
            assert_ne!(
                node["Node Type"].as_str(),
                Some("Seq Scan"),
                "children.sql must not scan all withdrawals: {node}"
            );
            let loops = node["Actual Loops"].as_u64().unwrap_or(0);
            let rows = node["Actual Rows"].as_u64().unwrap_or(0);
            assert!(
                loops <= 2 && rows * loops <= 2,
                "withdrawal lookup must scale with candidate page size: {node}"
            );
        }
        if let Some(children) = node["Plans"].as_array() {
            for child in children {
                check_withdrawals(child, found);
            }
        }
    }
    let mut found = false;
    check_withdrawals(&plan[0]["Plan"], &mut found);
    assert!(found, "expected a scoped withdrawals lookup in plan");
    // Visible page Atlas is still listed; withdrawing Atlas hides it immediately.
    let listed = call(&app, &sam, "list_items", json!({"parent_id":id(8)})).await;
    assert_eq!(listed["items"].as_array().unwrap().len(), 1);
    assert_eq!(listed["items"][0]["id"], json!(id(9)));
    sqlx::query("INSERT INTO withdrawals(package_id,withdrawn_by,reason) VALUES($1,$2,'test')")
        .bind(id(11))
        .bind(id(1))
        .execute(&pg.runtime)
        .await
        .unwrap();
    let hidden = call(&app, &sam, "list_items", json!({"parent_id":id(8)})).await;
    assert_eq!(hidden["items"], json!([]));
}

#[tokio::test]
async fn prefix_search_paginates_duplicate_exact_matches_and_excludes_withdrawn() {
    let (pg, app) = setup().await;
    let ada = person(1);
    let sam = person(2);
    let f1 = call(
        &app,
        &ada,
        "create_folder",
        json!({"parent_id":id(8),"title":"One"}),
    )
    .await;
    let f2 = call(
        &app,
        &ada,
        "create_folder",
        json!({"parent_id":id(8),"title":"Two"}),
    )
    .await;
    let e1 = call(
        &app,
        &ada,
        "create_folder",
        json!({"parent_id":f1["id"],"title":"Re"}),
    )
    .await;
    let e2 = call(
        &app,
        &ada,
        "create_folder",
        json!({"parent_id":f2["id"],"title":"RE"}),
    )
    .await;
    let p1 = call(
        &app,
        &ada,
        "create_folder",
        json!({"parent_id":id(8),"title":"Read"}),
    )
    .await;
    // Also create hidden siblings outside Guides that sort BEFORE ("Re" with a
    // deterministic low UUID), BETWEEN ("Re 0") and AFTER ("Remote Secret")
    // visible results to verify authorization runs before LIMIT and cannot
    // prematurely exhaust pagination.
    let hidden_re = Uuid::from_u128(99);
    sqlx::query(
        "INSERT INTO items(id,project_id,parent_id,kind,title,title_key,created_by,listed)
         VALUES($1,$2,NULL,'folder','Re','re',$3,true)",
    )
    .bind(hidden_re)
    .bind(id(6))
    .bind(id(1))
    .execute(&pg.runtime)
    .await
    .unwrap();
    for title in ["Re 0", "Remote Secret"] {
        call(
            &app,
            &ada,
            "create_folder",
            json!({"project_id":id(6),"title":title}),
        )
        .await;
    }
    // Paginate one result at a time across both exact matches ("re") and the prefix match ("read").
    let mut cursor = Value::Null;
    let mut seen = Vec::new();
    loop {
        let mut req = json!({"q":"re","limit":1});
        if !cursor.is_null() {
            req["cursor"] = cursor;
        }
        let res = call(&app, &sam, "search_pages", req).await;
        for row in res["items"].as_array().unwrap() {
            seen.push((
                row["id"].as_str().unwrap().to_owned(),
                row["match_reason"].as_str().unwrap().to_owned(),
            ));
        }
        cursor = res["next_cursor"].clone();
        if cursor.is_null() {
            break;
        }
    }
    let mut exact_ids = [
        e1["id"].as_str().unwrap().to_owned(),
        e2["id"].as_str().unwrap().to_owned(),
    ];
    exact_ids.sort();
    assert!(hidden_re.to_string() < exact_ids[0]);
    assert_eq!(
        seen,
        vec![
            (exact_ids[0].clone(), "exact".into()),
            (exact_ids[1].clone(), "exact".into()),
            (p1["id"].as_str().unwrap().to_owned(), "prefix".into()),
        ]
    );
    // Folder scope restricts prefix search to descendants of f1 only.
    let scoped = call(
        &app,
        &sam,
        "search_pages",
        json!({"q":"re","scope":"folder","folder_id":f1["id"]}),
    )
    .await;
    assert_eq!(scoped["items"].as_array().unwrap().len(), 1);
    assert_eq!(scoped["items"][0]["id"], e1["id"]);
    // Withdrawing Atlas hides it from short prefix search ("at").
    let before = call(&app, &sam, "search_pages", json!({"q":"at"})).await;
    assert_eq!(before["items"].as_array().unwrap().len(), 1);
    sqlx::query("INSERT INTO withdrawals(package_id,withdrawn_by,reason) VALUES($1,$2,'test')")
        .bind(id(11))
        .bind(id(1))
        .execute(&pg.runtime)
        .await
        .unwrap();
    let after = call(&app, &sam, "search_pages", json!({"q":"at"})).await;
    assert_eq!(after["items"], json!([]));
}

#[tokio::test]
async fn prefix_search_matches_across_sparse_and_broad_folder_threshold() {
    let (pg, app) = setup().await;
    let ada = person(1);
    let sam = person(2);
    // Remove Sam's seeded item grant (via Astronomy group) on Guides so the folder
    // count in down_folders is controlled exactly at 64 (sparse) and then 65 (broad).
    sqlx::query("DELETE FROM item_grants WHERE principal_id IN ($1, $2)")
        .bind(id(2))
        .bind(id(3))
        .execute(&pg.runtime)
        .await
        .unwrap();

    // Unrelated rank-0 project with many matching prefix titles that Sam cannot see.
    let noise_project = Uuid::new_v4();
    sqlx::query("INSERT INTO projects(id,name,owner_id,shared) VALUES($1,'Noise',$2,true)")
        .bind(noise_project)
        .bind(id(1))
        .execute(&pg.runtime)
        .await
        .unwrap();
    for i in 0..25 {
        sqlx::query(
            "INSERT INTO items(id,project_id,parent_id,kind,title,title_key,created_by,listed)
             VALUES($1,$2,NULL,'folder',$3,$4,$5,true)",
        )
        .bind(Uuid::new_v4())
        .bind(noise_project)
        .bind(format!("Re noise {i:02}"))
        .bind(format!("re noise {i:02}"))
        .bind(id(1))
        .execute(&pg.runtime)
        .await
        .unwrap();
    }

    // Create 64 root folders in Ada's project (id(6)) plus a nested child folder
    // under f0 (overlapping direct grant). Granting f0..f62 (63 roots) + child = 64
    // folders in down_folders; adding f63 crosses to 65 folders (broad strategy).
    let mut roots = Vec::with_capacity(64);
    for i in 0..64 {
        let title = match i {
            0 => "Re alpha".to_owned(),
            1 => "Re".to_owned(),
            2 => "Re gamma".to_owned(),
            63 => "Zeta boundary".to_owned(),
            _ => format!("Folder {i:02}"),
        };
        let folder = call(
            &app,
            &ada,
            "create_folder",
            json!({"project_id":id(6),"title":title}),
        )
        .await;
        roots.push(Uuid::parse_str(folder["id"].as_str().unwrap()).unwrap());
    }
    let nested = call(
        &app,
        &ada,
        "create_folder",
        json!({"parent_id":roots[0],"title":"Re beta"}),
    )
    .await;
    let nested_id = Uuid::parse_str(nested["id"].as_str().unwrap()).unwrap();
    // Ungranted sibling in the same project must stay invisible in both strategies.
    call(
        &app,
        &ada,
        "create_folder",
        json!({"project_id":id(6),"title":"Re secret"}),
    )
    .await;

    let grant = |item_id: Uuid| {
        let pool = pg.runtime.clone();
        async move {
            sqlx::query(
                "INSERT INTO item_grants(item_id,principal_id,role)
                 VALUES($1,$2,'viewer')",
            )
            .bind(item_id)
            .bind(id(2))
            .execute(&pool)
            .await
            .unwrap();
        }
    };
    for &folder_id in &roots[..63] {
        grant(folder_id).await;
    }
    // Overlapping direct grant on a child inside already-granted f0.
    grant(nested_id).await;

    let paginate = |base: Value| {
        let app = app.clone();
        let sam = sam.clone();
        async move {
            let mut cursor = Value::Null;
            let mut out = Vec::new();
            loop {
                let mut req = base.clone();
                if !cursor.is_null() {
                    req["cursor"] = cursor;
                }
                let res = call(&app, &sam, "search_pages", req).await;
                for row in res["items"].as_array().unwrap() {
                    out.push((
                        row["id"].as_str().unwrap().to_owned(),
                        row["title"].as_str().unwrap().to_owned(),
                        row["match_reason"].as_str().unwrap().to_owned(),
                    ));
                }
                cursor = res["next_cursor"].clone();
                if cursor.is_null() {
                    break;
                }
            }
            out
        }
    };

    let sparse_all = paginate(json!({"q":"re","limit":2})).await;
    let sparse_scoped =
        paginate(json!({"q":"re","scope":"folder","folder_id":roots[0],"limit":1})).await;
    assert_eq!(
        sparse_all,
        vec![
            (roots[1].to_string(), "Re".into(), "exact".into()),
            (roots[0].to_string(), "Re alpha".into(), "prefix".into()),
            (nested_id.to_string(), "Re beta".into(), "prefix".into()),
            (roots[2].to_string(), "Re gamma".into(), "prefix".into()),
        ]
    );
    assert_eq!(
        sparse_scoped,
        vec![(nested_id.to_string(), "Re beta".into(), "prefix".into())]
    );

    // Grant the 65th folder ("Zeta boundary") to cross the 64 -> 65 threshold into broad_item_hits.
    grant(roots[63]).await;
    let broad_all = paginate(json!({"q":"re","limit":2})).await;
    let broad_scoped =
        paginate(json!({"q":"re","scope":"folder","folder_id":roots[0],"limit":1})).await;
    assert_eq!(broad_all, sparse_all);
    assert_eq!(broad_scoped, sparse_scoped);
}
