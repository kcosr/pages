use super::*;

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
    assert_eq!(reviewed["live_withdrawn"], true);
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
async fn two_approvals_a_restore_and_a_direct_update_compete_on_one_head() {
    let (_pg, app, owner, agent) = setup().await;
    sqlx::query("UPDATE site SET review_updates=false")
        .execute(&app.pool)
        .await
        .unwrap();
    let page = call(&app, &agent, "create_page", create("Head race"))
        .await
        .unwrap();
    let page_id: Uuid = parse(&page["page_id"]).unwrap();
    let baseline = call(
        &app,
        &agent,
        "update_page",
        update(&page, Some(1), "second"),
    )
    .await
    .unwrap();
    assert_eq!(baseline["published_revision"], 2);
    let draft = |text: &str| {
        let mut r = update(&page, Some(2), text);
        r["draft_only"] = json!(true);
        r
    };
    let first = call(&app, &agent, "update_page", draft("first candidate"))
        .await
        .unwrap();
    let second = call(&app, &agent, "update_page", draft("second candidate"))
        .await
        .unwrap();
    let a = decision(&review(&app, &owner, &first).await);
    let b = decision(&review(&app, &owner, &second).await);
    let restore =
        json!({"operation_id":Uuid::new_v4(),"page_id":page_id,"expected_revision":2,"revision":1});
    let direct = update(&page, Some(2), "other");
    let (a, b, c, d) = tokio::join!(
        call(&app, &owner, "publish", a),
        call(&app, &owner, "publish", b),
        call(&app, &agent, "restore_revision", restore),
        call(&app, &agent, "update_page", direct)
    );
    let results = [a, b, c, d];
    let mut winners = results.iter().filter_map(|result| result.as_ref().ok());
    let winner = winners.next().unwrap();
    assert!(winners.next().is_none());
    assert_eq!(winner["published_revision"], 3);
    for failure in results.iter().filter_map(|result| result.as_ref().err()) {
        assert_eq!(failure.status, 409, "{}", failure.code);
    }
    for proposal in [&first, &second] {
        let latest = review(&app, &owner, proposal).await;
        assert_eq!(
            latest["status"],
            if latest["submission_id"] == winner["submission_id"] {
                "published"
            } else {
                "superseded"
            }
        );
    }
    let history = call(&app, &owner, "list_revisions", json!({"page_id":page_id}))
        .await
        .unwrap();
    assert_eq!(history["items"].as_array().unwrap().len(), 3);
    assert_eq!(
        history["items"][0]["manifest_hash"],
        winner["manifest_hash"]
    );
    let receipt = call(
        &app,
        &owner,
        "get_operation",
        json!({"operation_id":winner["operation_id"]}),
    )
    .await
    .unwrap();
    assert_eq!(receipt["published_revision"], 3);
    let audits: i64 = sqlx::query_scalar("SELECT count(*) FROM audit_events WHERE operation_id=$1")
        .bind(parse::<Uuid>(&winner["operation_id"]).unwrap())
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(audits, 1);
}
