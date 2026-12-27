#[path = "support/postgres.rs"]
mod fixture;

use fixture::Postgres;
use pages::{Actor, Result, recovery};
use serde_json::{Value, json};
use sqlx::PgPool;
use std::{fs, io::Write, os::unix::fs::PermissionsExt};
use tempfile::NamedTempFile;
use tokio::process::Command;
use uuid::Uuid;

const OLD: Uuid = Uuid::from_u128(1);
const PERSONAL: Uuid = Uuid::from_u128(6);
const SHARED: Uuid = Uuid::from_u128(7);
const REQUESTER: Uuid = Uuid::from_u128(20);
const OPERATOR: Uuid = Uuid::from_u128(21);
const RECIPIENT: Uuid = Uuid::from_u128(22);

async fn setup() -> (Postgres, Actor) {
    let pg = Postgres::new().await;
    sqlx::query("UPDATE site SET multi_user=true")
        .execute(&pg.owner)
        .await
        .unwrap();
    sqlx::raw_sql(include_str!("support/content.sql"))
        .execute(&pg.runtime)
        .await
        .unwrap();
    for (id, login) in [
        (REQUESTER, "requester"),
        (OPERATOR, "operator"),
        (RECIPIENT, "recipient"),
    ] {
        sqlx::query("INSERT INTO principals(id,kind,display_name) VALUES($1,'user',$2)")
            .bind(id)
            .bind(login)
            .execute(&pg.runtime)
            .await
            .unwrap();
        sqlx::query("INSERT INTO users(id,administrator,local_login,password_hash) VALUES($1,true,$2,'test only')")
            .bind(id).bind(login).execute(&pg.runtime).await.unwrap();
        sqlx::query("INSERT INTO projects(name,owner_id,shared) VALUES('My pages',$1,false)")
            .bind(id)
            .execute(&pg.runtime)
            .await
            .unwrap();
    }
    sqlx::query("UPDATE principals SET disabled_at=now(),version=version+1 WHERE id=$1")
        .bind(OLD)
        .execute(&pg.runtime)
        .await
        .unwrap();
    sqlx::query(
        "UPDATE projects SET suspended_at=now(),suspension_reason='owner_disabled' WHERE id=$1",
    )
    .bind(PERSONAL)
    .execute(&pg.runtime)
    .await
    .unwrap();
    let (credential_id,login_at)=sqlx::query_as("INSERT INTO credentials(user_id,kind,label,secret_hash,csrf_hash,security_version,expires_at)
        VALUES($1,'session','Browser',sha256('recovery session'::bytea),sha256('recovery csrf'::bytea),1,
               now()+interval '1 hour') RETURNING id,authenticated_at")
        .bind(REQUESTER).fetch_one(&pg.runtime).await.unwrap();
    let actor = Actor {
        user_id: REQUESTER,
        credential_id,
        session: true,
        oauth: None,
        admin: true,
        multi_user: true,
        scopes: vec![],
        projects: vec![],
        login_at,
    };
    (pg, actor)
}

async fn request(pool: &PgPool, actor: &Actor, body: &Value) -> Result<Value> {
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT singleton FROM site FOR UPDATE")
        .execute(&mut *tx)
        .await?;
    let result = recovery::run(&mut tx, actor, "request_recovery", body).await?;
    tx.commit().await?;
    Ok(result)
}

fn payload(project: Uuid) -> Value {
    json!({"project_id":project,"owner_id":OLD,"new_owner_id":RECIPIENT,
        "kind":if project==SHARED {"reassign"}else{"convert"},
        "reason":"Account permanently closed","owner_version":2,
        "access_version":1,"tree_version":1})
}

async fn owner_key(pg: &Postgres, operator: Option<Uuid>) -> NamedTempFile {
    let mut file = NamedTempFile::new_in(pg.cluster.root()).unwrap();
    let secret = hex::encode(rand::random::<[u8; 32]>());
    writeln!(file, "{secret}").unwrap();
    if let Some(user) = operator {
        manage(pg, Some(&file), user, "enroll", true).await;
    }
    file
}

async fn manage(
    pg: &Postgres,
    key: Option<&NamedTempFile>,
    user: Uuid,
    action: &str,
    success: bool,
) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_pages"));
    cmd.env_clear()
        .env("PAGES_OWNER_DATABASE_URL", &pg.owner_url);
    if let Some(file) = key {
        cmd.env("PAGES_RECOVERY_KEY_FILE", file.path());
    }
    let output = cmd
        .args(["admin", "recovery-operator", action, &user.to_string()])
        .output()
        .await
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    if let Some(file) = key {
        let secret = fs::read_to_string(file.path()).unwrap();
        let hash = hex::encode(pages::digest(secret.trim().as_bytes()));
        for text in [&stdout, &stderr] {
            assert!(!text.contains(secret.trim()) && !text.contains(&hash));
        }
    }
    assert_eq!(output.status.success(), success, "{stdout} {stderr}");
    if success {
        let state = match action {
            "enroll" => "enrolled",
            "replace" => "replaced",
            "disable" => "disabled",
            _ => unreachable!(),
        };
        assert_eq!(
            serde_json::from_str::<Value>(&stdout).unwrap(),
            json!({"user_id":user,"state":state})
        );
    }
}

