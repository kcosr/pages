use super::*;

#[tokio::test]
async fn concurrent_receipts_and_replays_survive_activation_and_token_rotation() {
    let (pg, app, owner, agent) = setup().await;
    let input = create("Exactly once");
    let (a, b) = tokio::join!(
        call(&app, &agent, "create_page", input.clone()),
        call(&app, &agent, "create_page", input.clone())
    );
    let page = a.unwrap();
    assert_eq!(b.unwrap(), page);
    assert_eq!(page["status"], "saved");
    activate(&app, &owner, &page, 1, 0).await;
    let request = update(&page, Some(1), "new version");
    let draft = call(&app, &agent, "create_version", request.clone())
        .await
        .unwrap();
    let change = activation(&page, 2, 1);
    let (a, b) = tokio::join!(
        call(&app, &owner, "activate_version", change.clone()),
        call(&app, &owner, "activate_version", change.clone())
    );
    let original = a.unwrap();
    assert_eq!(b.unwrap(), original);
    assert_eq!(original["activation_no"], 2);
    // Replaying either operation after rollback must return its original
    // receipt without changing the active version or allocating a new one.
    activate(&app, &owner, &page, 1, 2).await;
    assert_eq!(
        call(&app, &owner, "activate_version", change)
            .await
            .unwrap(),
        original
    );
    assert_eq!(status(&app, &owner, &page).await["activation_no"], 3);
    assert_eq!(history(&app, &owner, &page).await.len(), 2);
    let mut changed = request.clone();
    changed["message"] = json!("changed request");
    assert_eq!(
        call(&app, &agent, "create_version", changed)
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
        call(&app, &agent, "create_version", request.clone())
            .await
            .unwrap_err()
            .status,
        401
    );
    sqlx::query("INSERT INTO credentials(id,user_id,kind,label,secret_hash,security_version,scopes,expires_at)
         VALUES($1,$2,'agent','Rotated',sha256('new'::bytea),1,$3,now()+interval '1 hour')")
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
        call(&app, &rotated, "create_version", request)
            .await
            .unwrap(),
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
    assert_eq!(state["status"], "previous");
    assert_eq!(state["version_no"], 2);
    assert_eq!(state["active_version"], 1);
    assert_eq!(state["activation_no"], 3);
    let audit_count: i64 = sqlx::query_scalar("SELECT count(*) FROM audit_events WHERE item_id=$1")
        .bind(parse::<Uuid>(&page["page_id"]).unwrap())
        .fetch_one(&pg.runtime)
        .await
        .unwrap();
    assert_eq!(audit_count, 5);
}

#[tokio::test]
async fn receipt_hides_inaccessible_ancestors_after_grant_change() {
    let (pg, app, owner, _) = setup().await;
    sqlx::query("UPDATE project_members SET role='editor' WHERE project_id=$1")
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
    let user = secondary(&app).await;
    let author = token(&app, &user, id(7), &["submit"]).await;
    let mut req = create("Team notes");
    req["project_id"] = json!(id(7));
    req["parent_id"] = json!(id(81));
    let mut initial = call(&app, &author, "create_page", req.clone())
        .await
        .unwrap();
    assert_eq!(initial["status"], "saved");
    assert_eq!(initial["project_id"], json!(id(7)));
    assert_eq!(initial["parent_id"], json!(id(81)));
    activate(&app, &owner, &initial, 1, 0).await;
    let page = parse::<Uuid>(&initial["page_id"]).unwrap();
    sqlx::query("INSERT INTO item_grants(item_id,principal_id,role) VALUES($1,$2,'editor')")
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
