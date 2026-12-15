//! Activation policy and sharing evidence travels in the mutation transaction. Project
//! membership history is visible only to the current owners of a relevant project.
#[path = "support/postgres.rs"]
mod fixture;
use fixture::Postgres;
use pages::{Actor, App, execute, viewer};
use serde_json::{Value, json};
use uuid::Uuid;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

async fn setup() -> (Postgres, App, Actor, Actor) {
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
        VALUES($1,$2,'session','Browser',sha256('sam'),1,sha256('sam csrf'),now()+interval '1 hour')")
        .bind(id(17)).bind(id(2)).execute(&pg.runtime).await.unwrap();
    let app = App::test(pg.runtime.clone());
    async fn person(app: &App, cookie: &str) -> Actor {
        let mut headers = axum::http::HeaderMap::new();
        headers.insert("cookie", format!("__Host-pages={cookie}").parse().unwrap());
        pages::auth::authenticate(app, &headers, false, "/api/v1")
            .await
            .unwrap()
    }
    let ada = person(&app, "browser").await;
    let sam = person(&app, "sam").await;
    (pg, app, ada, sam)
}

async fn run(app: &App, a: &Actor, op: &str, mut input: Value) -> Value {
    if pages::registry::lookup(op).unwrap().idempotent() && input.get("operation_id").is_none() {
        input["operation_id"] = json!(Uuid::new_v4());
    }
    execute(app, a, op, input)
        .await
        .unwrap_or_else(|e| panic!("{op} failed: {e}"))
}

async fn change_owners(app: &App, a: &Actor, mut input: Value) -> Value {
    let preview = run(app, a, "members_preview", input.clone()).await;
    input["confirmation"] = preview["confirmation"].clone();
    run(app, a, "set_members", input).await
}

async fn project(app: &App, a: &Actor, number: u128) -> Value {
    run(app, a, "project_audit", json!({"project_id":id(number)})).await
}

fn event<'a>(rows: &'a Value, operation: &str) -> &'a Value {
    rows["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["event"] == operation)
        .unwrap_or_else(|| panic!("missing {operation} event"))
}

