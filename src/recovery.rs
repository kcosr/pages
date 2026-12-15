//! Administrative recovery is split across a fresh browser request and an
//! independently authenticated operator command. No browser action can decide it.
use crate::{Actor, Error, Result, config, digest, parse, postgres};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};
use std::{env, path::Path};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    project_id: Uuid,
    owner_id: Uuid,
    new_owner_id: Uuid,
    reason: String,
    kind: String,
    authorization: Option<String>,
    owner_version: i64,
    access_version: i64,
    tree_version: i64,
}

impl Request {
    fn validate(&self) -> Result<()> {
        if self.owner_id == self.new_owner_id
            || self.reason.trim().is_empty()
            || self.reason.chars().count() > 2000
            || self.reason.contains('\0')
        {
            return Err(Error::bad(
                "Choose a different owner and provide a reason of up to 2,000 characters.",
            ));
        }
        match (self.kind.as_str(), self.authorization.as_deref()) {
            ("reassign", None) => Ok(()),
            ("convert", Some(reference))
                if !reference.trim().is_empty()
                    && reference.chars().count() <= 2000
                    && !reference.contains('\0') =>
            {
                Ok(())
            }
            _ => Err(Error::bad(
                "Use reassign for a team project or convert with recorded organizational authorization for a personal library.",
            )),
        }
    }
}

async fn impact(db: &mut PgConnection, project: Uuid) -> Result<Value> {
    // Counts only. A request or inspection never returns library paths or files.
    Ok(sqlx::query_scalar(
        "WITH tree AS MATERIALIZED (
            SELECT id,kind FROM items i WHERE project_id=$1 AND
              (listed OR EXISTS(SELECT FROM submissions s WHERE s.page_id=i.id AND s.version_no IS NOT NULL))
        ), members AS (
            SELECT principal_id FROM project_members WHERE project_id=$1
            UNION SELECT owner_id FROM projects WHERE id=$1 AND shared
        )
        SELECT jsonb_build_object(
            'pages',(SELECT count(*) FROM tree WHERE kind='page'),
            'folders',(SELECT count(*) FROM tree WHERE kind='folder'),
            'publications',(SELECT count(*) FROM publications WHERE page_id IN (SELECT id FROM tree)),
            'memberships',(SELECT count(*) FROM members),
            'item_grants',(SELECT count(*) FROM item_grants WHERE item_id IN (SELECT id FROM tree)),
            'active_links',(SELECT count(*) FROM share_links WHERE revoked_at IS NULL
                AND (expires_at IS NULL OR expires_at>clock_timestamp()) AND page_id IN (SELECT id FROM tree)))"
    ).bind(project).fetch_one(db).await?)
}

