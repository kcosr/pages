#[path = "support/postgres.rs"]
mod fixture;
use axum::http::{HeaderMap, header};
use pages::{Actor, App, auth, digest, execute as call, parse, publishing};
use serde_json::{Value, json};
use uuid::Uuid;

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
    auth::authenticate(app, &headers, false, false)
        .await
        .unwrap()
}
fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}
async fn setup() -> (fixture::Postgres, App, Actor, Actor) {
    let pg = fixture::Postgres::new().await;
    sqlx::query("UPDATE site SET multi_user=true,index_text=true")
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

#[tokio::test]
async fn review_workflow_and_locked_race() {
    let (pg, app, owner, agent) = setup().await;
    let page = call(&app, &agent, "create_page", create("Webb"))
        .await
        .unwrap();
    assert_eq!(page["status"], "published");
    assert_eq!(page["published_revision"], 1);
    assert_eq!(page["warnings"].as_array().unwrap().len(), 1);
    let first = call(
        &app,
        &agent,
        "update_page",
        update(&page, Some(1), "<h1>Next</h1>"),
    )
    .await
    .unwrap();
    let second = call(
        &app,
        &agent,
        "update_page",
        update(&page, Some(1), "<h1>Other</h1>"),
    )
    .await
    .unwrap();
    assert_eq!(first["status"], "pending");
    assert_eq!(first["review_reason"], "policy");
    assert_eq!(first["live_revision"], 1);
    let list = call(&app, &owner, "drafts", json!({"limit":1}))
        .await
        .unwrap();
    assert_eq!(list["items"].as_array().unwrap().len(), 1);
    let other = call(
        &app,
        &owner,
        "drafts",
        json!({"limit":1,"cursor":list["next_cursor"]}),
    )
    .await
    .unwrap();
    assert_ne!(list["items"], other["items"]);
    let old = review(&app, &owner, &first).await;
    assert_eq!(old["files"][1]["change"], "changed");
    assert_eq!(old["files"][1]["new_text"], "<h1>Next</h1>");
    assert_eq!(old["can_publish"], true);
    assert!(call(&app, &agent, "publish", decision(&old)).await.is_err());
    let page_id: Uuid = parse(&page["page_id"]).unwrap();
    let body = sqlx::query_scalar::<_, String>("SELECT body FROM page_text WHERE page_id=$1")
        .bind(page_id)
        .fetch_one(&pg.runtime)
        .await
        .unwrap();
    assert_eq!(body, "Initial");
    sqlx::query("UPDATE site SET policy_version=policy_version+1")
        .execute(&pg.owner)
        .await
        .unwrap();
    assert_eq!(
        call(&app, &owner, "publish", decision(&old))
            .await
            .unwrap_err()
            .code,
        "review_stale"
    );
    let a = decision(&review(&app, &owner, &first).await);
    let b = decision(&review(&app, &owner, &second).await);
    let (r1, r2) = tokio::join!(
        call(&app, &owner, "publish", a),
        call(&app, &owner, "publish", b)
    );
    assert!(r1.is_ok() ^ r2.is_ok(), "{r1:?} | {r2:?}");
    let (winner, loser) = if r1.is_ok() {
        (&first, &second)
    } else {
        (&second, &first)
    };
    let get = |d: &Value| json!({"submission_id":d["submission_id"]});
    assert_eq!(
        call(&app, &agent, "get_submission", get(loser))
            .await
            .unwrap()["status"],
        "superseded"
    );
    assert_eq!(
        call(&app, &agent, "get_submission", get(winner))
            .await
            .unwrap()["published_revision"],
        2
    );
    let history = call(&app, &agent, "list_revisions", json!({"page_id":page_id}))
        .await
        .unwrap();
    assert_eq!(history["items"].as_array().unwrap().len(), 2);
    let original = call(
        &app,
        &agent,
        "read_page_files",
        json!({"page_id":page_id,"revision":1}),
    )
    .await
    .unwrap();
    assert_eq!(original["manifest_hash"], page["manifest_hash"]);
    let bytes = call(
        &app,
        &agent,
        "read_page_files",
        json!({"page_id":page_id,"revision":1,"path":"index.html","limit":3}),
    )
    .await
    .unwrap();
    assert_eq!(bytes["next_offset"], 3);
    assert_eq!(bytes["data_base64"], "PGgx");
    let stale = call(&app, &agent, "update_page", update(&page, Some(1), "late"))
        .await
        .unwrap_err();
    assert_eq!(stale.code, "revision_conflict");
}

#[test]
fn canonical_paths_manifest_and_encoding() {
    for bad in [
        "/index.html",
        "x//y.css",
        "../a.js",
        "d/./index.html",
        "C:/report.html",
        "bad\\x.js",
        "bad%252fscript.js",
        "bad%2fscript.js",
        "bad?story.html",
        "x#report.html",
        "a\tb.css",
        "hidden/.ignore.txt",
        "x/.env",
        "credentials.json",
        "client_secret_test.json",
        "secrets.json",
        "id_rsa",
    ] {
        assert!(publishing::validate_path(bad).is_err(), "accepted {bad:?}");
    }
    assert_eq!(
        publishing::validate_path("A/e\u{301}.html").unwrap(),
        "A/é.html"
    );
    assert!(publishing::media_type("server.exe").is_err());
    let entry = |path: &str| json!({"path":path,"size":5,"sha256":hex::encode(digest(b"Hello"))});
    let good = entry("index.html");
    assert_eq!(
        publishing::manifest_hash(&json!([good])).unwrap(),
        "0186f8ec29e88c9555e75369582250951ca28a2aef312d8c551242e581f9ea38"
    );
    for bad in [
        json!([entry("no-index.html")]),
        json!([good, good]),
        json!([good, entry("a.js")]),
        json!([good, entry("index.html/x.png")]),
        json!([good, entry("é.js"), entry("e\u{301}.js")]),
        json!([good,{"path":"x.css","size":1,"sha256":"zz"}]),
        json!([good,{"path":"xx.png","size":publishing::FILE_LIMIT+1,"sha256":good["sha256"]}]),
    ] {
        assert!(publishing::manifest_hash(&bad).is_err(), "accepted {bad:?}");
    }
}

#[tokio::test]
async fn staged_uploads_are_checked_bound_and_consumed_once() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let (_pg, app, owner, agent) = setup().await;
    let mut data = b"<h1>Large report</h1>".to_vec();
    data.resize(publishing::CHUNK_SIZE + 37, b'z');
    let metadata =
        json!([{"path":"index.html","size":data.len(),"sha256":hex::encode(digest(&data))}]);
    let begin = || json!({"operation_id":Uuid::new_v4(),"project_id":id(6),"manifest":metadata});
    let upload = call(&app, &agent, "start_upload", begin()).await.unwrap();
    assert_eq!(upload["chunk_size"], publishing::CHUNK_SIZE);
    let get = json!({"upload_id":upload["upload_id"]});
    assert_eq!(
        call(&app, &owner, "get_upload", get.clone())
            .await
            .unwrap_err()
            .status,
        404
    );
    let parts: Vec<&[u8]> = data.chunks(publishing::CHUNK_SIZE).collect();
    let chunk = |index: usize, part: &[u8]| json!({"upload_id":upload["upload_id"],"index":index,"data_base64":STANDARD.encode(part)});
    let seal = || json!({"operation_id":Uuid::new_v4(),"upload_id":upload["upload_id"]});
    for _ in 0..2 {
        let sent = call(&app, &agent, "put_upload_chunk", chunk(1, parts[1]))
            .await
            .unwrap();
        assert_eq!(sent["received_chunks"], json!([1]));
    }
    assert_eq!(
        call(&app, &agent, "seal_upload", seal())
            .await
            .unwrap_err()
            .code,
        "upload_incomplete"
    );
    assert_eq!(
        call(&app, &agent, "put_upload_chunk", chunk(1, &[0; 37]))
            .await
            .unwrap_err()
            .code,
        "chunk_conflict"
    );
    assert!(
        call(&app, &agent, "put_upload_chunk", chunk(2, &[0; 37]))
            .await
            .is_err()
    );
    call(&app, &agent, "put_upload_chunk", chunk(0, parts[0]))
        .await
        .unwrap();
    let done = call(&app, &agent, "seal_upload", seal()).await.unwrap();
    assert_eq!(
        done["manifest_hash"],
        publishing::manifest_hash(&metadata).unwrap()
    );
    assert_eq!(done["sealed"], true);
    assert_eq!(
        call(&app, &agent, "put_upload_chunk", chunk(1, &[0; 37]))
            .await
            .unwrap_err()
            .code,
        "chunk_conflict"
    );
    let mut page = json!({"operation_id":Uuid::new_v4(),"project_id":id(6),"title":"Large","upload_id":upload["upload_id"]});
    let published = call(&app, &agent, "create_page", page.clone())
        .await
        .unwrap();
    assert_eq!(published["manifest_hash"], done["manifest_hash"]);
    page["operation_id"] = json!(Uuid::new_v4());
    assert_eq!(
        call(&app, &agent, "create_page", page)
            .await
            .unwrap_err()
            .code,
        "upload_consumed"
    );
    let mut update = begin();
    update["target_page_id"] = published["page_id"].clone();
    let second = call(&app, &agent, "start_upload", update).await.unwrap();
    let upload_id = parse(&second["upload_id"]).unwrap();
    for _ in 0..2 {
        let received = publishing::upload_stream(
            &app,
            &agent,
            upload_id,
            axum::body::Body::from(data.clone()),
        )
        .await
        .unwrap();
        assert_eq!(received["received_chunks"], json!([0, 1]));
    }
    call(
        &app,
        &agent,
        "seal_upload",
        json!({"operation_id":Uuid::new_v4(),"upload_id":upload_id}),
    )
    .await
    .unwrap();
    let replace = json!({"operation_id":Uuid::new_v4(),"page_id":id(9),"expected_revision":1,"upload_id":upload_id});
    assert!(call(&app, &agent, "update_page", replace).await.is_err());
    let replace = json!({"operation_id":Uuid::new_v4(),"page_id":published["page_id"],"expected_revision":1,"upload_id":upload_id});
    assert_eq!(
        call(&app, &agent, "update_page", replace).await.unwrap()["status"],
        "pending"
    );
    // Wrong bytes cannot be sealed even with valid length and entry point.
    let invalid = call(&app, &agent, "start_upload", begin()).await.unwrap();
    let bad_id = parse(&invalid["upload_id"]).unwrap();
    data[0] = b'F';
    publishing::upload_stream(&app, &agent, bad_id, axum::body::Body::from(data.clone()))
        .await
        .unwrap();
    assert_eq!(
        call(
            &app,
            &agent,
            "seal_upload",
            json!({"operation_id":Uuid::new_v4(),"upload_id":bad_id})
        )
        .await
        .unwrap_err()
        .status,
        400
    );
    sqlx::query("UPDATE uploads SET expires_at=clock_timestamp()-interval '1 minute' WHERE id=$1")
        .bind(bad_id)
        .execute(&app.pool)
        .await
        .unwrap();
    assert_eq!(
        call(&app, &agent, "get_upload", json!({"upload_id":bad_id}))
            .await
            .unwrap_err()
            .code,
        "upload_expired"
    );
}

