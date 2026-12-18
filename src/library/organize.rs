use super::{confirmation, containing_project, destination, require, role};
use crate::{Actor, App, Error, Result, Role, digest, parse, secret, title_key};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{FromRow, PgConnection};
use std::collections::BTreeMap;
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Create {
    project_id: Option<Uuid>,
    parent_id: Option<Uuid>,
    title: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Rename {
    item_id: Uuid,
    expected_version: i64,
    title: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Move {
    item_id: Uuid,
    expected_version: i64,
    project_id: Option<Uuid>,
    parent_id: Option<Uuid>,
    confirmation: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Trash {
    item_id: Uuid,
    expected_version: i64,
    confirmation: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Restore {
    batch_id: Uuid,
    parent_id: Option<Uuid>,
    title: Option<String>,
    confirmation: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Empty {
    project_id: Uuid,
    confirmation: Option<String>,
}

#[derive(FromRow)]
struct Node {
    id: Uuid,
    parent_id: Option<Uuid>,
    title: String,
    version: i64,
    kind: String,
    listed: bool,
    trash_id: Option<Uuid>,
}

#[derive(FromRow)]
struct Project {
    id: Uuid,
    name: String,
    owner_id: Uuid,
    tree_version: i64,
    access_version: i64,
}

impl Project {
    fn stamp(&self) -> Value {
        json!([
            self.id,
            self.name,
            self.owner_id,
            self.tree_version,
            self.access_version
        ])
    }
}

struct Locks(Vec<Project>);

impl Locks {
    /// Projects serialize tree edits, grants and first activations. Determine
    /// both projects first, then acquire their rows in UUID order.
    async fn take(db: &mut PgConnection, ids: &[Uuid]) -> Result<Self> {
        let projects = sqlx::query_as::<_, Project>(
            "SELECT id,name,owner_id,tree_version,access_version FROM projects
             WHERE id=ANY($1) AND suspended_at IS NULL ORDER BY id FOR UPDATE",
        )
        .bind(ids)
        .fetch_all(db)
        .await?;
        Ok(Self(projects))
    }

    fn get(&self, id: Uuid) -> Result<&Project> {
        self.0
            .iter()
            .find(|p| p.id == id)
            .ok_or_else(Error::missing)
    }
}

async fn node(db: &mut PgConnection, project: Uuid, id: Uuid) -> Result<Node> {
    Ok(sqlx::query_as::<_, Node>(
        "SELECT id,title,parent_id,version,kind::text AS kind,listed,trash_id
         FROM items WHERE id=$1 AND project_id=$2",
    )
    .bind(id)
    .bind(project)
    .fetch_one(db)
    .await?)
}

async fn bump(db: &mut PgConnection, project: Uuid, access: bool) -> Result<()> {
    sqlx::query("UPDATE projects SET tree_version=tree_version+1,access_version=access_version+$2 WHERE id=$1")
        .bind(project).bind(i64::from(access)).execute(db).await?;
    Ok(())
}

fn version(node: &Node, expected: i64) -> Result<()> {
    if node.version != expected {
        return Err(Error::conflict(
            "version_conflict",
            "The item changed. Refresh it and try again.",
        ));
    }
    Ok(())
}

async fn ensure_title(
    db: &mut PgConnection,
    project: Uuid,
    parent: Option<Uuid>,
    id: Uuid,
    key: &str,
) -> Result<()> {
    let conflict: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT FROM items WHERE project_id=$1 AND parent_id IS NOT DISTINCT FROM $2
         AND title_key=$3 AND id<>$4 AND trash_id IS NULL AND listed)",
    )
    .bind(project)
    .bind(parent)
    .bind(key)
    .bind(id)
    .fetch_one(db)
    .await?;
    if conflict {
        return Err(Error::conflict(
            "title_unavailable",
            "Choose a different name in this folder.",
        ));
    }
    Ok(())
}

pub(super) async fn create(db: &mut PgConnection, actor: &Actor, input: Create) -> Result<Value> {
    let key = title_key(&input.title)?;
    let project = destination(db, actor, input.project_id, input.parent_id, Role::Editor).await?;
    Locks::take(db, &[project]).await?.get(project)?;
    destination(db, actor, Some(project), input.parent_id, Role::Editor).await?;
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO items(project_id,parent_id,kind,listed,title,title_key,created_by)
         VALUES($1,$2,'folder',true,$3,$4,$5) RETURNING id",
    )
    .bind(project)
    .bind(input.parent_id)
    .bind(&input.title)
    .bind(key)
    .bind(actor.user_id)
    .fetch_one(&mut *db)
    .await?;
    bump(db, project, false).await?;
    let visible = role(db, actor, project, None).await? != Role::None;
    Ok(
        json!({"id":id,"item_id":id,"kind":"folder","title":input.title,"version":1,
        "project_id":visible.then_some(project),"parent_id":input.parent_id}),
    )
}

pub(super) async fn rename(db: &mut PgConnection, actor: &Actor, input: Rename) -> Result<Value> {
    let key = title_key(&input.title)?;
    let project = containing_project(db, input.item_id).await?;
    Locks::take(db, &[project]).await?.get(project)?;
    let current = node(db, project, input.item_id).await?;
    // A private working draft remains invisible even to another editor. A saved
    // version may need a new title before the editor can activate it.
    if !current.listed {
        let allowed: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT FROM submissions s JOIN credentials c ON c.id=s.submitted_by
             WHERE page_id=$1 AND (s.state='saved' OR (s.state='working' AND c.user_id=$2)))",
        )
        .bind(current.id)
        .bind(actor.user_id)
        .fetch_one(&mut *db)
        .await?;
        if !allowed || role(db, actor, project, Some(current.id)).await? < Role::Editor {
            return Err(Error::missing());
        }
    }
    require(db, actor, project, Some(current.id), Role::Editor).await?;
    require(db, actor, project, current.parent_id, Role::Editor).await?;
    version(&current, input.expected_version)?;
    ensure_title(db, project, current.parent_id, current.id, &key).await?;
    sqlx::query(
        "UPDATE items SET title=$1,title_key=$2,version=version+1,changed_at=now() WHERE id=$3",
    )
    .bind(&input.title)
    .bind(key)
    .bind(current.id)
    .execute(&mut *db)
    .await?;
    bump(db, project, false).await?;
    let visible = role(db, actor, project, None).await? != Role::None;
    Ok(
        json!({"id":current.id,"item_id":current.id,"kind":current.kind,"title":input.title,
        "project_id":visible.then_some(project),"version":current.version+1,"parent_id":current.parent_id}),
    )
}

