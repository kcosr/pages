use super::*;

async fn project_policy(app: &App, owner: &Actor, project: Uuid, policy: &str) -> Value {
    let current = call(app, owner, "project_policy", json!({"project_id":project}))
        .await
        .unwrap();
    let write = || {
        json!({"project_id":project,"access_version":current["access_version"],
        "policy":policy,"operation_id":Uuid::new_v4()})
    };
    let result = call(app, owner, "set_project_policy", write())
        .await
        .unwrap();
    assert_eq!(result["policy"], policy);
    assert_eq!(
        call(app, owner, "set_project_policy", write())
            .await
            .unwrap_err()
            .status,
        409
    );
    result
}

async fn effective(app: &App, owner: &Actor, item: Uuid) -> Value {
    call(app, owner, "item_policy", json!({"item_id":item}))
        .await
        .unwrap()
}

async fn item_policy(app: &App, owner: &Actor, item: Uuid, policy: &str) -> Value {
    let current = effective(app, owner, item).await;
    let change = || {
        json!({"operation_id":Uuid::new_v4(),"item_id":item,
        "policy":policy,"access_version":current["access_version"]})
    };
    let result = call(app, owner, "set_item_policy", change()).await.unwrap();
    assert_eq!(result["policy"], policy);
    assert_eq!(
        call(app, owner, "set_item_policy", change())
            .await
            .unwrap_err()
            .status,
        409
    );
    result
}

async fn team_ceiling(app: &App, admin: &Actor, allow: bool) {
    let current = call(app, admin, "activation_policy", json!({}))
        .await
        .unwrap();
    let set = || {
        json!({"operation_id":Uuid::new_v4(),"policy_version":current["policy_version"],
        "allow_team_activation":allow})
    };
    let next = call(app, admin, "set_activation_policy", set())
        .await
        .unwrap();
    assert_eq!(next["allow_team_activation"], allow);
    assert_eq!(
        next["policy_version"],
        current["policy_version"].as_i64().unwrap() + 1
    );
    assert_eq!(
        call(app, admin, "set_activation_policy", set())
            .await
            .unwrap_err()
            .status,
        409
    );
}

async fn denied(app: &App, who: &Actor, version: &Value) {
    let request = activation(
        version,
        version["version_no"].as_i64().unwrap(),
        version["activation_no"].as_i64().unwrap(),
    );
    let error = call(app, who, "activate_version", request)
        .await
        .unwrap_err();
    assert_eq!(error.status, 403, "{}", error.code);
    assert_eq!(error.code, "activation_denied");
}

#[tokio::test]
async fn nearest_policy_applies_to_unactivated_pages_and_is_rechecked_at_activation() {
    let (_pg, app, owner, agent) = setup().await;
    let mut req = create("Nightly forecast");
    req["parent_id"] = json!(id(8));
    let first = call(&app, &agent, "create_page", req).await.unwrap();
    let page: Uuid = parse(&first["page_id"]).unwrap();
    let initial = effective(&app, &owner, page).await;
    assert_eq!(initial["policy"], "inherit");
    assert_eq!(initial["effective"], "human");
    assert_eq!(initial["team_blocked"], false);
    denied(&app, &agent, &first).await;

    // Owner changes at each level must apply to the same saved version.
    project_policy(&app, &owner, id(6), "allow").await;
    let by_project = effective(&app, &owner, page).await;
    assert_eq!(by_project["effective"], "allow");
    assert_eq!(by_project["source"], "My pages");
    item_policy(&app, &owner, id(8), "human").await;
    let folder = effective(&app, &owner, page).await;
    assert_eq!(folder["effective"], "human");
    assert_eq!(folder["source"], "Guides");
    denied(&app, &agent, &first).await;
    let direct = item_policy(&app, &owner, page, "allow").await;
    assert_eq!(direct["effective"], "allow");
    assert_eq!(direct["source"], "Nightly forecast");
    activate(&app, &agent, &first, 1, 0).await;

    // A permitted credential still has to take the second step explicitly.
    let second = call(
        &app,
        &agent,
        "create_version",
        update(&first, Some(1), "Night 2"),
    )
    .await
    .unwrap();
    assert_eq!(second["status"], "saved");
    assert_eq!(second["active_version"], 1);
    item_policy(&app, &owner, page, "inherit").await;
    denied(&app, &agent, &second).await;
    item_policy(&app, &owner, id(8), "inherit").await;
    activate(&app, &agent, &second, 2, 1).await;
    let events = call(&app, &owner, "activations", json!({"page_id":page}))
        .await
        .unwrap();
    assert_eq!(events["items"][0]["agent"], true);
    assert_eq!(events["items"][0]["credential"], second["credential"]);

    // The team-wide prohibition cannot prevent a personal owner (including
    // one without administrator rights) enabling their own project.
    let other = secondary(&app).await;
    let project: Uuid =
        sqlx::query_scalar("SELECT id FROM projects WHERE owner_id=$1 AND NOT shared")
            .bind(other.user_id)
            .fetch_one(&app.pool)
            .await
            .unwrap();
    let other_agent = token(&app, &other, project, &["submit", "activate"]).await;
    let mut req = create("My private report");
    req["project_id"] = json!(project);
    let saved = call(&app, &other_agent, "create_page", req).await.unwrap();
    denied(&app, &other_agent, &saved).await;
    project_policy(&app, &other, project, "allow").await;
    activate(&app, &other_agent, &saved, 1, 0).await;
}

