use super::*;

#[tokio::test]
async fn backfill_discards_stale_generation_and_changed_active_version() {
    let (pg, app, owner, agent) = setup().await;
    let page = active_page(&app, &agent, &owner, create("Index race")).await;
    let page_id: Uuid = parse(&page["page_id"]).unwrap();
    let catch_up = || {
        let pool = app.pool.clone();
        tokio::spawn(async move { publishing::backfill(&pool, 10).await })
    };
    // A job sees an enabled index on both sides of a disable/re-enable
    // sequence. Its captured generation is no longer valid.
    let mut config = app.pool.begin().await.unwrap();
    let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid() FROM site FOR UPDATE")
        .fetch_one(&mut *config)
        .await
        .unwrap();
    let old = catch_up();
    wait_until_blocked(&app, pid).await;
    // The first replica has extracted but not installed its text. A second
    // background pass must not duplicate the work or wait on the site row.
    let peer = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        publishing::backfill(&app.pool, 10),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(peer, 0);
    sqlx::raw_sql(
        "UPDATE site SET index_text=false,index_generation=index_generation+1;
       DELETE FROM page_text;
       UPDATE site SET index_text=true,index_generation=index_generation+1",
    )
    .execute(&mut *config)
    .await
    .unwrap();
    config.commit().await.unwrap();
    old.await.unwrap().unwrap();
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM page_text")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(count, 0);
    assert_eq!(publishing::backfill(&app.pool, 1).await.unwrap(), 1);
    assert_eq!(publishing::backfill(&app.pool, 10).await.unwrap(), 2);
    assert_eq!(publishing::backfill(&app.pool, 10).await.unwrap(), 0);
    sqlx::query("DELETE FROM page_text WHERE page_id=$1")
        .bind(page_id)
        .execute(&app.pool)
        .await
        .unwrap();
    call(
        &app,
        &agent,
        "create_version",
        update(&page, Some(1), "<p>Fresh publication</p>"),
    )
    .await
    .unwrap();
    // Block the activation log write after it has locked the page. Backfill
    // can still see the earlier active version until the transaction commits.
    let mut gate = pg.owner.begin().await.unwrap();
    sqlx::query("LOCK TABLE activations IN SHARE MODE")
        .execute(&mut *gate)
        .await
        .unwrap();
    let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *gate)
        .await
        .unwrap();
    let copy = app.clone();
    let publication = tokio::spawn(async move {
        call(&copy, &owner, "activate_version", activation(&page, 2, 1)).await
    });
    let writer = wait_until_blocked(&app, pid).await;
    let old = catch_up();
    wait_until_blocked(&app, writer).await;
    gate.commit().await.unwrap();
    assert_eq!(publication.await.unwrap().unwrap()["live_revision"], 2);
    old.await.unwrap().unwrap();
    let row: (i64, String) =
        sqlx::query_as("SELECT revision_no,body FROM page_text WHERE page_id=$1")
            .bind(page_id)
            .fetch_one(&app.pool)
            .await
            .unwrap();
    assert_eq!(row, (2, "Fresh publication".to_owned()));
}

#[tokio::test]
async fn unicode_body_and_retryable_failures_do_not_block_later_pages() {
    let (pg, app, owner, agent) = setup().await;
    let mut request = create("A folded article");
    let original = "Straße Σίγμα τέλος Cafe\u{301}";
    request["files"] = files(&format!("<p>{original}</p>"));
    let page = active_page(&app, &agent, &owner, request).await;
    let page_id: Uuid = parse(&page["page_id"]).unwrap();
    let read = || {
        sqlx::query_as::<_, (String, String)>("SELECT body,folded FROM page_text WHERE page_id=$1")
            .bind(page_id)
            .fetch_one(&app.pool)
    };
    let projected = read().await.unwrap();
    assert_eq!(projected.0, original);
    assert_eq!(projected.1, "strasse σίγμα τέλοσ café");
    // Cause one projection write to fail. A bad first page must not block
    // the next page in the same pass, or leak its contents into diagnostics.
    sqlx::raw_sql(
        "DELETE FROM page_text;
       ALTER TABLE page_text ADD CONSTRAINT simulated_index_error
         CHECK (page_id <> '00000000-0000-0000-0000-000000000009'::uuid)",
    )
    .execute(&pg.owner)
    .await
    .unwrap();
    assert_eq!(publishing::backfill(&app.pool, 10).await.unwrap(), 3);
    assert_eq!(read().await.unwrap(), projected);
    let error = || {
        sqlx::query_as::<_,(String,i32,bool)>("SELECT reason,attempts,retry_at>last_attempt_at FROM page_text_errors WHERE page_id=$1")
        .bind(id(9)).fetch_one(&app.pool)
    };
    assert_eq!(error().await.unwrap(), ("write".to_owned(), 1, true));
    let settings = call(&app, &owner, "settings", json!({})).await.unwrap();
    assert_eq!(settings["index_errors"], 1);
    assert!(!settings.to_string().contains("Atlas"));
    assert_eq!(publishing::backfill(&app.pool, 10).await.unwrap(), 0);
    let retry =
        || sqlx::query("UPDATE page_text_errors SET retry_at=clock_timestamp()").execute(&app.pool);
    retry().await.unwrap();
    assert_eq!(publishing::backfill(&app.pool, 10).await.unwrap(), 1);
    assert_eq!(error().await.unwrap(), ("write".to_owned(), 2, true));
    sqlx::query("ALTER TABLE page_text DROP CONSTRAINT simulated_index_error")
        .execute(&pg.owner)
        .await
        .unwrap();
    retry().await.unwrap();
    publishing::rebuild(&app.pool).await.unwrap();
    let counts: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM page_text_errors),(SELECT count(*) FROM page_text)",
    )
    .fetch_one(&app.pool)
    .await
    .unwrap();
    assert_eq!(counts, (0, 3));
    assert_eq!(
        call(&app, &owner, "settings", json!({})).await.unwrap()["index_errors"],
        0
    );
    // Exercise a failure reading the source, then turn indexing off. No
    // delayed retry from this generation may rebuild the old projection.
    sqlx::query("DELETE FROM page_text WHERE page_id=$1")
        .bind(id(9))
        .execute(&app.pool)
        .await
        .unwrap();
    sqlx::query("REVOKE SELECT ON blobs FROM pages_runtime")
        .execute(&pg.owner)
        .await
        .unwrap();
    assert_eq!(publishing::backfill(&app.pool, 10).await.unwrap(), 1);
    sqlx::query("GRANT SELECT ON blobs TO pages_runtime")
        .execute(&pg.owner)
        .await
        .unwrap();
    assert_eq!(error().await.unwrap(), ("extraction".to_owned(), 1, true));
    let disabled = call(
        &app,
        &owner,
        "set_settings",
        json!({"operation_id":Uuid::new_v4(),
        "access_version":settings["access_version"],"public_links":false,
        "index_text":false,"allow_empty_trash":false,"allow_api_tokens":true}),
    )
    .await
    .unwrap();
    assert_eq!(disabled["index_errors"], 0);
    assert_eq!(disabled["index_count"], 0);
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM page_text_errors")
            .fetch_one(&app.pool)
            .await
            .unwrap(),
        0
    );
    assert_eq!(publishing::backfill(&app.pool, 10).await.unwrap(), 0);
}
