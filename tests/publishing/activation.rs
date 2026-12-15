use super::*;

#[tokio::test]
async fn racing_saves_allocate_unique_versions_and_only_one_activation_wins() {
    let (_pg, app, owner, agent) = setup().await;
    let page = active_page(&app, &agent, &owner, create("Race log")).await;
    let (a, b) = tokio::join!(
        call(&app, &agent, "create_version", update(&page, Some(1), "A")),
        call(&app, &owner, "create_version", update(&page, Some(1), "B"))
    );
    let mut saved = [a.unwrap(), b.unwrap()];
    saved.sort_by_key(|v| v["version_no"].as_i64().unwrap());
    assert_eq!(saved[0]["version_no"], 2);
    assert_eq!(saved[1]["version_no"], 3);
    assert_ne!(saved[0]["submission_id"], saved[1]["submission_id"]);
    for version in &saved {
        assert_eq!(version["active_version"], 1);
        assert_eq!(version["status"], "saved");
    }
    let (a, b) = tokio::join!(
        call(&app, &owner, "activate_version", activation(&page, 2, 1)),
        call(&app, &owner, "activate_version", activation(&page, 3, 1)),
    );
    let (winner, loser, conflict) = match (a, b) {
        (Ok(_), Err(error)) => (2, 3, error),
        (Err(error), Ok(_)) => (3, 2, error),
        _ => panic!("exactly one activation must commit"),
    };
    assert_eq!(conflict.code, "activation_conflict");
    let index = |version: i64| &saved[(version - 2) as usize];
    assert_eq!(
        status(&app, &owner, index(winner)).await["status"],
        "active"
    );
    assert_eq!(status(&app, &owner, index(loser)).await["status"], "saved");
    // A new operation key cannot reactivate the already active version.
    assert_eq!(
        call(
            &app,
            &owner,
            "activate_version",
            activation(&page, winner, 2)
        )
        .await
        .unwrap_err()
        .code,
        "activation_conflict"
    );
    activate(&app, &owner, &page, 1, 2).await;
    // v1 is live again, but a stale action from when it was first active
    // cannot overwrite the intervening decisions.
    let stale = activation(&page, loser, 1);
    assert_eq!(
        call(&app, &owner, "activate_version", stale)
            .await
            .unwrap_err()
            .code,
        "activation_conflict"
    );
    activate(&app, &owner, &page, loser, 3).await;
    assert_eq!(history(&app, &owner, &page).await.len(), 3);
    let events = call(
        &app,
        &owner,
        "activations",
        json!({"page_id":page["page_id"]}),
    )
    .await
    .unwrap();
    assert_eq!(events["items"].as_array().unwrap().len(), 4);
}

#[tokio::test]
async fn queued_activation_rechecks_editor_access_and_author_security() {
    let (_pg, app, owner, agent) = setup().await;
    let editor = secondary(&app).await;
    let candidate = call(
        &app,
        &agent,
        "create_version",
        update(&json!({"page_id":id(9)}), Some(1), "New"),
    )
    .await
    .unwrap();
    let seen = detail(&app, &editor, &candidate).await;
    assert_eq!(seen["can_activate"], true);
    assert!(seen["project_id"].is_null());
    assert_eq!(seen["audience"]["grant_count"], 1);
    assert_eq!(seen["audience"]["grants"], json!([]));
    let attempt = || {
        let (app, who, change) = (app.clone(), editor.clone(), activation(&candidate, 2, 1));
        tokio::spawn(async move { call(&app, &who, "activate_version", change).await })
    };

    let mut tx = app.pool.begin().await.unwrap();
    let pid = sqlx::query_scalar("SELECT pg_backend_pid() FROM projects WHERE id=$1 FOR UPDATE")
        .bind(id(6))
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    let activation = attempt();
    wait_until_blocked(&app, pid).await;
    sqlx::query("UPDATE item_grants SET role='viewer' WHERE item_id=$1")
        .bind(id(8))
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert!(matches!(
        activation.await.unwrap().unwrap_err().status.as_u16(),
        403 | 404
    ));
    for (op, input) in [
        ("version_detail", target(&candidate)),
        ("submission_files", target(&candidate)),
        ("list_versions", json!({"page_id":id(9)})),
        ("read_page_files", json!({"page_id":id(9),"version_no":2})),
        (
            "create_version",
            update(&candidate, Some(1), "No permission"),
        ),
    ] {
        let error = call(&app, &editor, op, input).await.unwrap_err();
        assert!(matches!(error.status.as_u16(), 403 | 404), "{op}");
    }
    sqlx::query("UPDATE item_grants SET role='editor' WHERE item_id=$1")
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
    let next = attempt();
    wait_until_blocked(&app, pid).await;
    sqlx::query("UPDATE credentials SET revoked_at=now(),revocation_reason='security' WHERE id=$1")
        .bind(id(5))
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let blocked = next.await.unwrap().unwrap_err();
    assert_eq!(blocked.status, 403);
    assert_eq!(blocked.code, "author_blocked");
    let seen = detail(&app, &owner, &candidate).await;
    assert_eq!(seen["status"], "saved");
    assert_eq!(seen["can_activate"], false);
    assert_eq!(seen["active_version"], 1);
    assert_eq!(seen["activation_no"], 1);
    // A human can still roll back to the already public first version, even
    // though it was originally supplied by the same now-revoked agent.
    let new = call(
        &app,
        &owner,
        "create_version",
        update(&candidate, Some(1), "Human replacement"),
    )
    .await
    .unwrap();
    activate(&app, &editor, &new, 3, 1).await;
    activate(&app, &editor, &new, 1, 2).await;
}

#[tokio::test]
async fn routine_token_rotation_does_not_block_a_human_activation() {
    let (_pg, app, owner, agent) = setup().await;
    let page = call(&app, &agent, "create_page", create("Imported"))
        .await
        .unwrap();
    sqlx::query("UPDATE credentials SET revoked_at=now(),revocation_reason='rotation' WHERE id=$1")
        .bind(agent.credential_id)
        .execute(&app.pool)
        .await
        .unwrap();
    assert_eq!(
        call(&app, &agent, "activate_version", activation(&page, 1, 0))
            .await
            .unwrap_err()
            .status,
        401
    );
    assert_eq!(detail(&app, &owner, &page).await["can_activate"], true);
    activate(&app, &owner, &page, 1, 0).await;
}

#[tokio::test]
async fn first_activation_can_be_retried_after_resolving_a_title_collision() {
    let (_pg, app, owner, agent) = setup().await;
    let saved = call(&app, &agent, "create_page", create("Same title"))
        .await
        .unwrap();
    let other = active_page(&app, &agent, &owner, create("Same title")).await;
    let conflict = call(&app, &owner, "activate_version", activation(&saved, 1, 0))
        .await
        .unwrap_err();
    assert_eq!(conflict.code, "title_unavailable");
    let seen = detail(&app, &owner, &saved).await;
    assert_eq!(seen["activation_no"], 0);
    assert_eq!(seen["status"], "saved");
    call(
        &app,
        &owner,
        "rename_item",
        json!({"item_id":saved["page_id"],"title":"Renamed",
        "expected_version":seen["expected_version"],"operation_id":Uuid::new_v4()}),
    )
    .await
    .unwrap();
    let published = activate(&app, &owner, &saved, 1, 0).await;
    assert_eq!(published["page_id"], saved["page_id"]);
    assert_ne!(published["page_id"], other["page_id"]);
    assert_eq!(published["title"], "Renamed");
    assert_eq!(published["submission_id"], saved["submission_id"]);
}