async fn decide(
    pg: &Postgres,
    key: &NamedTempFile,
    id: Uuid,
    action: &str,
    success: bool,
) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_pages"))
        .env_clear()
        .env("PAGES_OWNER_DATABASE_URL", &pg.owner_url)
        .env("PAGES_RECOVERY_KEY_FILE", key.path())
        .env("USER", OPERATOR.to_string())
        .args(["admin", "recovery", action, &id.to_string()])
        .output()
        .await
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let secret = std::fs::read_to_string(key.path()).unwrap();
    assert!(!stdout.contains(secret.trim()) && !stderr.contains(secret.trim()));
    assert_eq!(output.status.success(), success, "{stdout} {stderr}");
    stdout.into_owned()
}

async fn state(pg: &Postgres, id: Uuid) -> String {
    sqlx::query_scalar("SELECT state FROM recovery_requests WHERE id=$1")
        .bind(id)
        .fetch_one(&pg.owner)
        .await
        .unwrap()
}

async fn rank(pg: &Postgres, user: Uuid, project: Uuid) -> i32 {
    sqlx::query_scalar("SELECT item_role($1,$2,NULL)")
        .bind(user)
        .bind(project)
        .fetch_one(&pg.runtime)
        .await
        .unwrap()
}

async fn issue(pg: &Postgres, actor: &Actor, body: &Value) -> Uuid {
    let result = request(&pg.runtime, actor, body).await.unwrap();
    assert_eq!(result["state"], "pending");
    assert_eq!(result["project_id"], body["project_id"]);
    assert!(result["expires_at"].is_string());
    assert!(!result.to_string().contains("Atlas"));
    result["id"].as_str().unwrap().parse().unwrap()
}

#[tokio::test]
async fn only_an_independently_bound_operator_can_reassign() {
    let (pg, actor) = setup().await;
    let mut db = pg.runtime.acquire().await.unwrap();
    let result = recovery::run(&mut db, &actor, "recoveries", &json!({}))
        .await
        .unwrap();
    assert_eq!(result["items"].as_array().unwrap().len(), 2);
    assert!(!result.to_string().contains("Atlas"));
    drop(db);
    let body = payload(SHARED);
    let mut denied = actor.clone();
    denied.session = false;
    assert!(request(&pg.runtime, &denied, &body).await.is_err());
    denied = actor.clone();
    denied.multi_user = false;
    assert!(request(&pg.runtime, &denied, &body).await.is_err());
    denied = actor.clone();
    denied.login_at = (denied.login_at.to_jiff() - jiff::SignedDuration::from_mins(6)).into();
    assert!(request(&pg.runtime, &denied, &body).await.is_err());
    let id = issue(&pg, &actor, &body).await;
    for unauthorized in [None, Some(REQUESTER), Some(RECIPIENT)] {
        let secret = owner_key(&pg, unauthorized).await;
        decide(&pg, &secret, id, "apply", false).await;
        assert_eq!(state(&pg, id).await, "pending");
    }
    let operator = owner_key(&pg, Some(OPERATOR)).await;
    let preview = decide(&pg, &operator, id, "inspect", true).await;
    assert_eq!(
        serde_json::from_str::<Value>(&preview).unwrap()["state"],
        "pending"
    );
    assert!(preview.contains("Account permanently closed"));
    assert!(!preview.contains("Atlas"));
    assert_eq!(state(&pg, id).await, "pending");
    let approved = decide(&pg, &operator, id, "apply", true).await;
    assert_eq!(
        serde_json::from_str::<Value>(&approved).unwrap()["state"],
        "applied"
    );
    assert_eq!(state(&pg, id).await, "applied");
    assert_eq!(rank(&pg, RECIPIENT, SHARED).await, 4);
    assert_eq!(rank(&pg, OPERATOR, SHARED).await, 0);
    assert_eq!(rank(&pg, REQUESTER, SHARED).await, 0);
    assert_eq!(rank(&pg, Uuid::from_u128(2), SHARED).await, 1);
    decide(&pg, &operator, id, "reject", false).await;
}

