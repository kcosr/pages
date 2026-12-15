//! Browser-only administration of named projects, library grants and page links.
//! The operation layer authenticates the session, locks site policy, and commits
//! the mutation with its sanitized receipt. Link redemption is a separate path.

use crate::{Actor, App, Error, Result, Role, digest, library, parse, secret, title_key};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{FromRow, PgConnection};
use std::collections::BTreeSet;
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Picker {
    q: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateProject {
    name: String,
    owner_id: Uuid,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rename {
    project_id: Uuid,
    access_version: i64,
    name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Transfer {
    project_id: Uuid,
    access_version: i64,
    owner_id: Uuid,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum GrantRole {
    Viewer,
    Contributor,
    Manager,
}

impl GrantRole {
    fn name(&self) -> &'static str {
        match self {
            Self::Viewer => "viewer",
            Self::Contributor => "contributor",
            Self::Manager => "manager",
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Grant {
    principal_id: Uuid,
    role: GrantRole,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectId {
    project_id: Uuid,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ItemId {
    item_id: Uuid,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Members {
    project_id: Uuid,
    access_version: i64,
    grants: Vec<Grant>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Grants {
    item_id: Uuid,
    access_version: i64,
    grants: Vec<Grant>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PageId {
    page_id: Uuid,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateLink {
    page_id: Uuid,
    access_version: i64,
    restricted: bool,
    snapshot_no: Option<i64>,
    expires_at: Option<DateTime<Utc>>,
    recipient_ids: Vec<Uuid>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RevokeLink {
    link_id: Uuid,
    access_version: i64,
}

#[derive(Clone, Copy)]
enum Target {
    Project(Uuid),
    Item(Uuid),
    Page(Uuid),
}

#[derive(FromRow)]
struct Project {
    id: Uuid,
    name: String,
    shared: bool,
    owner_id: Uuid,
    access_version: i64,
    tree_version: i64,
}

impl Project {
    fn response(&self) -> Value {
        json!({"id":self.id,"project_id":self.id,"name":self.name,"kind":"shared",
            "owner_id":self.owner_id,"access_version":self.access_version,"tree_version":self.tree_version})
    }
}

impl Target {
    fn item(self) -> Option<Uuid> {
        match self {
            Self::Project(_) => None,
            Self::Item(id) | Self::Page(id) => Some(id),
        }
    }

    /// Resolve again after the project lock. A simultaneous move, suspension
    /// or transfer must not let an old owner edit the destination's grants.
    async fn authorize(
        self,
        db: &mut PgConnection,
        actor: &Actor,
        version: Option<i64>,
    ) -> Result<Project> {
        let project = match self {
            Self::Project(id) => id,
            Self::Item(id) | Self::Page(id) => {
                sqlx::query_scalar(
                    "SELECT project_id FROM items WHERE id=$1 AND listed AND trash_id IS NULL",
                )
                .bind(id)
                .fetch_one(&mut *db)
                .await?
            }
        };
        let sql = if version.is_some() {
            "SELECT * FROM projects WHERE id=$1 AND suspended_at IS NULL FOR UPDATE"
        } else {
            "SELECT * FROM projects WHERE id=$1 AND suspended_at IS NULL"
        };
        let row = sqlx::query_as::<_, Project>(sql)
            .bind(project)
            .fetch_one(&mut *db)
            .await?;
        if matches!(self, Self::Project(_)) && !row.shared {
            return Err(Error::missing());
        }
        match library::role(db, actor, project, self.item()).await? {
            Role::Owner => {}
            Role::None => return Err(Error::missing()),
            _ => return Err(Error::forbidden()),
        }
        if let Some(item) = self.item() {
            let valid: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT FROM items i WHERE i.id=$1 AND i.project_id=$2 AND i.listed
                    AND i.trash_id IS NULL AND (NOT $3 OR i.kind='page'))",
            )
            .bind(item)
            .bind(project)
            .bind(matches!(self, Self::Page(_)))
            .fetch_one(&mut *db)
            .await?;
            if !valid {
                return Err(Error::missing());
            }
        }
        if version.is_some_and(|v| v != row.access_version) {
            return Err(Error::conflict(
                "access_conflict",
                "Access changed. Review the current settings before saving.",
            ));
        }
        Ok(row)
    }

    async fn changed(self, db: &mut PgConnection, project: Uuid) -> Result<i64> {
        if let Some(id) = self.item() {
            sqlx::query("UPDATE items SET version=version+1 WHERE id=$1 AND project_id=$2")
                .bind(id)
                .bind(project)
                .execute(&mut *db)
                .await?;
        }
        Ok(sqlx::query_scalar("UPDATE projects SET access_version=access_version+1 WHERE id=$1 RETURNING access_version")
            .bind(project).fetch_one(db).await?)
    }
}

async fn principals(db: &mut PgConnection, request: Picker) -> Result<Value> {
    let search = request.q.unwrap_or_default();
    if search.chars().count() > 200 || search.chars().any(char::is_control) {
        return Err(Error::bad("Use a shorter name without control characters."));
    }
    let hits: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id',p.id,'kind',p.kind,'display_name',p.display_name)
         FROM principals p LEFT JOIN users u ON u.id=p.id
         LEFT JOIN entra_groups g ON g.group_id=p.id CROSS JOIN site s
         WHERE p.disabled_at IS NULL AND
             (strpos(lower(p.display_name),lower($1))>0 OR u.local_login=lower($1))
           AND (g.group_id IS NULL OR (s.microsoft_enabled AND s.tenant_id=g.tenant_id))
           AND (p.kind='group' OR EXISTS(SELECT FROM effective_principals(p.id) e WHERE e.id=p.id))
         ORDER BY lower(p.display_name),p.id LIMIT 50",
    )
    .bind(search.trim())
    .fetch_all(db)
    .await?;
    Ok(json!({"items":hits}))
}

/// Check all new principals together, including those submitted outside the picker.
/// Only an enabled person can own a project. Names never identify grant targets.
async fn validate(db: &mut PgConnection, ids: &[Uuid], users_only: bool) -> Result<()> {
    if ids.is_empty() {
        return Ok(());
    }
    if ids.iter().collect::<BTreeSet<_>>().len() != ids.len() {
        return Err(Error::bad("Choose each person or group only once."));
    }
    let active:Vec<Uuid>=sqlx::query_scalar(
        "SELECT p.id FROM principals p LEFT JOIN entra_groups g ON g.group_id=p.id CROSS JOIN site s
         WHERE p.id=ANY($1) AND p.disabled_at IS NULL AND (NOT $2 OR p.kind='user')
           AND (g.group_id IS NULL OR (s.microsoft_enabled AND s.tenant_id=g.tenant_id))
           AND (p.kind='group' OR EXISTS(SELECT FROM effective_principals(p.id) e WHERE e.id=p.id))
         ORDER BY p.id FOR SHARE OF p",
    ).bind(ids).bind(users_only).fetch_all(db).await?;
    if active.len() != ids.len() {
        return Err(Error::bad("Choose enabled recipients from the directory."));
    }
    Ok(())
}

async fn create_project(
    db: &mut PgConnection,
    actor: &Actor,
    request: CreateProject,
) -> Result<Value> {
    actor.require_admin()?;
    title_key(&request.name)?;
    validate(db, &[request.owner_id], true).await?;
    let project = sqlx::query_as::<_, Project>(
        "INSERT INTO projects(name,owner_id,shared) VALUES($1,$2,true) RETURNING *",
    )
    .bind(request.name)
    .bind(request.owner_id)
    .fetch_one(db)
    .await?;
    Ok(project.response())
}

async fn rename(db: &mut PgConnection, actor: &Actor, request: Rename) -> Result<Value> {
    title_key(&request.name)?;
    Target::Project(request.project_id)
        .authorize(db, actor, Some(request.access_version))
        .await?;
    let project = sqlx::query_as::<_, Project>(
        "UPDATE projects SET name=$1,access_version=access_version+1,tree_version=tree_version+1
         WHERE id=$2 RETURNING *",
    )
    .bind(request.name)
    .bind(request.project_id)
    .fetch_one(db)
    .await?;
    Ok(project.response())
}

async fn transfer(db: &mut PgConnection, actor: &Actor, request: Transfer) -> Result<Value> {
    validate(db, &[request.owner_id], true).await?;
    let current = Target::Project(request.project_id)
        .authorize(db, actor, Some(request.access_version))
        .await?;
    if current.owner_id == request.owner_id {
        return Err(Error::bad("Choose a different owner."));
    }
    let project = sqlx::query_as::<_, Project>(
        "UPDATE projects SET owner_id=$1,access_version=access_version+1 WHERE id=$2 RETURNING *",
    )
    .bind(request.owner_id)
    .bind(current.id)
    .fetch_one(db)
    .await?;
    let mut response = project.response();
    response["previous_owner_id"] = json!(current.owner_id);
    Ok(response)
}

async fn grants(
    db: &mut PgConnection,
    actor: &Actor,
    target: Target,
    update: Option<(i64, Vec<Grant>)>,
) -> Result<Value> {
    let requested = update
        .as_ref()
        .map(|(_, grants)| grants.iter().map(|g| g.principal_id).collect::<Vec<_>>());
    if let Some(ids) = &requested {
        validate(db, ids, false).await?;
    }
    let p = target
        .authorize(db, actor, update.as_ref().map(|(version, _)| *version))
        .await?;
    let version = if let Some((_, grants)) = update {
        let ids = requested.ok_or_else(Error::internal)?;
        let roles = grants.iter().map(|g| g.role.name()).collect::<Vec<_>>();
        let (delete, insert, key) = if let Some(item) = target.item() {
            (
                "DELETE FROM item_grants WHERE item_id=$1",
                "INSERT INTO item_grants(item_id,principal_id,role)
              SELECT $1,id,role::grant_role FROM unnest($2::uuid[],$3::text[]) x(id,role)",
                item,
            )
        } else {
            (
                "DELETE FROM project_members WHERE project_id=$1",
                "INSERT INTO project_members(project_id,principal_id,role)
              SELECT $1,id,role::grant_role FROM unnest($2::uuid[],$3::text[]) x(id,role)",
                p.id,
            )
        };
        sqlx::query(delete).bind(key).execute(&mut *db).await?;
        sqlx::query(insert)
            .bind(key)
            .bind(ids)
            .bind(roles)
            .execute(&mut *db)
            .await?;
        target.changed(db, p.id).await?
    } else {
        p.access_version
    };
    let rows: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('principal_id',p.id,'display_name',p.display_name,
             'kind',p.kind,'role',g.role,'disabled',p.disabled_at IS NOT NULL)
         FROM (
            SELECT principal_id,role FROM project_members WHERE project_id=$1 AND $2::uuid IS NULL
            UNION ALL SELECT principal_id,role FROM item_grants WHERE item_id=$2
         ) g JOIN principals p ON p.id=g.principal_id ORDER BY lower(p.display_name),p.id",
    )
    .bind(p.id)
    .bind(target.item())
    .fetch_all(db)
    .await?;
    Ok(json!({"project_id":p.id,"item_id":target.item(),"access_version":version,"grants":rows}))
}

async fn links(db: &mut PgConnection, actor: &Actor, page: Uuid) -> Result<Value> {
    let p = Target::Page(page).authorize(db, actor, None).await?;
    let rows: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id',l.id,'restricted',l.restricted,'snapshot_no',l.snapshot_no,
             'expires_at',l.expires_at,'revoked_at',l.revoked_at,'created_at',l.created_at,
             'recipients',coalesce((SELECT jsonb_agg(jsonb_build_object(
                 'principal_id',u.id,'display_name',u.display_name,'kind',u.kind)
                 ORDER BY lower(u.display_name),u.id) FROM link_recipients r
                 JOIN principals u ON u.id=r.principal_id WHERE r.link_id=l.id),'[]'))
         FROM share_links l WHERE l.page_id=$1 ORDER BY l.created_at DESC,l.id",
    )
    .bind(page)
    .fetch_all(db)
    .await?;
    Ok(json!({"access_version":p.access_version,"items":rows}))
}

async fn create_link(
    app: &App,
    db: &mut PgConnection,
    actor: &Actor,
    request: CreateLink,
    public: bool,
) -> Result<Value> {
    if request.restricted {
        actor.require_multi()?;
        if request.recipient_ids.is_empty() {
            return Err(Error::bad("Select at least one recipient."));
        }
    } else {
        if !public {
            return Err(Error::forbidden());
        }
        if !request.recipient_ids.is_empty() {
            return Err(Error::bad("Anyone links cannot have named recipients."));
        }
    }
    validate(db, &request.recipient_ids, false).await?;
    let page = request.page_id;
    let target = Target::Page(page);
    let project = target
        .authorize(db, actor, Some(request.access_version))
        .await?;
    let valid:bool=sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM page_heads h JOIN publications p
           ON p.page_id=h.page_id AND p.revision_no=coalesce($2,h.live_no)
         JOIN submissions s ON s.id=p.submission_id
         WHERE h.page_id=$1 AND NOT EXISTS(SELECT FROM withdrawals w WHERE w.package_id=s.package_id))",
    ).bind(page).bind(request.snapshot_no).fetch_one(&mut *db).await?;
    if !valid {
        return Err(Error::conflict(
            "revision_unavailable",
            "Select an available published revision.",
        ));
    }
    let raw = secret();
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO share_links(page_id,secret_hash,restricted,snapshot_no,created_by,expires_at)
         SELECT $1,$2,$3,$4,$5,$6 WHERE $6::timestamptz IS NULL OR $6>clock_timestamp()
         RETURNING id",
    )
    .bind(page)
    .bind(digest(raw.as_bytes()))
    .bind(request.restricted)
    .bind(request.snapshot_no)
    .bind(actor.user_id)
    .bind(request.expires_at)
    .fetch_optional(&mut *db)
    .await?
    .ok_or_else(|| Error::bad("Choose a future expiry time."))?;
    if request.restricted {
        sqlx::query(
            "INSERT INTO link_recipients(link_id,principal_id) SELECT $1,unnest($2::uuid[])",
        )
        .bind(id)
        .bind(request.recipient_ids)
        .execute(&mut *db)
        .await?;
    }
    let version = target.changed(db, project.id).await?;
    // This response is the sole disclosure. The receipt layer removes the URL.
    let url = format!("{}/s#{raw}", app.config.management_origin);
    Ok(json!({"id":id,"page_id":page,"project_id":project.id,"access_version":version,"url":url}))
}

async fn revoke_link(db: &mut PgConnection, actor: &Actor, request: RevokeLink) -> Result<Value> {
    let page: Uuid = sqlx::query_scalar("SELECT page_id FROM share_links WHERE id=$1")
        .bind(request.link_id)
        .fetch_one(&mut *db)
        .await?;
    let target = Target::Page(page);
    let project = target
        .authorize(db, actor, Some(request.access_version))
        .await?;
    sqlx::query(
        "UPDATE share_links SET revoked_at=clock_timestamp() WHERE id=$1 AND revoked_at IS NULL",
    )
    .bind(request.link_id)
    .execute(&mut *db)
    .await?;
    sqlx::query("DELETE FROM view_tickets WHERE link_id=$1")
        .bind(request.link_id)
        .execute(&mut *db)
        .await?;
    let version = target.changed(db, project.id).await?;
    Ok(
        json!({"id":request.link_id,"page_id":page,"project_id":project.id,"access_version":version}),
    )
}

pub async fn run(
    app: &App,
    db: &mut PgConnection,
    actor: &Actor,
    op: &str,
    input: &Value,
) -> Result<Value> {
    actor.require_session()?;
    let public = if matches!(op, "links" | "create_link" | "revoke_link") {
        let enabled: bool = sqlx::query_scalar("SELECT public_links FROM site")
            .fetch_one(&mut *db)
            .await?;
        if !enabled {
            actor.require_multi()?;
        }
        enabled
    } else {
        actor.require_multi()?;
        false
    };
    match op {
        "principals" => principals(db, parse(input)?).await,
        "create_project" => create_project(db, actor, parse(input)?).await,
        "rename_project" => rename(db, actor, parse(input)?).await,
        "transfer_owner" => transfer(db, actor, parse(input)?).await,
        "members" => {
            grants(
                db,
                actor,
                Target::Project(parse::<ProjectId>(input)?.project_id),
                None,
            )
            .await
        }
        "set_members" => {
            let m: Members = parse(input)?;
            grants(
                db,
                actor,
                Target::Project(m.project_id),
                Some((m.access_version, m.grants)),
            )
            .await
        }
        "grants" => {
            grants(
                db,
                actor,
                Target::Item(parse::<ItemId>(input)?.item_id),
                None,
            )
            .await
        }
        "set_grants" => {
            let g: Grants = parse(input)?;
            grants(
                db,
                actor,
                Target::Item(g.item_id),
                Some((g.access_version, g.grants)),
            )
            .await
        }
        "links" => links(db, actor, parse::<PageId>(input)?.page_id).await,
        "create_link" => create_link(app, db, actor, parse(input)?, public).await,
        "revoke_link" => revoke_link(db, actor, parse(input)?).await,
        _ => Err(Error::missing()),
    }
}
