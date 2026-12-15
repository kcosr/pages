//! Only an Owner in the browser may change agent activation rules. Policies
//! follow the actual ancestry at activation time, never an upload-time snapshot.
use super::*;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    project_id: Option<Uuid>,
    item_id: Option<Uuid>,
    operation_id: Option<Uuid>,
    policy: Option<String>,
    access_version: Option<i64>,
}

pub(super) async fn handle(
    db: &mut PgConnection,
    actor: &Actor,
    op: &str,
    input: &Value,
) -> Result<Value> {
    actor.require_session()?;
    let r: Request = parse(input)?;
    let project = match (op, r.project_id, r.item_id) {
        ("project_policy" | "set_project_policy", Some(id), None) => id,
        ("item_policy" | "set_item_policy", None, Some(id)) => {
            sqlx::query_scalar("SELECT project_id FROM items WHERE id=$1 AND trash_id IS NULL")
                .bind(id)
                .fetch_one(&mut *db)
                .await?
        }
        _ => return Err(Error::bad("Choose one project or item.")),
    };
    let write = op.starts_with("set_");
    if write {
        actor.require_fresh()?;
        lock_project(db, project, true).await?;
    }
    required_role(db, actor, project, r.item_id, Role::Owner).await?;
    if let Some(item) = r.item_id {
        let visible:bool=sqlx::query_scalar(
            "SELECT listed OR EXISTS(SELECT FROM submissions s WHERE s.page_id=items.id AND s.state='saved')
             FROM items WHERE id=$1 AND project_id=$2 AND trash_id IS NULL"
        ).bind(item).bind(project).fetch_one(&mut *db).await?;
        if !visible {
            return Err(Error::missing());
        }
    }
    if write {
        let (Some(_), Some(policy), Some(expected)) = (r.operation_id, r.policy, r.access_version)
        else {
            return Err(Error::bad(
                "Supply a policy and the current access version.",
            ));
        };
        if !(matches!(policy.as_str(), "allow" | "human")
            || (policy == "inherit" && r.item_id.is_some()))
        {
            return Err(Error::bad(
                "Choose allow or human. Pages and folders can also inherit.",
            ));
        }
        if sqlx::query(
            "UPDATE projects SET access_version=access_version+1 WHERE id=$1 AND access_version=$2",
        )
        .bind(project)
        .bind(expected)
        .execute(&mut *db)
        .await?
        .rows_affected()
            != 1
        {
            return Err(Error::conflict(
                "access_conflict",
                "Access changed. Reload the policy and try again.",
            ));
        }
        if let Some(item) = r.item_id {
            sqlx::query(
                "UPDATE items SET agent_activation=$1 WHERE id=$2 AND project_id=$3 RETURNING id",
            )
            .bind(policy)
            .bind(item)
            .bind(project)
            .fetch_one(&mut *db)
            .await?;
        } else {
            sqlx::query("UPDATE projects SET agent_activation=$1 WHERE id=$2")
                .bind(policy)
                .bind(project)
                .execute(&mut *db)
                .await?;
        }
    } else if r.policy.is_some() || r.operation_id.is_some() || r.access_version.is_some() {
        return Err(Error::bad("Unexpected policy filter."));
    }
    Ok(sqlx::query_scalar("WITH RECURSIVE path AS (
            SELECT id,parent_id,title,agent_activation,ARRAY[id] AS seen FROM items WHERE id=$2 AND project_id=$1
            UNION ALL SELECT i.id,i.parent_id,i.title,i.agent_activation,seen||i.id
                FROM path a JOIN items i ON i.id=a.parent_id
                WHERE i.project_id=$1 AND NOT (i.id=ANY(a.seen)))
        SELECT jsonb_build_object('project_id',p.id,'item_id',$2::uuid,
            'policy',coalesce((SELECT agent_activation FROM path WHERE id=$2),p.agent_activation),
            'source',coalesce((SELECT title FROM path WHERE agent_activation<>'inherit'
                ORDER BY cardinality(seen) LIMIT 1),p.name),
            'effective',effective_activation_policy(p.id,$2),'team_blocked',p.shared AND NOT s.allow_team_activation,
            'access_version',p.access_version)
          FROM projects p CROSS JOIN site s WHERE p.id=$1")
        .bind(project).bind(r.item_id).fetch_one(db).await?)
}