#[tokio::test]
async fn reactivation_expiry_and_stale_permissions_cancel_recovery() {
    let (pg, actor) = setup().await;
    let body = payload(SHARED);
    let operator = owner_key(&pg, Some(OPERATOR)).await;
    let expired = issue(&pg, &actor, &body).await;
    sqlx::query(
        "UPDATE recovery_requests SET created_at=now()-interval '2 days',
        expires_at=now()-interval '1 day' WHERE id=$1",
    )
    .bind(expired)
    .execute(&pg.owner)
    .await
    .unwrap();
    decide(&pg, &operator, expired, "apply", false).await;
    assert_eq!(state(&pg, expired).await, "cancelled");
    let declined = issue(&pg, &actor, &body).await;
    let rejected = decide(&pg, &operator, declined, "reject", true).await;
    assert_eq!(
        serde_json::from_str::<Value>(&rejected).unwrap()["state"],
        "rejected"
    );
    assert_eq!(state(&pg, declined).await, "rejected");
    let stale = issue(&pg, &actor, &body).await;
    sqlx::query("UPDATE projects SET access_version=access_version+1 WHERE id=$1")
        .bind(SHARED)
        .execute(&pg.owner)
        .await
        .unwrap();
    decide(&pg, &operator, stale, "apply", false).await;
    assert_eq!(state(&pg, stale).await, "cancelled");
    assert!(request(&pg.runtime, &actor, &body).await.is_err());
    let mut body = body;
    body["access_version"] = json!(2);
    let withdrawn = issue(&pg, &actor, &body).await;
    sqlx::query("UPDATE principals SET disabled_at=NULL,version=version+1 WHERE id=$1")
        .bind(OLD)
        .execute(&pg.runtime)
        .await
        .unwrap();
    decide(&pg, &operator, withdrawn, "apply", false).await;
    assert_eq!(state(&pg, withdrawn).await, "cancelled");
    assert_eq!(rank(&pg, OLD, SHARED).await, 4);
    assert_eq!(rank(&pg, RECIPIENT, SHARED).await, 0);
}

