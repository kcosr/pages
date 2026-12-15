use super::*;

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
async fn private_working_copy_cannot_be_read_or_replaced_even_by_a_project_owner() {
    let (_pg, app, owner, _agent) = setup().await;
    let author = secondary(&app).await;
    let page = json!({"page_id":id(9)});
    let private = call(
        &app,
        &author,
        "editor_save",
        update(&page, Some(1), "confidential"),
    )
    .await
    .unwrap();
    let get = json!({"submission_id":private["submission_id"]});
    for op in [
        "editor_get",
        "editor_files",
        "get_submission",
        "submission_files",
        "review",
    ] {
        assert_eq!(
            call(&app, &owner, op, get.clone())
                .await
                .unwrap_err()
                .status,
            404,
            "{op}"
        );
    }
    let items = call(&app, &owner, "drafts", json!({"status":"working"}))
        .await
        .unwrap();
    assert_eq!(items["items"], json!([]));
    let mut replace = update(&page, Some(1), "unauthorized");
    replace["replaces_submission_id"] = private["submission_id"].clone();
    let mut submit = json!({"submission_id":private["submission_id"],"operation_id":Uuid::new_v4(),"manifest_hash":private["manifest_hash"]});
    let mut discard = get.clone();
    discard["operation_id"] = json!(Uuid::new_v4());
    for (op, input) in [
        ("editor_save", replace),
        ("editor_submit", submit.clone()),
        ("editor_discard", discard),
        ("publish", decision(&private)),
        ("reject", decision(&private)),
    ] {
        let denied = call(&app, &owner, op, input).await.unwrap_err();
        assert!(
            matches!(denied.status.as_u16(), 404 | 409),
            "{op}: {}",
            denied.code
        );
    }
    let existing = call(
        &app,
        &owner,
        "update_page",
        update(&page, Some(1), "independent proposal"),
    )
    .await
    .unwrap();
    submit["supersedes_pending_id"] = existing["submission_id"].clone();
    assert_eq!(
        call(&app, &author, "editor_submit", submit.clone())
            .await
            .unwrap_err()
            .code,
        "review_stale"
    );
    assert_eq!(review(&app, &owner, &existing).await["status"], "pending");
    assert_eq!(
        call(&app, &author, "editor_get", get.clone())
            .await
            .unwrap()["status"],
        "working"
    );
    submit
        .as_object_mut()
        .unwrap()
        .remove("supersedes_pending_id");
    submit["operation_id"] = json!(Uuid::new_v4());
    assert_eq!(
        call(&app, &author, "editor_submit", submit).await.unwrap()["status"],
        "pending"
    );
    let now_visible = review(&app, &owner, &private).await;
    assert_eq!(now_visible["can_publish"], true);
    assert_eq!(
        now_visible["files"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["path"] == "index.html")
            .unwrap()["new_text"],
        "confidential"
    );
}

#[tokio::test]
async fn rebasing_a_working_copy_uses_the_latest_locked_head_and_exact_previous_draft() {
    let (_pg, app, owner, agent) = setup().await;
    let page = call(&app, &agent, "create_page", create("Working rebase"))
        .await
        .unwrap();
    let mine = call(&app, &owner, "editor_save", update(&page, Some(1), "mine"))
        .await
        .unwrap();
    let live = call(&app, &agent, "update_page", update(&page, Some(1), "live"))
        .await
        .unwrap();
    call(
        &app,
        &owner,
        "publish",
        decision(&review(&app, &owner, &live).await),
    )
    .await
    .unwrap();
    let save = |base: i64| {
        let mut input = update(&page, Some(base), "resolved text");
        input["replaces_submission_id"] = mine["submission_id"].clone();
        input
    };
    assert_eq!(
        call(&app, &owner, "editor_save", save(1))
            .await
            .unwrap_err()
            .code,
        "revision_conflict"
    );
    let original = json!({"submission_id":mine["submission_id"]});
    let saved = call(&app, &owner, "editor_get", original.clone())
        .await
        .unwrap();
    assert_eq!(saved["base_revision"], 1);
    assert_eq!(saved["live_revision"], 2);
    let wrong=call(&app,&owner,"editor_submit",json!({"operation_id":Uuid::new_v4(),"submission_id":mine["submission_id"],"manifest_hash":mine["manifest_hash"]})).await.unwrap_err();
    assert_eq!(wrong.code, "revision_conflict");
    let (a, b) = tokio::join!(
        call(&app, &owner, "editor_save", save(2)),
        call(&app, &owner, "editor_save", save(2))
    );
    let rebased = match (a, b) {
        (Ok(saved), Err(e)) | (Err(e), Ok(saved)) => {
            assert_eq!(e.code, "review_stale");
            saved
        }
        _ => panic!("Only one replacement may claim the selected private draft"),
    };
    assert_eq!(rebased["base_revision"], 2);
    assert_eq!(rebased["status"], "working");
    assert_eq!(rebased["page_id"], page["page_id"]);
    assert_eq!(
        call(&app, &owner, "editor_get", original)
            .await
            .unwrap_err()
            .status,
        404
    );
    let pending=call(&app,&owner,"editor_submit",json!({"operation_id":Uuid::new_v4(),"submission_id":rebased["submission_id"],"manifest_hash":rebased["manifest_hash"]})).await.unwrap();
    let diff = review(&app, &owner, &pending).await;
    assert_eq!(diff["files"][1]["old_text"], "live");
    assert_eq!(diff["files"][1]["new_text"], "resolved text");
}