/// Compare the strongest grant per enabled principal, including active groups
/// independently of whether they currently contain a member.
async fn inherited(
    db: &mut PgConnection,
    project: Uuid,
    parent: Option<Uuid>,
) -> Result<Vec<Value>> {
    Ok(sqlx::query_scalar(
        "WITH RECURSIVE path AS (
            SELECT id,parent_id FROM items WHERE project_id=$1 AND id=$2 AND trash_id IS NULL
            UNION SELECT f.id,f.parent_id FROM path a JOIN items f ON f.id=a.parent_id
            WHERE f.project_id=$1 AND f.trash_id IS NULL
        ), grants AS (
            SELECT user_id AS principal_id,'owner' AS role,'owner' AS via FROM project_owners WHERE project_id=$1
            UNION ALL SELECT principal_id,role::text,'project' FROM project_members WHERE project_id=$1 AND role<>'owner'
            UNION ALL SELECT principal_id,role::text,item_id::text FROM item_grants g JOIN path p ON g.item_id=p.id
        )
        SELECT jsonb_build_object('principal_id',p.id,'display_name',p.display_name,
          'kind',p.kind,'role',g.role,'via',g.via,'disabled',p.disabled_at IS NOT NULL)
        FROM grants g JOIN principals p ON p.id=g.principal_id
        WHERE p.disabled_at IS NULL ORDER BY p.id,g.via",
    ).bind(project).bind(parent).fetch_all(db).await?)
}