#[tokio::test]
async fn activation_intersects_editor_role_team_ceiling_project_and_scopes() {
    let (_pg, app, owner, personal) = setup().await;
    let editor = secondary(&app).await;
    let project = id(7);
    let team = token(
        &app,
        &editor,
        project,
        &["submit", "activate", "source", "browse"],
    )
    .await;
    let mut req = create("Team report");
    req["project_id"] = json!(project);
    let policy = call(&app, &owner, "activation_policy", json!({}))
        .await
        .unwrap();
    assert_eq!(policy["allow_team_activation"], false);
    assert_eq!(
        call(&app, &editor, "activation_policy", json!({}))
            .await
            .unwrap_err()
            .status,
        403
    );
    assert_eq!(
        call(&app, &team, "create_page", req.clone())
            .await
            .unwrap_err()
            .status,
        403
    );
    assert!(matches!(
        call(&app, &personal, "create_page", req.clone())
            .await
            .unwrap_err()
            .status
            .as_u16(),
        403 | 404
    ));
    sqlx::query("UPDATE project_members SET role='editor' WHERE project_id=$1 AND principal_id=$2")
        .bind(project)
        .bind(id(3))
        .execute(&app.pool)
        .await
        .unwrap();
    let saved = call(&app, &team, "create_page", req).await.unwrap();
    let page: Uuid = parse(&saved["page_id"]).unwrap();
    let audience = &detail(&app, &owner, &saved).await["audience"];
    assert_eq!(audience["grant_count"], 2);
    assert_eq!(audience["grants"][0], json!({"role":"owner","name":"Ada"}));
    denied(&app, &team, &saved).await;
    project_policy(&app, &owner, project, "allow").await;
    let blocked = effective(&app, &owner, page).await;
    assert_eq!(blocked["team_blocked"], true);
    assert_eq!(blocked["effective"], "human");
    denied(&app, &team, &saved).await;
    let change = json!({"project_id":project,"operation_id":Uuid::new_v4(),
        "access_version":blocked["access_version"],"policy":"human"});
    for who in [&editor, &team] {
        assert_eq!(
            call(&app, who, "set_project_policy", change.clone())
                .await
                .unwrap_err()
                .status,
            403
        );
    }
    team_ceiling(&app, &owner, true).await;
    assert_eq!(effective(&app, &owner, page).await["effective"], "allow");
    activate(&app, &team, &saved, 1, 0).await;
    let second = call(
        &app,
        &team,
        "create_version",
        update(&saved, Some(1), "Team update"),
    )
    .await
    .unwrap();
    team_ceiling(&app, &owner, false).await;
    denied(&app, &team, &second).await;
    // A human Editor can still activate the version while agents cannot.
    activate(&app, &editor, &second, 2, 1).await;
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM audit_events WHERE event='set_activation_policy'")
            .fetch_one(&app.pool)
            .await
            .unwrap();
    assert_eq!(count, 2);
}