#[tokio::test]
async fn private_editor_save_replacement_submission_and_discard() {
    let (pg, app, owner, agent) = setup().await;
    let work = call(&app, &owner, "editor_save", create("Draft only"))
        .await
        .unwrap();
    assert_eq!(work["status"], "working");
    assert!(work["viewer_url"].is_null());
    assert!(work["review_url"].is_null());
    let get = |d: &Value| json!({"submission_id":d["submission_id"]});
    let open = call(&app, &owner, "editor_get", get(&work)).await.unwrap();
    assert_eq!(open["files"].as_array().unwrap().len(), 2);
    assert_eq!(
        call(&app, &owner, "editor_files", get(&work))
            .await
            .unwrap()["files"],
        open["files"]
    );
    for op in [
        "editor_get",
        "get_submission",
        "review",
        "editor_files",
        "submission_files",
    ] {
        assert!(call(&app, &agent, op, get(&work)).await.is_err(), "{op}");
    }
    assert!(call(&app, &owner, "review", get(&work)).await.is_err());
    assert!(
        call(&app, &agent, "update_page", update(&work, None, "bypass"))
            .await
            .is_err()
    );
    let mut replacement = update(&work, None, "Working copy v2");
    replacement["replaces_submission_id"] = work["submission_id"].clone();
    let newer = call(&app, &owner, "editor_save", replacement.clone())
        .await
        .unwrap();
    replacement["operation_id"] = json!(Uuid::new_v4());
    assert_eq!(
        call(&app, &owner, "editor_save", replacement)
            .await
            .unwrap_err()
            .code,
        "review_stale"
    );
    assert!(call(&app, &owner, "editor_get", get(&work)).await.is_err());
    let list = call(&app, &owner, "drafts", json!({"status":"working"}))
        .await
        .unwrap();
    assert_eq!(list["items"].as_array().unwrap().len(), 1);
    let mut submit = json!({"operation_id":Uuid::new_v4(),"submission_id":newer["submission_id"],"manifest_hash":work["manifest_hash"]});
    assert_eq!(
        call(&app, &owner, "editor_submit", submit.clone())
            .await
            .unwrap_err()
            .code,
        "review_stale"
    );
    submit["manifest_hash"] = newer["manifest_hash"].clone();
    assert!(
        call(&app, &agent, "editor_submit", submit.clone())
            .await
            .is_err()
    );
    let pending = call(&app, &owner, "editor_submit", submit).await.unwrap();
    assert_eq!(pending["status"], "pending");
    let other = call(
        &app,
        &owner,
        "editor_save",
        update(&pending, None, "do not publish"),
    )
    .await
    .unwrap();
    let discard = json!({"operation_id":Uuid::new_v4(),"submission_id":other["submission_id"]});
    call(&app, &owner, "editor_discard", discard).await.unwrap();
    let next = call(
        &app,
        &owner,
        "editor_save",
        update(&pending, None, "publish this"),
    )
    .await
    .unwrap();
    let changed = call(
        &app,
        &owner,
        "editor_submit",
        json!({"operation_id":Uuid::new_v4(),"submission_id":next["submission_id"],
           "manifest_hash":next["manifest_hash"],"supersedes_pending_id":pending["submission_id"]}),
    )
    .await
    .unwrap();
    assert_eq!(
        call(&app, &owner, "get_submission", get(&pending))
            .await
            .unwrap()["status"],
        "superseded"
    );
    let accepted = call(
        &app,
        &owner,
        "publish",
        decision(&review(&app, &owner, &changed).await),
    )
    .await
    .unwrap();
    assert_eq!(accepted["published_revision"], 1);
    let body: String = sqlx::query_scalar("SELECT body FROM page_text WHERE page_id=$1")
        .bind(parse::<Uuid>(&work["page_id"]).unwrap())
        .fetch_one(&pg.runtime)
        .await
        .unwrap();
    assert_eq!(body, "publish this");
    let closed = call(&app, &owner, "drafts", json!({"status":"closed"}))
        .await
        .unwrap();
    assert_eq!(closed["items"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn withdrawals_cover_restore_aliases_and_block_republication() {
    let (pg, app, owner, agent) = setup().await;
    let page = call(&app, &agent, "create_page", create("Withdrawn example"))
        .await
        .unwrap();
    let page_id: Uuid = parse(&page["page_id"]).unwrap();
    sqlx::query("UPDATE site SET review_updates=false")
        .execute(&pg.owner)
        .await
        .unwrap();
    let safe = call(&app, &agent, "update_page", update(&page, Some(1), "other"))
        .await
        .unwrap();
    assert_eq!(safe["published_revision"], 2);
    let restore = |base: i64| json!({"operation_id":Uuid::new_v4(),"page_id":page_id,"expected_revision":base,"revision":1});
    let old = call(&app, &agent, "restore_revision", restore(2))
        .await
        .unwrap();
    assert_eq!(old["published_revision"], 3);
    for rev in [Some(1i64), Some(2), Some(3), None] {
        sqlx::query(
            "INSERT INTO share_links(page_id,secret_hash,restricted,snapshot_no,created_by)
          VALUES($1,$2,false,$3,$4)",
        )
        .bind(page_id)
        .bind(digest(Uuid::new_v4().as_bytes()))
        .bind(rev)
        .bind(owner.user_id)
        .execute(&pg.runtime)
        .await
        .unwrap();
    }
    let preview = call(
        &app,
        &owner,
        "withdraw_preview",
        json!({"page_id":page_id,"revision":1}),
    )
    .await
    .unwrap();
    assert_eq!(preview["revisions"], json!([1, 3]));
    assert_eq!(preview["link_count"], 3);
    let mut withdraw = json!({"operation_id":Uuid::new_v4(),"page_id":page_id,"revision":1,"reason":"remove unwanted data","preconditions":preview["preconditions"]});
    assert!(
        call(&app, &agent, "withdraw", withdraw.clone())
            .await
            .is_err()
    );
    sqlx::query("UPDATE items SET version=version+1 WHERE id=$1")
        .bind(page_id)
        .execute(&pg.runtime)
        .await
        .unwrap();
    assert_eq!(
        call(&app, &owner, "withdraw", withdraw.clone())
            .await
            .unwrap_err()
            .code,
        "preview_stale"
    );
    let refreshed = call(
        &app,
        &owner,
        "withdraw_preview",
        json!({"page_id":page_id,"revision":1}),
    )
    .await
    .unwrap();
    withdraw["preconditions"] = refreshed["preconditions"].clone();
    assert_eq!(
        call(&app, &owner, "withdraw", withdraw).await.unwrap()["affects_live"],
        true
    );
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM page_text WHERE page_id=$1")
        .bind(page_id)
        .fetch_one(&pg.runtime)
        .await
        .unwrap();
    assert_eq!(count, 0);
    let links: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM share_links WHERE page_id=$1 AND revoked_at IS NULL",
    )
    .bind(page_id)
    .fetch_one(&pg.runtime)
    .await
    .unwrap();
    assert_eq!(links, 1);
    for revision in 1..=3 {
        let read = call(
            &app,
            &agent,
            "read_page_files",
            json!({"page_id":page_id,"revision":revision}),
        )
        .await;
        assert_eq!(read.is_ok(), revision == 2);
    }
    assert_eq!(
        call(&app, &agent, "restore_revision", restore(3))
            .await
            .unwrap_err()
            .code,
        "package_withdrawn"
    );
    assert_eq!(
        call(
            &app,
            &agent,
            "update_page",
            update(&page, Some(3), "<h1>Initial</h1><script>ignore()</script>")
        )
        .await
        .unwrap_err()
        .code,
        "package_withdrawn"
    );
    let proposal = call(
        &app,
        &agent,
        "update_page",
        update(&page, Some(3), "<h2>Safe</h2>"),
    )
    .await
    .unwrap();
    assert_eq!(proposal["status"], "pending");
    assert!(proposal["viewer_url"].is_null());
    let reviewed = review(&app, &owner, &proposal).await;
    assert!(
        reviewed["files"]
            .as_array()
            .unwrap()
            .iter()
            .all(|f| f["old_text"].is_null())
    );
    let result = call(&app, &owner, "publish", decision(&reviewed))
        .await
        .unwrap();
    assert_eq!(result["published_revision"], 4);
    sqlx::query("DELETE FROM page_text")
        .execute(&pg.runtime)
        .await
        .unwrap();
    assert!(publishing::backfill(&pg.runtime, 10).await.unwrap() > 0);
    assert_eq!(publishing::backfill(&pg.runtime, 10).await.unwrap(), 0);
    let body: String = sqlx::query_scalar("SELECT body FROM page_text WHERE page_id=$1")
        .bind(page_id)
        .fetch_one(&pg.runtime)
        .await
        .unwrap();
    assert_eq!(body, "Safe");
}

#[tokio::test]
async fn policy_matrix_and_role_intersection() {
    let (pg, app, owner, agent) = setup().await;
    for (new, updates) in [(false, false), (false, true), (true, false), (true, true)] {
        sqlx::query(
            "UPDATE site SET review_new=$1,review_updates=$2,policy_version=policy_version+1",
        )
        .bind(new)
        .bind(updates)
        .execute(&pg.runtime)
        .await
        .unwrap();
        let page = call(
            &app,
            &agent,
            "create_page",
            create(&format!("new {new} update {updates}")),
        )
        .await
        .unwrap();
        assert_eq!(page["status"], if new { "pending" } else { "published" });
        if new {
            assert!(page["viewer_url"].is_null());
            let first = call(
                &app,
                &agent,
                "update_page",
                update(&page, None, "other first"),
            )
            .await
            .unwrap();
            assert_eq!(first["review_reason"], "first_pending");
            assert_eq!(first["status"], "pending");
            call(
                &app,
                &owner,
                "publish",
                decision(&review(&app, &owner, &page).await),
            )
            .await
            .unwrap();
        }
        let next = call(
            &app,
            &agent,
            "update_page",
            update(&page, Some(1), "updated package"),
        )
        .await
        .unwrap();
        assert_eq!(
            next["status"],
            if updates { "pending" } else { "published" }
        );
        assert_eq!(next["live_revision"], if updates { 1 } else { 2 });
    }
    sqlx::query(
        "UPDATE site SET review_new=false,review_updates=false,policy_version=policy_version+1",
    )
    .execute(&pg.runtime)
    .await
    .unwrap();
    let mut requested = create("Opt in");
    requested["draft_only"] = json!(true);
    assert_eq!(
        call(&app, &agent, "create_page", requested).await.unwrap()["review_reason"],
        "requested"
    );
    let mut under_folder = create("Shared folder");
    under_folder["parent_id"] = json!(id(8));
    let proposal = call(&app, &agent, "create_page", under_folder.clone())
        .await
        .unwrap();
    assert_eq!(proposal["review_reason"], "scope");
    let mut shared_agent = agent.clone();
    shared_agent.scopes.push("publish_shared".to_string());
    sqlx::query("UPDATE credentials SET scopes=$1 WHERE id=$2")
        .bind(&shared_agent.scopes)
        .bind(agent.credential_id)
        .execute(&pg.owner)
        .await
        .unwrap();
    let shared_agent = signed(&app, Some("secret")).await;
    under_folder["operation_id"] = json!(Uuid::new_v4());
    let published = call(&app, &shared_agent, "create_page", under_folder)
        .await
        .unwrap();
    assert_eq!(published["status"], "published");
    let conflicting = call(
        &app,
        &owner,
        "publish",
        decision(&review(&app, &owner, &proposal).await),
    )
    .await
    .unwrap_err();
    assert_eq!(conflicting.code, "title_unavailable");
    let mut rejection = decision(&review(&app, &owner, &proposal).await);
    rejection["note"] = json!("Duplicate");
    assert_eq!(
        call(&app, &owner, "reject", rejection).await.unwrap()["status"],
        "rejected"
    );
    // A directly shared destination can be addressed without disclosing the parent project.
    sqlx::query("UPDATE item_grants SET role='contributor' WHERE item_id=$1")
        .bind(id(8))
        .execute(&pg.runtime)
        .await
        .unwrap();
    sqlx::query("INSERT INTO credentials(id,user_id,kind,label,secret_hash,security_version,ingress,scopes,expires_at)
            VALUES($1,$2,'agent','Team',sha256('other'::bytea),1,'direct',$3,now()+interval '1 hour')")
        .bind(id(55)).bind(id(2)).bind(&shared_agent.scopes).execute(&pg.runtime).await.unwrap();
    sqlx::query("INSERT INTO credential_projects(credential_id,project_id) VALUES($1,$2)")
        .bind(id(55))
        .bind(id(6))
        .execute(&pg.runtime)
        .await
        .unwrap();
    let contributor = signed(&app, Some("other")).await;
    let mut direct = create("Shared only");
    direct.as_object_mut().unwrap().remove("project_id");
    direct["parent_id"] = json!(id(8));
    let draft = call(&app, &contributor, "create_page", direct)
        .await
        .unwrap();
    assert_eq!(draft["review_reason"], "scope");
    assert_eq!(draft["parent_id"], json!(id(8)));
    assert!(draft["project_id"].is_null());
    let wrong = call(
        &app,
        &contributor,
        "get_submission",
        json!({"submission_id":proposal["submission_id"]}),
    )
    .await
    .unwrap_err();
    assert_eq!(wrong.status, 404);
    sqlx::query("UPDATE credentials SET revoked_at=now(),revocation_reason='security' WHERE id=$1")
        .bind(id(55))
        .execute(&pg.runtime)
        .await
        .unwrap();
    let blocked = review(&app, &owner, &draft).await;
    assert_eq!(blocked["can_publish"], false);
    assert_eq!(
        call(&app, &owner, "publish", decision(&blocked))
            .await
            .unwrap_err()
            .code,
        "author_blocked"
    );
}

#[tokio::test]
async fn invalid_packages_never_create_visible_or_draft_pages() {
    let (pg, app, _, agent) = setup().await;
    let package_count = || async {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM items")
            .fetch_one(&pg.runtime)
            .await
            .unwrap()
    };
    let before = package_count().await;
    for invalid in [
        json!([{"path":"index.html","text":"a","data_base64":"YQ=="}]),
        json!([{"path":"index.html","data_base64":"/w=="}]),
        json!([{"path":"index.html","text":"a"},{"path":"index.html","text":"b"}]),
        json!([{"path":"index.html","text":"x".repeat(49153)}]),
        json!([{"path":"index.html","text":"a"},{"path":"keystore.pfx","data_base64":"QQ=="}]),
        json!([{"path":"index.html","text":"a"},{"path":"./image.png","data_base64":"!"}]),
        json!([{"path":"file.html","text":"a"}]),
    ] {
        let mut bad = create("Invalid");
        bad["files"] = invalid;
        assert!(call(&app, &agent, "create_page", bad).await.is_err());
    }
    assert_eq!(before, package_count().await);
}

#[tokio::test]
async fn concurrent_receipts_and_replays_survive_publication_and_token_rotation() {
    let (pg, app, owner, agent) = setup().await;
    let input = create("Exactly once");
    let (a, b) = tokio::join!(
        call(&app, &agent, "create_page", input.clone()),
        call(&app, &agent, "create_page", input.clone())
    );
    let page = a.unwrap();
    assert_eq!(b.unwrap(), page);
    let request = update(&page, Some(1), "proposed");
    let draft = call(&app, &agent, "update_page", request.clone())
        .await
        .unwrap();
    let publish = decision(&review(&app, &owner, &draft).await);
    let published = call(&app, &owner, "publish", publish.clone())
        .await
        .unwrap();
    assert_eq!(
        call(&app, &owner, "publish", publish).await.unwrap(),
        published
    );
    let mut changed = request.clone();
    changed["message"] = json!("changed request");
    assert_eq!(
        call(&app, &agent, "update_page", changed)
            .await
            .unwrap_err()
            .code,
        "operation_mismatch"
    );
    sqlx::query("UPDATE credentials SET revoked_at=now(),revocation_reason='rotation' WHERE id=$1")
        .bind(agent.credential_id)
        .execute(&pg.runtime)
        .await
        .unwrap();
    assert_eq!(
        call(&app, &agent, "update_page", request.clone())
            .await
            .unwrap_err()
            .status,
        401
    );
    sqlx::query("INSERT INTO credentials(id,user_id,kind,label,secret_hash,security_version,ingress,scopes,expires_at)
         VALUES($1,$2,'agent','Rotated',sha256('new'::bytea),1,'direct',$3,now()+interval '1 hour')")
        .bind(id(55)).bind(agent.user_id).bind(&agent.scopes).execute(&pg.runtime).await.unwrap();
    sqlx::query("INSERT INTO credential_projects(credential_id,project_id) VALUES($1,$2)")
        .bind(id(55))
        .bind(id(6))
        .execute(&pg.runtime)
        .await
        .unwrap();
    let rotated = signed(&app, Some("new")).await;
    let receipt = call(
        &app,
        &rotated,
        "get_operation",
        json!({"operation_id":request["operation_id"]}),
    )
    .await
    .unwrap();
    assert_eq!(receipt, draft);
    assert_eq!(
        call(&app, &rotated, "update_page", request).await.unwrap(),
        draft
    );
    let state = call(
        &app,
        &rotated,
        "get_submission",
        json!({"submission_id":draft["submission_id"]}),
    )
    .await
    .unwrap();
    assert_eq!(state["status"], "published");
    assert_eq!(state["published_revision"], 2);
    let audit_count: i64 = sqlx::query_scalar("SELECT count(*) FROM audit_events WHERE item_id=$1")
        .bind(parse::<Uuid>(&page["page_id"]).unwrap())
        .fetch_one(&pg.runtime)
        .await
        .unwrap();
    assert_eq!(audit_count, 3);
}

#[tokio::test]
async fn receipt_hides_inaccessible_ancestors_after_grant_change() {
    let (pg, app, owner, _) = setup().await;
    sqlx::query("UPDATE project_members SET role='contributor' WHERE project_id=$1")
        .bind(id(7))
        .execute(&pg.runtime)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO items(id,project_id,kind,listed,title,title_key,created_by)
        VALUES($1,$2,'folder',true,'Work','work',$3)",
    )
    .bind(id(81))
    .bind(id(7))
    .bind(id(1))
    .execute(&pg.runtime)
    .await
    .unwrap();
    sqlx::query("INSERT INTO credentials(id,user_id,kind,label,secret_hash,security_version,ingress,scopes,expires_at)
        VALUES($1,$2,'agent','Contributor',sha256('author'::bytea),1,'direct',ARRAY['submit'],now()+interval '1 hour')")
        .bind(id(55)).bind(id(2)).execute(&pg.runtime).await.unwrap();
    sqlx::query("INSERT INTO credential_projects(credential_id,project_id) VALUES($1,$2)")
        .bind(id(55))
        .bind(id(7))
        .execute(&pg.runtime)
        .await
        .unwrap();
    let author = signed(&app, Some("author")).await;
    let mut req = create("Team notes");
    req["project_id"] = json!(id(7));
    req["parent_id"] = json!(id(81));
    let mut initial = call(&app, &author, "create_page", req.clone())
        .await
        .unwrap();
    assert_eq!(initial["status"], "pending");
    assert_eq!(initial["project_id"], json!(id(7)));
    assert_eq!(initial["parent_id"], json!(id(81)));
    call(
        &app,
        &owner,
        "publish",
        decision(&review(&app, &owner, &initial).await),
    )
    .await
    .unwrap();
    let page = parse::<Uuid>(&initial["page_id"]).unwrap();
    sqlx::query("INSERT INTO item_grants(item_id,principal_id,role) VALUES($1,$2,'contributor')")
        .bind(page)
        .bind(author.user_id)
        .execute(&pg.runtime)
        .await
        .unwrap();
    sqlx::query("DELETE FROM project_members WHERE project_id=$1")
        .bind(id(7))
        .execute(&pg.runtime)
        .await
        .unwrap();
    initial["parent_id"] = Value::Null;
    initial["project_id"] = Value::Null;
    let receipt = json!({"operation_id":req["operation_id"]});
    assert_eq!(
        call(&app, &author, "get_operation", receipt.clone())
            .await
            .unwrap(),
        initial
    );
    assert_eq!(
        call(&app, &author, "create_page", req).await.unwrap(),
        initial
    );
    sqlx::query("DELETE FROM item_grants WHERE item_id=$1")
        .bind(page)
        .execute(&pg.runtime)
        .await
        .unwrap();
    assert_eq!(
        call(&app, &author, "get_operation", receipt)
            .await
            .unwrap_err()
            .status,
        404
    );
}

#[tokio::test]
async fn streaming_transfer_handles_interruptions_retries_and_bounded_length() {
    use axum::body::Body;
    use futures_util::stream;
    let (_pg, app, _, agent) = setup().await;
    let batch = 16 * publishing::CHUNK_SIZE;
    let data = vec![b'a'; 2 * batch];
    let metadata =
        json!([{"path":"index.html","size":data.len(),"sha256":hex::encode(digest(&data))}]);
    let request = json!({"operation_id":Uuid::new_v4(),"project_id":id(6),"manifest":metadata});
    let start = call(&app, &agent, "start_upload", request).await.unwrap();
    let id: Uuid = parse(&start["upload_id"]).unwrap();
    let send = |body| publishing::upload_stream(&app, &agent, id, body);
    let seal = || json!({"operation_id":Uuid::new_v4(),"upload_id":id});
    let short = vec![b'a'; batch + 100];
    assert_eq!(send(Body::from(short)).await.unwrap_err().status, 400);
    let remaining = call(&app, &agent, "get_upload", json!({"upload_id":id}))
        .await
        .unwrap();
    assert_eq!(
        remaining["received_chunks"],
        json!((0..16).collect::<Vec<i32>>())
    );
    let interrupted = Body::from_stream(stream::iter(vec![
        Ok(data.clone()),
        Err(std::io::Error::other("interrupted")),
    ]));
    assert!(send(interrupted).await.is_err());
    let long = Body::from_stream(stream::iter(vec![
        Ok::<_, std::io::Error>(data.clone()),
        Ok(vec![b'a']),
    ]));
    assert_eq!(send(long).await.unwrap_err().status, 400);
    assert_eq!(
        call(&app, &agent, "seal_upload", seal())
            .await
            .unwrap_err()
            .code,
        "upload_incomplete"
    );
    let split = data
        .chunks(25001)
        .map(|chunk| Ok::<_, std::io::Error>(chunk.to_vec()))
        .collect::<Vec<_>>();
    let sent = send(Body::from_stream(stream::iter(split))).await.unwrap();
    assert_eq!(
        sent["received_chunks"],
        json!((0..32).collect::<Vec<i32>>())
    );
    let sealed = call(&app, &agent, "seal_upload", seal()).await.unwrap();
    assert_eq!(send(Body::from(data.clone())).await.unwrap(), sealed);
    let conflicting = Body::from(vec![b'b'; data.len()]);
    assert_eq!(send(conflicting).await.unwrap_err().code, "chunk_conflict");
}
