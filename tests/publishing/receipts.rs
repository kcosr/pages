use super::*;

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