#[tokio::test]
async fn personal_conversion_requires_authorization_and_revokes_access() {
    let (pg, actor) = setup().await;
    let mut body = payload(PERSONAL);
    assert!(request(&pg.runtime, &actor, &body).await.is_err());
    body["authorization"] = json!("Organizational approval 124");
    let id = issue(&pg, &actor, &body).await;
    let operator = owner_key(&pg, Some(OPERATOR)).await;
    let preview = decide(&pg, &operator, id, "inspect", true).await;
    assert!(preview.contains("Organizational approval 124"));
    assert!(!preview.contains("Atlas"));
    decide(&pg, &operator, id, "apply", true).await;
    let shared: bool =
        sqlx::query_scalar("SELECT shared AND suspended_at IS NULL FROM projects WHERE id=$1")
            .bind(PERSONAL)
            .fetch_one(&pg.runtime)
            .await
            .unwrap();
    assert!(shared);
    assert_eq!(rank(&pg, RECIPIENT, PERSONAL).await, 4);
    assert_eq!(rank(&pg, OPERATOR, PERSONAL).await, 0);
    let private: bool = sqlx::query_scalar(
        "SELECT
        NOT EXISTS(SELECT FROM item_grants) AND NOT EXISTS(SELECT FROM view_tickets)
        AND NOT EXISTS(SELECT FROM share_links WHERE revoked_at IS NULL)
        AND NOT EXISTS(SELECT FROM credential_projects)
        AND NOT EXISTS(SELECT FROM projects WHERE owner_id=$1 AND NOT shared)
        AND (SELECT count(*) FROM publications)=2",
    )
    .bind(OLD)
    .fetch_one(&pg.runtime)
    .await
    .unwrap();
    assert!(private);
    let recorded: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_events WHERE event='recovery.applied'
        AND actor_id=$1 AND project_id=$2 AND details->>'request_id'=$3",
    )
    .bind(OPERATOR)
    .bind(PERSONAL)
    .bind(id.to_string())
    .fetch_one(&pg.runtime)
    .await
    .unwrap();
    assert_eq!(recorded, 1);
}

#[tokio::test]
async fn administrator_replay_requires_current_role_and_operator_rotation_invalidates_prior_binding()
 {
    let (pg, actor) = setup().await;
    let app = pages::App::test(pg.runtime.clone());
    let victims = pages::execute(&app, &actor, "recoveries", json!({}))
        .await
        .unwrap();
    assert_eq!(victims["items"].as_array().unwrap().len(), 2);
    assert_eq!(
        victims["items"][0]["owners"],
        json!([{"id":OLD,"display_name":"Ada","disabled":true}])
    );
    let mut body = payload(SHARED);
    body["operation_id"] = json!(Uuid::new_v4());
    let submitted = pages::execute(&app, &actor, "request_recovery", body.clone())
        .await
        .unwrap();
    let replay = pages::execute(&app, &actor, "request_recovery", body.clone())
        .await
        .unwrap();
    assert_eq!(submitted, replay);
    let id: Uuid = submitted["id"].as_str().unwrap().parse().unwrap();
    let operator = owner_key(&pg, Some(OPERATOR)).await;
    sqlx::query("UPDATE users SET security_version=security_version+1 WHERE id=$1")
        .bind(OPERATOR)
        .execute(&pg.runtime)
        .await
        .unwrap();
    decide(&pg, &operator, id, "apply", false).await;
    assert_eq!(state(&pg, id).await, "pending");
    sqlx::query("UPDATE users SET administrator=false WHERE id=$1")
        .bind(REQUESTER)
        .execute(&pg.runtime)
        .await
        .unwrap();
    assert!(
        pages::execute(&app, &actor, "request_recovery", body)
            .await
            .is_err()
    );
    let pending: i64 = sqlx::query_scalar("SELECT count(id) FROM recovery_requests")
        .fetch_one(&pg.runtime)
        .await
        .unwrap();
    assert_eq!(pending, 1);
}

