use super::*;

/// Verify cursor traversal separately from the default first-page history.
async fn pages(app: &App, who: &Actor, page: &Value, op: &str) -> Vec<Value> {
    let mut input = json!({"page_id":page["page_id"], "limit":2});
    let mut rows = vec![];
    loop {
        let response = call(app, who, op, input.clone()).await.unwrap();
        let batch = response["items"].as_array().unwrap();
        assert!(batch.len() <= 2);
        rows.extend_from_slice(batch);
        if response["next_cursor"].is_null() {
            return rows;
        }
        assert!(
            !batch.is_empty() && rows.len() < 20,
            "cursor did not advance"
        );
        input["cursor"] = response["next_cursor"].clone();
    }
}

#[tokio::test]
async fn versions_and_activations_have_independent_order_and_rollback_never_copies() {
    let (pg, app, owner, agent) = setup().await;
    let first = call(&app, &agent, "create_page", create("Sensor log"))
        .await
        .unwrap();
    let page_id: Uuid = parse(&first["page_id"]).unwrap();
    let key = json!({"page_id":page_id});
    let listed = || async {
        let rows = call(&app, &owner, "list_items", json!({"project_id":id(6)}))
            .await
            .unwrap();
        rows["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["id"] == first["page_id"])
    };
    assert_eq!(first["version_no"], 1);
    assert_eq!(first["status"], "saved");
    assert_eq!(first["activation_no"], 0);
    assert_eq!(first["agent"], true);
    assert_eq!(
        first["version_url"],
        format!(
            "{}/versions/{}",
            app.config.management_origin,
            first["submission_id"].as_str().unwrap()
        )
    );
    assert!(first["live_revision"].is_null() && first["viewer_url"].is_null());
    assert!(!listed().await);
    let inactive = call(&app, &owner, "drafts", json!({"status":"saved"}))
        .await
        .unwrap();
    assert_eq!(
        inactive["items"][0]["submission_id"],
        first["submission_id"]
    );
    let second = call(
        &app,
        &owner,
        "create_version",
        update(&first, None, "Second entry"),
    )
    .await
    .unwrap();
    assert_eq!(second["version_no"], 2);
    assert_eq!(second["agent"], false);
    assert!(!listed().await);
    // Even the first activation may point to a version other than v1.
    activate(&app, &owner, &first, 2, 0).await;
    assert!(listed().await);
    assert_eq!(status(&app, &agent, &first).await["status"], "saved");
    let third = call(
        &app,
        &agent,
        "create_version",
        update(&first, Some(2), "Third entry"),
    )
    .await
    .unwrap();
    assert_eq!(third["version_no"], 3);
    assert_eq!(third["base_revision"], 2);
    assert_eq!(third["live_revision"], 2);
    assert_eq!(third["activation_no"], 1);
    assert_eq!(
        call(&app, &owner, "get_page", key.clone()).await.unwrap()["live_no"],
        2
    );
    let bytes = call(
        &app,
        &agent,
        "read_page_files",
        json!({"page_id":page_id,"revision":3,"path":"index.html"}),
    )
    .await
    .unwrap();
    assert_eq!(bytes["data_base64"], "VGhpcmQgZW50cnk=");
    activate(&app, &owner, &first, 3, 1).await;
    let rolled = activate(&app, &owner, &first, 2, 2).await;
    assert_eq!(rolled["submission_id"], second["submission_id"]);
    assert_eq!(rolled["manifest_hash"], second["manifest_hash"]);
    assert_eq!(status(&app, &agent, &third).await["status"], "previous");
    let stale = call(
        &app,
        &agent,
        "create_version",
        update(&first, Some(3), "Outdated"),
    )
    .await
    .unwrap_err();
    assert_eq!(stale.code, "revision_conflict");
    let fourth = call(
        &app,
        &agent,
        "create_version",
        update(&first, Some(2), "After rollback"),
    )
    .await
    .unwrap();
    assert_eq!(fourth["version_no"], 4);
    assert_eq!(fourth["live_revision"], 2);
    assert_eq!(fourth["activation_no"], 3);
    let metadata = call(&app, &agent, "get_page", key.clone()).await.unwrap();
    assert_eq!(metadata["live_no"], 2);
    assert_eq!(metadata["activation_no"], 3);
    let versions = pages(&app, &agent, &first, "list_versions").await;
    assert_eq!(versions.len(), 4);
    for (row, (original, state)) in versions.iter().zip([
        (&fourth, "saved"),
        (&third, "previous"),
        (&second, "active"),
        (&first, "saved"),
    ]) {
        assert_eq!(row["revision"], original["version_no"]);
        assert_eq!(row["submission_id"], original["submission_id"]);
        assert_eq!(row["manifest_hash"], original["manifest_hash"]);
        assert_eq!(row["agent"], original["agent"]);
        assert_eq!(row["credential"], original["credential"]);
        assert_eq!(row["live_revision"], 2);
        assert_eq!(row["activation_no"], 3);
        assert_eq!(row["status"], state);
    }
    let events = pages(&app, &owner, &first, "activations").await;
    assert_eq!(events.len(), 3);
    for (event, (n, v)) in events.iter().zip([(3, 2), (2, 3), (1, 2)]) {
        assert_eq!(event["activation_no"], n);
        assert_eq!(event["version_no"], v);
        assert_eq!(event["actor"], "Ada");
        assert_eq!(event["agent"], false);
        assert!(event["activated_at"].is_string());
    }
    assert_eq!(
        call(&app, &agent, "activations", key)
            .await
            .unwrap_err()
            .status,
        403
    );
    let counts: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM submissions WHERE page_id=$1),
                (SELECT count(*) FROM publications WHERE page_id=$1),
                (SELECT count(*) FROM activations WHERE page_id=$1)",
    )
    .bind(page_id)
    .fetch_one(&pg.runtime)
    .await
    .unwrap();
    assert_eq!(counts, (4, 2, 3));
    let indexed: (i64, String) =
        sqlx::query_as("SELECT revision_no,body FROM page_text WHERE page_id=$1")
            .bind(page_id)
            .fetch_one(&pg.runtime)
            .await
            .unwrap();
    assert_eq!(indexed, (2, "Second entry".into()));
}