pub async fn run(db: &mut PgConnection, actor: &Actor, op: &str, input: &Value) -> Result<Value> {
    actor.require_multi()?;
    actor.require_admin()?;
    if op == "recoveries" {
        if !input.as_object().is_some_and(serde_json::Map::is_empty) {
            return Err(Error::bad("Recovery listing takes no arguments."));
        }
        let items: Vec<Value> = sqlx::query_scalar(
            "SELECT jsonb_build_object('project_id',p.id,'name',p.name,'owner_id',p.owner_id,
                'shared',p.shared,'owner_version',o.version,
                'owners',(SELECT jsonb_agg(jsonb_build_object('id',pr.id,'display_name',pr.display_name,
                            'disabled',true) ORDER BY pr.id)
                  FROM project_owners own JOIN principals pr ON pr.id=own.user_id WHERE own.project_id=p.id),
                'access_version',p.access_version,'tree_version',p.tree_version)
             FROM projects p JOIN principals o ON o.id=p.owner_id
             WHERE NOT EXISTS (
                 SELECT FROM project_owners own JOIN principals pr ON pr.id=own.user_id
                 LEFT JOIN entra_users eu ON eu.user_id=own.user_id
                 WHERE own.project_id=p.id AND pr.disabled_at IS NULL AND eu.blocked_at IS NULL)
               AND (p.shared OR p.suspended_at IS NOT NULL)
             ORDER BY p.name,p.id",
        )
        .fetch_all(db)
        .await?;
        return Ok(json!({"items":items}));
    }
    if op != "request_recovery" {
        return Err(Error::missing());
    }
    actor.require_fresh()?;
    let req: Request = parse(input)?;
    req.validate()?;
    // The shared operation wrapper owns the site lock. Lock the selected project
    // and capture the full Owner set and requester's credential generation here.
    let issued:Option<(Uuid,DateTime<Utc>,Vec<Uuid>)>=sqlx::query_as(
        r#"INSERT INTO recovery_requests(project_id,requested_by,old_owner_id,old_owner_ids,new_owner_id,kind,
            reason,"authorization",owner_version,owner_security_version,new_owner_version,
            new_owner_security_version,requester_security_version,access_version,tree_version,expires_at)
        SELECT p.id,requester.id,old.id,
            ARRAY(SELECT user_id FROM project_owners WHERE project_id=p.id ORDER BY user_id),
            recipient.id,$5,$6,$7,old.version,old_account.security_version,
            recipient.version,next_account.security_version,requester.security_version,
            p.access_version,p.tree_version,clock_timestamp()+interval '24 hours'
        FROM projects p JOIN principals old ON old.id=p.owner_id
        JOIN users old_account ON old_account.id=old.id
        JOIN principals recipient ON recipient.id=$4 JOIN users next_account ON next_account.id=recipient.id
        JOIN users requester ON requester.id=$2 AND requester.administrator
        JOIN credentials c ON c.id=$11 AND c.kind='session' AND c.user_id=requester.id
            AND c.revoked_at IS NULL AND c.expires_at>clock_timestamp()
            AND c.authenticated_at>clock_timestamp()-interval '5 minutes'
            AND c.security_version=requester.security_version
        WHERE p.id=$1 AND p.owner_id=$3 AND old.version=$8 AND p.access_version=$9 AND p.tree_version=$10
          AND NOT EXISTS (
               SELECT FROM project_owners own JOIN principals pr ON pr.id=own.user_id
               LEFT JOIN entra_users eu ON eu.user_id=own.user_id
               WHERE own.project_id=p.id AND pr.disabled_at IS NULL AND eu.blocked_at IS NULL)
          AND ((p.shared AND $5='reassign') OR
                (NOT p.shared AND p.suspended_at IS NOT NULL AND $5='convert'))
          AND EXISTS(SELECT FROM site WHERE multi_user)
          AND EXISTS(SELECT FROM effective_principals(recipient.id) WHERE id=recipient.id)
          AND EXISTS(SELECT FROM effective_principals(requester.id) WHERE id=requester.id)
        FOR UPDATE OF p RETURNING id, expires_at, old_owner_ids"#,
    ).bind(req.project_id).bind(actor.user_id).bind(req.owner_id).bind(req.new_owner_id)
       .bind(&req.kind).bind(req.reason.trim()).bind(req.authorization.as_deref().map(str::trim))
       .bind(req.owner_version).bind(req.access_version).bind(req.tree_version).bind(actor.credential_id)
       .fetch_optional(&mut *db).await?;
    let (id, expires, former) = issued.ok_or_else(stale)?;
    let effect = impact(db, req.project_id).await?;
    sqlx::query("INSERT INTO audit_events(actor_id,credential_id,event,project_id,details)
        VALUES($1,$2,'recovery.requested',$3,$4)")
        .bind(actor.user_id).bind(actor.credential_id).bind(req.project_id)
        .bind(json!({"request_id":id,"kind":req.kind,"old_owner_ids":former,"new_owner_id":req.new_owner_id}))
        .execute(db).await?;
    Ok(
        json!({"id":id,"project_id":req.project_id,"state":"pending","expires_at":expires,"impact":effect}),
    )
}

fn stale() -> Error {
    Error::conflict(
        "recovery_stale",
        "Recovery conditions changed. Refresh the project and obtain a new request if still needed.",
    )
}

