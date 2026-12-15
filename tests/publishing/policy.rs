use super::*;

#[tokio::test]
async fn policy_matrix_and_role_intersection() {
    let (pg, app, owner, agent) = setup().await;
    for (new, updates) in [(false, false), (false, true), (true, false), (true, true)] {
        sqlx::query(
            "UPDATE site SET review_new=$1,review_updates=$2,policy_version=policy_version+1",
        )
        .bind(new)
        .bind(updates)
        .execute(&pg.runtime)
        .await
        .unwrap();
        let page = call(
            &app,
            &agent,
            "create_page",
            create(&format!("new {new} update {updates}")),
        )
        .await
        .unwrap();
        assert_eq!(page["status"], if new { "pending" } else { "published" });
        if new {
            assert!(page["viewer_url"].is_null());
            let first = call(
                &app,
                &agent,
                "update_page",
                update(&page, None, "other first"),
            )
            .await
            .unwrap();
            assert_eq!(first["review_reason"], "first_pending");
            assert_eq!(first["status"], "pending");
            call(
                &app,
                &owner,
                "publish",
                decision(&review(&app, &owner, &page).await),
            )
            .await
            .unwrap();
        }
        let next = call(
            &app,
            &agent,
            "update_page",
            update(&page, Some(1), "updated package"),
        )
        .await
        .unwrap();
        assert_eq!(
            next["status"],
            if updates { "pending" } else { "published" }
        );
        assert_eq!(next["live_revision"], if updates { 1 } else { 2 });
    }
    sqlx::query(
        "UPDATE site SET review_new=false,review_updates=false,policy_version=policy_version+1",
    )
    .execute(&pg.runtime)
    .await
    .unwrap();
    let mut requested = create("Opt in");
    requested["draft_only"] = json!(true);
    assert_eq!(
        call(&app, &agent, "create_page", requested).await.unwrap()["review_reason"],
        "requested"
    );
    let mut under_folder = create("Shared folder");
    under_folder["parent_id"] = json!(id(8));
    let proposal = call(&app, &agent, "create_page", under_folder.clone())
        .await
        .unwrap();
    assert_eq!(proposal["review_reason"], "scope");
    let mut shared_agent = agent.clone();
    shared_agent.scopes.push("publish_shared".to_string());
    sqlx::query("UPDATE credentials SET scopes=$1 WHERE id=$2")
        .bind(&shared_agent.scopes)
        .bind(agent.credential_id)
        .execute(&pg.owner)
        .await
        .unwrap();
    let shared_agent = signed(&app, Some("secret")).await;
    under_folder["operation_id"] = json!(Uuid::new_v4());
    let published = call(&app, &shared_agent, "create_page", under_folder)
        .await
        .unwrap();
    assert_eq!(published["status"], "published");
    let conflicting = call(
        &app,
        &owner,
        "publish",
        decision(&review(&app, &owner, &proposal).await),
    )
    .await
    .unwrap_err();
    assert_eq!(conflicting.code, "title_unavailable");
    let mut rejection = decision(&review(&app, &owner, &proposal).await);
    rejection["note"] = json!("Duplicate");
    assert_eq!(
        call(&app, &owner, "reject", rejection).await.unwrap()["status"],
        "rejected"
    );
    let closed = review(&app, &owner, &proposal).await;
    assert_eq!(closed["can_trash"], true);
    assert!(closed["expected_version"].is_i64());
    let manager = secondary(&app).await;
    assert_eq!(review(&app, &manager, &proposal).await["can_trash"], false);
    // A directly shared destination can be addressed without disclosing the parent project.
    sqlx::query("UPDATE item_grants SET role='contributor' WHERE item_id=$1")
        .bind(id(8))
        .execute(&pg.runtime)
        .await
        .unwrap();
    sqlx::query("INSERT INTO credentials(id,user_id,kind,label,secret_hash,security_version,ingress,scopes,expires_at)
            VALUES($1,$2,'agent','Team',sha256('other'::bytea),1,'direct',$3,now()+interval '1 hour')")
        .bind(id(55)).bind(id(2)).bind(&shared_agent.scopes).execute(&pg.runtime).await.unwrap();
    sqlx::query("INSERT INTO credential_projects(credential_id,project_id) VALUES($1,$2)")
        .bind(id(55))
        .bind(id(6))
        .execute(&pg.runtime)
        .await
        .unwrap();
    let contributor = signed(&app, Some("other")).await;
    let mut direct = create("Shared only");
    direct.as_object_mut().unwrap().remove("project_id");
    direct["parent_id"] = json!(id(8));
    let draft = call(&app, &contributor, "create_page", direct)
        .await
        .unwrap();
    assert_eq!(draft["review_reason"], "scope");
    assert_eq!(draft["parent_id"], json!(id(8)));
    assert!(draft["project_id"].is_null());
    let wrong = call(
        &app,
        &contributor,
        "get_submission",
        json!({"submission_id":proposal["submission_id"]}),
    )
    .await
    .unwrap_err();
    assert_eq!(wrong.status, 404);
    sqlx::query("UPDATE credentials SET revoked_at=now(),revocation_reason='security' WHERE id=$1")
        .bind(id(55))
        .execute(&pg.runtime)
        .await
        .unwrap();
    let blocked = review(&app, &owner, &draft).await;
    assert_eq!(blocked["can_publish"], false);
    assert_eq!(
        call(&app, &owner, "publish", decision(&blocked))
            .await
            .unwrap_err()
            .code,
        "author_blocked"
    );
}

async fn token(app: &App, owner: &Actor, scopes: &[&str]) -> Actor {
    let issued = call(
        app,
        owner,
        "create_token",
        json!({"operation_id":Uuid::new_v4(),
        "label":"Review tests","ingress":"direct","project_ids":[id(6)],"scopes":scopes}),
    )
    .await
    .unwrap();
    signed(app, Some(issued["secret"].as_str().unwrap())).await
}

#[tokio::test]
async fn policy_versions_and_all_scope_combinations_cover_new_and_existing_publications() {
    let (_pg, app, owner, private) = setup().await;
    sqlx::query("UPDATE item_grants SET role='contributor' WHERE item_id=$1")
        .bind(id(8))
        .execute(&app.pool)
        .await
        .unwrap();
    let second = secondary(&app).await;
    let full = ["submit", "publish", "publish_shared"];
    let contributor = token(&app, &second, &full).await;
    let publisher = token(&app, &owner, &full).await;
    let limited = token(&app, &owner, &["submit"]).await;
    let read_only = token(&app, &owner, &["browse"]).await;
    assert!(
        call(&app, &read_only, "create_page", create("No submission"))
            .await
            .is_err()
    );
    assert!(
        call(&app, &second, "publishing_policy", json!({}))
            .await
            .is_err()
    );

    for (new, updates) in [(false, false), (false, true), (true, false), (true, true)] {
        let current = call(&app, &owner, "publishing_policy", json!({}))
            .await
            .unwrap();
        let change = || {
            json!({"operation_id":Uuid::new_v4(),"policy_version":current["policy_version"],
            "review_new":new,"review_updates":updates})
        };
        let result = call(&app, &owner, "set_publishing_policy", change())
            .await
            .unwrap();
        assert_eq!(
            result["policy_version"],
            current["policy_version"].as_i64().unwrap() + 1
        );
        assert_eq!(
            call(&app, &owner, "set_publishing_policy", change())
                .await
                .unwrap_err()
                .status,
            409
        );

        for (name, actor, shared, eligible) in [
            ("private publisher", &private, false, true),
            ("shared publisher", &publisher, true, true),
            ("private publisher in shared folder", &private, true, false),
            ("submit only", &limited, false, false),
            ("contributor", &contributor, true, false),
        ] {
            let expected = |required: bool| {
                if eligible && !required {
                    "published"
                } else {
                    "pending"
                }
            };
            let mut request = create(&format!("{name}, new {new} existing {updates}"));
            if shared {
                request["parent_id"] = json!(id(8));
            }
            let proposal = call(&app, actor, "create_page", request).await.unwrap();
            assert_eq!(proposal["status"], expected(new), "{name}");
            if proposal["status"] == "pending" {
                assert_eq!(
                    proposal["review_reason"],
                    if new { "policy" } else { "scope" }
                );
                let shown = review(&app, &owner, &proposal).await;
                assert!(
                    call(&app, actor, "publish", decision(&shown))
                        .await
                        .is_err()
                );
                call(&app, &owner, "publish", decision(&shown))
                    .await
                    .unwrap();
            }
            let next = call(
                &app,
                actor,
                "update_page",
                update(&proposal, Some(1), "updated text"),
            )
            .await
            .unwrap();
            assert_eq!(next["status"], expected(updates), "{name}");
            if next["status"] == "pending" {
                assert_eq!(
                    next["review_reason"],
                    if updates { "policy" } else { "scope" }
                );
                assert_eq!(next["live_revision"], 1);
            }
        }
    }
    let audit: i64 =
        sqlx::query_scalar("SELECT count(*) FROM audit_events WHERE event='set_publishing_policy'")
            .fetch_one(&app.pool)
            .await
            .unwrap();
    assert_eq!(audit, 4);
}
