//! Browser-only administration of named projects, library grants and page links.
//! The operation layer authenticates the session, locks site policy, and commits
//! the mutation with its sanitized receipt. Link redemption is a separate path.

use crate::library::confirmation;
use crate::{Actor, App, Error, Result, Role, digest, library, parse, secret, title_key};
use jiff_sqlx::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{FromRow, PgConnection};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Picker {
    q: String,
    item_id: Option<Uuid>,
    project_id: Option<Uuid>,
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

#[derive(Deserialize, Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum GrantRole {
    Viewer,
    Editor,
    Owner,
}

impl GrantRole {
    fn name(&self) -> &'static str {
        match self {
            Self::Viewer => "viewer",
            Self::Editor => "editor",
            Self::Owner => "owner",
        }
    }
}

#[derive(Deserialize, Serialize)]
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
    confirmation: Option<String>,
}

struct Replacement {
    access_version: i64,
    grants: Vec<Grant>,
    preview: bool,
    confirmation: Option<String>,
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
    #[serde(deserialize_with = "Option::deserialize")]
    snapshot_no: Option<i64>,
    #[serde(deserialize_with = "Option::deserialize")]
    expires_at: Option<String>,
    recipient_ids: Vec<Uuid>,
    confirmation: Option<String>,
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

async fn principals(db: &mut PgConnection, actor: &Actor, request: Picker) -> Result<Value> {
    let search = request.q.trim();
    if !(2..=200).contains(&search.chars().count()) || request.q.chars().any(char::is_control) {
        return Err(Error::bad("Enter 2 to 200 characters of a display name."));
    }
    // All users own a personal project. Checking for ownership of *any*
    // project would effectively expose the picker to the entire directory.
    // Only a site administrator managing users can search without a target.
    match (request.item_id, request.project_id) {
        (Some(item), None) => Target::Item(item)
            .authorize(db, actor, None)
            .await
            .map(drop)?,
        (None, Some(project)) => Target::Project(project)
            .authorize(db, actor, None)
            .await
            .map(drop)?,
        (None, None) if actor.admin => {}
        (None, None) => return Err(Error::forbidden()),
        _ => return Err(Error::bad("Choose one sharing target.")),
    }
    let hits: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id',p.id,'kind',p.kind,'display_name',p.display_name)
         FROM principals p LEFT JOIN entra_groups g ON g.group_id=p.id CROSS JOIN site s
         WHERE p.disabled_at IS NULL AND
             strpos(lower(p.display_name),lower($1))>0
           AND (g.group_id IS NULL OR (s.microsoft_enabled AND s.tenant_id=g.tenant_id))
           AND (p.kind='group' OR EXISTS(SELECT FROM effective_principals(p.id) e WHERE e.id=p.id))
         ORDER BY lower(p.display_name),p.id LIMIT 12",
    )
    .bind(search)
    .fetch_all(db)
    .await?;
    Ok(json!({"items":hits}))
}