#[tokio::test]
async fn operator_keys_require_private_files_and_audited_owner_commands() {
    let (pg, actor) = setup().await;
    let id = issue(&pg, &actor, &payload(SHARED)).await;
    let key = owner_key(&pg, None).await;
    let mode = |bits| fs::set_permissions(key.path(), fs::Permissions::from_mode(bits)).unwrap();
    manage(&pg, None, OPERATOR, "enroll", false).await;
    mode(0o644);
    manage(&pg, Some(&key), OPERATOR, "enroll", false).await;
    mode(0o400);
    for excluded in [OLD, Uuid::from_u128(2)] {
        manage(&pg, Some(&key), excluded, "enroll", false).await;
    }
    manage(&pg, Some(&key), OPERATOR, "replace", false).await;
    manage(&pg, Some(&key), OPERATOR, "enroll", true).await;
    manage(&pg, Some(&key), OPERATOR, "enroll", false).await;
    manage(&pg, Some(&key), OPERATOR, "replace", false).await;
    manage(&pg, Some(&key), RECIPIENT, "enroll", false).await;
    mode(0o644);
    decide(&pg, &key, id, "inspect", false).await;
    mode(0o400);
    decide(&pg, &key, id, "inspect", true).await;

    let next = owner_key(&pg, None).await;
    manage(&pg, Some(&next), OPERATOR, "replace", true).await;
    decide(&pg, &key, id, "inspect", false).await;
    decide(&pg, &next, id, "inspect", true).await;
    manage(&pg, None, OPERATOR, "disable", true).await;
    manage(&pg, None, OPERATOR, "disable", false).await;
    manage(&pg, Some(&next), OPERATOR, "replace", false).await;
    decide(&pg, &next, id, "apply", false).await;
    assert_eq!(state(&pg, id).await, "pending");
    let events: Vec<(String, Value)> = sqlx::query_as(
        "SELECT event,details FROM audit_events
       WHERE event LIKE 'recovery_operator.%' ORDER BY id",
    )
    .fetch_all(&pg.owner)
    .await
    .unwrap();
    let expected: Vec<_> = ["enrolled", "replaced", "disabled"]
        .into_iter()
        .map(|state| {
            (
                format!("recovery_operator.{state}"),
                json!({"user_id":OPERATOR,"state":state}),
            )
        })
        .collect();
    assert_eq!(events, expected);
}