#[derive(sqlx::FromRow)]
struct Review {
    project_id: Uuid,
    requested_by: Uuid,
    old_owner_ids: Vec<Uuid>,
    new_owner_id: Uuid,
    kind: String,
    reason: String,
    authorization: Option<String>,
    expires_at: DateTime<Utc>,
    state: String,
    decided_by: Option<Uuid>,
    decided_at: Option<DateTime<Utc>>,
    valid: bool,
}

async fn review(db: &mut PgConnection, id: Uuid) -> Result<Review> {
    sqlx::query_as(
        r#"SELECT r.project_id,r.requested_by,r.old_owner_ids,r.new_owner_id,r.kind,r.reason,
          r."authorization",r.expires_at,r.state,r.decided_by,r.decided_at,
          (p.owner_id=r.old_owner_id AND p.tree_version=r.tree_version AND p.access_version=r.access_version
           AND r.old_owner_ids=ARRAY(SELECT user_id FROM project_owners WHERE project_id=p.id ORDER BY user_id)
           AND old.version=r.owner_version AND old_account.security_version=r.owner_security_version
           AND NOT EXISTS (
               SELECT FROM project_owners own JOIN principals pr ON pr.id=own.user_id
               LEFT JOIN entra_users eu ON eu.user_id=own.user_id
               WHERE own.project_id=p.id AND pr.disabled_at IS NULL AND eu.blocked_at IS NULL)
           AND ((r.kind='reassign' AND p.shared) OR (r.kind='convert' AND NOT p.shared
               AND p.suspended_at IS NOT NULL AND length(btrim(coalesce(r."authorization",'')))>0))
           AND recipient.version=r.new_owner_version AND next_account.security_version=r.new_owner_security_version
           AND requester.administrator AND requester.security_version=r.requester_security_version
           AND EXISTS(SELECT FROM effective_principals(requester.id) WHERE id=requester.id)
           AND EXISTS(SELECT FROM effective_principals(recipient.id) WHERE id=recipient.id)
           AND r.expires_at>clock_timestamp()) AS valid
        FROM recovery_requests r JOIN projects p ON p.id=r.project_id
        JOIN principals old ON old.id=r.old_owner_id JOIN users old_account ON old_account.id=old.id
        JOIN principals recipient ON recipient.id=r.new_owner_id JOIN users next_account ON next_account.id=recipient.id
        JOIN users requester ON requester.id=r.requested_by
        WHERE r.id=$1 FOR UPDATE OF r,p"#,
    ).bind(id).fetch_optional(db).await?.ok_or_else(Error::missing)
}