/// Check all new principals together, including those submitted outside the picker.
/// Only an enabled person can own a project. Names never identify grant targets.
async fn eligible(db: &mut PgConnection, ids: &[Uuid], users_only: bool) -> Result<BTreeSet<Uuid>> {
    if ids.is_empty() {
        return Ok(BTreeSet::new());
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
    Ok(active.into_iter().collect())
}

async fn validate(db: &mut PgConnection, ids: &[Uuid], users_only: bool) -> Result<()> {
    if eligible(db, ids, users_only).await?.len() != ids.len() {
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

/// The membership form edits one set. In storage one owner is the mandatory
/// custodian and all additional owners are user-only project member rows.
/// Keep the current custodian when possible and never make a disabled member
/// the successor. The caller holds the project lock and checked access_version.
async fn owner_change(
    db: &mut PgConnection,
    actor: &Actor,
    project: &Project,
    grants: &[Grant],
    active: &BTreeSet<Uuid>,
) -> Result<Option<(Uuid, Value)>> {
    let desired: BTreeSet<_> = grants
        .iter()
        .filter(|g| g.role == GrantRole::Owner)
        .map(|g| g.principal_id)
        .collect();
    let previous: BTreeSet<Uuid> =
        sqlx::query_scalar("SELECT user_id FROM project_owners WHERE project_id=$1")
            .bind(project.id)
            .fetch_all(&mut *db)
            .await?
            .into_iter()
            .collect();
    if previous == desired {
        // The requesting owner is currently authorized and remains in the set.
        return Ok(None);
    }
    actor.require_fresh()?;
    if desired.is_empty() || desired.is_disjoint(active) {
        return Err(Error::conflict(
            "last_active_owner",
            "Keep at least one active person as project owner.",
        ));
    }
    let users: Vec<Uuid> = desired.iter().copied().collect();
    if sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS (SELECT FROM principals WHERE id=ANY($1) AND kind<>'user')",
    )
    .bind(&users)
    .fetch_one(&mut *db)
    .await?
    {
        return Err(Error::bad("Only individual people can own projects."));
    }
    let next = if desired.contains(&project.owner_id) && active.contains(&project.owner_id) {
        project.owner_id
    } else {
        *desired
            .intersection(active)
            .next()
            .ok_or_else(Error::internal)?
    };
    // Count the whole project, including Trash, without disclosing even a
    // count of someone else's private working copies. Evaluate the caller's
    // projected root role using their current direct and group identities.
    let previous: Vec<_> = previous.into_iter().collect();
    let requested: Vec<_> = grants.iter().map(|g| g.principal_id).collect();
    let roles: Vec<_> = grants.iter().map(|g| g.role.name()).collect();
    let impact:Value=sqlx::query_scalar(
        "WITH owners AS MATERIALIZED (
            SELECT p.id,jsonb_build_object('id',p.id,'display_name',p.display_name,'disabled',
                NOT EXISTS(SELECT FROM effective_principals(p.id) x WHERE x.id=p.id)) AS person
            FROM principals p WHERE p.id=ANY($2) OR p.id=ANY($3)
         ), requested AS (
            SELECT id,role::grant_role FROM unnest($4::uuid[],$5::text[]) x(id,role)
         ), tree AS MATERIALIZED (
            SELECT id,kind FROM items i WHERE project_id=$1 AND
              (listed OR EXISTS(SELECT FROM submissions s WHERE s.page_id=i.id AND s.version_no IS NOT NULL))
         )
         SELECT jsonb_build_object(
            'project_id',id,'name',name,'access_version',access_version,'tree_version',tree_version,
            'owners_before',(SELECT jsonb_agg(person ORDER BY id) FROM owners WHERE id=ANY($2)),
            'owners_after',(SELECT jsonb_agg(person ORDER BY id) FROM owners WHERE id=ANY($3)),
            'remaining_role',(SELECT max(role) FROM requested JOIN effective_principals($6) USING(id)),
            'pages',(SELECT count(*) FROM tree WHERE kind='page'),
            'folders',(SELECT count(*) FROM tree WHERE kind='folder'),
            'project_members',(SELECT count(*) FROM requested),
            'item_grants',(SELECT count(*) FROM item_grants WHERE item_id IN (SELECT id FROM tree)),
            'active_links',(SELECT count(*) FROM share_links WHERE page_id IN (SELECT id FROM tree)
                 AND revoked_at IS NULL AND (expires_at IS NULL OR expires_at>statement_timestamp())))
         FROM projects WHERE id=$1",
    ).bind(project.id).bind(previous).bind(users).bind(requested).bind(roles).bind(actor.user_id)
        .fetch_one(db).await?;
    Ok(Some((next, impact)))
}

async fn grants(
    app: &App,
    db: &mut PgConnection,
    actor: &Actor,
    target: Target,
    update: Option<Replacement>,
) -> Result<Value> {
    let requested = update.as_ref().map(|edit| {
        edit.grants
            .iter()
            .map(|g| g.principal_id)
            .collect::<Vec<_>>()
    });
    let active = eligible(db, requested.as_deref().unwrap_or_default(), false).await?;
    let p = target
        .authorize(db, actor, update.as_ref().map(|edit| edit.access_version))
        .await?;
    let version = if let Some(Replacement {
        mut grants,
        preview,
        confirmation: token,
        ..
    }) = update
    {
        let mut ids = requested.ok_or_else(Error::internal)?;
        if target.item().is_some() && grants.iter().any(|g| g.role == GrantRole::Owner) {
            return Err(Error::bad(
                "Ownership is available on shared projects only.",
            ));
        }
        let (table, column, key) = if let Some(item) = target.item() {
            ("item_grants", "item_id", item)
        } else {
            ("project_members", "project_id", p.id)
        };
        if active.len() != ids.len() {
            let rows = sqlx::query_as::<_, (Uuid, String)>(sqlx::AssertSqlSafe(format!(
                "SELECT principal_id,role::text FROM {table} WHERE {column}=$1"
            )))
            .bind(key)
            .fetch_all(&mut *db)
            .await?;
            let before = BTreeMap::from_iter(rows);
            for grant in &grants {
                if !active.contains(&grant.principal_id)
                    && !(target.item().is_none()
                        && grant.principal_id == p.owner_id
                        && grant.role == GrantRole::Owner)
                    && before.get(&grant.principal_id).map(String::as_str)
                        != Some(grant.role.name())
                {
                    return Err(Error::bad(
                        "Disabled recipients may only be retained unchanged or removed.",
                    ));
                }
            }
        }
        let mut still_owner = true;
        if target.item().is_none() {
            let mut custodian = p.owner_id;
            if let Some((next, mut impact)) = owner_change(db, actor, &p, &grants, &active).await? {
                // Bind the full replacement, including unrelated grants in this form.
                let scope = json!(["set_members", impact, grants]);
                if preview {
                    impact["confirmation"] = json!(confirmation::issue(app, actor, &scope)?);
                    return Ok(impact);
                }
                confirmation::verify(app, actor, &scope, token.as_deref().unwrap_or_default())?;
                if next != custodian {
                    sqlx::query("UPDATE projects SET owner_id=$1 WHERE id=$2")
                        .bind(next)
                        .bind(p.id)
                        .execute(&mut *db)
                        .await?;
                    custodian = next;
                }
            } else if preview || token.is_some() {
                return Err(Error::bad("Preview only changes to the Owner list."));
            }
            still_owner = grants
                .iter()
                .any(|g| g.principal_id == actor.user_id && g.role == GrantRole::Owner);
            grants.retain(|g| g.principal_id != custodian);
            ids.retain(|id| *id != custodian);
        }
        let roles = grants.iter().map(|g| g.role.name()).collect::<Vec<_>>();
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE {column}=$1 AND NOT principal_id=ANY($2)"
        )))
        .bind(key)
        .bind(&ids)
        .execute(&mut *db)
        .await?;
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "INSERT INTO {table}({column},principal_id,role)
             SELECT $1,id,role::grant_role FROM unnest($2::uuid[],$3::text[]) x(id,role)
             ON CONFLICT({column},principal_id) DO UPDATE SET role=EXCLUDED.role
             WHERE {table}.role IS DISTINCT FROM EXCLUDED.role"
        )))
        .bind(key)
        .bind(ids)
        .bind(roles)
        .execute(&mut *db)
        .await?;
        let version = target.changed(db, p.id).await?;
        if !still_owner {
            return Ok(
                json!({"project_id":p.id,"item_id":null,"access_version":version,
                "grants":[],"inherited":[]}),
            );
        }
        version
    } else {
        p.access_version
    };
    let agent_activation: bool =
        sqlx::query_scalar("SELECT effective_activation_policy($1,$2)='allow'")
            .bind(p.id)
            .bind(target.item())
            .fetch_one(&mut *db)
            .await?;
    let rows: Vec<Value> = sqlx::query_scalar(
        "WITH RECURSIVE ancestors AS (
            SELECT f.id,f.parent_id,f.title FROM items node JOIN items f ON node.parent_id=f.id
             WHERE node.id=$2 AND f.project_id=$1 AND f.trash_id IS NULL
            UNION SELECT f.id,f.parent_id,f.title FROM items f JOIN ancestors a ON f.id=a.parent_id
             WHERE f.project_id=$1 AND f.trash_id IS NULL
         ), entries AS (
            SELECT o.user_id AS principal_id,'owner' AS role,
                   CASE WHEN $2::uuid IS NULL THEN 'direct' ELSE 'owner' END AS via,
                   p.name AS source_name,p.id AS source_id
            FROM project_owners o JOIN projects p ON p.id=o.project_id WHERE p.id=$1
            UNION ALL SELECT m.principal_id,m.role::text,CASE WHEN $2 IS NULL THEN 'direct' ELSE 'project' END,p.name,p.id
            FROM project_members m JOIN projects p ON p.id=m.project_id
            WHERE p.id=$1 AND m.role<>'owner' AND m.principal_id<>p.owner_id
            UNION ALL SELECT g.principal_id,g.role::text,'folder',a.title,a.id FROM item_grants g JOIN ancestors a ON g.item_id=a.id
            UNION ALL SELECT principal_id,role::text,'direct',NULL,item_id FROM item_grants WHERE item_id=$2
         )
         SELECT jsonb_build_object('principal_id',p.id,'display_name',p.display_name,
            'kind',p.kind,'role',e.role,'via',e.via,'source_name',e.source_name,'source_id',e.source_id,
            'disabled', p.disabled_at IS NOT NULL
             OR (g.group_id IS NOT NULL AND (NOT s.microsoft_enabled OR g.tenant_id IS DISTINCT FROM s.tenant_id))
             OR (p.kind='user' AND NOT EXISTS (SELECT FROM effective_principals(p.id) ep WHERE ep.id=p.id)))
         FROM entries e JOIN principals p ON p.id=e.principal_id
             LEFT JOIN entra_groups g ON g.group_id=p.id CROSS JOIN site s
         ORDER BY e.via,lower(p.display_name),p.id,e.source_id",
    ).bind(p.id).bind(target.item()).fetch_all(db).await?;
    let (direct, inherited): (Vec<_>, Vec<_>) =
        rows.into_iter().partition(|row| row["via"] == "direct");
    Ok(
        json!({"project_id":p.id,"item_id":target.item(),"access_version":version,"grants":direct,"inherited":inherited,"agent_activation_allowed":agent_activation}),
    )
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

