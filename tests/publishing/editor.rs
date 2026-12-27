use super::*;

async fn personal_bytes(app: &App, owner: &Actor) -> u64 {
    call(app, owner, "storage_usage", json!({})).await.unwrap()["projects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == json!(id(6)))
        .unwrap()["bytes"]
        .as_u64()
        .unwrap()
}

#[tokio::test]
async fn last_private_discard_reclaims_storage_only_through_confirmed_empty_trash() {
    let (pg, app, owner, _) = setup().await;
    sqlx::query("UPDATE site SET allow_empty_trash=true")
        .execute(&pg.owner)
        .await
        .unwrap();
    let initial = personal_bytes(&app, &owner).await;
    let project = json!({"project_id":id(6)});
    let first = call(&app, &owner, "editor_save", create("Private root"))
        .await
        .unwrap();
    let mut replace = update(&first, None, "New content");
    replace["replaces_submission_id"] = first["submission_id"].clone();
    let newer = call(&app, &owner, "editor_save", replace).await.unwrap();
    let parallel = call(
        &app,
        &owner,
        "editor_save",
        update(&first, None, "Other tab"),
    )
    .await
    .unwrap();
    call(&app, &owner, "editor_discard", discard(&newer))
        .await
        .unwrap();
    call(&app, &owner, "editor_get", target(&parallel))
        .await
        .unwrap();
    assert_eq!(
        call(&app, &owner, "empty_preview", project.clone())
            .await
            .unwrap_err()
            .code,
        "trash_empty"
    );
    let retained = personal_bytes(&app, &owner).await;
    assert!(retained > initial);
    let last = discard(&parallel);
    let receipt = call(&app, &owner, "editor_discard", last.clone())
        .await
        .unwrap();
    assert_eq!(
        receipt,
        call(&app, &owner, "editor_discard", last).await.unwrap()
    );
    assert_eq!(personal_bytes(&app, &owner).await, retained);
    let preview = call(&app, &owner, "empty_preview", project.clone())
        .await
        .unwrap();
    assert_eq!(preview["discarded_private_pages"], 1);
    assert_eq!(preview["bytes"], retained - initial);
    assert_eq!(preview["batches"], json!([]));
    assert_eq!(personal_bytes(&app, &owner).await, retained);

    // The other editor has access to a folder only. The owner can recover its
    // quota without seeing private titles, files or draft and page identifiers.
    let editor = secondary(&app).await;
    let mut create_page = create("Secret field notes");
    create_page["parent_id"] = json!(id(8));
    let private = call(&app, &editor, "editor_save", create_page)
        .await
        .unwrap();
    let request = discard(&private);
    let receipt = call(&app, &editor, "editor_discard", request.clone())
        .await
        .unwrap();
    assert_eq!(
        receipt,
        call(&app, &editor, "editor_discard", request.clone())
            .await
            .unwrap()
    );
    sqlx::query("DELETE FROM item_grants WHERE item_id=$1")
        .bind(id(8))
        .execute(&pg.runtime)
        .await
        .unwrap();
    assert_eq!(
        call(&app, &editor, "editor_discard", request)
            .await
            .unwrap_err()
            .status,
        404
    );
    let empty = |preview: &Value| json!({"operation_id":Uuid::new_v4(),"project_id":id(6),"confirmation":preview["confirmation"]});
    assert_eq!(
        call(&app, &owner, "empty_trash", empty(&preview))
            .await
            .unwrap_err()
            .code,
        "preview_stale"
    );
    let trash = call(&app, &owner, "trash_list", project.clone())
        .await
        .unwrap();
    let preview = call(&app, &owner, "empty_preview", project.clone())
        .await
        .unwrap();
    for result in [&trash, &preview] {
        assert_eq!(result["discarded_private_pages"], 2);
        assert_eq!(result["items"], json!([]));
        for key in ["title", "page_id", "submission_id", "manifest_hash"] {
            assert!(!result.to_string().contains(private[key].as_str().unwrap()));
        }
    }
    assert_eq!(
        call(&app, &owner, "drafts", json!({"status":"discarded"}))
            .await
            .unwrap()["items"],
        json!([])
    );
    assert_eq!(
        call(
            &app,
            &owner,
            "trash_preview",
            json!({"item_id":private["page_id"],"expected_version":1})
        )
        .await
        .unwrap_err()
        .status,
        404
    );
    assert!(
        call(&app, &editor, "empty_preview", project.clone())
            .await
            .is_err()
    );
    let result = call(&app, &owner, "empty_trash", empty(&preview))
        .await
        .unwrap();
    assert_eq!(result["removed"], 2);
    assert_eq!(personal_bytes(&app, &owner).await, initial);
    assert_eq!(
        call(&app, &owner, "trash_list", project).await.unwrap()["discarded_private_pages"],
        0
    );
    // Once the collector's grace period expires, the unreferenced blobs
    // from the drafts can go, but the original fixture files must remain.
    sqlx::query("UPDATE blobs SET created_at=now()-interval '2 hours'")
        .execute(&pg.owner)
        .await
        .unwrap();
    let removed: i64 = sqlx::query_scalar("SELECT collect_blobs(64)")
        .fetch_one(&pg.runtime)
        .await
        .unwrap();
    assert_eq!(removed, 4);
    assert_eq!(personal_bytes(&app, &owner).await, initial);
}

#[tokio::test]
async fn trash_keeps_private_discards_out_of_restorable_batches() {
    let (pg, app, owner, _) = setup().await;
    let draft = call(&app, &owner, "editor_save", create("Private only"))
        .await
        .unwrap();
    call(&app, &owner, "editor_discard", discard(&draft))
        .await
        .unwrap();
    let batch: Uuid = sqlx::query_scalar("SELECT id FROM trash_batches WHERE private_discard")
        .fetch_one(&pg.runtime)
        .await
        .unwrap();
    assert_eq!(
        call(&app, &owner, "restore_preview", json!({"batch_id":batch}))
            .await
            .unwrap_err()
            .status,
        404
    );
    let target = json!({"item_id":id(9),"expected_version":1});
    let preview = call(&app, &owner, "trash_preview", target.clone())
        .await
        .unwrap();
    let mut request = target;
    request["confirmation"] = preview["confirmation"].clone();
    request["operation_id"] = json!(Uuid::new_v4());
    call(&app, &owner, "trash", request).await.unwrap();
    let trash = call(&app, &owner, "trash_list", json!({"limit":1}))
        .await
        .unwrap();
    assert_eq!(trash["discarded_private_pages"], 1);
    assert!(trash["next_cursor"].is_null());
    assert_eq!(trash["items"][0]["id"], json!(id(9)));
    let project = json!({"project_id":id(6)});
    assert_eq!(
        call(&app, &owner, "empty_preview", project.clone())
            .await
            .unwrap_err()
            .status,
        404
    );
    sqlx::query("UPDATE site SET allow_empty_trash=true")
        .execute(&pg.owner)
        .await
        .unwrap();
    let impact = call(&app, &owner, "empty_preview", project).await.unwrap();
    assert_eq!(impact["count"], 2);
    assert_eq!(impact["discarded_private_pages"], 1);
    assert_eq!(impact["batches"].as_array().unwrap().len(), 1);
    assert_eq!(impact["batches"][0]["root_id"], json!(id(9)));
    assert!(!impact.to_string().contains(&batch.to_string()));
}

#[tokio::test]
async fn private_work_preserves_edits_until_save_version_and_discard_is_final() {
    let (_pg, app, owner, agent) = setup().await;
    let request = create("Working notes");
    let work = call(&app, &owner, "editor_save", request.clone())
        .await
        .unwrap();
    assert_eq!(work["status"], "working");
    assert!(work["version_no"].is_null());
    assert_eq!(work["base_activation"], 0);
    assert_eq!(work["activation_no"], 0);
    assert!(work["version_url"].is_null());
    assert_eq!(
        call(&app, &owner, "editor_save", request).await.unwrap(),
        work
    );
    let loaded = call(&app, &owner, "editor_get", target(&work))
        .await
        .unwrap();
    assert_eq!(loaded["files"].as_array().unwrap().len(), 2);
    assert_eq!(
        call(&app, &owner, "editor_files", target(&work))
            .await
            .unwrap()["files"],
        loaded["files"]
    );
    assert_eq!(
        call(&app, &owner, "version_detail", target(&work))
            .await
            .unwrap_err()
            .status,
        404
    );
    for operation in [
        "editor_get",
        "editor_files",
        "version_detail",
        "submission_files",
        "get_submission",
    ] {
        let error = call(&app, &agent, operation, target(&work))
            .await
            .unwrap_err();
        assert!(matches!(error.status.as_u16(), 403 | 404), "{operation}");
    }
    assert_eq!(
        call(&app, &agent, "create_version", update(&work, None, "Agent"))
            .await
            .unwrap_err()
            .status,
        404
    );
    let mut replace = update(&work, None, "Rewritten");
    replace["replaces_submission_id"] = work["submission_id"].clone();
    let newer = call(&app, &owner, "editor_save", replace.clone())
        .await
        .unwrap();
    assert_ne!(newer["submission_id"], work["submission_id"]);
    replace["operation_id"] = json!(Uuid::new_v4());
    assert!(call(&app, &owner, "editor_save", replace).await.is_err());
    assert_eq!(
        call(&app, &owner, "editor_get", target(&work))
            .await
            .unwrap_err()
            .status,
        404
    );
    let list = call(&app, &owner, "drafts", json!({"status":"working"}))
        .await
        .unwrap();
    assert_eq!(list["items"].as_array().unwrap().len(), 1);
    assert_eq!(list["items"][0]["submission_id"], newer["submission_id"]);

    let mut stale = editor_version(&newer, false);
    stale["manifest_hash"] = work["manifest_hash"].clone();
    assert_eq!(
        call(&app, &owner, "editor_version", stale)
            .await
            .unwrap_err()
            .status,
        409
    );
    assert_eq!(
        call(&app, &agent, "editor_version", editor_version(&newer, true))
            .await
            .unwrap_err()
            .status,
        403
    );
    let promote = editor_version(&newer, false);
    let saved = call(&app, &owner, "editor_version", promote.clone())
        .await
        .unwrap();
    assert_eq!(saved["status"], "saved");
    assert_eq!(saved["version_no"], 1);
    assert_eq!(saved["manifest_hash"], newer["manifest_hash"]);
    assert!(saved["active_version"].is_null());
    assert_eq!(
        call(&app, &owner, "editor_version", promote).await.unwrap(),
        saved
    );
    assert_eq!(
        call(&app, &owner, "editor_get", target(&newer))
            .await
            .unwrap_err()
            .status,
        404
    );
    let spare = call(
        &app,
        &owner,
        "editor_save",
        update(&work, None, "Disposable"),
    )
    .await
    .unwrap();
    let list = call(&app, &owner, "drafts", json!({})).await.unwrap();
    assert_eq!(list["items"].as_array().unwrap().len(), 2);
    let mut request = json!({"limit":1});
    for draft in list["items"].as_array().unwrap() {
        let page = call(&app, &owner, "drafts", request.clone()).await.unwrap();
        assert_eq!(page["items"], json!([draft]));
        request["cursor"] = page["next_cursor"].clone();
    }
    assert!(request["cursor"].is_null());
    assert!(
        call(&app, &owner, "discard_version", discard(&spare))
            .await
            .is_err()
    );
    assert!(
        call(&app, &owner, "editor_discard", discard(&saved))
            .await
            .is_err()
    );
    call(&app, &owner, "editor_discard", discard(&spare))
        .await
        .unwrap();
    assert_eq!(
        call(&app, &owner, "editor_get", target(&spare))
            .await
            .unwrap_err()
            .status,
        404
    );
    let last = call(&app, &owner, "editor_save", update(&work, None, "Current"))
        .await
        .unwrap();
    let live = call(&app, &owner, "editor_version", editor_version(&last, true))
        .await
        .unwrap();
    assert_eq!(live["status"], "active");
    assert_eq!(live["version_no"], 2);
    assert_eq!(live["active_version"], 2);
    assert_eq!(live["activation_no"], 1);
    assert_eq!(status(&app, &owner, &saved).await["status"], "saved");
    assert_eq!(history(&app, &owner, &saved).await.len(), 2);
    let body: String = sqlx::query_scalar("SELECT body FROM page_text WHERE page_id=$1")
        .bind(parse::<Uuid>(&work["page_id"]).unwrap())
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(body, "Current");
}

#[tokio::test]
async fn even_an_owner_cannot_read_or_take_over_another_editors_private_work() {
    let (_pg, app, owner, _) = setup().await;
    let editor = secondary(&app).await;
    let page = json!({"page_id":id(9)});
    let private = call(
        &app,
        &editor,
        "editor_save",
        update(&page, Some(1), "Confidential"),
    )
    .await
    .unwrap();
    for op in [
        "editor_get",
        "editor_files",
        "version_detail",
        "get_submission",
        "submission_files",
    ] {
        assert_eq!(
            call(&app, &owner, op, target(&private))
                .await
                .unwrap_err()
                .status,
            404,
            "{op}"
        );
    }
    assert_eq!(
        call(&app, &owner, "drafts", json!({"status":"working"}))
            .await
            .unwrap()["items"],
        json!([])
    );
    let mut take_over = update(&page, Some(1), "Replacement");
    take_over["replaces_submission_id"] = private["submission_id"].clone();
    for (op, input) in [
        ("editor_save", take_over),
        ("editor_version", editor_version(&private, false)),
        ("editor_version", editor_version(&private, true)),
        ("editor_discard", discard(&private)),
        ("discard_version", discard(&private)),
    ] {
        assert!(call(&app, &owner, op, input).await.is_err(), "{op}");
    }
    assert_eq!(
        call(&app, &editor, "editor_get", target(&private))
            .await
            .unwrap()["status"],
        "working"
    );
    assert_eq!(history(&app, &owner, &page).await.len(), 1);
    let visible = call(
        &app,
        &editor,
        "editor_version",
        editor_version(&private, false),
    )
    .await
    .unwrap();
    let shown = detail(&app, &owner, &visible).await;
    assert_eq!(shown["can_activate"], true);
    assert_eq!(shown["can_edit"], true);
    assert_eq!(shown["version_no"], 2);
    let text = shown["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["path"] == "index.html")
        .unwrap();
    assert_eq!(text["new_text"], "Confidential");
    assert_eq!(history(&app, &owner, &page).await.len(), 2);
}

#[tokio::test]
async fn editor_rebase_detects_an_intervening_activation_and_is_atomic() {
    let (_pg, app, owner, agent) = setup().await;
    let page = active_page(&app, &agent, &owner, create("Working rebase")).await;
    let mut request = update(&page, Some(1), "Edited locally");
    request["expected_activation"] = json!(1);
    let mine = call(&app, &owner, "editor_save", request.clone())
        .await
        .unwrap();
    assert_eq!(mine["base_activation"], 1);
    call(
        &app,
        &agent,
        "create_version",
        update(&page, Some(1), "Another version"),
    )
    .await
    .unwrap();
    activate(&app, &owner, &page, 2, 1).await;
    let save = editor_version(&mine, true);
    assert_eq!(
        call(&app, &owner, "editor_version", save.clone())
            .await
            .unwrap_err()
            .code,
        "active_version_conflict"
    );
    activate(&app, &owner, &page, 1, 2).await;
    // The active version number matches the original now, but an unsaved
    // editor change still needs an explicit rebase across two activations.
    assert_eq!(
        call(&app, &owner, "editor_version", save)
            .await
            .unwrap_err()
            .code,
        "active_version_conflict"
    );
    request["operation_id"] = json!(Uuid::new_v4());
    request["replaces_submission_id"] = mine["submission_id"].clone();
    assert_eq!(
        call(&app, &owner, "editor_save", request.clone())
            .await
            .unwrap_err()
            .code,
        "active_version_conflict"
    );
    assert_eq!(history(&app, &owner, &page).await.len(), 2);
    let current = call(&app, &owner, "editor_get", target(&mine))
        .await
        .unwrap();
    assert_eq!(current["activation_no"], 3);
    assert_eq!(current["base_activation"], 1);
    request["expected_activation"] = current["activation_no"].clone();
    request["operation_id"] = json!(Uuid::new_v4());
    let rebased = call(&app, &owner, "editor_save", request).await.unwrap();
    assert_eq!(rebased["base_activation"], 3);
    let saved = call(
        &app,
        &owner,
        "editor_version",
        editor_version(&rebased, true),
    )
    .await
    .unwrap();
    assert_eq!(saved["version_no"], 3);
    assert_eq!(saved["activation_no"], 4);
    assert_eq!(saved["manifest_hash"], mine["manifest_hash"]);
    assert_eq!(history(&app, &owner, &page).await.len(), 3);
}

#[tokio::test]
async fn discarding_is_limited_to_unactivated_versions_by_the_author_or_owner() {
    let (_pg, app, owner, agent) = setup().await;
    let editor = secondary(&app).await;
    let page = json!({"page_id":id(9)});
    let agent_version = call(
        &app,
        &agent,
        "create_version",
        update(&page, Some(1), "Agent source"),
    )
    .await
    .unwrap();
    let foreign = detail(&app, &editor, &agent_version).await;
    assert_eq!(foreign["can_activate"], true);
    assert_eq!(foreign["can_discard"], false);
    for unauthorized in [&agent, &editor] {
        assert!(matches!(
            call(
                &app,
                unauthorized,
                "discard_version",
                discard(&agent_version)
            )
            .await
            .unwrap_err()
            .status
            .as_u16(),
            403 | 404
        ));
    }
    let request = discard(&agent_version);
    let removed = call(&app, &owner, "discard_version", request.clone())
        .await
        .unwrap();
    assert_eq!(
        call(&app, &owner, "discard_version", request)
            .await
            .unwrap(),
        removed
    );
    let tombstone = status(&app, &agent, &agent_version).await;
    assert_eq!(tombstone["status"], "discarded");
    assert_eq!(tombstone["can_activate"], false);
    assert_eq!(tombstone["can_edit"], false);
    assert_eq!(
        call(&app, &editor, "get_submission", target(&agent_version))
            .await
            .unwrap_err()
            .status,
        404
    );
    assert_eq!(
        call(&app, &owner, "submission_files", target(&agent_version))
            .await
            .unwrap_err()
            .status,
        404
    );
    assert!(
        call(&app, &owner, "activate_version", activation(&page, 2, 1))
            .await
            .is_err()
    );
    assert!(
        call(
            &app,
            &owner,
            "read_page_files",
            json!({"page_id":id(9),"version_no":2})
        )
        .await
        .is_err()
    );
    assert_eq!(history(&app, &owner, &page).await.len(), 1);

    let own = call(
        &app,
        &editor,
        "create_version",
        update(&page, Some(1), "Editor source"),
    )
    .await
    .unwrap();
    assert_eq!(own["version_no"], 3);
    assert_eq!(detail(&app, &editor, &own).await["can_discard"], true);
    call(&app, &editor, "discard_version", discard(&own))
        .await
        .unwrap();
    assert_eq!(status(&app, &editor, &own).await["status"], "discarded");
    let list = call(&app, &owner, "drafts", json!({"status":"discarded"}))
        .await
        .unwrap();
    assert_eq!(list["items"].as_array().unwrap().len(), 2);
    let next = call(
        &app,
        &editor,
        "create_version",
        update(&page, Some(1), "Visible"),
    )
    .await
    .unwrap();
    assert_eq!(next["version_no"], 4);
    activate(&app, &editor, &page, 4, 1).await;
    for version in [
        &next,
        &status(&app, &owner, &json!({"submission_id":id(12)})).await,
    ] {
        assert!(
            call(&app, &owner, "discard_version", discard(version))
                .await
                .is_err()
        );
    }
    assert_eq!(history(&app, &owner, &page).await.len(), 2);
}

#[tokio::test]
async fn competing_save_and_activate_keeps_the_other_draft_without_numbering_it() {
    let (_pg, app, owner, agent) = setup().await;
    let page = active_page(&app, &agent, &owner, create("Atomic save")).await;
    let first = call(
        &app,
        &owner,
        "editor_save",
        update(&page, Some(1), "First edit"),
    )
    .await
    .unwrap();
    let second = call(
        &app,
        &owner,
        "editor_save",
        update(&page, Some(1), "Second edit"),
    )
    .await
    .unwrap();
    let (a, b) = tokio::join!(
        call(&app, &owner, "editor_version", editor_version(&first, true)),
        call(
            &app,
            &owner,
            "editor_version",
            editor_version(&second, true)
        ),
    );
    let (saved, working, error) = match (a, b) {
        (Ok(saved), Err(error)) => (saved, &second, error),
        (Err(error), Ok(saved)) => (saved, &first, error),
        _ => panic!("exactly one editor may commit through the original active version"),
    };
    assert_eq!(error.code, "active_version_conflict");
    assert_eq!(saved["version_no"], 2);
    assert_eq!(saved["activation_no"], 2);
    assert_eq!(saved["status"], "active");
    let resumed = call(&app, &owner, "editor_get", target(working))
        .await
        .unwrap();
    assert_eq!(resumed["manifest_hash"], working["manifest_hash"]);
    assert!(resumed["version_no"].is_null());
    assert_eq!(resumed["base_activation"], 1);
    assert_eq!(resumed["activation_no"], 2);
    assert_eq!(history(&app, &owner, &page).await.len(), 2);
    let next = call(
        &app,
        &owner,
        "create_version",
        update(&page, Some(2), "Third change"),
    )
    .await
    .unwrap();
    assert_eq!(next["version_no"], 3);
}
