//! Transactional access history. Read both sides from the locked records, never
//! from caller-supplied names or a copy of an HTTP request. Grant evidence uses
//! immutable local IDs. Resolve current display names only when serving a feed.

use crate::{Actor, Error, Result, Role, library, parse};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgConnection;
use std::collections::BTreeSet;
use uuid::Uuid;

#[derive(PartialEq, Eq, PartialOrd, Ord, Serialize, sqlx::FromRow)]
struct Assignment {
    principal_id: Uuid,
    role: String,
}

#[derive(Default)]
struct State {
    grants: BTreeSet<Assignment>,
    settings: Value,
}

pub(crate) struct Change {
    id: Option<Uuid>,
    kind: &'static str,
    prior: State,
}

async fn snapshot(db: &mut PgConnection, op: &str, id: Option<Uuid>) -> Result<State> {
    let assignments = match op {
        "set_members" | "create_project" => {
            "SELECT user_id AS principal_id,'owner' AS role FROM project_owners WHERE project_id=$1
             UNION ALL SELECT principal_id,role::text FROM project_members WHERE project_id=$1 AND role<>'owner'"
        }
        "set_grants" => "SELECT principal_id,role::text AS role FROM item_grants WHERE item_id=$1",
        "create_group" | "group_members" => {
            "SELECT user_id AS principal_id,'member' AS role FROM local_members WHERE group_id=$1"
        }
        "create_link" | "revoke_link" => {
            "SELECT r.principal_id,'recipient' AS role FROM link_recipients r
             JOIN share_links l ON l.id=r.link_id WHERE l.id=$1 AND l.revoked_at IS NULL"
        }
        _ => "",
    };
    let settings = match op {
        "set_settings" => "SELECT jsonb_build_object('index_text',index_text,'allow_empty_trash',allow_empty_trash,
            'allow_api_tokens',allow_api_tokens,'public_links',public_links) FROM site",
        "set_activation_policy" => "SELECT jsonb_build_object('allow_team_activation',allow_team_activation) FROM site",
        "set_project_policy" => "SELECT jsonb_build_object('policy',agent_activation) FROM projects WHERE id=$1",
        "set_item_policy" => "SELECT jsonb_build_object('policy',agent_activation) FROM items WHERE id=$1",
        "create_user" | "update_user" | "password" =>
            "SELECT jsonb_build_object('disabled',p.disabled_at IS NOT NULL,'administrator',u.administrator,
                'security_version',u.security_version,'personal_suspended',EXISTS(
                 SELECT FROM projects WHERE owner_id=p.id AND NOT shared AND suspended_at IS NOT NULL))
             FROM principals p JOIN users u ON u.id=p.id WHERE p.id=$1",
        "create_group" | "update_group" => "SELECT jsonb_build_object('display_name',display_name,
            'disabled',disabled_at IS NOT NULL) FROM principals WHERE id=$1",
        "create_link" | "revoke_link" => "SELECT jsonb_build_object('restricted',restricted,
            'snapshot_no',snapshot_no,'expires_at',expires_at,'revoked',revoked_at IS NOT NULL)
            FROM share_links WHERE id=$1",
        "create_token" | "revoke_token" => "SELECT jsonb_build_object('kind',kind,
            'revoked',revoked_at IS NOT NULL,'revocation_reason',revocation_reason,'expires_at',expires_at)
            FROM credentials WHERE id=$1",
        _ => "",
    };
    let mut result = State::default();
    if !assignments.is_empty() {
        result.grants = sqlx::query_as::<_, Assignment>(assignments)
            .bind(id)
            .fetch_all(&mut *db)
            .await?
            .into_iter()
            .collect();
    }
    if !settings.is_empty() {
        let query = sqlx::query_scalar(settings);
        result.settings = if let Some(target) = id {
            query.bind(target)
        } else {
            query
        }
        .fetch_one(db)
        .await?;
    }
    Ok(result)
}