/// Evaluate the same enabled subjects used at redemption. Bind every member
/// to the confirmation. Only administrators may inspect another group's roster.
async fn audience(
    db: &mut PgConnection,
    actor: &Actor,
    ids: &[Uuid],
) -> Result<(Vec<Value>, usize, Vec<(Uuid, Uuid)>)> {
    if ids.is_empty() {
        return Ok((Vec::new(), 0, Vec::new()));
    }
    let authorized: Vec<(Uuid, Uuid, String)> = sqlx::query_as(
        "WITH candidates AS (
            SELECT id FROM users WHERE id=ANY($1)
            UNION SELECT user_id FROM local_members WHERE group_id=ANY($1)
            UNION SELECT user_id FROM entra_members WHERE group_id=ANY($1))
         SELECT ep.id,p.id,p.display_name FROM candidates c JOIN principals p ON p.id=c.id
           CROSS JOIN LATERAL effective_principals(c.id) ep WHERE ep.id=ANY($1)
         ORDER BY ep.id,lower(p.display_name),p.id",
    )
    .bind(ids)
    .fetch_all(&mut *db)
    .await?;
    let mut members = BTreeMap::<Uuid, Vec<Value>>::new();
    let mut people = BTreeSet::new();
    let mut proof = Vec::new();
    for (recipient, id, display_name) in authorized {
        people.insert(id);
        members
            .entry(recipient)
            .or_default()
            .push(json!({"id":id,"display_name":display_name}));
        proof.push((recipient, id));
    }
    let mut recipients: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id',id,'kind',kind,'display_name',display_name) FROM principals
         WHERE id=ANY($1) ORDER BY lower(display_name),id",
    )
    .bind(ids)
    .fetch_all(db)
    .await?;
    for entry in &mut recipients {
        let id = parse::<Uuid>(&entry["id"])?;
        let matched = members.remove(&id).unwrap_or_default();
        entry["member_count"] = json!(matched.len());
        if entry["kind"] == "group" && actor.admin {
            entry["members"] = Value::Array(matched);
        }
    }
    Ok((recipients, people.len(), proof))
}