fn audience(entries: &[Value]) -> BTreeMap<&str, u8> {
    let mut ranks = BTreeMap::new();
    for entry in entries {
        let rank = match entry["role"].as_str() {
            Some("owner") => 4,
            Some("editor") => 3,
            _ => 1,
        };
        let id = entry["principal_id"].as_str().unwrap_or_default();
        let effective = ranks.entry(id).or_insert(0);
        *effective = rank.max(*effective);
    }
    ranks
}

async fn subtree(db: &mut PgConnection, project: Uuid, root: Uuid, all: bool) -> Result<Vec<Uuid>> {
    Ok(sqlx::query_scalar(
        "WITH RECURSIVE tree(id) AS (
            SELECT $1::uuid UNION SELECT i.id FROM tree t JOIN items i ON i.parent_id=t.id
            WHERE i.project_id=$2 AND ($3 OR i.trash_id IS NULL)
         ) SELECT id FROM tree ORDER BY id",
    )
    .bind(root)
    .bind(project)
    .bind(all)
    .fetch_all(db)
    .await?)
}

async fn statistics(db: &mut PgConnection, ids: &[Uuid], user_id: Uuid) -> Result<Value> {
    Ok(sqlx::query_scalar(include_str!("impact.sql"))
        .bind(ids)
        .bind(user_id)
        .fetch_one(db)
        .await?)
}

async fn transfer_checks(db: &mut PgConnection, ids: &[Uuid]) -> Result<()> {
    let blocked: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM items WHERE id=ANY($1) AND trash_id IS NOT NULL)
         OR EXISTS(SELECT FROM submissions WHERE page_id=ANY($1) AND state IN ('working','saved'))
         OR EXISTS(SELECT FROM uploads WHERE (target_page_id=ANY($1) OR parent_id=ANY($1))
             AND consumed_by IS NULL AND expires_at>clock_timestamp())",
    )
    .bind(ids)
    .fetch_one(db)
    .await?;
    if blocked {
        return Err(Error::conflict(
            "transfer_blocked",
            "Resolve saved versions, working drafts, active uploads and nested Trash batches before transferring.",
        ));
    }
    Ok(())
}