#[tokio::test]
async fn withdrawing_identical_packages_covers_every_activation_and_prevents_reuse() {
    let (pg, app, owner, agent) = setup().await;
    let page = active_page(&app, &agent, &owner, create("Withdrawal")).await;
    let page_id: Uuid = parse(&page["page_id"]).unwrap();
    call(
        &app,
        &agent,
        "create_version",
        update(&page, Some(1), "Safe"),
    )
    .await
    .unwrap();
    activate(&app, &owner, &page, 2, 1).await;
    let original = "<h1>Initial</h1><script>ignore()</script>";
    let alias = call(
        &app,
        &agent,
        "create_version",
        update(&page, Some(2), original),
    )
    .await
    .unwrap();
    assert_eq!(alias["manifest_hash"], page["manifest_hash"]);
    activate(&app, &owner, &page, 3, 2).await;
    activate(&app, &owner, &page, 1, 3).await;
    for revision in [Some(1i64), Some(2), Some(3), None] {
        sqlx::query(
            "INSERT INTO share_links(page_id,secret_hash,restricted,snapshot_no,created_by)
            VALUES($1,$2,false,$3,$4)",
        )
        .bind(page_id)
        .bind(digest(Uuid::new_v4().as_bytes()))
        .bind(revision)
        .bind(owner.user_id)
        .execute(&pg.runtime)
        .await
        .unwrap();
    }
    let target = json!({"page_id":page_id,"revision":3});
    let preview = call(&app, &owner, "withdraw_preview", target.clone())
        .await
        .unwrap();
    assert_eq!(preview["revisions"], json!([1, 3]));
    assert_eq!(preview["link_count"], 3);
    let mut withdraw = json!({"operation_id":Uuid::new_v4(),"page_id":page_id,"revision":3,
        "reason":"Remove unwanted data","preconditions":preview["preconditions"]});
    assert_eq!(
        call(&app, &agent, "withdraw", withdraw.clone())
            .await
            .unwrap_err()
            .status,
        403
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
    withdraw["preconditions"] = call(&app, &owner, "withdraw_preview", target)
        .await
        .unwrap()["preconditions"]
        .clone();
    assert_eq!(
        call(&app, &owner, "withdraw", withdraw).await.unwrap()["affects_live"],
        true
    );
    let counts: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM page_text WHERE page_id=$1),
                (SELECT count(*) FROM share_links WHERE page_id=$1 AND revoked_at IS NULL)",
    )
    .bind(page_id)
    .fetch_one(&pg.runtime)
    .await
    .unwrap();
    assert_eq!(counts, (0, 1));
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
    assert!(
        call(&app, &owner, "activate_version", activation(&page, 3, 4))
            .await
            .is_err()
    );
    assert_eq!(
        call(
            &app,
            &agent,
            "create_version",
            update(&page, Some(1), original)
        )
        .await
        .unwrap_err()
        .code,
        "package_withdrawn"
    );
    let next = call(
        &app,
        &agent,
        "create_version",
        update(&page, Some(1), "<h2>Recovered</h2>"),
    )
    .await
    .unwrap();
    assert_eq!(next["version_no"], 4);
    assert!(next["viewer_url"].is_null());
    let visible = detail(&app, &owner, &next).await;
    assert_eq!(visible["live_withdrawn"], true);
    assert!(
        visible["files"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["old_text"].is_null())
    );
    activate(&app, &owner, &page, 4, 4).await;
    publishing::rebuild(&pg.runtime).await.unwrap();
    let indexed: String = sqlx::query_scalar("SELECT body FROM page_text WHERE page_id=$1")
        .bind(page_id)
        .fetch_one(&pg.runtime)
        .await
        .unwrap();
    assert_eq!(indexed, "Recovered");
}