async fn version(app: &App, project: u128) -> i64 {
    sqlx::query_scalar("SELECT access_version FROM projects WHERE id=$1")
        .bind(id(project))
        .fetch_one(&app.pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn access_deltas_follow_the_current_owner_and_only_the_projects_affected_at_the_time() {
    let (pg, app, ada, sam) = setup().await;
    // Set Sam as a non-administrator owner of project 7. Group 3 is granted
    // access to that project and to two different targets within project 6.
    sqlx::query("UPDATE projects SET owner_id=$2 WHERE id=$1")
        .bind(id(7))
        .bind(id(2))
        .execute(&pg.runtime)
        .await
        .unwrap();
    let denied = json!({"project_id":id(7)});
    assert!(
        execute(&app, &ada, "project_audit", denied.clone())
            .await
            .is_err()
    );
    assert!(execute(&app, &sam, "audit", json!({})).await.is_err());
    assert!(
        execute(&app, &sam, "project_audit", json!({"project_id":id(6)}))
            .await
            .is_err()
    );
    let mut machine = sam.clone();
    machine.session = false;
    assert!(
        execute(&app, &machine, "project_audit", denied)
            .await
            .is_err()
    );
    let change = json!({"id":id(3),"member_ids":[id(1)],"version":1,"operation_id":Uuid::new_v4()});
    let receipt = run(&app, &ada, "group_members", change.clone()).await;
    assert_eq!(run(&app, &ada, "group_members", change).await, receipt);
    run(
        &app,
        &ada,
        "update_group",
        json!({"id":id(3),"version":2,"display_name":"Stargazers"}),
    )
    .await;
    let member_feed = project(&app, &sam, 7).await;
    let group = event(&member_feed, "group_members");
    assert_eq!(group["actor_display_name"], "Ada");
    assert_eq!(group["details"]["target_id"], json!(id(3)));
    assert_eq!(
        group["details"]["removed"],
        json!([{"principal_id":id(2),"display_name":"Sam","role":"member"}])
    );
    assert_eq!(
        group["details"]["added"],
        json!([{"principal_id":id(1),"display_name":"Ada","role":"member"}])
    );
    let renamed = &event(&member_feed, "update_group")["details"];
    assert_eq!(renamed["before"]["display_name"], "Astronomy");
    assert_eq!(renamed["after"]["display_name"], "Stargazers");
    assert!(!member_feed.to_string().contains("Atlas"));
    let personal = project(&app, &ada, 6).await;
    assert_eq!(personal["items"].as_array().unwrap().len(), 2);
    assert_eq!(member_feed["items"].as_array().unwrap().len(), 2);

    let members = json!({"project_id":id(7),"access_version":version(&app,7).await,
        "grants":[{"principal_id":id(2),"role":"owner"},{"principal_id":id(3),"role":"editor"}]});
    run(&app, &sam, "set_members", members.clone()).await;
    let mut stale = members;
    stale["operation_id"] = json!(Uuid::new_v4());
    assert_eq!(
        execute(&app, &sam, "set_members", stale)
            .await
            .unwrap_err()
            .status,
        409
    );
    let feed = project(&app, &sam, 7).await;
    assert_eq!(feed["items"].as_array().unwrap().len(), 3);
    let changed = &event(&feed, "set_members")["details"];
    assert_eq!(changed["removed"][0]["role"], "viewer");
    assert_eq!(changed["added"][0]["role"], "editor");
    assert_eq!(changed["added"][0]["display_name"], "Stargazers");
    let admin = run(&app, &ada, "audit", json!({})).await;
    assert_eq!(event(&admin, "set_members")["details"], json!({}));

    run(
        &app,
        &sam,
        "set_members",
        json!({"project_id":id(7),"access_version":version(&app,7).await,
        "grants":[{"principal_id":id(2),"role":"owner"}]}),
    )
    .await;
    run(
        &app,
        &ada,
        "group_members",
        json!({"id":id(3),"version":3,"member_ids":[]}),
    )
    .await;
    run(
        &app,
        &sam,
        "set_members",
        json!({"project_id":id(7),"access_version":version(&app,7).await,
        "grants":[{"principal_id":id(2),"role":"owner"},{"principal_id":id(3),"role":"viewer"}]}),
    )
    .await;
    let history = project(&app, &sam, 7).await;
    let filtered = history["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["event"] == "group_members")
        .count();
    assert_eq!(
        filtered, 1,
        "re-adding a group must not expose changes made in its absence"
    );
    run(
        &app,
        &ada,
        "set_grants",
        json!({"item_id":id(8),"access_version":version(&app,6).await,
        "grants":[{"principal_id":id(2),"role":"editor"}]}),
    )
    .await;
    let feed = project(&app, &ada, 6).await;
    let grant = &event(&feed, "set_grants")["details"];
    assert_eq!(grant["target_display_name"], "Guides");
    assert_eq!(grant["added"][0]["principal_id"], json!(id(2)));
    assert_eq!(grant["removed"][0]["role"], "editor");

    let owners = |second: bool| {
        let mut grants = vec![
            json!({"principal_id":id(1),"role":"owner"}),
            json!({"principal_id":id(3),"role":"viewer"}),
        ];
        if second {
            grants.push(json!({"principal_id":id(2),"role":"owner"}));
        }
        grants
    };
    change_owners(
        &app,
        &sam,
        json!({"project_id":id(7),"access_version":version(&app,7).await,"grants":owners(true)}),
    )
    .await;
    let introduced = project(&app, &ada, 7).await;
    assert_eq!(introduced, project(&app, &sam, 7).await);
    let owners_added = &event(&introduced, "set_members")["details"];
    assert_eq!(owners_added["added"][0]["role"], "owner");
    assert_eq!(owners_added["added"][0]["principal_id"], json!(id(1)));
    change_owners(
        &app,
        &ada,
        json!({"project_id":id(7),"access_version":version(&app,7).await,"grants":owners(false)}),
    )
    .await;
    assert!(
        execute(&app, &sam, "project_audit", json!({"project_id":id(7)}))
            .await
            .is_err()
    );
    let now = project(&app, &ada, 7).await;
    let owners = &event(&now, "set_members")["details"];
    assert_eq!(owners["added"], json!([]));
    assert_eq!(owners["removed"][0]["role"], "owner");
    assert_eq!(owners["removed"][0]["principal_id"], json!(id(2)));
    assert!(
        sqlx::query("DELETE FROM audit_project_impact")
            .execute(&pg.runtime)
            .await
            .is_err()
    );
}

async fn sharing(app: &App, a: &Actor, public: bool) -> Value {
    let current = run(app, a, "settings", json!({})).await;
    run(
        app,
        a,
        "set_settings",
        json!({"access_version":current["access_version"],"public_links":public,
        "allow_api_tokens":true,"index_text":false,"allow_empty_trash":false}),
    )
    .await
}

async fn link(app: &App, a: &Actor, targets: Vec<Uuid>) -> (Value, Value) {
    let mut data = json!({"page_id":id(9),"access_version":version(app,6).await,
        "restricted":!targets.is_empty(),"recipient_ids":targets,"snapshot_no":1,"expires_at":null});
    let preview = run(app, a, "link_preview", data.clone()).await;
    data["confirmation"] = preview["confirmation"].clone();
    (run(app, a, "create_link", data).await, preview)
}

#[tokio::test]
async fn link_recipients_and_security_changes_are_audited_without_secrets() {
    let (pg, app, ada, sam) = setup().await;
    sharing(&app, &ada, true).await;
    let (named, confirmation) = link(&app, &ada, vec![sam.user_id]).await;
    let secret = |data: &Value| {
        data["url"]
            .as_str()
            .unwrap()
            .split_once("/s#")
            .unwrap()
            .1
            .to_owned()
    };
    let named_view = viewer::view(
        &app,
        Some(&sam),
        "redeem",
        &json!({"secret":secret(&named)}),
    )
    .await
    .unwrap();
    let (public, _) = link(&app, &ada, vec![]).await;
    let open = viewer::view(&app, None, "redeem", &json!({"secret":secret(&public)}))
        .await
        .unwrap();
    sharing(&app, &ada, false).await;
    let tickets: (i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE link_restricted=false),
        count(*) FILTER (WHERE link_restricted=true) FROM view_tickets",
    )
    .fetch_one(&pg.runtime)
    .await
    .unwrap();
    assert_eq!(tickets, (0, 1));
    assert!(
        viewer::view(&app, None, "renew", &json!({"ticket":open["ticket"]}))
            .await
            .is_err()
    );
    assert!(
        viewer::view(
            &app,
            Some(&sam),
            "renew",
            &json!({"ticket":named_view["ticket"]})
        )
        .await
        .is_ok()
    );
    run(
        &app,
        &ada,
        "revoke_link",
        json!({"link_id":named["id"],"access_version":version(&app,6).await}),
    )
    .await;
    let feed = project(&app, &ada, 6).await;
    let created = feed["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["event"] == "create_link" && row["details"]["target_id"] == named["id"])
        .unwrap();
    assert_eq!(created["details"]["after"]["restricted"], true);
    assert_eq!(created["details"]["after"]["snapshot_no"], 1);
    let removed = &event(&feed, "revoke_link")["details"];
    assert_eq!(removed["before"]["revoked"], false);
    assert_eq!(removed["after"]["revoked"], true);
    assert_eq!(removed["removed"], created["details"]["added"]);
    assert_eq!(removed["removed"][0]["display_name"], "Sam");
    assert_eq!(removed["removed"][0]["role"], "recipient");

    let password = pages::secret();
    run(
        &app,
        &ada,
        "update_user",
        json!({"id":sam.user_id,"version":1,"password":password,"disabled":true}),
    )
    .await;
    run(
        &app,
        &ada,
        "set_activation_policy",
        json!({"policy_version":1,"allow_team_activation":true}),
    )
    .await;
    let audit = run(&app, &ada, "audit", json!({})).await;
    assert_eq!(
        event(&audit, "set_settings")["details"]["before"]["public_links"],
        true
    );
    assert_eq!(
        event(&audit, "set_settings")["details"]["after"]["public_links"],
        false
    );
    assert_eq!(
        event(&audit, "set_activation_policy")["details"]["before"]["allow_team_activation"],
        false
    );
    assert_eq!(
        event(&audit, "set_activation_policy")["details"]["after"]["allow_team_activation"],
        true
    );
    let user = &event(&audit, "update_user")["details"];
    assert_eq!(user["password_reset"], true);
    assert_eq!(user["before"]["disabled"], false);
    assert_eq!(user["after"]["disabled"], true);
    let stored: String =
        sqlx::query_scalar("SELECT string_agg(details::text,'') FROM audit_events")
            .fetch_one(&pg.runtime)
            .await
            .unwrap();
    for sensitive in [
        password,
        secret(&named),
        secret(&public),
        confirmation["confirmation"].as_str().unwrap().to_string(),
        open["ticket"].as_str().unwrap().to_string(),
    ] {
        assert!(!stored.contains(&sensitive));
        assert!(!audit.to_string().contains(&sensitive));
    }
}

#[tokio::test]
async fn project_and_item_policy_audit_tracks_both_sides_for_every_owner() {
    let (_pg, app, ada, sam) = setup().await;
    change_owners(
        &app,
        &ada,
        json!({"project_id":id(7),"access_version":1,
         "grants":[{"principal_id":id(1),"role":"owner"},{"principal_id":id(2),"role":"owner"}]}),
    )
    .await;
    let folder = run(
        &app,
        &sam,
        "create_folder",
        json!({"project_id":id(7),"title":"Guides"}),
    )
    .await;
    run(
        &app,
        &sam,
        "set_project_policy",
        json!({"project_id":id(7),"access_version":version(&app,7).await,"policy":"allow"}),
    )
    .await;
    run(
        &app,
        &sam,
        "set_item_policy",
        json!({"item_id":folder["id"],"access_version":version(&app,7).await,"policy":"human"}),
    )
    .await;
    let feed = project(&app, &ada, 7).await;
    assert_eq!(feed, project(&app, &sam, 7).await);
    for (op, target, before, after) in [
        ("set_project_policy", json!(id(7)), "human", "allow"),
        ("set_item_policy", folder["id"].clone(), "inherit", "human"),
    ] {
        let detail = &event(&feed, op)["details"];
        assert_eq!(detail["target_id"], target);
        assert_eq!(detail["before"]["policy"], before);
        assert_eq!(detail["after"]["policy"], after);
    }
}
