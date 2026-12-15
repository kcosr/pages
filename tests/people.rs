//! Browser administration against the runtime role, real operation receipts,
//! effective grants and actual credentials.
#[path = "support/postgres.rs"]
mod fixture;
use axum::http::{HeaderMap, header};
use fixture::Postgres;
use pages::{Actor, App, Result, auth, execute};
use serde_json::{Value, json};
use uuid::Uuid;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

async fn setup() -> (Postgres, App, Actor) {
    let pg = Postgres::new().await;
    sqlx::query("UPDATE site SET multi_user=true")
        .execute(&pg.owner)
        .await
        .unwrap();
    sqlx::raw_sql(include_str!("support/content.sql"))
        .execute(&pg.runtime)
        .await
        .unwrap();
    let app = App::test(pg.runtime.clone());
    let mut headers = HeaderMap::new();
    headers.insert(header::COOKIE, "__Host-pages=browser".parse().unwrap());
    let actor = auth::authenticate(&app, &headers, false, "/api/v1")
        .await
        .unwrap();
    (pg, app, actor)
}

async fn call(app: &App, actor: &Actor, op: &str, mut data: Value) -> Result<Value> {
    if !matches!(op, "users" | "groups") {
        data["operation_id"] = json!(Uuid::new_v4());
    }
    execute(app, actor, op, data).await
}

