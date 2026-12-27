#[path = "support/postgres.rs"]
mod fixture;
use fixture::Postgres;
use jiff::Timestamp;
use pages::{Actor, App, Error, Role, library, sharing};
use serde_json::{Value, json};
use uuid::Uuid;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}
fn person(user: u128, multi_user: bool) -> Actor {
    Actor {
        user_id: id(user),
        credential_id: if user == 1 { id(4) } else { id(17) },
        session: true,
        oauth: None,
        admin: user == 1,
        multi_user,
        login_at: Timestamp::now().into(),
        scopes: vec![],
        projects: vec![],
    }
}

async fn setup() -> (Postgres, App) {
    let pg = Postgres::new().await;
    sqlx::query("UPDATE site SET multi_user=true")
        .execute(&pg.owner)
        .await
        .unwrap();
    sqlx::raw_sql(include_str!("support/content.sql"))
        .execute(&pg.runtime)
        .await
        .unwrap();
    sqlx::query("INSERT INTO credentials(id,user_id,kind,label,secret_hash,security_version,csrf_hash,expires_at)
        VALUES($1,$2,'session','Sam',sha256('sam'::bytea),1,sha256('sam csrf'::bytea),now()+interval '1 hour')")
        .bind(id(17)).bind(id(2)).execute(&pg.runtime).await.unwrap();
    let app = App::test(pg.runtime.clone());
    (pg, app)
}

async fn run(app: &App, actor: &Actor, op: &str, input: Value) -> Result<Value, Error> {
    let mut tx = app.pool.begin().await?;
    sqlx::query("SELECT FROM site FOR SHARE")
        .execute(&mut *tx)
        .await?;
    let result = sharing::run(app, &mut tx, actor, op, &input).await?;
    tx.commit().await?;
    Ok(result)
}

async fn call(app: &App, actor: &Actor, op: &str, input: Value) -> Value {
    run(app, actor, op, input)
        .await
        .unwrap_or_else(|e| panic!("{op} failed: {e}"))
}

async fn change_owners(app: &App, actor: &Actor, mut fields: Value) -> Value {
    fields["confirmation"] =
        call(app, actor, "members_preview", fields.clone()).await["confirmation"].clone();
    call(app, actor, "set_members", fields).await
}

async fn item_access(app: &App, actor: &Actor, n: u128) -> Role {
    library::role(
        &mut app.pool.acquire().await.unwrap(),
        actor,
        id(6),
        Some(id(n)),
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn picker_needs_a_display_name_query_and_never_matches_private_login() {
    let (pg, app) = setup().await;
    let sam = person(2, true);
    let ada = person(1, true);
    let owner = Actor {
        admin: false,
        ..person(1, true)
    };
    for invalid in [
        json!({}),
        json!({"q":"  "}),
        json!({"q":"  a  "}),
        json!({"q":"ab\n"}),
        json!({"q":"a".repeat(201)}),
    ] {
        assert!(run(&app, &ada, "principals", invalid).await.is_err());
    }
    for input in [
        json!({"q":"ada"}),
        json!({"q":"ada","item_id":id(9)}),
        json!({"q":"ada","project_id":id(7)}),
    ] {
        assert!(run(&app, &sam, "principals", input).await.is_err());
    }
    assert!(
        run(
            &app,
            &ada,
            "principals",
            json!({"q":"ada","project_id":id(7),"item_id":id(9)})
        )
        .await
        .is_err()
    );
    assert!(
        run(
            &app,
            &owner,
            "principals",
            json!({"q":"ada","project_id":id(6)})
        )
        .await
        .is_err()
    );
    sqlx::query("UPDATE principals SET display_name='Stargazer' WHERE id=$1")
        .bind(id(1))
        .execute(&pg.runtime)
        .await
        .unwrap();
    assert_eq!(
        call(
            &app,
            &owner,
            "principals",
            json!({"q":"ada","project_id":id(7)})
        )
        .await["items"],
        json!([])
    );
    assert_eq!(
        call(
            &app,
            &owner,
            "principals",
            json!({"q":"  GaZ  ","item_id":id(9)})
        )
        .await["items"],
        json!([{"id":id(1),"display_name":"Stargazer","kind":"user"}])
    );
}

#[tokio::test]
async fn directory_search_limits_follow_session_and_user_across_instances() {
    let (pg, app) = setup().await;
    let peer = App::test(pg.runtime.clone());
    let ada = session(&app, 1).await;
    let query = || json!({"q":"Sam","item_id":id(9)});
    for i in 0..30 {
        let node = if i % 2 == 0 { &app } else { &peer };
        let result = pages::execute(node, &ada, "principals", query())
            .await
            .unwrap();
        assert_eq!(result["items"][0]["display_name"], "Sam");
    }
    let limited = pages::execute(&peer, &ada, "principals", query())
        .await
        .unwrap_err();
    assert_eq!(limited.status, 429);
    assert_eq!(limited.code, "rate_limited");
    // Another session has its own short window but shares the account budget.
    let other = Actor {
        credential_id: id(18),
        login_at: ada.login_at,
        ..person(1, true)
    };
    sqlx::query("INSERT INTO credentials(id,user_id,kind,label,secret_hash,security_version,csrf_hash,expires_at,authenticated_at)
        VALUES ($1,$2,'session','Second',sha256('other'::bytea),1,sha256('other csrf'::bytea),now()+interval '1 hour',$3)")
        .bind(other.credential_id).bind(ada.user_id).bind(other.login_at).execute(&pg.runtime).await.unwrap();
    pages::execute(&app, &other, "principals", query())
        .await
        .unwrap();
    sqlx::query("UPDATE rate_windows SET attempts=120 WHERE bucket=$1")
        .bind(pages::digest(
            format!("pages/picker_user/{}", ada.user_id).as_bytes(),
        ))
        .execute(&pg.runtime)
        .await
        .unwrap();
    assert_eq!(
        pages::execute(&peer, &other, "principals", query())
            .await
            .unwrap_err()
            .status,
        429
    );
    // A lookup limit must never block authorized library reads.
    pages::execute(&app, &other, "grants", json!({"item_id":id(9)}))
        .await
        .unwrap();
}

#[tokio::test]
async fn disabled_grants_allow_only_retention_or_removal_across_both_targets() {
    let (pg, app) = setup().await;
    let ada = person(1, true);
    sqlx::query("UPDATE principals SET disabled_at=now() WHERE id=$1")
        .bind(id(3))
        .execute(&pg.runtime)
        .await
        .unwrap();
    let page = call(&app, &ada, "grants", json!({"item_id":id(9)})).await;
    assert!(
        page["inherited"]
            .as_array()
            .unwrap()
            .iter()
            .any(|g| g["via"] == "folder" && g["source_name"] == "Guides" && g["disabled"] == true)
    );
    assert_eq!(item_access(&app, &person(2, true), 9).await, Role::None);
    for (read, write, params, role) in [
        (
            "members",
            "set_members",
            json!({"project_id":id(7)}),
            "viewer",
        ),
        ("grants", "set_grants", json!({"item_id":id(8)}), "editor"),
    ] {
        let initial = call(&app, &ada, read, params.clone()).await;
        assert!(
            initial["grants"]
                .as_array()
                .unwrap()
                .iter()
                .any(|g| g["disabled"] == true && g["principal_id"] == json!(id(3)))
        );
        let include_owner = |mut request: Value| {
            if read == "members" {
                request
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"principal_id":id(1),"role":"owner"}));
            }
            request
        };
        let mut request = params;
        request["access_version"] = initial["access_version"].clone();
        let keep = json!({"principal_id":id(3),"role":role});
        let add = json!({"principal_id":id(2),"role":"viewer"});
        request["grants"] = include_owner(json!([keep, add]));
        let saved = call(&app, &ada, write, request.clone()).await;
        assert_eq!(
            saved["grants"].as_array().unwrap().len(),
            2 + usize::from(read == "members")
        );
        assert!(
            saved["grants"]
                .as_array()
                .unwrap()
                .iter()
                .any(|g| g["principal_id"] == json!(id(3))
                    && g["role"] == role
                    && g["disabled"] == true)
        );
        request["access_version"] = saved["access_version"].clone();
        request["grants"][0]["role"] = json!(if role == "viewer" { "editor" } else { "viewer" });
        assert!(run(&app, &ada, write, request.clone()).await.is_err());
        request["grants"] = include_owner(json!([add]));
        let removed = call(&app, &ada, write, request.clone()).await;
        assert_eq!(
            removed["grants"].as_array().unwrap().len(),
            1 + usize::from(read == "members")
        );
        assert_eq!(removed["grants"][0]["disabled"], false);
        request["access_version"] = removed["access_version"].clone();
        request["grants"] = include_owner(json!([keep, add]));
        assert!(run(&app, &ada, write, request).await.is_err());
    }
}

#[tokio::test]
async fn shared_owners_are_equal_and_changes_need_fresh_auth_and_an_active_person() {
    let (pg, app) = setup().await;
    let ada = person(1, true);
    let sam = person(2, true);
    let stale = Actor {
        login_at: (Timestamp::now() - jiff::SignedDuration::from_mins(6)).into(),
        ..ada.clone()
    };
    let member = |n, role: &str| json!({"principal_id":id(n),"role":role});
    let update = |version, grants: Value| json!({"project_id":id(7),"access_version":version,"grants":grants});
    let owners = json!([member(1, "owner"), member(2, "owner")]);
    let original = call(&app, &ada, "members", json!({"project_id":id(7)})).await;
    assert_eq!(original["grants"][0]["role"], "owner");
    assert_eq!(original["grants"][0]["principal_id"], json!(id(1)));
    for (actor, request, code) in [
        (&stale, update(1, owners.clone()), "reauthenticate"),
        (&ada, update(1, json!([])), "last_active_owner"),
        (
            &ada,
            update(1, json!([member(1, "viewer")])),
            "last_active_owner",
        ),
        (
            &ada,
            update(1, json!([member(3, "owner")])),
            "invalid_request",
        ),
        (
            &ada,
            update(1, json!([member(1, "owner"), member(1, "viewer")])),
            "invalid_request",
        ),
    ] {
        assert_eq!(
            run(&app, actor, "set_members", request)
                .await
                .unwrap_err()
                .code,
            code
        );
    }
    // Storage enforces the same restrictions for groups, personal projects and direct shares.
    for (sql, project, person) in [
        (
            "UPDATE project_members SET role='owner' WHERE project_id=$1 AND principal_id=$2",
            7,
            3,
        ),
        (
            "INSERT INTO project_members(project_id,principal_id,role) VALUES($1,$2,'owner')",
            6,
            2,
        ),
        (
            "INSERT INTO item_grants(item_id,principal_id,role) VALUES($1,$2,'owner')",
            9,
            2,
        ),
    ] {
        assert!(
            sqlx::query(sql)
                .bind(id(project))
                .bind(id(person))
                .execute(&pg.runtime)
                .await
                .is_err()
        );
    }
    let saved = change_owners(&app, &ada, update(1, owners.clone())).await;
    let peer = call(&app, &sam, "members", json!({"project_id":id(7)})).await;
    assert_eq!(peer, saved);
    assert_eq!(peer["grants"].as_array().unwrap().len(), 2);
    assert!(
        peer["grants"]
            .as_array()
            .unwrap()
            .iter()
            .all(|g| g["role"] == "owner")
    );
    let renamed = call(
        &app,
        &sam,
        "rename_project",
        json!({"project_id":id(7),"access_version":2,"name":"Sky"}),
    )
    .await;
    assert_eq!(renamed["name"], "Sky");
    assert_eq!(
        run(&app, &sam, "set_members", update(2, owners))
            .await
            .unwrap_err()
            .code,
        "access_conflict"
    );
    sqlx::query("UPDATE principals SET disabled_at=now() WHERE id=$1")
        .bind(id(1))
        .execute(&pg.runtime)
        .await
        .unwrap();
    assert_eq!(
        run(
            &app,
            &sam,
            "set_members",
            update(3, json!([member(1, "owner")]))
        )
        .await
        .unwrap_err()
        .code,
        "last_active_owner"
    );
    let kept = change_owners(&app, &sam, update(3, json!([member(2, "owner")]))).await;
    assert_eq!(kept["grants"].as_array().unwrap().len(), 1);
    assert_eq!(
        sqlx::query_scalar::<_, Uuid>("SELECT owner_id FROM projects WHERE id=$1")
            .bind(id(7))
            .fetch_one(&pg.runtime)
            .await
            .unwrap(),
        id(2)
    );
    sqlx::query("UPDATE principals SET disabled_at=NULL WHERE id=$1")
        .bind(id(1))
        .execute(&pg.runtime)
        .await
        .unwrap();
    assert!(
        run(&app, &ada, "members", json!({"project_id":id(7)}))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn shared_owner_project_members_and_versioned_changes() {
    let (_pg, app) = setup().await;
    let ada = person(1, true);
    let sam = person(2, true);
    let read = call(&app, &ada, "principals", json!({"q":"astr"})).await;
    assert_eq!(read["items"][0]["id"], json!(id(3)));
    assert!(!read.to_string().contains("password"));
    let create = json!({"name":"Library","owner_id":id(1)});
    assert!(
        run(&app, &sam, "create_project", create.clone())
            .await
            .is_err()
    );
    assert!(
        run(
            &app,
            &ada,
            "create_project",
            json!({"name":"No group owners","owner_id":id(3)})
        )
        .await
        .is_err()
    );
    assert!(
        run(&app, &ada, "members", json!({"project_id":id(6)}))
            .await
            .is_err()
    );
    let project = call(&app, &ada, "create_project", create).await;
    let selected = json!({"project_id":project["id"]});
    assert_eq!(
        run(&app, &sam, "members", selected.clone())
            .await
            .unwrap_err()
            .code,
        "not_found"
    );
    let input = json!({"project_id":project["id"],"access_version":1,
        "grants":[{"principal_id":id(1),"role":"owner"},{"principal_id":id(3),"role":"editor"},{"principal_id":id(2),"role":"viewer"}]});
    let competing = json!({"project_id":project["id"],"access_version":1,"grants":[{"principal_id":id(1),"role":"owner"}]});
    let (a, b) = tokio::join!(
        run(&app, &ada, "set_members", input.clone()),
        run(&app, &ada, "set_members", competing)
    );
    assert_ne!(a.is_ok(), b.is_ok());
    assert_eq!(a.err().or_else(|| b.err()).unwrap().code, "access_conflict");
    let mut next = input;
    next["access_version"] = json!(2);
    let result = call(&app, &ada, "set_members", next).await;
    assert_eq!(result["grants"].as_array().unwrap().len(), 3);
    let effective = library::role(
        &mut app.pool.acquire().await.unwrap(),
        &sam,
        serde_json::from_value(project["id"].clone()).unwrap(),
        None,
    )
    .await
    .unwrap();
    assert_eq!(effective, Role::Editor);
    assert_eq!(
        run(&app, &sam, "members", selected.clone())
            .await
            .unwrap_err()
            .code,
        "forbidden"
    );
    let renamed = call(
        &app,
        &ada,
        "rename_project",
        json!({"project_id":project["id"],"access_version":3,"name":"Sky"}),
    )
    .await;
    assert_eq!(renamed["name"], "Sky");
    let response = change_owners(
        &app,
        &ada,
        json!({"project_id":project["id"],"access_version":4,
        "grants":[{"principal_id":id(2),"role":"owner"}]}),
    )
    .await;
    assert_eq!(response["grants"], json!([]));
    let team = call(&app, &sam, "members", selected.clone()).await;
    assert_eq!(team["access_version"], 5);
    // Site administration confers no content privilege on the former owner.
    assert_eq!(
        run(&app, &ada, "members", selected).await.unwrap_err().code,
        "not_found"
    );
}

#[tokio::test]
async fn direct_grants_never_downgrade_inherited_roles_or_create_project_membership() {
    let (pg, app) = setup().await;
    let ada = person(1, true);
    let sam = person(2, true);
    let agent = Actor {
        session: false,
        credential_id: id(5),
        scopes: vec!["activate".into()],
        projects: vec![id(6)],
        ..ada.clone()
    };
    let grant = json!({"principal_id":id(2),"role":"viewer"});
    let set = json!({"item_id":id(9),"access_version":1,"grants":[grant]});
    assert!(run(&app, &agent, "set_grants", set.clone()).await.is_err());
    assert!(run(&app, &sam, "set_grants", set.clone()).await.is_err());
    for rows in [
        json!([grant, grant]),
        json!([{"principal_id":id(2),"role":"owner"}]),
        json!([{"principal_id":id(90),"role":"viewer"}]),
    ] {
        assert!(
            run(
                &app,
                &ada,
                "set_grants",
                json!({"item_id":id(9),"access_version":1,"grants":rows})
            )
            .await
            .is_err()
        );
    }
    call(&app, &ada, "set_grants", set.clone()).await;
    let read = call(&app, &ada, "grants", json!({"item_id":id(9)})).await;
    assert_eq!(read["grants"][0]["display_name"], "Sam");
    assert!(
        read["inherited"]
            .as_array()
            .unwrap()
            .iter()
            .any(|g| g["via"] == "folder"
                && g["source_id"] == json!(id(8))
                && g["principal_id"] == json!(id(3))
                && g["kind"] == "group"
                && g["role"] == "editor")
    );
    assert_eq!(read["inherited"].as_array().unwrap().len(), 2);
    assert_eq!(item_access(&app, &sam, 9).await, Role::Editor);
    assert_eq!(
        run(&app, &ada, "set_grants", set).await.unwrap_err().code,
        "access_conflict"
    );
    call(
        &app,
        &ada,
        "set_grants",
        json!({"item_id":id(8),"access_version":2,"grants":[]}),
    )
    .await;
    assert_eq!(item_access(&app, &sam, 9).await, Role::Viewer);
    assert_eq!(item_access(&app, &sam, 8).await, Role::None);
    assert_eq!(item_access(&app, &sam, 10).await, Role::None);
    sqlx::query("UPDATE principals SET disabled_at=now() WHERE id=$1")
        .bind(id(2))
        .execute(&pg.runtime)
        .await
        .unwrap();
    assert_eq!(item_access(&app, &sam, 9).await, Role::None);
    let picker = call(&app, &ada, "principals", json!({"q":"sam"})).await;
    assert_eq!(picker["items"], json!([]));
    assert!(
        run(
            &app,
            &ada,
            "set_grants",
            json!({"item_id":id(10),"access_version":3,"grants":[grant]})
        )
        .await
        .is_err()
    );
}

fn link(version: i64, restricted: bool) -> Value {
    json!({"page_id":id(10),"access_version":version,"restricted":restricted,"snapshot_no":null,
        "expires_at":null,"recipient_ids":if restricted{json!([id(3),id(2)])}else{json!([])}})
}

#[tokio::test]
async fn group_review_binds_hidden_roster_and_requires_explicit_content_and_expiry() {
    let (pg, app) = setup().await;
    let owner = Actor {
        admin: false,
        ..person(1, true)
    };
    let mut request = link(1, true);
    request["recipient_ids"] = json!([id(3)]);
    for key in ["snapshot_no", "expires_at", "recipient_ids"] {
        let mut incomplete = request.clone();
        incomplete.as_object_mut().unwrap().remove(key);
        assert!(run(&app, &owner, "link_preview", incomplete).await.is_err());
    }
    let preview = call(&app, &owner, "link_preview", request.clone()).await;
    assert_eq!(preview["person_count"], 1);
    assert_eq!(
        preview["recipients"],
        json!([{"id":id(3),"kind":"group","display_name":"Astronomy","member_count":1}])
    );
    assert!(!preview.to_string().contains("Sam"));
    assert!(!preview.to_string().contains(&id(2).to_string()));
    assert_eq!(
        run(&app, &owner, "create_link", request.clone())
            .await
            .unwrap_err()
            .code,
        "preview_stale"
    );
    request["confirmation"] = preview["confirmation"].clone();
    for (key, value) in [
        ("snapshot_no", json!(1)),
        (
            "expires_at",
            json!(Timestamp::now() + jiff::SignedDuration::from_hours(30 * 24)),
        ),
        ("recipient_ids", json!([id(2)])),
    ] {
        let mut changed = request.clone();
        changed[key] = value;
        assert_eq!(
            run(&app, &owner, "create_link", changed)
                .await
                .unwrap_err()
                .code,
            "preview_stale"
        );
    }
    // Simulate a directory refresh that replaced the eligible member but preserved the total.
    sqlx::query("DELETE FROM local_members WHERE group_id=$1")
        .bind(id(3))
        .execute(&pg.runtime)
        .await
        .unwrap();
    sqlx::query("INSERT INTO local_members(group_id,user_id) VALUES ($1,$2)")
        .bind(id(3))
        .bind(id(1))
        .execute(&pg.runtime)
        .await
        .unwrap();
    assert_eq!(
        run(&app, &owner, "create_link", request)
            .await
            .unwrap_err()
            .code,
        "preview_stale"
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM share_links WHERE page_id=$1")
            .bind(id(10))
            .fetch_one(&pg.runtime)
            .await
            .unwrap(),
        0
    );
}

#[tokio::test]
async fn link_management_is_independent_of_browsing_and_discloses_a_secret_once() {
    let (pg, app) = setup().await;
    let ada = person(1, true);
    let sam = person(2, true);
    let public = link(1, false);
    assert!(
        run(&app, &ada, "create_link", public.clone())
            .await
            .is_err()
    );
    assert!(run(&app, &sam, "create_link", link(1, true)).await.is_err());
    for (k, v) in [
        ("snapshot_no", json!(2)),
        ("recipient_ids", json!([])),
        ("recipient_ids", json!([id(2), id(2)])),
        ("expires_at", json!("2020-01-01T00:00:00Z")),
        ("expires_at", json!("2099-04-01T09:15:00")),
        ("expires_at", json!("2099-04-01T09:15:00-05:00[UTC]")),
    ] {
        let mut request = link(1, true);
        request[k] = v;
        assert!(
            run(&app, &ada, "link_preview", request.clone())
                .await
                .is_err(),
            "{k}"
        );
        assert!(
            run(&app, &ada, "create_link", request).await.is_err(),
            "{k}"
        );
    }
    let mut request = link(1, true);
    request["snapshot_no"] = json!(1);
    request["expires_at"] = json!("2099-04-01T09:15:00.123456789-05:00");
    let preview = call(&app, &ada, "link_preview", request.clone()).await;
    assert_eq!(preview["person_count"], 1);
    assert_eq!(preview["expires_at"], "2099-04-01T14:15:00.123456Z");
    assert_eq!(
        preview["recipients"][0]["members"][0]["display_name"],
        "Sam"
    );
    assert!(preview.get("url").is_none());
    // Confirmation binds the same instant even when the client sends back UTC.
    request["expires_at"] = preview["expires_at"].clone();
    request["confirmation"] = preview["confirmation"].clone();
    let result = call(&app, &ada, "create_link", request).await;
    assert_eq!(result["access_version"], 2);
    let url = result["url"].as_str().unwrap();
    let (origin, raw) = url.split_once("/s#").unwrap();
    assert_eq!(origin, app.config.management_origin);
    assert_eq!(raw.len(), 43);
    let key: Uuid = serde_json::from_value(result["id"].clone()).unwrap();
    let (hashed, expiry): (Vec<u8>, jiff_sqlx::Timestamp) =
        sqlx::query_as("SELECT secret_hash::bytea, expires_at FROM share_links WHERE id=$1")
            .bind(key)
            .fetch_one(&pg.runtime)
            .await
            .unwrap();
    assert_eq!(hashed, pages::digest(raw.as_bytes()));
    assert_eq!(json!(expiry), preview["expires_at"]);
    let list = call(&app, &ada, "links", json!({"page_id":id(10)})).await;
    assert!(!list.to_string().contains(raw));
    assert_eq!(list["items"][0]["snapshot_no"], 1);
    assert_eq!(list["items"][0]["recipients"].as_array().unwrap().len(), 2);
    assert_eq!(item_access(&app, &sam, 10).await, Role::None);
    assert!(
        run(&app, &sam, "links", json!({"page_id":id(10)}))
            .await
            .is_err()
    );
    sqlx::query(
        "INSERT INTO view_tickets(secret_hash,page_id,version_no,session_id,link_id,link_restricted,expires_at)
         VALUES(sha256('restricted view'::bytea),$1,1,$2,$3,true,now()+interval '1 min')",
    ).bind(id(10)).bind(id(17)).bind(key).execute(&pg.runtime).await.unwrap();
    assert!(
        run(
            &app,
            &ada,
            "revoke_link",
            json!({"link_id":key,"access_version":1})
        )
        .await
        .is_err()
    );
    call(
        &app,
        &ada,
        "revoke_link",
        json!({"link_id":key,"access_version":2}),
    )
    .await;
    let tickets: i64 = sqlx::query_scalar("SELECT count(*) FROM view_tickets WHERE link_id=$1")
        .bind(key)
        .fetch_one(&pg.runtime)
        .await
        .unwrap();
    assert_eq!(tickets, 0);
    sqlx::query("UPDATE site SET public_links=true")
        .execute(&pg.runtime)
        .await
        .unwrap();
    let mut mixed = link(3, true);
    mixed["restricted"] = json!(false);
    assert!(run(&app, &ada, "create_link", mixed).await.is_err());
    let mut input = link(3, false);
    input["confirmation"] =
        call(&app, &ada, "link_preview", input.clone()).await["confirmation"].clone();
    let public = call(&app, &ada, "create_link", input).await;
    assert_eq!(public["access_version"], 4);
    let list = call(&app, &ada, "links", json!({"page_id":id(10)})).await;
    assert_eq!(list["items"][0]["restricted"], false);
    assert_eq!(list["items"][0]["snapshot_no"], Value::Null);
    assert!(list["items"][1]["revoked_at"].is_string());
    assert_eq!(item_access(&app, &sam, 10).await, Role::None);
}

async fn public_setting(app: &App, owner: &Actor, version: i64, enabled: bool) {
    let mut tx = app.pool.begin().await.unwrap();
    let request = json!({"access_version":version,"allow_empty_trash":false,"public_links":enabled,
                       "index_text":false,"allow_api_tokens":true});
    pages::account::run(&mut tx, owner, "set_settings", &request, None)
        .await
        .unwrap();
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn single_user_public_links_are_opt_in_and_never_revived() {
    let pg = Postgres::new().await;
    let app = App::test(pg.runtime.clone());
    let mut tx = app.pool.begin().await.unwrap();
    let uid = pages::auth::create_user(&mut tx, "ada", "Ada", "test-only", true)
        .await
        .unwrap();
    pages::auth::issue_session(&mut tx, uid).await.unwrap();
    let (session_id, login_at) =
        sqlx::query_as("SELECT id,authenticated_at FROM credentials WHERE kind='session'")
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    let project: Uuid = sqlx::query_scalar("SELECT id FROM projects")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    let actor = Actor {
        user_id: uid,
        credential_id: session_id,
        login_at,
        ..person(1, false)
    };
    sqlx::query("UPDATE site SET allow_api_tokens=true")
        .execute(&mut *tx)
        .await
        .unwrap();
    let token = pages::account::run(
        &mut tx,
        &actor,
        "create_token",
        &json!({
            "label":"Fixture","scopes":["submit","activate"],"project_ids":[project]
        }),
        None,
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    let agent = Actor {
        credential_id: serde_json::from_value(token["id"].clone()).unwrap(),
        session: false,
        scopes: vec!["submit".into(), "activate".into()],
        projects: vec![project],
        ..actor.clone()
    };
    let request = json!({"operation_id":Uuid::new_v4(),"project_id":project,"title":"Private sample",
        "files":[{"path":"index.html","text":"<h1>Guest list</h1>"}]});
    let prepared = pages::publishing::prepare(&app, &agent, "create_page", &request)
        .await
        .unwrap();
    let mut tx = app.pool.begin().await.unwrap();
    let created = pages::publishing::run(&app, &mut tx, &agent, "create_page", &request, prepared)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(created["status"], "saved");
    let page = created["page_id"].clone();
    let activated = pages::execute(
        &app,
        &actor,
        "activate_version",
        json!({"operation_id":Uuid::new_v4(),
        "page_id":page,"version_no":created["version_no"],"expected_activation":0}),
    )
    .await
    .unwrap();
    assert_eq!(activated["status"], "active");
    let mut request = link(1, false);
    request["page_id"] = page.clone();
    for (op, params) in [
        ("principals", json!({"q":"Ada"})),
        ("members", json!({"project_id":project})),
        ("grants", json!({"item_id":page})),
        ("create_project", json!({"name":"no team","owner_id":uid})),
        ("links", json!({"page_id":page})),
        ("create_link", request.clone()),
    ] {
        assert_eq!(
            run(&app, &actor, op, params).await.unwrap_err().code,
            "not_found"
        );
    }
    public_setting(&app, &actor, 1, true).await;
    let mut restricted = link(1, true);
    restricted["page_id"] = page.clone();
    assert_eq!(
        run(&app, &actor, "create_link", restricted)
            .await
            .unwrap_err()
            .code,
        "not_found"
    );
    let before = call(&app, &actor, "link_preview", request.clone()).await;
    assert_eq!(before["agent_activation_allowed"], false);
    sqlx::query("UPDATE projects SET agent_activation='allow' WHERE id=$1")
        .bind(project)
        .execute(&pg.owner)
        .await
        .unwrap();
    let preview = call(&app, &actor, "link_preview", request.clone()).await;
    assert_eq!(preview["agent_activation_allowed"], true);
    let mut snapshot = request.clone();
    snapshot["snapshot_no"] = json!(1);
    assert_eq!(
        call(&app, &actor, "link_preview", snapshot).await["agent_activation_allowed"],
        false
    );
    request["confirmation"] = before["confirmation"].clone();
    assert!(
        run(&app, &actor, "create_link", request.clone())
            .await
            .is_err()
    );
    request["confirmation"] = preview["confirmation"].clone();
    let issued = call(&app, &actor, "create_link", request).await;
    assert!(issued["url"].as_str().unwrap().contains("/s#"));
    public_setting(&app, &actor, 2, false).await;
    public_setting(&app, &actor, 3, true).await;
    let result = call(&app, &actor, "links", json!({"page_id":page})).await;
    assert_eq!(result["items"][0]["id"], issued["id"]);
    assert!(result["items"][0]["revoked_at"].is_string());
}

async fn session(app: &App, person_id: u128) -> Actor {
    let mut actor = person(person_id, true);
    actor.login_at = sqlx::query_scalar("SELECT authenticated_at FROM credentials WHERE id=$1")
        .bind(actor.credential_id)
        .fetch_one(&app.pool)
        .await
        .unwrap();
    actor
}

#[tokio::test]
async fn committed_receipts_redact_link_secrets_and_redeemed_tickets_require_current_membership() {
    let (pg, app) = setup().await;
    let owner = session(&app, 1).await;
    let reader = session(&app, 2).await;
    let op = Uuid::new_v4();
    let mut request = link(1, true);
    request["recipient_ids"] = json!([id(3)]);
    let review = pages::execute(&app, &owner, "link_preview", request.clone())
        .await
        .unwrap();
    request["confirmation"] = review["confirmation"].clone();
    request["operation_id"] = json!(op);
    let first = pages::execute(&app, &owner, "create_link", request.clone())
        .await
        .unwrap();
    let raw = first["url"].as_str().unwrap().split_once('#').unwrap().1;
    let replay = pages::execute(&app, &owner, "create_link", request)
        .await
        .unwrap();
    assert_eq!(replay["id"], first["id"]);
    assert!(replay.get("url").is_none());
    let stored:String=sqlx::query_scalar(
        "SELECT r.result::text||a.details::text FROM receipts r JOIN audit_events a USING(operation_id)
         WHERE r.operation_id=$1",
    ).bind(op).fetch_one(&pg.runtime).await.unwrap();
    assert!(!stored.contains(raw));
    let redeem = json!({"secret":raw});
    let anonymous = pages::viewer::view(&app, None, "redeem", &redeem)
        .await
        .unwrap_err();
    assert_eq!(anonymous.status.as_u16(), 401);
    // Even an owner using a forwarded restricted link needs the recipient grant.
    assert!(
        pages::viewer::view(&app, Some(&owner), "redeem", &redeem)
            .await
            .is_err()
    );
    let opened = pages::viewer::view(&app, Some(&reader), "redeem", &redeem)
        .await
        .unwrap();
    assert_eq!(opened["page_id"], json!(id(10)));
    assert_eq!(opened["version_no"], 1);
    let renew = json!({"ticket":opened["ticket"]});
    pages::viewer::view(&app, Some(&reader), "renew", &renew)
        .await
        .unwrap();
    sqlx::query("DELETE FROM local_members WHERE user_id=$1")
        .bind(id(2))
        .execute(&pg.runtime)
        .await
        .unwrap();
    assert!(
        pages::viewer::view(&app, Some(&reader), "renew", &renew)
            .await
            .is_err()
    );
    assert!(
        pages::viewer::view(&app, Some(&reader), "redeem", &redeem)
            .await
            .is_err()
    );
    sqlx::query("INSERT INTO local_members(group_id,user_id) VALUES($1,$2)")
        .bind(id(3))
        .bind(id(2))
        .execute(&pg.runtime)
        .await
        .unwrap();
    pages::execute(
        &app,
        &owner,
        "revoke_link",
        json!({"operation_id":Uuid::new_v4(),
        "link_id":first["id"],"access_version":first["access_version"]}),
    )
    .await
    .unwrap();
    assert!(
        pages::viewer::view(&app, Some(&reader), "renew", &renew)
            .await
            .is_err()
    );
    assert!(
        pages::viewer::view(&app, Some(&reader), "redeem", &redeem)
            .await
            .is_err()
    );
    let shared = pages::execute(&app, &reader, "list_items", json!({"shared":true}))
        .await
        .unwrap();
    assert!(!shared.to_string().contains(&id(10).to_string()));
}

async fn library_call(app: &App, actor: &Actor, op: &str, input: Value) -> Result<Value, Error> {
    let mut tx = app.pool.begin().await?;
    sqlx::query("SELECT FROM site FOR SHARE")
        .execute(&mut *tx)
        .await?;
    let result = library::run(app, &mut tx, actor, op, &input).await?;
    tx.commit().await?;
    Ok(result)
}

#[tokio::test]
async fn editor_moves_preserve_configured_activation_even_with_a_closed_team_ceiling() {
    let (pg, app) = setup().await;
    let ada = person(1, true);
    let sam = person(2, true);
    call(
        &app,
        &ada,
        "set_members",
        json!({"project_id":id(7),"access_version":1,
        "grants":[{"principal_id":id(1),"role":"owner"},{"principal_id":id(2),"role":"editor"}]}),
    )
    .await;
    let source = library_call(
        &app,
        &sam,
        "create_folder",
        json!({"project_id":id(7),"title":"Sources"}),
    )
    .await
    .unwrap();
    let target = library_call(
        &app,
        &sam,
        "create_folder",
        json!({"project_id":id(7),"title":"Destination"}),
    )
    .await
    .unwrap();
    let directory: Uuid = serde_json::from_value(target["id"].clone()).unwrap();
    let mut movement = json!({"item_id":source["id"],"expected_version":1,"parent_id":directory});
    let preview = library_call(&app, &sam, "move_preview", movement.clone())
        .await
        .unwrap();
    assert_eq!(preview["activation_before"], "human");
    assert_eq!(preview["activation_after"], "human");
    sqlx::query("UPDATE items SET agent_activation='allow' WHERE id=$1")
        .bind(directory)
        .execute(&pg.runtime)
        .await
        .unwrap();
    assert_eq!(
        library_call(&app, &sam, "move_preview", movement.clone())
            .await
            .unwrap_err()
            .code,
        "owner_required"
    );
    movement["confirmation"] = preview["confirmation"].clone();
    assert_eq!(
        library_call(&app, &sam, "move", movement.clone())
            .await
            .unwrap_err()
            .code,
        "owner_required"
    );
    movement.as_object_mut().unwrap().remove("confirmation");
    let owner_preview = library_call(&app, &ada, "move_preview", movement.clone())
        .await
        .unwrap();
    assert_eq!(owner_preview["activation_before"], "human");
    assert_eq!(owner_preview["activation_after"], "allow");
    // A fixed policy at the root preserves the whole subtree.
    sqlx::query("UPDATE items SET agent_activation='human' WHERE id=$1")
        .bind(serde_json::from_value::<Uuid>(source["id"].clone()).unwrap())
        .execute(&pg.runtime)
        .await
        .unwrap();
    let preview = library_call(&app, &sam, "move_preview", movement.clone())
        .await
        .unwrap();
    assert_eq!(preview["activation_after"], "human");
    movement["confirmation"] = preview["confirmation"].clone();
    library_call(&app, &sam, "move", movement).await.unwrap();
}

#[tokio::test]
async fn additional_owner_can_transfer_a_tree_and_manage_trash_without_carrying_over_policies() {
    let (pg, app) = setup().await;
    let ada = person(1, true);
    let sam = person(2, true);
    let project = call(
        &app,
        &ada,
        "create_project",
        json!({"name":"Destination","owner_id":id(1)}),
    )
    .await;
    let destination: Uuid = serde_json::from_value(project["id"].clone()).unwrap();
    for p in [id(7), destination] {
        change_owners(&app,&ada,json!({"project_id":p,"access_version":1,
            "grants":[{"principal_id":id(1),"role":"owner"},{"principal_id":id(2),"role":"owner"}]})).await;
    }
    let source = library_call(
        &app,
        &sam,
        "create_folder",
        json!({"project_id":id(7),"title":"Guidelines"}),
    )
    .await
    .unwrap();
    library_call(
        &app,
        &sam,
        "create_folder",
        json!({"parent_id":source["id"],"title":"Notes"}),
    )
    .await
    .unwrap();
    sqlx::query("UPDATE items SET agent_activation='allow' WHERE project_id=$1")
        .bind(id(7))
        .execute(&pg.runtime)
        .await
        .unwrap();
    let mut movement =
        json!({"item_id":source["id"],"expected_version":1,"project_id":destination});
    let preview = library_call(&app, &sam, "move_preview", movement.clone())
        .await
        .unwrap();
    assert_eq!(preview["activation_before"], "allow");
    assert_eq!(preview["activation_after"], "human");
    assert_eq!(preview["reset_policies"], 2);
    movement["confirmation"] = preview["confirmation"].clone();
    let moved = library_call(&app, &sam, "move", movement).await.unwrap();
    assert_eq!(moved["project_id"], json!(destination));
    let reset: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM items WHERE project_id=$1 AND agent_activation='inherit'",
    )
    .bind(destination)
    .fetch_one(&pg.runtime)
    .await
    .unwrap();
    assert_eq!(reset, 2);
    let items = library_call(&app, &sam, "list_items", json!({"project_id":destination}))
        .await
        .unwrap();
    assert_eq!(items["items"][0]["role"], "owner");
    let found = library_call(
        &app,
        &sam,
        "search_pages",
        json!({"scope":"project","project_id":destination,"q":"Guidelines"}),
    )
    .await
    .unwrap();
    assert_eq!(found["items"][0]["role"], "owner");
    let mut trash = json!({"item_id":source["id"],"expected_version":moved["version"]});
    let preview = library_call(&app, &sam, "trash_preview", trash.clone())
        .await
        .unwrap();
    trash["confirmation"] = preview["confirmation"].clone();
    let removed = library_call(&app, &sam, "trash", trash).await.unwrap();
    let list = library_call(&app, &sam, "trash_list", json!({"project_id":destination}))
        .await
        .unwrap();
    assert_eq!(list["items"][0]["batch_id"], removed["batch_id"]);
    sqlx::query("UPDATE site SET allow_empty_trash=true")
        .execute(&pg.runtime)
        .await
        .unwrap();
    let preview = library_call(
        &app,
        &sam,
        "empty_preview",
        json!({"project_id":destination}),
    )
    .await
    .unwrap();
    let purged = library_call(
        &app,
        &sam,
        "empty_trash",
        json!({"project_id":destination,"confirmation":preview["confirmation"]}),
    )
    .await
    .unwrap();
    assert_eq!(purged["removed"], 2);
}

#[tokio::test]
async fn unlisted_numbered_versions_can_be_trashed_but_working_copies_stay_private() {
    let (_pg, app) = setup().await;
    let ada = session(&app, 1).await;
    let sam = session(&app, 2).await;
    call(
        &app,
        &ada,
        "set_members",
        json!({"project_id":id(7),"access_version":1,
        "grants":[{"principal_id":id(1),"role":"owner"},{"principal_id":id(2),"role":"editor"}]}),
    )
    .await;
    let draft = |title: &str| {
        json!({"operation_id":Uuid::new_v4(),"project_id":id(7),"title":title,
        "files":[{"path":"index.html","text":"<h1>First version</h1>"}]})
    };
    let working = pages::execute(&app, &sam, "editor_save", draft("Personal edits"))
        .await
        .unwrap();
    let rename = |page: &Value, title: &str| json!({"item_id":page["page_id"],"expected_version":page["expected_version"],"title":title});
    let trash = |page: &Value| json!({"item_id":page["page_id"],"expected_version":page["expected_version"]});
    assert_eq!(
        library_call(&app, &ada, "trash_preview", trash(&working))
            .await
            .unwrap_err()
            .code,
        "not_found"
    );
    assert_eq!(
        library_call(&app, &ada, "rename_item", rename(&working, "Other edits"))
            .await
            .unwrap_err()
            .code,
        "not_found"
    );
    library_call(&app, &sam, "rename_item", rename(&working, "My copy"))
        .await
        .unwrap();
    let saved = pages::execute(&app, &sam, "create_page", draft("New document"))
        .await
        .unwrap();
    let discarded = pages::execute(&app, &sam, "create_page", draft("Outdated document"))
        .await
        .unwrap();
    pages::execute(
        &app,
        &ada,
        "discard_version",
        json!({"submission_id":discarded["submission_id"],"operation_id":Uuid::new_v4()}),
    )
    .await
    .unwrap();
    let root = library_call(&app, &ada, "list_items", json!({"project_id":id(7)}))
        .await
        .unwrap();
    assert_eq!(root["items"], json!([]));
    let drafts = pages::execute(&app, &ada, "drafts", json!({"project_id":id(7)}))
        .await
        .unwrap();
    assert_eq!(drafts["items"].as_array().unwrap().len(), 1);
    assert_eq!(drafts["items"][0]["submission_id"], saved["submission_id"]);
    assert_eq!(drafts["items"][0]["can_trash"], true);

    for page in [saved, discarded] {
        let mut input = trash(&page);
        assert_eq!(
            library_call(&app, &sam, "trash_preview", input.clone())
                .await
                .unwrap_err()
                .code,
            "not_found"
        );
        let preview = library_call(&app, &ada, "trash_preview", input.clone())
            .await
            .unwrap();
        input["confirmation"] = preview["confirmation"].clone();
        library_call(&app, &ada, "trash", input).await.unwrap();
    }
    let list = library_call(&app, &ada, "trash_list", json!({"project_id":id(7)}))
        .await
        .unwrap();
    assert_eq!(list["items"].as_array().unwrap().len(), 2);
    assert!(!list.to_string().contains("My copy"));
}

#[tokio::test]
async fn owner_preview_binds_the_complete_form_session_and_project_impact() {
    let (_pg, app) = setup().await;
    let ada = session(&app, 1).await;
    let sam = session(&app, 2).await;
    let other = Actor {
        credential_id: Uuid::new_v4(),
        ..ada.clone()
    };
    let stale = Actor {
        login_at: (Timestamp::now() - jiff::SignedDuration::from_mins(6)).into(),
        ..ada.clone()
    };
    let mut change = json!({"project_id":id(7),"access_version":1,"grants":[
        {"principal_id":id(1),"role":"owner"},
        {"principal_id":id(2),"role":"owner"},
        {"principal_id":id(3),"role":"viewer"}]});
    for actor in [&sam, &stale] {
        assert!(
            run(&app, actor, "members_preview", change.clone())
                .await
                .is_err()
        );
    }
    let preview = pages::execute(&app, &ada, "members_preview", change.clone())
        .await
        .unwrap();
    let owner = |n, name: &str| json!({"id":id(n),"display_name":name,"disabled":false});
    assert_eq!(preview["owners_before"], json!([owner(1, "Ada")]));
    assert_eq!(
        preview["owners_after"],
        json!([owner(1, "Ada"), owner(2, "Sam")])
    );
    assert_eq!(preview["project_members"], 3);
    assert_eq!(preview["remaining_role"], "owner");
    assert_eq!(preview["name"], "Team library");
    for field in ["pages", "folders", "item_grants", "active_links"] {
        assert_eq!(preview[field], 0);
    }
    let mut signed = change.clone();
    signed["confirmation"] = preview["confirmation"].clone();
    let mut altered = signed.clone();
    altered["grants"][2]["role"] = json!("editor");
    for (actor, body) in [
        (&ada, change.clone()),
        (&other, signed.clone()),
        (&ada, altered),
    ] {
        assert_eq!(
            run(&app, actor, "set_members", body)
                .await
                .unwrap_err()
                .code,
            "preview_stale"
        );
    }
    library_call(
        &app,
        &ada,
        "create_folder",
        json!({"project_id":id(7),"title":"Team docs"}),
    )
    .await
    .unwrap();
    assert_eq!(
        run(&app, &ada, "set_members", signed)
            .await
            .unwrap_err()
            .code,
        "preview_stale"
    );
    let refreshed = pages::execute(&app, &ada, "members_preview", change.clone())
        .await
        .unwrap();
    assert_eq!(refreshed["folders"], 1);
    assert_ne!(refreshed["tree_version"], preview["tree_version"]);
    assert_eq!(refreshed["access_version"], preview["access_version"]);
    let mut approved = change.clone();
    approved["operation_id"] = json!(Uuid::new_v4());
    approved["confirmation"] = refreshed["confirmation"].clone();
    let saved = pages::execute(&app, &ada, "set_members", approved.clone())
        .await
        .unwrap();
    assert_eq!(
        pages::execute(&app, &ada, "set_members", approved)
            .await
            .unwrap(),
        saved
    );
    change["access_version"] = saved["access_version"].clone();
    assert_eq!(
        run(&app, &ada, "members_preview", change.clone())
            .await
            .unwrap_err()
            .code,
        "invalid_request"
    );

    // Sam's direct Viewer grant cannot diminish the group's Editor grant.
    change["grants"][1]["role"] = json!("viewer");
    change["grants"][2]["role"] = json!("editor");
    let preview = pages::execute(&app, &sam, "members_preview", change.clone())
        .await
        .unwrap();
    assert_eq!(preview["remaining_role"], "editor");
    assert_eq!(
        run(&app, &sam, "set_members", change.clone())
            .await
            .unwrap_err()
            .code,
        "preview_stale"
    );
    change["confirmation"] = preview["confirmation"].clone();
    change["operation_id"] = json!(Uuid::new_v4());
    pages::execute(&app, &sam, "set_members", change)
        .await
        .unwrap();
    assert_eq!(
        library::role(&mut app.pool.acquire().await.unwrap(), &sam, id(7), None)
            .await
            .unwrap(),
        Role::Editor
    );
}

#[tokio::test]
async fn owners_cannot_both_leave_from_the_same_membership_snapshot() {
    let (_pg, app) = setup().await;
    let ada = session(&app, 1).await;
    let sam = session(&app, 2).await;
    let owner = |a: &Actor| json!({"principal_id":a.user_id,"role":"owner"});
    async fn reviewed(app: &App, actor: &Actor, version: i64, grants: Value) -> Value {
        let mut body = json!({"project_id":id(7),"access_version":version,"grants":grants});
        let preview = pages::execute(app, actor, "members_preview", body.clone())
            .await
            .unwrap();
        body["confirmation"] = preview["confirmation"].clone();
        body["operation_id"] = json!(Uuid::new_v4());
        body
    }
    let add = reviewed(&app, &ada, 1, json!([owner(&ada), owner(&sam)])).await;
    pages::execute(&app, &ada, "set_members", add)
        .await
        .unwrap();
    let leave_ada = reviewed(&app, &ada, 2, json!([owner(&sam)])).await;
    let leave_sam = reviewed(&app, &sam, 2, json!([owner(&ada)])).await;
    let (one, two) = tokio::join!(
        pages::execute(&app, &ada, "set_members", leave_ada),
        pages::execute(&app, &sam, "set_members", leave_sam)
    );
    assert_ne!(one.is_ok(), two.is_ok());
    let (remaining, outgoing, failed) = if let Err(failed) = one {
        (&ada, &sam, failed)
    } else {
        (&sam, &ada, two.unwrap_err())
    };
    assert_eq!(failed.code, "access_conflict");
    let team = call(&app, remaining, "members", json!({"project_id":id(7)})).await;
    assert_eq!(team["access_version"], 3);
    assert_eq!(team["grants"].as_array().unwrap().len(), 1);
    assert_eq!(team["grants"][0]["principal_id"], json!(remaining.user_id));
    assert!(
        run(&app, outgoing, "members", json!({"project_id":id(7)}))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn single_user_mode_excludes_shared_storage_and_purge_even_for_the_named_owner() {
    let (pg, app) = setup().await;
    let mut owner = session(&app, 1).await;
    let personal = id(6);
    let shared = id(7);
    sqlx::query("UPDATE site SET allow_empty_trash=true")
        .execute(&pg.runtime)
        .await
        .unwrap();
    for (project, bytes) in [(personal, 11_i64), (shared, 17)] {
        sqlx::query(
            "INSERT INTO uploads(credential_id,user_id,project_id,manifest,manifest_hash,total_bytes,expires_at)
             VALUES($1,$2,$3,'[]',sha256('manifest'),$4,now()+interval '15 minutes')",
        ).bind(owner.credential_id).bind(owner.user_id).bind(project).bind(bytes).execute(&pg.runtime).await.unwrap();
    }
    let usage = pages::execute(&app, &owner, "storage_usage", json!({}))
        .await
        .unwrap();
    assert_eq!(usage["projects"].as_array().unwrap().len(), 2);
    assert_eq!(usage["reserved_bytes"], 28);
    assert_eq!(usage["upload_count"], 2);

    let folder = library_call(
        &app,
        &owner,
        "create_folder",
        json!({"project_id":shared,"title":"Temporary"}),
    )
    .await
    .unwrap();
    let mut delete = json!({"item_id":folder["id"],"expected_version":folder["version"]});
    let preview = library_call(&app, &owner, "trash_preview", delete.clone())
        .await
        .unwrap();
    delete["confirmation"] = preview["confirmation"].clone();
    library_call(&app, &owner, "trash", delete).await.unwrap();
    let prepare =
        "SELECT prepare_purge($1,$2,(SELECT tree_version FROM projects WHERE id=$2),sha256($3))";
    let purge = "SELECT purge_trash($1,$2,sha256($3))";
    let handle = b"pending team purge".as_slice();
    let batches: i64 = sqlx::query_scalar(prepare)
        .bind(owner.credential_id)
        .bind(shared)
        .bind(handle)
        .fetch_one(&pg.runtime)
        .await
        .unwrap();
    assert_eq!(batches, 1);

    // Simulate unexpected residual team rows under a single-user site.
    // Only this disposable fixture can change the mode directly.
    sqlx::query("UPDATE site SET multi_user=false")
        .execute(&pg.owner)
        .await
        .unwrap();
    owner.multi_user = false;
    let usage = pages::execute(&app, &owner, "storage_usage", json!({}))
        .await
        .unwrap();
    assert_eq!(usage["projects"].as_array().unwrap().len(), 1);
    assert_eq!(usage["projects"][0]["id"], json!(personal));
    assert_eq!(usage["reserved_bytes"], 11);
    assert_eq!(usage["upload_count"], 1);
    let empty: i64 = sqlx::query_scalar(prepare)
        .bind(owner.credential_id)
        .bind(personal)
        .bind(b"personal".as_slice())
        .fetch_one(&pg.runtime)
        .await
        .unwrap();
    assert_eq!(empty, 0);
    for (sql, key, code) in [
        (prepare, b"new team purge".as_slice(), "23514"),
        (purge, handle, "42501"),
    ] {
        let denied = sqlx::query_scalar::<_, i64>(sql)
            .bind(owner.credential_id)
            .bind(shared)
            .bind(key)
            .fetch_one(&pg.runtime)
            .await
            .unwrap_err();
        assert_eq!(
            denied.as_database_error().unwrap().code().as_deref(),
            Some(code)
        );
    }
    // The denied attempt neither consumed the valid handle nor removed data.
    sqlx::query("UPDATE site SET multi_user=true")
        .execute(&pg.owner)
        .await
        .unwrap();
    let count: i64 = sqlx::query_scalar(purge)
        .bind(owner.credential_id)
        .bind(shared)
        .bind(handle)
        .fetch_one(&pg.runtime)
        .await
        .unwrap();
    assert_eq!(count, 1);
}
