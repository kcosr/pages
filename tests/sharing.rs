#[path = "support/postgres.rs"]
mod fixture;
use chrono::Utc;
use fixture::Postgres;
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
        ingress: None,
        admin: user == 1,
        multi_user,
        discovery: false,
        login_at: Utc::now(),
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
        "grants":[{"principal_id":id(3),"role":"manager"},{"principal_id":id(2),"role":"viewer"}]});
    let competing = json!({"project_id":project["id"],"access_version":1,"grants":[]});
    let (a, b) = tokio::join!(
        run(&app, &ada, "set_members", input.clone()),
        run(&app, &ada, "set_members", competing)
    );
    assert_ne!(a.is_ok(), b.is_ok());
    assert_eq!(a.err().or_else(|| b.err()).unwrap().code, "access_conflict");
    let mut next = input;
    next["access_version"] = json!(2);
    let result = call(&app, &ada, "set_members", next).await;
    assert_eq!(result["grants"].as_array().unwrap().len(), 2);
    let effective = library::role(
        &mut app.pool.acquire().await.unwrap(),
        &sam,
        serde_json::from_value(project["id"].clone()).unwrap(),
        None,
    )
    .await
    .unwrap();
    assert_eq!(effective, Role::Manager);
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
    let transfer = json!({"project_id":project["id"],"access_version":4,"owner_id":id(2)});
    let response = call(&app, &ada, "transfer_owner", transfer).await;
    assert_eq!(response["owner_id"], json!(id(2)));
    assert_eq!(response["previous_owner_id"], json!(id(1)));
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
        ingress: Some("direct".into()),
        credential_id: id(5),
        scopes: vec!["publish".into()],
        projects: vec![id(6)],
        ..ada.clone()
    };
    let grant = json!({"principal_id":id(2),"role":"contributor"});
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
    assert_eq!(item_access(&app, &sam, 9).await, Role::Manager);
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
    assert_eq!(item_access(&app, &sam, 9).await, Role::Contributor);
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
    ] {
        let mut request = link(1, true);
        request[k] = v;
        assert!(
            run(&app, &ada, "create_link", request).await.is_err(),
            "{k}"
        );
    }
    let mut request = link(1, true);
    request["snapshot_no"] = json!(1);
    let result = call(&app, &ada, "create_link", request).await;
    assert_eq!(result["access_version"], 2);
    let url = result["url"].as_str().unwrap();
    let (origin, raw) = url.split_once("/s#").unwrap();
    assert_eq!(origin, app.config.management_origin);
    assert_eq!(raw.len(), 43);
    let key: Uuid = serde_json::from_value(result["id"].clone()).unwrap();
    let hashed: Vec<u8> =
        sqlx::query_scalar("SELECT secret_hash::bytea FROM share_links WHERE id=$1")
            .bind(key)
            .fetch_one(&pg.runtime)
            .await
            .unwrap();
    assert_eq!(hashed, pages::digest(raw.as_bytes()));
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
        "INSERT INTO view_tickets(secret_hash,page_id,revision_no,session_id,link_id,link_restricted,expires_at)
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
    let public = call(&app, &ada, "create_link", link(3, false)).await;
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
                       "index_text":false,"direct_agents":true});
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
    let session_id = sqlx::query_scalar("SELECT id FROM credentials WHERE kind='session'")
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
        ..person(1, false)
    };
    let token=pages::account::run(&mut tx,&actor,"create_token",&json!({
        "label":"Fixture","ingress":"direct","scopes":["submit","publish"],"project_ids":[project]
    }),None).await.unwrap();
    tx.commit().await.unwrap();
    let agent = Actor {
        credential_id: serde_json::from_value(token["id"].clone()).unwrap(),
        session: false,
        ingress: Some("direct".into()),
        scopes: vec!["submit".into(), "publish".into()],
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
    assert_eq!(created["status"], "published");
    let page = created["page_id"].clone();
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
    assert_eq!(opened["revision"], 1);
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