pub(crate) async fn before(
    db: &mut PgConnection,
    actor: &Actor,
    op: &str,
    input: &Value,
) -> Result<Option<Change>> {
    let (kind, id) = match op {
        "set_settings" | "set_activation_policy" => ("site", None),
        "set_grants" | "set_item_policy" => ("item", Some(parse(&input["item_id"])?)),
        "set_members" | "set_project_policy" => ("project", Some(parse(&input["project_id"])?)),
        "create_project" => ("project", None),
        "create_group" => ("group", None),
        "group_members" | "update_group" => ("group", Some(parse(&input["id"])?)),
        "create_link" => ("link", None),
        "revoke_link" => ("link", Some(parse(&input["link_id"])?)),
        "create_user" => ("user", None),
        "update_user" => ("user", Some(parse(&input["id"])?)),
        "password" => ("user", Some(actor.user_id)),
        "create_token" => ("token", None),
        "revoke_token" => ("token", Some(parse(&input["token_id"])?)),
        _ => return Ok(None),
    };
    // The operation guard already holds the site lock for global changes and
    // the credential lock for revocations. Serialize project reads with writes.
    let project = match op {
        "set_members" | "set_project_policy" => "SELECT id FROM projects WHERE id=$1",
        "set_grants" => "SELECT project_id FROM items WHERE id=$1 AND listed AND trash_id IS NULL",
        "set_item_policy" => "SELECT project_id FROM items WHERE id=$1 AND trash_id IS NULL",
        "revoke_link" => {
            "SELECT i.project_id FROM share_links l JOIN items i ON i.id=l.page_id WHERE l.id=$1"
        }
        _ => "",
    };
    if !project.is_empty() {
        let sql = format!(
            "SELECT id FROM projects WHERE id=({project}) AND suspended_at IS NULL FOR UPDATE"
        );
        let locked: Option<Uuid> = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
            .bind(id)
            .fetch_optional(&mut *db)
            .await?;
        if !sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT FROM project_owners WHERE project_id=$1 AND user_id=$2)",
        )
        .bind(locked)
        .bind(actor.user_id)
        .fetch_one(&mut *db)
        .await?
        {
            // Let the normal operation return its specific missing/forbidden
            // result. No private assignments are inspected on this path.
            return Ok(None);
        }
    }
    let prior = if id.is_none() && kind != "site" {
        State::default()
    } else {
        snapshot(db, op, id).await?
    };
    Ok(Some(Change { id, kind, prior }))
}

impl Change {
    pub(crate) async fn finish(
        self,
        db: &mut PgConnection,
        op: &str,
        result: &Value,
        details: &mut Value,
    ) -> Result<Option<Uuid>> {
        let id = match self.id {
            None if self.kind != "site" => Some(parse(&result["id"])?),
            other => other,
        };
        let after = snapshot(db, op, id).await?;
        if let Some(id) = id {
            details["target_id"] = json!(id);
            details["target_kind"] = json!(self.kind);
        }
        if !self.prior.settings.is_null() || !after.settings.is_null() {
            details["before"] = if self.prior.settings.is_null() {
                json!({})
            } else {
                self.prior.settings
            };
            details["after"] = after.settings;
        }
        if matches!(self.kind, "group" | "project" | "link" | "item")
            && !matches!(op, "set_project_policy" | "set_item_policy")
        {
            details["added"] = json!(
                after
                    .grants
                    .difference(&self.prior.grants)
                    .collect::<Vec<_>>()
            );
            details["removed"] = json!(
                self.prior
                    .grants
                    .difference(&after.grants)
                    .collect::<Vec<_>>()
            );
        }
        Ok(id.filter(|_| matches!(op, "group_members" | "update_group")))
    }
}