async fn member(app: &App, user: Uuid, group: Uuid) -> bool {
    sqlx::query_scalar("SELECT EXISTS(SELECT FROM effective_principals($1) WHERE id=$2)")
        .bind(user)
        .bind(group)
        .fetch_one(&app.pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn local_disable_records_each_directory_removal_and_invalidates_overlapping_grants_once() {
    let (pg, app, actor) = setup().await;
    // Sam belongs to a local group covering two projects. Only the shared
    // project has a grant to the directory group being removed.
    sqlx::raw_sql(
        "DO $seed$
         DECLARE
            tenant uuid := gen_random_uuid();
            member_id uuid := '00000000-0000-0000-0000-000000000002';
            team uuid := gen_random_uuid();
         BEGIN
            UPDATE site SET microsoft_enabled=true,tenant_id=tenant,client_id=gen_random_uuid();
            UPDATE users SET local_login=NULL,password_hash=NULL WHERE id=member_id;
            INSERT INTO entra_users(user_id,tenant_id,object_id,admission,directory_version,
                observation_source,observed_at,valid_until,groups_complete)
                VALUES(member_id,tenant,gen_random_uuid(),'invited',1,'claims',now(),now()+interval '1h',true);
            INSERT INTO principals(id,kind,display_name) VALUES(team,'group','Night sky');
            INSERT INTO groups(id,source) VALUES(team,'entra');
            INSERT INTO entra_groups(group_id,tenant_id,object_id) VALUES(team,tenant,gen_random_uuid());
            INSERT INTO entra_members(user_id,tenant_id,group_id) VALUES(member_id,tenant,team);
            INSERT INTO project_members(project_id,principal_id,role)
                VALUES('00000000-0000-0000-0000-000000000007',team,'viewer');
         END
         $seed$;"
    ).execute(&pg.runtime).await.unwrap();
    let update = json!({"id":id(2),"version":1,"disabled":true,"operation_id":Uuid::new_v4()});
    execute(&app, &actor, "update_user", update.clone())
        .await
        .unwrap();
    execute(&app, &actor, "update_user", update).await.unwrap();
    let changes = execute(&app, &actor, "project_audit", json!({"project_id":id(7)}))
        .await
        .unwrap();
    let events = changes["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["event"] == "directory_members")
        .collect::<Vec<_>>();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["details"]["target_display_name"], "Night sky");
    assert_eq!(
        events[0]["details"]["removed"][0]["principal_id"],
        json!(id(2))
    );
    assert_eq!(events[0]["details"]["removed"][0]["display_name"], "Sam");
    let unrelated = execute(&app, &actor, "project_audit", json!({"project_id":id(6)}))
        .await
        .unwrap();
    assert!(!unrelated.to_string().contains("Night sky"));
    let versions: Vec<i64> =
        sqlx::query_scalar("SELECT access_version FROM projects WHERE id=ANY($1)")
            .bind(vec![id(6), id(7)])
            .fetch_all(&pg.runtime)
            .await
            .unwrap();
    assert_eq!(versions, vec![2, 2]);
}

#[tokio::test]
async fn groups_preserve_membership_and_invalidate_project_confirmations() {
    let (_pg, app, actor) = setup().await;
    let before = call(&app, &actor, "groups", json!({})).await.unwrap();
    let team = &before["items"][0];
    assert_eq!(team["member_ids"], json!([id(2)]));
    assert_eq!(team["project_count"], 2);
    assert_eq!(team["source"], "local");
    let create = call(
        &app,
        &actor,
        "create_group",
        json!({"display_name":"New","member_ids":[id(1),id(2)]}),
    )
    .await
    .unwrap();
    let new_id = create["id"].as_str().unwrap().parse().unwrap();
    assert!(member(&app, id(1), new_id).await);
    for ids in [vec![id(3)], vec![id(2), id(2)], vec![Uuid::new_v4()]] {
        assert!(
            call(
                &app,
                &actor,
                "group_members",
                json!({"id":id(3),"version":1,"member_ids":ids})
            )
            .await
            .is_err()
        );
    }
    let mut request = json!({"id":id(3),"version":1,"member_ids":[],"operation_id":Uuid::new_v4()});
    let changed = execute(&app, &actor, "group_members", request.clone())
        .await
        .unwrap();
    assert_eq!(
        execute(&app, &actor, "group_members", request.clone())
            .await
            .unwrap(),
        changed
    );
    assert!(!member(&app, id(2), id(3)).await);
    let versions: Vec<i64> =
        sqlx::query_scalar("SELECT access_version FROM projects WHERE id=ANY($1)")
            .bind(vec![id(6), id(7)])
            .fetch_all(&app.pool)
            .await
            .unwrap();
    assert_eq!(versions, vec![2, 2]);
    request["member_ids"] = json!([id(2)]);
    assert_eq!(
        execute(&app, &actor, "group_members", request.clone())
            .await
            .unwrap_err()
            .code,
        "operation_mismatch"
    );
    request["operation_id"] = json!(Uuid::new_v4());
    assert_eq!(
        execute(&app, &actor, "group_members", request.clone())
            .await
            .unwrap_err()
            .code,
        "version_conflict"
    );
    request["version"] = json!(2);
    execute(&app, &actor, "group_members", request)
        .await
        .unwrap();
    for (version, disabled) in [(3, true), (4, false)] {
        call(
            &app,
            &actor,
            "update_group",
            json!({"id":id(3),"version":version,"disabled":disabled}),
        )
        .await
        .unwrap();
        assert_eq!(member(&app, id(2), id(3)).await, !disabled);
    }
    let mut delegated = actor.clone();
    delegated.session = false;
    assert!(call(&app, &delegated, "groups", json!({})).await.is_err());
    let mut single = actor.clone();
    single.multi_user = false;
    assert!(call(&app, &single, "groups", json!({})).await.is_err());
}

#[tokio::test]
async fn disabled_accounts_require_deliberate_recovery_and_cannot_reuse_credentials() {
    let (pg, app, actor) = setup().await;
    let cookie = auth::issue_session(&mut app.pool.acquire().await.unwrap(), id(2))
        .await
        .unwrap();
    let mut headers = HeaderMap::new();
    headers.insert(
        header::COOKIE,
        cookie.split(';').next().unwrap().parse().unwrap(),
    );
    assert!(
        auth::authenticate(&app, &headers, false, "/api/v1")
            .await
            .is_ok()
    );
    let update =
        |version: i64, disabled: bool| json!({"version":version,"id":id(2),"disabled":disabled});
    call(&app, &actor, "update_user", update(1, true))
        .await
        .unwrap();
    assert!(
        auth::authenticate(&app, &headers, false, "/api/v1")
            .await
            .is_err()
    );
    assert!(!member(&app, id(2), id(3)).await);
    let suspended = || {
        sqlx::query_scalar::<_, bool>(
            "SELECT suspended_at IS NOT NULL FROM projects WHERE owner_id=$1 AND NOT shared",
        )
        .bind(id(2))
        .fetch_one(&app.pool)
    };
    assert!(suspended().await.unwrap());
    assert!(
        call(
            &app,
            &actor,
            "update_user",
            json!({"id":id(2),"version":2,"resume_personal":true})
        )
        .await
        .is_err()
    );
    call(&app, &actor, "update_user", update(2, false))
        .await
        .unwrap();
    assert!(suspended().await.unwrap());
    assert!(
        auth::authenticate(&app, &headers, false, "/api/v1")
            .await
            .is_err()
    );
    call(
        &app,
        &actor,
        "update_user",
        json!({"id":id(2),"version":3,"resume_personal":true}),
    )
    .await
    .unwrap();
    assert!(!suspended().await.unwrap());
    call(&app, &actor, "update_user", update(4, true))
        .await
        .unwrap();
    // Simulate a separately approved conversion while the owner was disabled.
    sqlx::query("UPDATE projects SET owner_id=$2,shared=true WHERE owner_id=$1 AND NOT shared")
        .bind(id(2))
        .bind(id(1))
        .execute(&pg.owner)
        .await
        .unwrap();
    call(&app, &actor, "update_user", update(5, false))
        .await
        .unwrap();
    assert!(!suspended().await.unwrap());
}

#[tokio::test]
async fn independent_recovery_for_former_administrators_and_last_local_owner() {
    let (_pg, app, actor) = setup().await;
    for fields in [json!({"administrator":false}), json!({"disabled":true})] {
        let mut args = fields;
        args["id"] = json!(id(1));
        args["version"] = json!(1);
        assert!(call(&app, &actor, "update_user", args).await.is_err());
    }
    let created = call(
        &app,
        &actor,
        "create_user",
        json!({"local_login":"alex","display_name":"Alex",
        "password":"For test use only","administrator":true}),
    )
    .await
    .unwrap();
    let alex = &created["id"];
    call(
        &app,
        &actor,
        "update_user",
        json!({"id":alex,"version":1,"administrator":false}),
    )
    .await
    .unwrap();
    assert!(
        call(
            &app,
            &actor,
            "update_user",
            json!({"id":alex,"version":2,"password":"Forbidden test password"})
        )
        .await
        .is_err()
    );
    let rows = call(&app, &actor, "users", json!({})).await.unwrap();
    assert_eq!(
        rows["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["id"] == *alex)
            .unwrap()["password_reset_allowed"],
        false
    );
    call(
        &app,
        &actor,
        "update_user",
        json!({"id":id(2),"version":1,"password":"New test password"}),
    )
    .await
    .unwrap();
    let secrets:i64=sqlx::query_scalar("SELECT count(*) FROM receipts WHERE result::text LIKE '%test password%' OR result::text LIKE '%argon2%'")
        .fetch_one(&app.pool).await.unwrap();
    assert_eq!(secrets, 0);

    // Another administrator without independent local login cannot demote the
    // last local recovery administrator.
    sqlx::query(
        "UPDATE users SET administrator=true,local_login=NULL,password_hash=NULL WHERE id=$1",
    )
    .bind(id(2))
    .execute(&app.pool)
    .await
    .unwrap();
    sqlx::query("UPDATE site SET microsoft_enabled=true,tenant_id=$1,client_id=$2")
        .bind(id(21))
        .bind(id(22))
        .execute(&app.pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO entra_users(user_id,tenant_id,object_id,admission,directory_version)
        VALUES($1,$2,$3,'invited',1)",
    )
    .bind(id(2))
    .bind(id(21))
    .bind(id(23))
    .execute(&app.pool)
    .await
    .unwrap();
    let session = auth::issue_session(&mut app.pool.acquire().await.unwrap(), id(2))
        .await
        .unwrap();
    let mut headers = HeaderMap::new();
    headers.insert(
        header::COOKIE,
        session.split(';').next().unwrap().parse().unwrap(),
    );
    let other = auth::authenticate(&app, &headers, false, "/api/v1")
        .await
        .unwrap();
    let denied = call(
        &app,
        &other,
        "update_user",
        json!({"id":id(1),"version":1,"administrator":false}),
    )
    .await
    .unwrap_err();
    assert_eq!(denied.code, "last_administrator");
}

#[tokio::test]
async fn disabling_a_primary_owner_invalidates_membership_forms_and_preserves_peer_access() {
    let (_pg, app, actor) = setup().await;
    let project = call(
        &app,
        &actor,
        "create_project",
        json!({"name":"Shared guides","owner_id":id(2)}),
    )
    .await
    .unwrap();
    let project_id = &project["id"];
    let grant = |user| json!({"principal_id":id(user),"role":"owner"});
    let saved = call(
        &app,
        &actor,
        "set_members",
        json!({"project_id":project_id,"access_version":1,
        "grants":[grant(1),grant(2)]}),
    )
    .await;
    // This person is a site administrator but needs actual ownership to edit.
    assert!(saved.is_err());
    sqlx::query("INSERT INTO project_members(project_id,principal_id,role) VALUES($1,$2,'owner')")
        .bind(serde_json::from_value::<Uuid>(project_id.clone()).unwrap())
        .bind(actor.user_id)
        .execute(&app.pool)
        .await
        .unwrap();
    let snapshot = execute(&app, &actor, "members", json!({"project_id":project_id}))
        .await
        .unwrap();
    call(
        &app,
        &actor,
        "update_user",
        json!({"id":id(2),"version":1,"disabled":true}),
    )
    .await
    .unwrap();
    let previous = json!({"project_id":project_id,"access_version":snapshot["access_version"],"grants":[grant(1)]});
    let stale = call(&app, &actor, "set_members", previous)
        .await
        .unwrap_err();
    assert_eq!(stale.code, "access_conflict");
    let current = execute(&app, &actor, "members", json!({"project_id":project_id}))
        .await
        .unwrap();
    assert!(
        current["grants"]
            .as_array()
            .unwrap()
            .iter()
            .any(|g| g["principal_id"] == json!(id(2)) && g["disabled"] == true)
    );
    let retained = call(
        &app,&actor,"set_members",
        json!({"project_id":project_id,"access_version":current["access_version"],"grants":[grant(1),grant(2)]})
    ).await.unwrap();
    assert_eq!(current["grants"], retained["grants"]);
    assert_eq!(
        sqlx::query_scalar::<_, Uuid>("SELECT owner_id FROM projects WHERE id=$1")
            .bind(serde_json::from_value::<Uuid>(project_id.clone()).unwrap())
            .fetch_one(&app.pool)
            .await
            .unwrap(),
        id(2)
    );
    let mut update = json!({"project_id":project_id,"access_version":retained["access_version"],"grants":[grant(1)]});
    let preview = execute(&app, &actor, "members_preview", update.clone())
        .await
        .unwrap();
    assert_eq!(preview["owners_before"].as_array().unwrap().len(), 2);
    assert!(
        preview["owners_before"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == json!(id(2)) && p["disabled"] == true)
    );
    update["confirmation"] = preview["confirmation"].clone();
    let updated = call(&app, &actor, "set_members", update).await.unwrap();
    assert_eq!(updated["grants"].as_array().unwrap().len(), 1);
    assert_eq!(updated["grants"][0]["principal_id"], json!(actor.user_id));
}