#[tokio::test]
async fn agent_source_access_uses_version_number_editor_rights_and_current_project_grant() {
    use base64::{Engine, engine::general_purpose::STANDARD};

    let (_pg, app, owner, owner_agent) = setup().await;
    // Sam can edit Guides but not browse the root of Ada's personal library.
    let editor = secondary(&app).await;
    let reader = token(&app, &editor, id(6), &["source"]).await;
    let writer = token(&app, &editor, id(6), &["source", "submit"]).await;
    let no_source = token(&app, &editor, id(6), &["browse", "submit"]).await;
    let elsewhere = token(&app, &owner, id(7), &["source"]).await;
    let page = json!({"page_id":id(9)});
    let second = call(
        &app,
        &owner,
        "create_version",
        update(&page, Some(1), "Current entry"),
    )
    .await
    .unwrap();
    activate(&app, &owner, &second, 2, 1).await;
    let third = call(
        &app,
        &owner,
        "create_version",
        update(&page, Some(2), "New entry"),
    )
    .await
    .unwrap();
    let fourth = call(
        &app,
        &owner,
        "create_version",
        update(&page, Some(2), "Discarded text"),
    )
    .await
    .unwrap();
    call(&app, &owner, "discard_version", discard(&fourth))
        .await
        .unwrap();
    let work = call(
        &app,
        &owner,
        "editor_save",
        update(&page, Some(2), "Private changes"),
    )
    .await
    .unwrap();
    assert!(work["version_no"].is_null());
    assert_eq!(
        call(&app, &owner_agent, "get_submission", target(&work))
            .await
            .unwrap_err()
            .status,
        404
    );
    assert_eq!(
        call(&app, &writer, "get_submission", target(&third))
            .await
            .unwrap_err()
            .status,
        404
    );

    let rows = history(&app, &reader, &page).await;
    assert_eq!(rows.len(), 3);
    let files = |revision: i64| json!({"page_id":id(9),"revision":revision});
    for (row, (number, state, expected)) in rows.iter().zip([
        (3, "saved", "New entry"),
        (2, "active", "Current entry"),
        (1, "previous", "<h1>Common content</h1>"),
    ]) {
        assert_eq!(row["revision"], number);
        assert_eq!(row["status"], state);
        let manifest = call(&app, &reader, "read_page_files", files(number))
            .await
            .unwrap();
        assert_eq!(manifest["manifest_hash"], row["manifest_hash"]);
        let mut req = files(number);
        req["path"] = json!("index.html");
        req["limit"] = json!(4);
        let mut bytes = vec![];
        loop {
            let chunk = call(&app, &reader, "read_page_files", req.clone())
                .await
                .unwrap();
            assert_eq!(chunk["offset"], bytes.len());
            let part = STANDARD
                .decode(chunk["data_base64"].as_str().unwrap())
                .unwrap();
            assert!(!part.is_empty() && part.len() <= 4);
            bytes.extend_from_slice(&part);
            if chunk["next_offset"].is_null() {
                break;
            }
            assert_eq!(chunk["next_offset"], bytes.len());
            assert!(bytes.len() < expected.len());
            req["offset"] = chunk["next_offset"].clone();
        }
        assert_eq!(bytes, expected.as_bytes());
    }
    for actor in [&reader, &owner_agent] {
        assert_eq!(
            call(&app, actor, "read_page_files", files(4))
                .await
                .unwrap_err()
                .status,
            404
        );
        assert_eq!(
            call(&app, actor, "read_page_files", files(5))
                .await
                .unwrap_err()
                .status,
            404
        );
    }
    for actor in [&elsewhere, &no_source] {
        for (op, input) in [
            ("read_page_files", files(2)),
            ("list_versions", page.clone()),
        ] {
            assert!(matches!(
                call(&app, actor, op, input)
                    .await
                    .unwrap_err()
                    .status
                    .as_u16(),
                403 | 404
            ));
        }
    }
    let preview = call(&app, &owner, "withdraw_preview", files(1))
        .await
        .unwrap();
    call(
        &app,
        &owner,
        "withdraw",
        json!({"page_id":id(9),"revision":1,"operation_id":Uuid::new_v4(),
        "reason":"Withdraw an old entry","preconditions":preview["preconditions"]}),
    )
    .await
    .unwrap();
    assert_eq!(
        call(&app, &reader, "read_page_files", files(1))
            .await
            .unwrap_err()
            .status,
        404
    );
    assert_eq!(history(&app, &reader, &page).await[2]["withdrawn"], true);
    sqlx::query("UPDATE item_grants SET role='viewer' WHERE item_id=$1")
        .bind(id(8))
        .execute(&app.pool)
        .await
        .unwrap();
    assert_eq!(
        call(&app, &reader, "read_page_files", files(2))
            .await
            .unwrap_err()
            .status,
        403
    );
    assert_eq!(
        call(&app, &reader, "list_versions", page)
            .await
            .unwrap_err()
            .status,
        403
    );
}