async fn reassign(db: &mut PgConnection, request: &Review) -> Result<()> {
    // Team grants survive except for those naming departed owners.
    // A personal library converted to a new team starts without any grants.
    let convert = request.kind == "convert";
    let project = request.project_id;
    sqlx::query("DELETE FROM project_members WHERE project_id=$1 AND principal_id=$2")
        .bind(project)
        .bind(request.new_owner_id)
        .execute(&mut *db)
        .await?;
    for sql in [
        "DELETE FROM project_members WHERE project_id=$1 AND ($2 OR principal_id=ANY($3))",
        "DELETE FROM item_grants WHERE item_id IN (SELECT id FROM items WHERE project_id=$1)
           AND ($2 OR principal_id=ANY($3))",
        "DELETE FROM credential_projects WHERE project_id=$1 AND ($2 OR credential_id IN
            (SELECT id FROM credentials WHERE user_id=ANY($3)))",
        "DELETE FROM uploads WHERE project_id=$1 AND ($2 OR user_id=ANY($3))",
        "DELETE FROM recent_items WHERE item_id IN (SELECT id FROM items WHERE project_id=$1)
            AND ($2 OR user_id=ANY($3))",
    ] {
        sqlx::query(sql)
            .bind(project)
            .bind(convert)
            .bind(&request.old_owner_ids)
            .execute(&mut *db)
            .await?;
    }
    for sql in [
        "UPDATE share_links SET revoked_at=clock_timestamp() WHERE revoked_at IS NULL
             AND page_id IN (SELECT id FROM items WHERE project_id=$1)",
        "DELETE FROM view_tickets WHERE page_id IN (SELECT id FROM items WHERE project_id=$1)",
        "DELETE FROM purge_confirmations WHERE project_id=$1",
    ] {
        sqlx::query(sql).bind(project).execute(&mut *db).await?;
    }
    if convert {
        // Personal activation rules do not carry over to a team, even for
        // unlisted or trashed items that could become visible later.
        sqlx::query(
            "UPDATE items SET agent_activation='inherit'
             WHERE project_id=$1 AND agent_activation<>'inherit'",
        )
        .bind(project)
        .execute(&mut *db)
        .await?;
    }
    sqlx::query(
        "UPDATE projects SET owner_id=$2,shared=true,suspended_at=NULL,suspension_reason=NULL,
        agent_activation=CASE WHEN $3 THEN 'human' ELSE agent_activation END,
        tree_version=tree_version+1,access_version=access_version+1 WHERE id=$1",
    )
    .bind(project)
    .bind(request.new_owner_id)
    .bind(convert)
    .execute(&mut *db)
    .await?;
    sqlx::query("UPDATE site SET access_version=access_version+1")
        .execute(db)
        .await?;
    Ok(())
}

fn operator_digest() -> Result<Vec<u8>> {
    let path = env::var_os("PAGES_RECOVERY_KEY_FILE")
        .ok_or_else(|| Error::bad("Supply an independently issued PAGES_RECOVERY_KEY_FILE."))?;
    let key = config::read_private(Path::new(&path))?;
    let text = key.trim_end_matches(['\r', '\n']);
    if text.len() != 64
        || !text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(Error::forbidden());
    }
    Ok(digest(text.as_bytes()))
}

/// The database administrator enrolls keys in the protected operator
/// environment. Only the digest enters PostgreSQL. Revocation remains possible
/// after a key is lost or a person loses their administrator privilege.
pub(crate) async fn manage_operator(pool: &PgPool, action: &str, user: Uuid) -> Result<Value> {
    let (state, hash) = match action {
        "enroll" => ("enrolled", Some(operator_digest()?)),
        "replace" => ("replaced", Some(operator_digest()?)),
        "disable" => ("disabled", None),
        _ => return Err(Error::bad("Choose enroll, replace or disable.")),
    };
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT singleton FROM site WHERE multi_user FOR UPDATE")
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(Error::missing)?;
    let changed = if let Some(digest) = hash {
        let version: i64 = sqlx::query_scalar(
            "SELECT security_version FROM users u
            WHERE id=$1 AND administrator AND EXISTS(
                SELECT FROM effective_principals(u.id) WHERE id=u.id)
            FOR SHARE",
        )
        .bind(user)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| Error::bad("Select a current, admitted administrator."))?;
        let sql = if action == "enroll" {
            "INSERT INTO recovery_operators(user_id,token_hash,security_version)
             VALUES($1,$2,$3) ON CONFLICT DO NOTHING"
        } else {
            "UPDATE recovery_operators SET token_hash=$2,security_version=$3,disabled_at=NULL
             WHERE user_id=$1 AND token_hash<>$2"
        };
        sqlx::query(sql)
            .bind(user)
            .bind(digest)
            .bind(version)
            .execute(&mut *tx)
            .await?
    } else {
        sqlx::query(
            "UPDATE recovery_operators SET disabled_at=clock_timestamp()
            WHERE user_id=$1 AND disabled_at IS NULL",
        )
        .bind(user)
        .execute(&mut *tx)
        .await?
    };
    if changed.rows_affected() != 1 {
        return Err(Error::conflict(
            "operator_unchanged",
            "Check the existing binding and use a fresh key for enrollment or replacement.",
        ));
    }
    let result = json!({"user_id":user,"state":state});
    crate::audit(
        &mut tx,
        None,
        None,
        &format!("recovery_operator.{state}"),
        &result,
    )
    .await?;
    tx.commit().await?;
    Ok(result)
}

