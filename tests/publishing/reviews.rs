use super::*;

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

#[tokio::test]
async fn review_is_bound_to_the_page_and_audience_and_rejection_only_to_the_proposal() {
    let (pg, app, owner, agent) = setup().await;
    let page = call(&app, &agent, "create_page", create("Focused review"))
        .await
        .unwrap();
    let page_id: Uuid = parse(&page["page_id"]).unwrap();
    let mut data = "界".repeat(4000).into_bytes();
    let mut manifest =
        vec![json!({"path":"index.html","size":data.len(),"sha256":hex::encode(digest(&data))})];
    for file in 0..17 {
        let text = "x".repeat(8192);
        manifest.push(json!({"path":format!("z{file:02}.txt"),"size":text.len(),"sha256":hex::encode(digest(text.as_bytes()))}));
        data.extend_from_slice(text.as_bytes());
    }
    let start = call(
        &app,
        &agent,
        "start_upload",
        json!({"operation_id":Uuid::new_v4(),
        "target_page_id":page_id,"manifest":manifest}),
    )
    .await
    .unwrap();
    let upload_id: Uuid = parse(&start["upload_id"]).unwrap();
    publishing::upload_stream(&app, &agent, upload_id, axum::body::Body::from(data))
        .await
        .unwrap();
    call(
        &app,
        &agent,
        "seal_upload",
        json!({"operation_id":Uuid::new_v4(),"upload_id":upload_id}),
    )
    .await
    .unwrap();
    let large = json!({"operation_id":Uuid::new_v4(),"page_id":page_id,"expected_revision":1,"upload_id":upload_id});
    let proposal = call(&app, &agent, "update_page", large).await.unwrap();
    let first = review(&app, &owner, &proposal).await;
    let files = first["files"].as_array().unwrap();
    assert_eq!(files[1]["truncated"], true);
    assert_eq!(files[1]["new_text"], "界".repeat(8192 / 3));
    assert_eq!(files.last().unwrap()["truncated"], true);
    assert!(files.last().unwrap()["new_text"].is_null());
    let sibling = call(&app, &agent, "create_page", create("Sibling"))
        .await
        .unwrap();
    let child: Uuid = parse(&sibling["page_id"]).unwrap();
    sqlx::query("INSERT INTO item_grants(item_id,principal_id,role) VALUES ($1,$2,'viewer')")
        .bind(child)
        .bind(id(2))
        .execute(&pg.runtime)
        .await
        .unwrap();
    sqlx::query("UPDATE projects SET access_version=access_version+1 WHERE id=$1")
        .bind(id(6))
        .execute(&pg.runtime)
        .await
        .unwrap();
    sqlx::query("UPDATE site SET access_version=access_version+1")
        .execute(&pg.runtime)
        .await
        .unwrap();
    // A snapshot of v1 cannot see the proposed v2.
    sqlx::query(
        "INSERT INTO share_links(page_id,secret_hash,restricted,snapshot_no,created_by)
                    VALUES($1,sha256('fixed'::bytea),false,1,$2)",
    )
    .bind(page_id)
    .bind(id(1))
    .execute(&pg.runtime)
    .await
    .unwrap();
    assert_eq!(
        review(&app, &owner, &proposal).await["preconditions"],
        first["preconditions"]
    );
    assert_eq!(
        call(&app, &owner, "publish", decision(&first))
            .await
            .unwrap()["published_revision"],
        2
    );

    let next = call(
        &app,
        &agent,
        "update_page",
        update(&page, Some(2), "revision 3"),
    )
    .await
    .unwrap();
    let before = review(&app, &owner, &next).await;
    sqlx::query("INSERT INTO item_grants(item_id,principal_id,role) VALUES ($1,$2,'viewer')")
        .bind(page_id)
        .bind(id(3))
        .execute(&pg.runtime)
        .await
        .unwrap();
    let after_grant = review(&app, &owner, &next).await;
    assert_eq!(after_grant["audience"]["grants"][0]["name"], "Astronomy");
    assert_eq!(
        call(&app, &owner, "publish", decision(&before))
            .await
            .unwrap_err()
            .code,
        "review_stale"
    );
    sqlx::query("UPDATE groups SET version=version+1 WHERE id=$1")
        .bind(id(3))
        .execute(&pg.runtime)
        .await
        .unwrap();
    assert_eq!(
        call(&app, &owner, "publish", decision(&after_grant))
            .await
            .unwrap_err()
            .code,
        "review_stale"
    );
    let latest = review(&app, &owner, &next).await;
    sqlx::query(
        "INSERT INTO share_links(page_id,secret_hash,restricted,created_by)
                    VALUES($1,sha256('moving'::bytea),false,$2)",
    )
    .bind(page_id)
    .bind(id(1))
    .execute(&pg.runtime)
    .await
    .unwrap();
    assert_eq!(
        call(&app, &owner, "publish", decision(&latest))
            .await
            .unwrap_err()
            .code,
        "review_stale"
    );
    sqlx::query("UPDATE site SET access_version=access_version+1,policy_version=policy_version+1")
        .execute(&pg.runtime)
        .await
        .unwrap();
    let mut wrong = decision(&before);
    wrong["preconditions"]["manifest_hash"] = first["manifest_hash"].clone();
    assert_eq!(
        call(&app, &owner, "reject", wrong).await.unwrap_err().code,
        "review_stale"
    );
    assert_eq!(
        call(&app, &owner, "reject", decision(&before))
            .await
            .unwrap()["status"],
        "rejected"
    );
    assert_eq!(review(&app, &owner, &next).await["can_trash"], false);
}