/// Record the set of affected projects once, independently of changes to grants
/// or ownership after this transaction. Never expose that set in either API.
pub(crate) async fn impact(db: &mut PgConnection, event: i64, group: Uuid) -> Result<()> {
    sqlx::query("INSERT INTO audit_project_impact(project_id,event_id)
        SELECT project_id,$1 FROM project_members WHERE principal_id=$2
        UNION SELECT i.project_id,$1 FROM item_grants g JOIN items i ON i.id=g.item_id WHERE g.principal_id=$2
        UNION SELECT i.project_id,$1 FROM link_recipients r JOIN share_links l ON l.id=r.link_id
          JOIN items i ON i.id=l.page_id WHERE r.principal_id=$2 AND l.revoked_at IS NULL
          AND (l.expires_at IS NULL OR l.expires_at>statement_timestamp())")
        .bind(event).bind(group).execute(db).await?;
    Ok(())
}

pub(crate) async fn directory_groups(db: &mut PgConnection, user: Uuid) -> Result<Vec<Uuid>> {
    Ok(
        sqlx::query_scalar("SELECT group_id FROM entra_members WHERE user_id=$1")
            .bind(user)
            .fetch_all(db)
            .await?,
    )
}

pub(crate) async fn directory_change(
    db: &mut PgConnection,
    user: Uuid,
    prior: &[Uuid],
) -> Result<()> {
    let old: BTreeSet<_> = prior.iter().copied().collect();
    let new: BTreeSet<_> = directory_groups(db, user).await?.into_iter().collect();
    if old != new {
        // The user's current groups include additions. Include the removed IDs
        // explicitly, then lock the union of affected projects in UUID order.
        let affected: Vec<_> = std::iter::once(user)
            .chain(old.difference(&new).copied())
            .collect();
        crate::people::changes_audiences(db, &affected).await?;
    }
    for group in old.symmetric_difference(&new) {
        // Separate events prevent one group's owner learning other memberships
        // that changed during the same sign-in or background observation.
        let mut details = json!({"target_kind":"group","target_id":group,"added":[],"removed":[]});
        details[if new.contains(group) {
            "added"
        } else {
            "removed"
        }] = json!([{"principal_id":user,"role":"member"}]);
        let event = sqlx::query_scalar(
            "INSERT INTO audit_events(event,details)
            VALUES('directory_members',$1) RETURNING id",
        )
        .bind(details)
        .fetch_one(&mut *db)
        .await?;
        impact(db, event, *group).await?;
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Project {
    project_id: Uuid,
}

pub(crate) async fn feed(
    db: &mut PgConnection,
    actor: &Actor,
    op: &str,
    input: &Value,
) -> Result<Value> {
    actor.require_session()?;
    let project = if op == "project_audit" {
        let Project { project_id } = parse(input)?;
        if library::role(db, actor, project_id, None).await? != Role::Owner {
            return Err(Error::missing());
        }
        Some(project_id)
    } else {
        actor.require_admin()?;
        if input != &json!({}) {
            return Err(Error::bad("Unexpected audit filter."));
        }
        None
    };
    let selection = if project.is_some() {
        "SELECT * FROM audit_events WHERE project_id=$1 AND event IN
            ('create_project','set_project_policy','set_item_policy','set_members','set_grants','create_link','revoke_link','recovery.applied')
         UNION ALL
         SELECT e.* FROM audit_project_impact s JOIN audit_events e ON e.id=s.event_id
            WHERE s.project_id=$1 AND e.project_id IS NULL AND e.event IN
            ('group_members','update_group','directory_members')"
    } else {
        "SELECT * FROM audit_events WHERE $1::uuid IS NULL"
    };
    // Never retain page titles in the audit ledger. A transferred, trashed or
    // purged item cannot reveal its current name to a former owner.
    let query=format!("WITH recent AS ({selection} ORDER BY id DESC LIMIT 200),
        visible AS (
            SELECT e.*, CASE WHEN e.project_id IS NULL OR (p.suspended_at IS NULL AND
                         EXISTS(SELECT FROM project_owners o WHERE o.project_id=p.id AND o.user_id=$2))
                         THEN e.details ELSE '{{}}'::jsonb END AS info,
                   p.name AS project_name, i.title AS item_name, a.display_name AS actor_name
            FROM recent e LEFT JOIN projects p ON p.id=e.project_id
            LEFT JOIN items i ON i.id=e.item_id AND i.project_id=e.project_id AND i.listed AND i.trash_id IS NULL
            LEFT JOIN principals a ON a.id=e.actor_id)
        SELECT jsonb_build_object('id',id,'occurred_at',occurred_at,'actor_id',actor_id,
            'actor_display_name',actor_name,'event',event,'details',info ||
            CASE WHEN info ? 'target_kind' THEN jsonb_strip_nulls(jsonb_build_object('target_display_name',
                CASE info->>'target_kind' WHEN 'item' THEN item_name WHEN 'link' THEN item_name
                    WHEN 'project' THEN project_name ELSE
                    (SELECT display_name FROM principals WHERE id=(info->>'target_id')::uuid) END))
                ELSE '{{}}'::jsonb END ||
            coalesce((SELECT jsonb_object_agg(k,named) FROM (
                SELECT k, coalesce((SELECT jsonb_agg(entry || jsonb_build_object('display_name',p.display_name)
                    ORDER BY entry->>'principal_id') FROM jsonb_array_elements(info->k) entry
                    JOIN principals p ON p.id=(entry->>'principal_id')::uuid),'[]'::jsonb) AS named
                FROM unnest(ARRAY['added','removed']) k WHERE info ? k) names),'{{}}'::jsonb))
        FROM visible ORDER BY id DESC");
    let items: Vec<Value> = sqlx::query_scalar(sqlx::AssertSqlSafe(query))
        .bind(project)
        .bind(actor.user_id)
        .fetch_all(db)
        .await?;
    Ok(json!({"items":items}))
}
