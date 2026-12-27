//! User and local-group administration. The caller holds the site lock,
//! verifies the administrator's browser session and owns the transaction.
//! Only precomputed password verifiers cross this transaction boundary.
use crate::{Actor, Error, Result, auth, parse};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewUser {
    local_login: String,
    display_name: String,
    administrator: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateUser {
    id: Uuid,
    version: i64,
    display_name: Option<String>,
    disabled: Option<bool>,
    administrator: Option<bool>,
    resume_personal: Option<bool>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewGroup {
    display_name: String,
    member_ids: Vec<Uuid>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateGroup {
    id: Uuid,
    version: i64,
    display_name: Option<String>,
    disabled: Option<bool>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GroupMembers {
    id: Uuid,
    version: i64,
    member_ids: Vec<Uuid>,
}

pub async fn run(
    db: &mut PgConnection,
    actor: &Actor,
    op: &str,
    input: &Value,
    verifier: Option<&str>,
) -> Result<Value> {
    actor.require_admin()?;
    actor.require_multi()?;
    if verifier.is_some() && !matches!(op, "create_user" | "update_user") {
        return Err(Error::bad("This operation cannot set a password."));
    }
    let (id, version) = match op {
        "users" => {
            parse::<Empty>(input)?;
            return users(db, actor.user_id).await;
        }
        "groups" => {
            parse::<Empty>(input)?;
            return groups(db).await;
        }
        "create_user" => {
            let args: NewUser = parse(input)?;
            let password = verifier
                .filter(|v| !v.is_empty())
                .ok_or_else(|| Error::bad("Provide a local password."))?;
            let id = auth::create_user(
                db,
                &args.local_login,
                name(&args.display_name)?,
                password,
                args.administrator,
            )
            .await?;
            (id, 1)
        }
        "update_user" => update_user(db, actor, parse(input)?, verifier).await?,
        "create_group" => create_group(db, parse(input)?).await?,
        "update_group" => update_group(db, parse(input)?, None).await?,
        "group_members" => {
            let args: GroupMembers = parse(input)?;
            update_group(
                db,
                UpdateGroup {
                    id: args.id,
                    version: args.version,
                    display_name: None,
                    disabled: None,
                },
                Some(args.member_ids),
            )
            .await?
        }
        _ => return Err(Error::missing()),
    };
    let access_version: i64 = sqlx::query_scalar(
        "UPDATE site SET access_version=access_version+1 RETURNING access_version",
    )
    .fetch_one(db)
    .await?;
    let mut result = json!({"id":id,"version":version,"access_version":access_version});
    for key in ["administrator", "disabled", "resume_personal"] {
        if let Some(value) = input[key].as_bool() {
            result[key] = value.into();
        }
    }
    if let Some(ids) = input["member_ids"].as_array() {
        result["member_count"] = ids.len().into();
    }
    if op == "update_user" && verifier.is_some() {
        result["password_reset"] = true.into();
    }
    Ok(result)
}

fn name(s: &str) -> Result<&str> {
    let v = s.trim();
    if v.is_empty() || v.chars().count() > 200 || s.chars().any(char::is_control) {
        return Err(Error::bad(
            "Choose a display name of 1 to 200 characters without control characters.",
        ));
    }
    Ok(v)
}

async fn users(db: &mut PgConnection, person: Uuid) -> Result<Value> {
    let items=sqlx::query_scalar::<_,Value>(
        "SELECT jsonb_build_object('id',u.id,'display_name',p.display_name,'local_login',u.local_login,
            'administrator',u.administrator,'disabled',p.disabled_at IS NOT NULL,'version',p.version,
            'blocked',e.blocked_at IS NOT NULL,'object_id',e.object_id,
            'password_reset_allowed',u.local_login IS NOT NULL AND e.user_id IS NULL AND NOT u.ever_administrator AND u.id<>$1,
            'suspended_project_id',pr.id)
          FROM users u JOIN principals p ON u.id=p.id LEFT JOIN entra_users e ON e.user_id=u.id
          LEFT JOIN projects pr ON pr.owner_id=u.id AND NOT pr.shared AND pr.suspended_at IS NOT NULL
          ORDER BY lower(p.display_name),u.id").bind(person).fetch_all(db).await?;
    Ok(json!({"items":items,"next_cursor":null}))
}

// The administrator sees how many projects an edit can affect. Do not disclose
// the projects' names, item paths or link details to someone without access.
const AUDIENCES:&str="
    SELECT principal_id,project_id FROM project_members
    UNION SELECT owner_id,id FROM projects WHERE shared
    UNION SELECT g.principal_id,i.project_id FROM item_grants g JOIN items i ON i.id=g.item_id
    UNION SELECT r.principal_id,i.project_id FROM link_recipients r JOIN share_links l ON l.id=r.link_id
        JOIN items i ON i.id=l.page_id WHERE l.revoked_at IS NULL AND (l.expires_at IS NULL OR l.expires_at>now())";

async fn groups(db: &mut PgConnection) -> Result<Value> {
    let items=sqlx::query_scalar::<_,Value>(sqlx::AssertSqlSafe(format!(
        "WITH audiences AS ({AUDIENCES}), impact AS (SELECT principal_id,count(*) AS total FROM audiences GROUP BY principal_id)
         SELECT jsonb_build_object('id',g.id,'source',g.source,'display_name',p.display_name,
            'disabled',p.disabled_at IS NOT NULL,'version',g.version,'project_count',coalesce(i.total,0),
            'member_ids',CASE WHEN g.source='local' THEN
                ARRAY(SELECT user_id FROM local_members WHERE group_id=g.id ORDER BY user_id)
            ELSE ARRAY(SELECT m.user_id FROM entra_members m WHERE m.group_id=g.id
                   AND EXISTS(SELECT FROM effective_principals(m.user_id) WHERE id=g.id) ORDER BY m.user_id) END)
          FROM groups g JOIN principals p ON p.id=g.id LEFT JOIN impact i ON i.principal_id=g.id
          ORDER BY lower(p.display_name),g.id"))).fetch_all(db).await?;
    Ok(json!({"items":items,"next_cursor":null}))
}

pub(crate) async fn changes_audience(db: &mut PgConnection, id: Uuid) -> Result<()> {
    changes_audiences(db, &[id]).await
}

pub(crate) async fn changes_audiences(db: &mut PgConnection, ids: &[Uuid]) -> Result<()> {
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "WITH audiences AS ({AUDIENCES}), affected AS (
            SELECT unnest($1::uuid[]) AS id UNION SELECT group_id FROM local_members WHERE user_id=ANY($1)
            UNION SELECT group_id FROM entra_members WHERE user_id=ANY($1)
        ), ordered AS MATERIALIZED (
            SELECT id FROM projects WHERE id IN (
                SELECT project_id FROM audiences WHERE principal_id IN (SELECT id FROM affected)
            ) ORDER BY id FOR UPDATE
        ) UPDATE projects SET access_version=access_version+1 WHERE id IN (SELECT id FROM ordered)"
    )))
    .bind(ids)
    .execute(db)
    .await?;
    Ok(())
}

fn current(expected: i64, actual: i64) -> Result<()> {
    if expected != actual {
        return Err(Error::conflict(
            "version_conflict",
            "This record changed. Reload before saving.",
        ));
    }
    Ok(())
}

#[derive(sqlx::FromRow)]
struct Account {
    version: i64,
    disabled: bool,
    administrator: bool,
    ever_administrator: bool,
    local: bool,
    blocked: bool,
}

async fn update_user(
    db: &mut PgConnection,
    actor: &Actor,
    args: UpdateUser,
    verifier: Option<&str>,
) -> Result<(Uuid, i64)> {
    let id = args.id;
    let before=sqlx::query_as::<_,Account>(
        "SELECT p.version,p.disabled_at IS NOT NULL AS disabled,u.administrator,u.ever_administrator,
            u.local_login IS NOT NULL AND e.user_id IS NULL AS local,e.blocked_at IS NOT NULL AS blocked
         FROM users u JOIN principals p ON u.id=p.id LEFT JOIN entra_users e ON e.user_id=u.id
         WHERE u.id=$1 FOR UPDATE OF u,p").bind(id).fetch_one(&mut *db).await?;
    current(args.version, before.version)?;
    let disabled = args.disabled.unwrap_or(before.disabled);
    let administrator = args.administrator.unwrap_or(before.administrator);
    let new_name = args.display_name.as_deref().map(name).transpose()?;
    let resume = args.resume_personal.unwrap_or(false);
    if id == actor.user_id && (disabled || !administrator || verifier.is_some()) {
        return Err(Error::bad(
            "Use Account for your own password. Another administrator must change your access.",
        ));
    }
    if verifier.is_some() && (!before.local || before.ever_administrator || administrator) {
        return Err(Error::bad(
            "Only an operator can reset current or former local administrators. Microsoft accounts use Microsoft sign-in.",
        ));
    }
    if verifier == Some("") {
        return Err(Error::bad("Provide a valid local password."));
    }
    if before.local && before.administrator && !before.disabled && (disabled || !administrator) {
        let other:bool=sqlx::query_scalar(
            "SELECT EXISTS(SELECT FROM users u JOIN principals p ON u.id=p.id
             WHERE u.id<>$1 AND u.local_login IS NOT NULL AND u.administrator AND p.disabled_at IS NULL
             AND NOT EXISTS(SELECT FROM entra_users e WHERE e.user_id=u.id))")
            .bind(id).fetch_one(&mut *db).await?;
        if !other {
            return Err(Error::conflict(
                "last_administrator",
                "Keep at least one active local recovery administrator.",
            ));
        }
    }
    if resume && (disabled || before.blocked) {
        return Err(Error::bad(
            "Enable this account before restoring its personal library.",
        ));
    }
    if args.administrator.is_none()
        && args.disabled.is_none()
        && new_name.is_none()
        && verifier.is_none()
        && !resume
    {
        return Err(Error::bad("Choose a change to make."));
    }
    let version=sqlx::query_scalar::<_,i64>("UPDATE principals SET display_name=coalesce($2,display_name),
        disabled_at=CASE WHEN $3 THEN coalesce(disabled_at,now()) END,version=version+1 WHERE id=$1 RETURNING version")
        .bind(id).bind(new_name).bind(disabled).fetch_one(&mut *db).await?;
    sqlx::query(
        "UPDATE users SET administrator=$2,password_hash=coalesce($3,password_hash) WHERE id=$1",
    )
    .bind(id)
    .bind(administrator)
    .bind(verifier)
    .execute(&mut *db)
    .await?;
    if verifier.is_some() || before.administrator != administrator || before.disabled != disabled {
        auth::invalidate(db, id, "security").await?;
    }
    if before.disabled != disabled {
        if before.local {
            changes_audience(db, id).await?;
        } else {
            let prior = crate::audit::directory_groups(db, id).await?;
            // A sign-in begun before either transition may never establish a
            // stale grant after the account returns.
            sqlx::query("DELETE FROM entra_members WHERE user_id=$1")
                .bind(id)
                .execute(&mut *db)
                .await?;
            if prior.is_empty() {
                changes_audience(db, id).await?;
            } else {
                // The directory change also invalidates direct and local-group
                // grants, once per project even when the audiences overlap.
                crate::audit::directory_change(db, id, &prior).await?;
            }
            sqlx::query("UPDATE entra_users SET observation_source=NULL,observed_at=NULL,
                groups_complete=false,valid_until=NULL,applied_seq=nextval('observation_seq'),
                last_error_code=NULL,refresh_lease_until=NULL,next_refresh_at=CASE
                    WHEN NOT $2 AND (SELECT directory_enabled FROM site) THEN now() END WHERE user_id=$1")
                .bind(id).bind(disabled).execute(&mut *db).await?;
        }
        if disabled {
            auth::suspend_personal(db, id).await?;
        } else if !before.blocked {
            // A converted private library has a new owner. Keep it with them.
            sqlx::query(
                "INSERT INTO projects(name,owner_id,shared) VALUES('My pages',$1,false)
                ON CONFLICT(owner_id) WHERE NOT shared DO NOTHING",
            )
            .bind(id)
            .execute(&mut *db)
            .await?;
        }
    }
    if resume {
        let result=sqlx::query("UPDATE projects SET suspended_at=NULL,suspension_reason=NULL,access_version=access_version+1
            WHERE owner_id=$1 AND NOT shared AND suspended_at IS NOT NULL
              AND EXISTS(SELECT FROM effective_principals($1) WHERE id=$1)")
            .bind(id).execute(db).await?;
        if result.rows_affected() != 1 {
            return Err(Error::conflict(
                "resume_unavailable",
                "Check account access and the suspended library before resuming sharing.",
            ));
        }
    }
    Ok((id, version))
}

async fn create_group(db: &mut PgConnection, args: NewGroup) -> Result<(Uuid, i64)> {
    let id = sqlx::query_scalar::<_, Uuid>(
        "INSERT INTO principals(kind,display_name) VALUES('group',$1) RETURNING id",
    )
    .bind(name(&args.display_name)?)
    .fetch_one(&mut *db)
    .await?;
    sqlx::query("INSERT INTO groups(id,source) VALUES($1,'local')")
        .bind(id)
        .execute(&mut *db)
        .await?;
    members(db, id, args.member_ids).await?;
    Ok((id, 1))
}

async fn update_group(
    db: &mut PgConnection,
    args: UpdateGroup,
    people: Option<Vec<Uuid>>,
) -> Result<(Uuid, i64)> {
    let id = args.id;
    let (version,local,disabled):(i64,bool,bool)=sqlx::query_as(
        "SELECT g.version,g.source='local',p.disabled_at IS NOT NULL FROM groups g JOIN principals p ON g.id=p.id
         WHERE g.id=$1 FOR UPDATE OF g,p").bind(id).fetch_one(&mut *db).await?;
    current(args.version, version)?;
    if !local {
        return Err(Error::bad(
            "Manage Microsoft groups through the directory settings.",
        ));
    }
    if let Some(ids) = people {
        members(db, id, ids).await?;
    } else if args.disabled.is_none() && args.display_name.is_none() {
        return Err(Error::bad("Choose a change to make."));
    }
    let new_name = args.display_name.as_deref().map(name).transpose()?;
    sqlx::query(
        "UPDATE principals SET display_name=coalesce($2,display_name),version=version+1,
        disabled_at=CASE WHEN $3 THEN coalesce(disabled_at,now()) END WHERE id=$1",
    )
    .bind(id)
    .bind(new_name)
    .bind(args.disabled.unwrap_or(disabled))
    .execute(&mut *db)
    .await?;
    sqlx::query("UPDATE groups SET version=version+1 WHERE id=$1")
        .bind(id)
        .execute(&mut *db)
        .await?;
    changes_audience(db, id).await?;
    Ok((id, version + 1))
}

async fn members(db: &mut PgConnection, id: Uuid, mut people: Vec<Uuid>) -> Result<()> {
    people.sort_unstable();
    if people.windows(2).any(|w| w[0] == w[1]) {
        return Err(Error::bad("Select each person only once."));
    }
    let eligible: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM users u JOIN principals p ON p.id=u.id
        LEFT JOIN entra_users e ON e.user_id=u.id WHERE u.id=ANY($1)
        AND ((p.disabled_at IS NULL AND e.blocked_at IS NULL)
        OR EXISTS (SELECT FROM local_members WHERE user_id=u.id AND group_id=$2))",
    )
    .bind(&people)
    .bind(id)
    .fetch_one(&mut *db)
    .await?;
    if eligible as usize != people.len() {
        return Err(Error::bad(
            "Add enabled people only. Groups cannot contain other groups.",
        ));
    }
    sqlx::query("DELETE FROM local_members WHERE group_id=$1 AND NOT (user_id=ANY($2))")
        .bind(id)
        .bind(&people)
        .execute(&mut *db)
        .await?;
    sqlx::query("INSERT INTO local_members(group_id,user_id) SELECT $1,unnest($2::uuid[]) ON CONFLICT DO NOTHING")
        .bind(id).bind(people).execute(db).await?;
    Ok(())
}