fn routine_error(error: sqlx::Error) -> Error {
    match error.as_database_error().and_then(|e| e.code()).as_deref() {
        Some("42501") => Error::forbidden(),
        Some("23514") => Error::conflict(
            "preview_stale",
            "The selection changed or confirmation expired. Review it again.",
        ),
        _ => error.into(),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Move,
    Trash,
    Restore,
}

struct Request {
    action: Action,
    id: Uuid,
    batch: Option<Uuid>,
    source: Uuid,
    destination: Uuid,
    parent: Option<Uuid>,
    expected: Option<i64>,
    title: Option<String>,
    confirmation: Option<String>,
}

impl Request {
    async fn read(db: &mut PgConnection, actor: &Actor, op: &str, input: &Value) -> Result<Self> {
        match op {
            "move" | "move_preview" => {
                let m: Move = parse(input)?;
                let source = containing_project(db, m.item_id).await?;
                let target =
                    destination(db, actor, m.project_id, m.parent_id, Role::Editor).await?;
                if target != source {
                    actor.require_multi()?;
                }
                Ok(Self {
                    action: Action::Move,
                    id: m.item_id,
                    batch: None,
                    source,
                    destination: target,
                    parent: m.parent_id,
                    expected: Some(m.expected_version),
                    title: None,
                    confirmation: m.confirmation,
                })
            }
            "trash" | "trash_preview" => {
                let t: Trash = parse(input)?;
                let source = containing_project(db, t.item_id).await?;
                Ok(Self {
                    action: Action::Trash,
                    id: t.item_id,
                    batch: None,
                    source,
                    destination: source,
                    parent: None,
                    expected: Some(t.expected_version),
                    title: None,
                    confirmation: t.confirmation,
                })
            }
            _ => {
                let r: Restore = parse(input)?;
                let (id,source):(Uuid,Uuid)=sqlx::query_as(
                    "SELECT root_id,project_id FROM trash_batches WHERE id=$1 AND restored_at IS NULL AND NOT private_discard",
                ).bind(r.batch_id).fetch_one(db).await?;
                Ok(Self {
                    action: Action::Restore,
                    id,
                    batch: Some(r.batch_id),
                    source,
                    destination: source,
                    parent: r.parent_id,
                    expected: None,
                    title: r.title,
                    confirmation: r.confirmation,
                })
            }
        }
    }

    fn transfer(&self) -> bool {
        self.source != self.destination
    }

    async fn authorize(&self, db: &mut PgConnection, actor: &Actor, root: &Node) -> Result<bool> {
        if root.trash_id != self.batch {
            return Err(Error::missing());
        }
        let owner = role(db, actor, self.source, None).await? == Role::Owner;
        if !root.listed
            && (!owner
                || self.action == Action::Move
                || !super::unlisted_saved(db, root.id).await?)
        {
            return Err(Error::missing());
        }
        if self.action == Action::Move {
            require(db, actor, self.source, Some(root.id), Role::Editor).await?;
            require(db, actor, self.source, root.parent_id, Role::Editor).await?;
        }
        if self.action != Action::Move || self.transfer() {
            require(db, actor, self.source, None, Role::Owner).await?;
        }
        if self.transfer() {
            require(db, actor, self.destination, None, Role::Owner).await?;
        }
        if self.action != Action::Trash {
            destination(db, actor, Some(self.destination), self.parent, Role::Editor).await?;
        }
        if let Some(expected) = self.expected {
            version(root, expected)?;
        }
        Ok(owner)
    }

    async fn selection(&self, db: &mut PgConnection, root: &Node) -> Result<Vec<Uuid>> {
        if self.action == Action::Restore {
            return Ok(sqlx::query_scalar(
                "SELECT id FROM items WHERE project_id=$1 AND trash_id=$2 ORDER BY id",
            )
            .bind(self.source)
            .bind(self.batch)
            .fetch_all(db)
            .await?);
        }
        if self.action == Action::Move && !self.transfer() && root.parent_id == self.parent {
            return Err(Error::conflict("same_folder", "Choose another folder."));
        }
        let ids = subtree(db, self.source, self.id, self.transfer()).await?;
        if self.parent.is_some_and(|id| ids.contains(&id)) {
            return Err(Error::conflict(
                "folder_cycle",
                "A folder cannot contain itself.",
            ));
        }
        if self.transfer() {
            transfer_checks(db, &ids).await?;
        }
        Ok(ids)
    }
}

pub(super) async fn change(
    app: &App,
    db: &mut PgConnection,
    actor: &Actor,
    op: &str,
    input: &Value,
) -> Result<Value> {
    let req = Request::read(db, actor, op, input).await?;
    let preview = op.ends_with("_preview");
    if preview == req.confirmation.is_some() {
        return Err(Error::bad(
            "Provide confirmation only when committing a preview.",
        ));
    }
    let locks = Locks::take(db, &[req.source, req.destination]).await?;
    let src = locks.get(req.source)?;
    let dst = locks.get(req.destination)?;
    let root = node(db, req.source, req.id).await?;
    let owner = req.authorize(db, actor, &root).await?;
    let ids = req.selection(db, &root).await?;
    let title = req.title.as_ref().unwrap_or(&root.title);
    let key = title_key(title)?;
    if req.action != Action::Trash && root.listed {
        ensure_title(db, req.destination, req.parent, req.id, &key).await?;
    }
    let before = if req.action == Action::Restore {
        Vec::new()
    } else {
        inherited(db, req.source, root.parent_id).await?
    };
    let after = if req.action == Action::Trash {
        Vec::new()
    } else {
        inherited(db, req.destination, req.parent).await?
    };
    let audience_changed = req.transfer() || audience(&before) != audience(&after);
    if audience_changed && !owner {
        return Err(Error::new(
            403,
            "owner_required",
            "This move changes inherited access. Ask the project owner to review it.",
        ));
    }
    // An override on the moved root protects the entire subtree from
    // changes in its parent policy. Transfers discard all such overrides.
    // Compare configured values even if the site currently blocks agents.
    let (policy_before, policy_after): (String,String) = sqlx::query_as(
        "SELECT effective_activation_policy($1,$2,false),
                CASE WHEN $3 OR agent_activation='inherit' THEN effective_activation_policy($4,$5,false)
                     ELSE agent_activation END
         FROM items WHERE id=$2")
        .bind(req.source).bind(root.id).bind(req.transfer()).bind(req.destination).bind(req.parent)
        .fetch_one(&mut *db).await?;
    if !owner && policy_before != policy_after {
        return Err(Error::new(
            403,
            "owner_required",
            "This move changes the agent activation policy. Ask a project owner to review it.",
        ));
    }
    let action = match req.action {
        Action::Move => "move",
        Action::Trash => "trash",
        Action::Restore => "restore",
    };
    let site: (i64, i64, i64) =
        sqlx::query_as("SELECT policy_version,access_version,directory_version FROM site")
            .fetch_one(&mut *db)
            .await?;
    let mut info = statistics(db, &ids, actor.user_id).await?;
    info["activation_before"] = json!((req.action != Action::Restore).then_some(policy_before));
    info["activation_after"] = json!((req.action != Action::Trash).then_some(policy_after));
    info["reset_policies"] = json!(0);
    if req.transfer() {
        let reset: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM items WHERE id=ANY($1) AND agent_activation<>'inherit'",
        )
        .bind(&ids)
        .fetch_one(&mut *db)
        .await?;
        info["reset_policies"] = json!(reset);
        // Check on both preview and commit under the destination project lock.
        // Logical bytes include all retained packages, even shared blobs.
        let added = info["bytes"].as_i64().ok_or_else(Error::internal)?;
        crate::publishing::ensure_capacity(db, req.destination, added).await?;
    }
    let impact = json!([
        action,
        root.id,
        req.batch,
        req.parent,
        title,
        site,
        src.stamp(),
        dst.stamp(),
        before,
        after,
        info
    ]);
    if preview {
        info["confirmation"] = json!(confirmation::issue(app, actor, &impact)?);
        info["title"] = json!(title);
        info["count"] = json!(ids.len());
        info["transfer"] = json!(req.transfer());
        info["audience_changed"] = json!(audience_changed);
        info["parent_id"] = json!(req.parent);
        info["before"] = if owner { json!(before) } else { json!([]) };
        info["after"] = if owner { json!(after) } else { json!([]) };
        if owner {
            info["owner_id"] = json!(src.owner_id);
            info["destination"] = json!({"id":dst.id,"name":dst.name});
        } else {
            info["links"] = json!([]);
            info["grants"] = json!([]);
            info["bytes"] = json!(0);
        }
        // Author-only work participates in change detection but cannot reveal
        // titles, IDs or unpublished working submissions to other people.
        info.as_object_mut()
            .ok_or_else(Error::internal)?
            .remove("drafts");
        if let Some(items) = info["items"].as_array_mut() {
            items.retain(|item| item["listed"] == true || item["id"] == json!(root.id));
            for item in items.iter_mut() {
                *item = json!({"id":item["id"],"title":item["title"],"kind":item["kind"]});
            }
            if !owner {
                info["count"] = json!(items.len());
            }
        }
        return Ok(info);
    }
    confirmation::verify(
        app,
        actor,
        &impact,
        req.confirmation.as_deref().unwrap_or_default(),
    )?;
    let mut batch = req.batch;
    match req.action {
        Action::Move if req.transfer() => {
            let count: i64 =
                sqlx::query_scalar("SELECT transfer_subtree($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)")
                    .bind(actor.credential_id)
                    .bind(req.id)
                    .bind(src.id)
                    .bind(dst.id)
                    .bind(req.parent)
                    .bind(root.version)
                    .bind(src.tree_version)
                    .bind(src.access_version)
                    .bind(dst.tree_version)
                    .bind(dst.access_version)
                    .fetch_one(&mut *db)
                    .await
                    .map_err(routine_error)?;
            if count != ids.len() as i64 {
                return Err(Error::internal());
            }
        }
        Action::Move => {
            sqlx::query(
                "UPDATE items SET parent_id=CASE WHEN id=$1 THEN $2 ELSE parent_id END,
                         version=version+1,changed_at=now() WHERE id=ANY($3)",
            )
            .bind(root.id)
            .bind(req.parent)
            .bind(&ids)
            .execute(&mut *db)
            .await?;
            bump(db, src.id, true).await?;
        }
        Action::Trash => {
            batch = Some(send_to_trash(db, actor, src.id, root.id, &ids).await?);
            bump(db, src.id, true).await?;
        }
        Action::Restore => {
            restore(
                db,
                req.batch.ok_or_else(Error::internal)?,
                root.id,
                req.parent,
                title,
                &key,
            )
            .await?;
            bump(db, src.id, true).await?;
        }
    }
    let visible = role(db, actor, req.destination, None).await? != Role::None;
    Ok(
        json!({"id":root.id,"item_id":root.id,"project_id":visible.then_some(dst.id),
        "title":title,"kind":root.kind,"version":root.version+1,
        "source_project_id":req.transfer().then_some(src.id),"parent_id":req.parent,"batch_id":batch,"transfer":req.transfer(),"action":action}),
    )
}

/// Called only on explicit discard, with the project and page locked. These
/// pages never had a reader, a grant or a publication. Detach them so moving
/// the original folder cannot reveal or transfer abandoned private work.
pub(crate) async fn trash_private_discard(
    db: &mut PgConnection,
    actor: &Actor,
    project: Uuid,
    page: Uuid,
) -> Result<()> {
    let moved = sqlx::query(
        "WITH batch AS (
             INSERT INTO trash_batches(project_id,root_id,trashed_by,private_discard)
             SELECT project_id,id,$3,true FROM items
             WHERE id=$1 AND project_id=$2 AND NOT listed AND trash_id IS NULL
               AND NOT EXISTS (SELECT FROM submissions WHERE page_id=$1
                               AND (state <> 'discarded' OR version_no IS NOT NULL))
             RETURNING id
         )
         UPDATE items SET trash_id=batch.id,parent_id=NULL,version=version+1,changed_at=now()
         FROM batch WHERE items.id=$1",
    )
    .bind(page)
    .bind(project)
    .bind(actor.user_id)
    .execute(&mut *db)
    .await?;
    if moved.rows_affected() != 0 {
        bump(db, project, false).await?;
    }
    Ok(())
}