#[tokio::test]
async fn an_agent_cannot_change_policy_activate_another_authors_work_or_roll_back() {
    let (_pg, app, owner, agent) = setup().await;
    let another = token(&app, &owner, id(6), &["submit", "activate"]).await;
    let limited = token(&app, &owner, id(6), &["submit"]).await;
    let read_only = token(&app, &owner, id(6), &["browse"]).await;
    let bad = call(
        &app,
        &owner,
        "create_token",
        json!({"operation_id":Uuid::new_v4(),"label":"Incomplete",
        "project_ids":[id(6)],"scopes":["activate"]}),
    )
    .await
    .unwrap_err();
    assert_eq!(bad.status, 400);
    assert!(
        call(&app, &read_only, "create_page", create("No permission"))
            .await
            .is_err()
    );
    let policy = project_policy(&app, &owner, id(6), "allow").await;
    let page = call(&app, &agent, "create_page", create("Scoped"))
        .await
        .unwrap();
    for (op, changes) in [
        ("set_project_policy", json!({"project_id":id(6)})),
        ("set_item_policy", json!({"item_id":page["page_id"]})),
    ] {
        let mut req = changes;
        req["policy"] = json!("human");
        req["operation_id"] = json!(Uuid::new_v4());
        req["access_version"] = policy["access_version"].clone();
        assert_eq!(call(&app, &agent, op, req).await.unwrap_err().status, 403);
    }
    let admin = call(&app, &owner, "activation_policy", json!({}))
        .await
        .unwrap();
    assert_eq!(
        call(
            &app,
            &agent,
            "set_activation_policy",
            json!({"operation_id":Uuid::new_v4(),
        "policy_version":admin["policy_version"],"allow_team_activation":true})
        )
        .await
        .unwrap_err()
        .status,
        403
    );
    denied(&app, &another, &page).await;
    activate(&app, &agent, &page, 1, 0).await;
    let human = call(
        &app,
        &owner,
        "create_version",
        update(&page, Some(1), "Human changes"),
    )
    .await
    .unwrap();
    denied(&app, &agent, &human).await;
    let from_limited = call(
        &app,
        &limited,
        "create_version",
        update(&page, Some(1), "Restricted agent"),
    )
    .await
    .unwrap();
    assert!(
        call(&app, &limited, "activate_version", activation(&page, 3, 1))
            .await
            .is_err()
    );
    denied(&app, &agent, &from_limited).await;
    let full = call(
        &app,
        &agent,
        "create_version",
        update(&page, Some(1), "Own changes"),
    )
    .await
    .unwrap();
    activate(&app, &agent, &full, 4, 1).await;
    // Fresh expected_activation alone cannot turn an old version into an
    // agent rollback. Human editors may still choose either older entry.
    denied(
        &app,
        &agent,
        &json!({"page_id":page["page_id"],"version_no":1,"activation_no":2}),
    )
    .await;
    activate(&app, &owner, &page, 2, 2).await;
    activate(&app, &owner, &page, 1, 3).await;
}

#[tokio::test]
async fn agent_cannot_activate_a_version_based_on_an_earlier_activation_of_the_same_number() {
    let (_pg, app, owner, agent) = setup().await;
    project_policy(&app, &owner, id(6), "allow").await;
    let page = active_page(&app, &agent, &owner, create("Snapshots")).await;
    let saved = call(
        &app,
        &agent,
        "create_version",
        update(&page, Some(1), "Prepared against activation one"),
    )
    .await
    .unwrap();
    call(
        &app,
        &owner,
        "create_version",
        update(&page, Some(1), "Changed"),
    )
    .await
    .unwrap();
    activate(&app, &owner, &page, 3, 1).await;
    activate(&app, &owner, &page, 1, 2).await;
    let error = call(&app, &agent, "activate_version", activation(&saved, 2, 3))
        .await
        .unwrap_err();
    assert_eq!(error.code, "activation_conflict");
    activate(&app, &owner, &saved, 2, 3).await;
}

#[tokio::test]
async fn queued_agent_activation_honors_an_intervening_folder_override() {
    let (_pg, app, owner, agent) = setup().await;
    project_policy(&app, &owner, id(6), "allow").await;
    let mut request = create("Queued activation");
    request["parent_id"] = json!(id(8));
    let version = call(&app, &agent, "create_page", request).await.unwrap();
    let mut change = app.pool.begin().await.unwrap();
    let pid = sqlx::query_scalar("SELECT pg_backend_pid() FROM projects WHERE id=$1 FOR UPDATE")
        .bind(id(6))
        .fetch_one(&mut *change)
        .await
        .unwrap();
    let service = app.clone();
    let request = activation(&version, 1, 0);
    let queued =
        tokio::spawn(async move { call(&service, &agent, "activate_version", request).await });
    wait_until_blocked(&app, pid).await;
    sqlx::query("UPDATE items SET agent_activation='human' WHERE id=$1")
        .bind(id(8))
        .execute(&mut *change)
        .await
        .unwrap();
    change.commit().await.unwrap();
    assert_eq!(queued.await.unwrap().unwrap_err().code, "activation_denied");
    let current = status(&app, &owner, &version).await;
    assert_eq!(current["status"], "saved");
    assert_eq!(current["activation_no"], 0);
    activate(&app, &owner, &version, 1, 0).await;
}