fn link_expiry(value: &str) -> Result<Timestamp> {
    // Jiff ignores bracketed zones, even when they contradict the numeric offset.
    if value.contains('[') {
        return Err(Error::bad("Omit bracketed zones from expiry times."));
    }
    // Preview and sign the exact instant PostgreSQL will store.
    let at = value
        .parse::<jiff::Timestamp>()
        .and_then(|at| jiff::Timestamp::from_microsecond(at.as_microsecond()))
        .map_err(|_| Error::bad("Invalid expiry time."))?;
    if at <= jiff::Timestamp::now() {
        return Err(Error::bad("Choose a future expiry time."));
    }
    Ok(at.into())
}

async fn create_link(
    app: &App,
    db: &mut PgConnection,
    actor: &Actor,
    request: CreateLink,
    public: bool,
    preview: bool,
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
    let expires_at = request.expires_at.as_deref().map(link_expiry).transpose()?;
    let (title,version_no,publication,version,agent_activation):(String,i64,Uuid,i64,bool)=sqlx::query_as(
        "SELECT i.title,p.version_no,p.submission_id,i.version,
           ($2 IS NULL AND effective_activation_policy(i.project_id,i.id)='allow')
         FROM page_heads h JOIN publications p
           ON p.page_id=h.page_id AND p.version_no=coalesce($2,h.active_version)
         JOIN items i ON i.id=h.page_id JOIN submissions s ON s.id=p.submission_id
         WHERE h.page_id=$1 AND NOT EXISTS(SELECT FROM withdrawals w WHERE w.package_id=s.package_id)")
        .bind(page).bind(request.snapshot_no).fetch_optional(&mut *db).await?
        .ok_or_else(|| Error::conflict("version_unavailable","Select an available version that has been active."))?;
    let (recipients, person_count, proof) = audience(db, actor, &request.recipient_ids).await?;
    let mut review = json!({"title":title,"page_id":page,"access_version":project.access_version,
        "agent_activation_allowed":agent_activation,
        "restricted":request.restricted,"recipients":recipients,"person_count":person_count,
        "snapshot_no":request.snapshot_no,"version_no":version_no,"expires_at":expires_at});
    let scope = json!([
        "create_link",
        review,
        project.id,
        version,
        publication,
        proof
    ]);
    if preview {
        if request.confirmation.is_some() {
            return Err(Error::bad("Omit confirmation when requesting a preview."));
        }
        review["confirmation"] = json!(confirmation::issue(app, actor, &scope)?);
        return Ok(review);
    }
    confirmation::verify(
        app,
        actor,
        &scope,
        request.confirmation.as_deref().unwrap_or_default(),
    )?;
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
    .bind(expires_at)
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
    let public = if matches!(op, "links" | "link_preview" | "create_link" | "revoke_link") {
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
        "principals" => principals(db, actor, parse(input)?).await,
        "create_project" => create_project(db, actor, parse(input)?).await,
        "rename_project" => rename(db, actor, parse(input)?).await,
        "members" => {
            grants(
                app,
                db,
                actor,
                Target::Project(parse::<ProjectId>(input)?.project_id),
                None,
            )
            .await
        }
        "members_preview" | "set_members" => {
            let m: Members = parse(input)?;
            let preview = op == "members_preview";
            if preview && m.confirmation.is_some() {
                return Err(Error::bad("Omit confirmation when requesting a preview."));
            }
            grants(
                app,
                db,
                actor,
                Target::Project(m.project_id),
                Some(Replacement {
                    access_version: m.access_version,
                    grants: m.grants,
                    preview,
                    confirmation: m.confirmation,
                }),
            )
            .await
        }
        "grants" => {
            grants(
                app,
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
                app,
                db,
                actor,
                Target::Item(g.item_id),
                Some(Replacement {
                    access_version: g.access_version,
                    grants: g.grants,
                    preview: false,
                    confirmation: None,
                }),
            )
            .await
        }
        "links" => links(db, actor, parse::<PageId>(input)?.page_id).await,
        "link_preview" | "create_link" => {
            create_link(app, db, actor, parse(input)?, public, op == "link_preview").await
        }
        "revoke_link" => revoke_link(db, actor, parse(input)?).await,
        _ => Err(Error::missing()),
    }
}