async fn send_to_trash(
    db: &mut PgConnection,
    actor: &Actor,
    project: Uuid,
    root: Uuid,
    ids: &[Uuid],
) -> Result<Uuid> {
    let batch: Uuid = sqlx::query_scalar(
        "INSERT INTO trash_batches (project_id,root_id,trashed_by) VALUES ($1,$2,$3) RETURNING id",
    )
    .bind(project)
    .bind(root)
    .bind(actor.user_id)
    .fetch_one(&mut *db)
    .await?;
    sqlx::query("UPDATE items SET trash_id=$1,version=version+1,changed_at=now() WHERE id=ANY($2)")
        .bind(batch)
        .bind(ids)
        .execute(&mut *db)
        .await?;
    sqlx::query(
        "UPDATE share_links SET revoked_at=now() WHERE page_id=ANY($1) AND revoked_at IS NULL",
    )
    .bind(ids)
    .execute(&mut *db)
    .await?;
    sqlx::query("DELETE FROM view_tickets WHERE page_id=ANY($1)")
        .bind(ids)
        .execute(&mut *db)
        .await?;
    sqlx::query("DELETE FROM page_text WHERE page_id=ANY($1)")
        .bind(ids)
        .execute(&mut *db)
        .await?;
    sqlx::query("DELETE FROM page_text_errors WHERE page_id=ANY($1)")
        .bind(ids)
        .execute(&mut *db)
        .await?;
    sqlx::query("DELETE FROM recent_items WHERE item_id=ANY($1)")
        .bind(ids)
        .execute(db)
        .await?;
    Ok(batch)
}