#[tokio::test]
async fn decisions_recheck_reviewer_role_and_submitting_credential_after_waiting() {
    let (_pg, app, _owner, agent) = setup().await;
    let manager = secondary(&app).await;
    let proposal = call(
        &app,
        &agent,
        "update_page",
        update(&json!({"page_id":id(9)}), Some(1), "new"),
    )
    .await
    .unwrap();
    let seen = review(&app, &manager, &proposal).await;
    assert_eq!(seen["can_publish"], true);
    assert_eq!(seen["audience"]["grant_count"], 1);
    assert_eq!(seen["audience"]["grants"], json!([]));
    assert!(seen["project_id"].is_null());
    assert!(
        !seen["preconditions"]
            .to_string()
            .contains(&id(6).to_string())
    );
    let publish = || {
        let (app, manager, request) = (app.clone(), manager.clone(), decision(&seen));
        tokio::spawn(async move { call(&app, &manager, "publish", request).await })
    };
    let mut tx = app.pool.begin().await.unwrap();
    let pid = sqlx::query_scalar("SELECT pg_backend_pid() FROM projects WHERE id=$1 FOR UPDATE")
        .bind(id(6))
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    let first = publish();
    wait_until_blocked(&app, pid).await;
    sqlx::query("UPDATE item_grants SET role='viewer' WHERE item_id=$1")
        .bind(id(8))
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert!(matches!(
        first.await.unwrap().unwrap_err().status.as_u16(),
        403 | 404
    ));
    assert!(matches!(
        call(&app, &manager, "reject", decision(&seen))
            .await
            .unwrap_err()
            .status
            .as_u16(),
        403 | 404
    ));
    sqlx::query("UPDATE item_grants SET role='manager' WHERE item_id=$1")
        .bind(id(8))
        .execute(&app.pool)
        .await
        .unwrap();

    let mut tx = app.pool.begin().await.unwrap();
    let pid = sqlx::query_scalar("SELECT pg_backend_pid() FROM users WHERE id=$1 FOR UPDATE")
        .bind(id(1))
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    let next = publish();
    wait_until_blocked(&app, pid).await;
    sqlx::query("UPDATE credentials SET revoked_at=now(),revocation_reason='security' WHERE id=$1")
        .bind(id(5))
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(next.await.unwrap().unwrap_err().code, "review_stale");
    let blocked = review(&app, &manager, &proposal).await;
    assert_eq!(blocked["status"], "pending");
    assert_eq!(blocked["can_publish"], false);
    assert!(blocked["author_warning"].is_string());
    assert_eq!(
        call(&app, &manager, "publish", decision(&blocked))
            .await
            .unwrap_err()
            .code,
        "author_blocked"
    );
    assert_eq!(
        call(&app, &manager, "reject", decision(&seen))
            .await
            .unwrap()["status"],
        "rejected"
    );
}

#[tokio::test]
async fn first_publication_can_be_renamed_after_a_collision_without_recreating_the_page() {
    let (_pg, app, owner, agent) = setup().await;
    let mut pending = create("Same title");
    pending["draft_only"] = json!(true);
    let proposal = call(&app, &agent, "create_page", pending).await.unwrap();
    let shown = review(&app, &owner, &proposal).await;
    let published = call(&app, &agent, "create_page", create("Same title"))
        .await
        .unwrap();
    assert_eq!(
        call(&app, &owner, "publish", decision(&shown))
            .await
            .unwrap_err()
            .code,
        "title_unavailable"
    );
    call(
        &app,
        &owner,
        "rename_item",
        json!({"item_id":proposal["page_id"],"title":"Renamed",
        "expected_version":shown["expected_version"],"operation_id":Uuid::new_v4()}),
    )
    .await
    .unwrap();
    assert_eq!(
        call(&app, &owner, "publish", decision(&shown))
            .await
            .unwrap_err()
            .code,
        "review_stale"
    );
    let fresh = review(&app, &owner, &proposal).await;
    let release = call(&app, &owner, "publish", decision(&fresh))
        .await
        .unwrap();
    assert_eq!(release["page_id"], proposal["page_id"]);
    assert_ne!(release["page_id"], published["page_id"]);
    assert_eq!(release["title"], "Renamed");
    assert_eq!(release["published_revision"], 1);
}