/// Called only by the operator CLI. A key is bound by the database owner to a
/// specific current administrator. Neither input nor environment selects a UUID.
pub async fn decide(pool: &PgPool, action: &str, id: Uuid) -> Result<Value> {
    let hash = operator_digest()?;
    postgres::verify_owner(pool).await?;
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT singleton FROM site WHERE multi_user FOR UPDATE")
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(Error::missing)?;
    let operator: Uuid = sqlx::query_scalar(
        "SELECT k.user_id FROM recovery_operators k
        JOIN users u ON u.id=k.user_id AND u.administrator AND u.security_version=k.security_version
        WHERE k.token_hash=$1 AND k.disabled_at IS NULL
          AND EXISTS(SELECT FROM effective_principals(k.user_id) WHERE id=k.user_id)
        FOR SHARE OF k,u",
    )
    .bind(hash)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(Error::forbidden)?;
    let request = review(&mut tx, id).await?;
    if [request.requested_by, request.new_owner_id].contains(&operator)
        || request.old_owner_ids.contains(&operator)
    {
        return Err(Error::forbidden());
    }
    let next = match action {
        "inspect" => None,
        "apply" | "reject" if request.state != "pending" => {
            return Err(Error::conflict(
                "recovery_closed",
                "This recovery already has a decision. Inspect it to see the result.",
            ));
        }
        "apply" | "reject" if !request.valid => Some("cancelled"),
        "apply" => Some("applied"),
        "reject" => Some("rejected"),
        _ => return Err(Error::bad("Choose inspect, apply or reject.")),
    };
    let mut result = json!({"id":id,"project_id":request.project_id,"state":next.unwrap_or(&request.state),
        "kind":request.kind,"requested_by":request.requested_by,"old_owner_ids":request.old_owner_ids,
        "new_owner_id":request.new_owner_id,"expires_at":request.expires_at});
    if let Some(state) = next {
        if state == "applied" {
            reassign(&mut tx, &request).await?;
        }
        let updated = sqlx::query(
            "UPDATE recovery_requests SET state=$2,decided_by=$3,decided_at=clock_timestamp()
            WHERE id=$1 AND state='pending' AND ($2='cancelled' OR expires_at>clock_timestamp())",
        )
        .bind(id)
        .bind(state)
        .bind(operator)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if updated != 1 {
            return Err(stale());
        }
        result["decided_by"] = json!(operator);
    } else {
        result["impact"] = impact(&mut tx, request.project_id).await?;
        result["applicable"] = json!(request.valid && request.state == "pending");
        result["reason"] = json!(request.reason);
        result["authorization"] = json!(request.authorization);
        result["decided_by"] = json!(request.decided_by);
        result["decided_at"] = json!(request.decided_at);
    }
    let mut evidence = json!({"request_id":id,"kind":request.kind,"old_owner_ids":request.old_owner_ids,
        "new_owner_id":request.new_owner_id,"requested_by":request.requested_by});
    if next == Some("applied") {
        evidence["target_kind"] = json!("project");
        evidence["target_id"] = json!(request.project_id);
        evidence["added"] = json!([{"principal_id":request.new_owner_id,"role":"owner"}]);
        evidence["removed"] = Value::Array(
            request
                .old_owner_ids
                .iter()
                .map(|id| json!({"principal_id":id,"role":"owner"}))
                .collect(),
        );
    }
    sqlx::query(
        "INSERT INTO audit_events(actor_id,project_id,event,details)
          VALUES($1,$2,$3,$4)",
    )
    .bind(operator)
    .bind(request.project_id)
    .bind(format!("recovery.{}", next.unwrap_or("inspected")))
    .bind(evidence)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    if next == Some("cancelled") {
        return Err(stale());
    }
    Ok(result)
}