async fn restore(
    db: &mut PgConnection,
    batch: Uuid,
    root: Uuid,
    parent: Option<Uuid>,
    title: &str,
    key: &str,
) -> Result<()> {
    sqlx::query("UPDATE items SET parent_id=$1,title=$2,title_key=$3 WHERE id=$4")
        .bind(parent)
        .bind(title)
        .bind(key)
        .bind(root)
        .execute(&mut *db)
        .await?;
    // Title search becomes usable on commit. Missing page_text rows are
    // picked up by the bounded backfill worker outside this project lock.
    sqlx::query(
        "UPDATE items SET trash_id=NULL,version=version+1,changed_at=now()
         WHERE trash_id=$1",
    )
    .bind(batch)
    .execute(&mut *db)
    .await?;
    sqlx::query("UPDATE trash_batches SET restored_at=now() WHERE id=$1")
        .bind(batch)
        .execute(&mut *db)
        .await?;
    Ok(())
}

pub(super) async fn empty(
    db: &mut PgConnection,
    actor: &Actor,
    input: Empty,
    preview: bool,
) -> Result<Value> {
    if preview == input.confirmation.is_some() {
        return Err(Error::bad(
            "Provide confirmation only when permanently emptying Trash.",
        ));
    }
    let enabled: bool = sqlx::query_scalar("SELECT allow_empty_trash FROM site")
        .fetch_one(&mut *db)
        .await?;
    if !enabled {
        return Err(Error::missing());
    }
    actor.require_fresh()?;
    let id = input.project_id;
    let locks = Locks::take(db, &[id]).await?;
    let project = locks.get(id)?;
    require(db, actor, id, None, Role::Owner).await?;
    if let Some(handle) = input.confirmation {
        let removed: i64 = sqlx::query_scalar("SELECT purge_trash($1,$2,$3)")
            .bind(actor.credential_id)
            .bind(id)
            .bind(digest(handle.as_bytes()))
            .fetch_one(db)
            .await
            .map_err(routine_error)?;
        return Ok(json!({"project_id":id,"removed":removed,"storage_reclaimed":false}));
    }
    let handle = secret();
    let count: i64 = sqlx::query_scalar("SELECT prepare_purge($1,$2,$3,$4)")
        .bind(actor.credential_id)
        .bind(id)
        .bind(project.tree_version)
        .bind(digest(handle.as_bytes()))
        .fetch_one(&mut *db)
        .await
        .map_err(routine_error)?;
    if count == 0 {
        return Err(Error::conflict(
            "trash_empty",
            "This project's Trash is empty.",
        ));
    }
    let batches: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id',b.id,'title',i.title,'root_id',i.id,'kind',i.kind,
              'count',(SELECT count(*) FROM items WHERE trash_id=b.id))
         FROM trash_batches b JOIN items i ON i.id=b.root_id AND i.trash_id=b.id
         WHERE b.project_id=$1 AND b.restored_at IS NULL AND NOT b.private_discard ORDER BY b.id",
    )
    .bind(id)
    .fetch_all(&mut *db)
    .await?;
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM items WHERE project_id=$1 AND trash_id IS NOT NULL ORDER BY id",
    )
    .bind(id)
    .fetch_all(&mut *db)
    .await?;
    let mut info = statistics(db, &ids, actor.user_id).await?;
    info["count"] = json!(ids.len());
    info["title"] = json!(project.name);
    info["project_id"] = json!(id);
    info["owner_id"] = json!(project.owner_id);
    info["confirmation"] = json!(handle);
    info["discarded_private_pages"] = json!(count - batches.len() as i64);
    info["batches"] = json!(batches);
    info["transfer"] = json!(false);
    info["audience_changed"] = json!(false);
    info["before"] = json!([]);
    info["after"] = json!([]);
    info.as_object_mut()
        .ok_or_else(Error::internal)?
        .remove("drafts");
    if let Some(items) = info["items"].as_array_mut() {
        items.retain(|item| item["listed"] == true);
    }
    Ok(info)
}