#[tokio::test]
async fn recovery_requires_all_owners_disabled_and_drops_all_previous_owner_grants() {
    let (pg, actor) = setup().await;
    let operator = owner_key(&pg, Some(OPERATOR)).await;
    let peer = Uuid::from_u128(2);
    sqlx::query("INSERT INTO project_members(project_id,principal_id,role) VALUES ($1,$2,'owner'),($1,$3,'editor')")
        .bind(SHARED).bind(peer).bind(RECIPIENT).execute(&pg.runtime).await.unwrap();
    let listing = recovery::run(
        &mut pg.runtime.acquire().await.unwrap(),
        &actor,
        "recoveries",
        &json!({}),
    )
    .await
    .unwrap();
    assert!(
        listing["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["project_id"] != json!(SHARED))
    );
    let body = payload(SHARED);
    assert_eq!(
        request(&pg.runtime, &actor, &body).await.unwrap_err().code,
        "recovery_stale"
    );

    // The operator decision rechecks all owners, even if external admission
    // changed without changing the original primary owner's version.
    let disable = "UPDATE principals SET disabled_at=now() WHERE id=$1";
    let enable = "UPDATE principals SET disabled_at=NULL WHERE id=$1";
    sqlx::query(disable)
        .bind(peer)
        .execute(&pg.runtime)
        .await
        .unwrap();
    let cancelled = issue(&pg, &actor, &body).await;
    sqlx::query(enable)
        .bind(peer)
        .execute(&pg.runtime)
        .await
        .unwrap();
    decide(&pg, &operator, cancelled, "apply", false).await;
    assert_eq!(state(&pg, cancelled).await, "cancelled");
    assert_eq!(rank(&pg, peer, SHARED).await, 4);

    sqlx::query(disable)
        .bind(peer)
        .execute(&pg.runtime)
        .await
        .unwrap();
    let listing = recovery::run(
        &mut pg.runtime.acquire().await.unwrap(),
        &actor,
        "recoveries",
        &json!({}),
    )
    .await
    .unwrap();
    let shared = listing["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["project_id"] == json!(SHARED))
        .unwrap();
    assert_eq!(
        shared["owners"],
        json!([{"id":OLD,"display_name":"Ada","disabled":true},{"id":peer,"display_name":"Sam","disabled":true}])
    );
    let applied = issue(&pg, &actor, &body).await;
    for (action, memberships) in [("inspect", Some(4)), ("apply", None), ("inspect", Some(2))] {
        let result: Value =
            serde_json::from_str(&decide(&pg, &operator, applied, action, true).await).unwrap();
        assert_eq!(result["old_owner_ids"], json!([OLD, peer]));
        assert!(result.get("old_owner_id").is_none());
        if let Some(count) = memberships {
            assert_eq!(result["impact"]["memberships"], count);
        }
    }
    let recorded: Vec<Value> = sqlx::query_scalar(
        "SELECT details->'old_owner_ids' FROM audit_events WHERE details->>'request_id'=$1",
    )
    .bind(applied.to_string())
    .fetch_all(&pg.runtime)
    .await
    .unwrap();
    assert_eq!(recorded, vec![json!([OLD, peer]); 4]);
    sqlx::query(enable)
        .bind(peer)
        .execute(&pg.runtime)
        .await
        .unwrap();
    let owners: Vec<Uuid> =
        sqlx::query_scalar("SELECT user_id FROM project_owners WHERE project_id=$1")
            .bind(SHARED)
            .fetch_all(&pg.runtime)
            .await
            .unwrap();
    assert_eq!(owners, vec![RECIPIENT]);
    assert_eq!(rank(&pg, RECIPIENT, SHARED).await, 4);
    // The group's independent Viewer role survives the reassignment.
    assert_eq!(rank(&pg, peer, SHARED).await, 1);
    let removed: Value=sqlx::query_scalar("SELECT details->'removed' FROM audit_events WHERE project_id=$1 AND event='recovery.applied'")
        .bind(SHARED).fetch_one(&pg.runtime).await.unwrap();
    assert_eq!(
        removed,
        json!([{"principal_id":OLD,"role":"owner"},{"principal_id":peer,"role":"owner"}])
    );
}

#[tokio::test]
async fn conversion_resets_agent_activation_but_shared_reassignment_preserves_it() {
    let (pg, actor) = setup().await;
    let operator = owner_key(&pg, Some(OPERATOR)).await;
    // A closed team ceiling would mask an unsafe retained rule.
    sqlx::query("UPDATE site SET allow_team_activation=true")
        .execute(&pg.runtime)
        .await
        .unwrap();
    sqlx::query("UPDATE projects SET agent_activation='allow' WHERE id IN ($1,$2)")
        .bind(PERSONAL)
        .bind(SHARED)
        .execute(&pg.runtime)
        .await
        .unwrap();
    sqlx::query("UPDATE items SET agent_activation='allow' WHERE project_id=$1")
        .bind(PERSONAL)
        .execute(&pg.runtime)
        .await
        .unwrap();
    let team_folder: Uuid = sqlx::query_scalar(
        "INSERT INTO items(project_id,kind,listed,title,title_key,created_by,agent_activation)
         VALUES($1,'folder',true,'Restricted','restricted',$2,'human') RETURNING id",
    )
    .bind(SHARED)
    .bind(OLD)
    .fetch_one(&pg.runtime)
    .await
    .unwrap();

    let mut body = payload(PERSONAL);
    body["authorization"] = json!("Approved transfer 712");
    let id = issue(&pg, &actor, &body).await;
    decide(&pg, &operator, id, "apply", true).await;
    let reset:bool=sqlx::query_scalar(
        "SELECT p.shared AND p.agent_activation='human' AND effective_activation_policy(p.id,NULL)='human'
            AND (SELECT bool_and(i.agent_activation='inherit' AND effective_activation_policy(p.id,i.id)='human')
                 FROM items i WHERE i.project_id=p.id)
         FROM projects p WHERE p.id=$1",
    ).bind(PERSONAL).fetch_one(&pg.runtime).await.unwrap();
    assert!(reset);

    let id = issue(&pg, &actor, &payload(SHARED)).await;
    decide(&pg, &operator, id, "apply", true).await;
    let preserved: bool = sqlx::query_scalar(
        "SELECT p.agent_activation='allow' AND effective_activation_policy(p.id,NULL)='allow'
            AND i.agent_activation='human' AND effective_activation_policy(p.id,i.id)='human'
         FROM projects p JOIN items i ON i.project_id=p.id WHERE p.id=$1 AND i.id=$2",
    )
    .bind(SHARED)
    .bind(team_folder)
    .fetch_one(&pg.runtime)
    .await
    .unwrap();
    assert!(preserved);
}
