use super::{
    as_role,
    confirmation::{Key, Pagination},
    containing_project, require, role,
};
use crate::{Actor, App, Error, Result, Role};
use jiff_sqlx::Timestamp;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{FromRow, PgConnection, types::Json};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Listing {
    project_id: Option<Uuid>,
    parent_id: Option<Uuid>,
    shared: Option<bool>,
    limit: Option<i64>,
    cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PageSize {
    limit: Option<i64>,
    cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Trash {
    project_id: Option<Uuid>,
    limit: Option<i64>,
    cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Access {
    item_id: Uuid,
    user_id: Option<Uuid>,
}

#[derive(FromRow)]
struct ProjectRow {
    id: Uuid,
    name: String,
    shared: bool,
    owner_id: Uuid,
    tree_version: i64,
    access_version: i64,
    rank: i32,
}

impl ProjectRow {
    fn view(&self, actor: &Actor) -> Value {
        let role = as_role(self.rank);
        let mut actions = actions(actor, role, Role::None, "project");
        if role == Role::Owner && actor.session && self.shared {
            actions.push("manage_members");
        }
        json!({
            "id":self.id, "name":self.name, "owner_id":self.owner_id,
            "kind":if self.shared {"shared"} else {"personal"},
            "role":role,"access_version":self.access_version,"tree_version":self.tree_version,
            "allowed_actions":actions,
        })
    }
}

fn actions(actor: &Actor, role: Role, parent: Role, kind: &str) -> Vec<&'static str> {
    let mut actions = Vec::new();
    if kind == "page" {
        actions.push("view");
        if role >= Role::Editor {
            if actor.has("source") {
                actions.push("history");
            }
            if actor.has("submit") {
                actions.push("submit");
            }
        }
        if actor.session && role >= Role::Editor {
            actions.push("activate");
        }
        if actor.session && role == Role::Owner {
            actions.push("withdraw");
        }
    } else {
        actions.push("browse");
        if role >= Role::Editor && actor.has("submit") {
            actions.push("create_page");
        }
        if role >= Role::Editor && actor.has("organize") {
            actions.push("create_folder");
        }
    }
    if actor.session && kind != "project" {
        if role >= Role::Editor && parent >= Role::Editor {
            actions.extend(["rename", "move"]);
        }
        if role == Role::Owner {
            actions.extend(["trash", "share"]);
        }
    }
    actions
}

fn project_scope(actor: &Actor) -> Option<&[Uuid]> {
    (!actor.session).then_some(actor.projects.as_slice())
}

pub(super) async fn projects(
    app: &App,
    db: &mut PgConnection,
    actor: &Actor,
    params: PageSize,
) -> Result<Value> {
    let paging = Pagination::new(
        app,
        actor,
        "projects",
        Value::Null,
        params.limit,
        params.cursor.as_deref(),
    )?;
    let start = paging.start.as_ref();
    let mut projects = sqlx::query_as::<_, ProjectRow>(
        "WITH granted AS MATERIALIZED (
            SELECT p.*,item_role($1,p.id,NULL) AS rank FROM projects p
            WHERE p.suspended_at IS NULL AND ($2::uuid[] IS NULL OR p.id=ANY($2))
        )
        SELECT * FROM granted WHERE rank>0 AND
          ($3::uuid IS NULL OR (shared::int,name,id)>($4::int,$5::text,$3))
        ORDER BY shared,name,id LIMIT $6",
    )
    .bind(actor.user_id)
    .bind(project_scope(actor))
    .bind(start.map(|k| k.id))
    .bind(start.map(|k| k.tier))
    .bind(start.map(|k| &k.title_key))
    .bind(paging.limit + 1)
    .fetch_all(db)
    .await?;
    let next = paging.finish(&mut projects, |p| Key {
        tier: i32::from(p.shared),
        title_key: p.name.clone(),
        id: p.id,
        ..Key::default()
    })?;
    let items = projects.iter().map(|p| p.view(actor)).collect::<Vec<_>>();
    Ok(json!({"items":items,"next_cursor":next}))
}

#[derive(Deserialize)]
struct ChildItem {
    id: Uuid,
    kind: String,
    title: String,
    title_key: String,
    version: i64,
    changed_at: Timestamp,
    active_version: Option<i64>,
    rank: i32,
}

#[derive(FromRow)]
struct ChildrenPage {
    project_id: Uuid,
    project_name: String,
    project_shared: bool,
    project_owner_id: Uuid,
    project_tree_version: i64,
    project_access_version: i64,
    project_rank: i32,
    folder_id: Option<Uuid>,
    folder_title: Option<String>,
    folder_version: Option<i64>,
    folder_changed_at: Option<Timestamp>,
    folder_parent_id: Option<Uuid>,
    container_rank: i32,
    folder_parent_rank: Option<i32>,
    folder_path: Option<Value>,
    children: Json<Vec<ChildItem>>,
}

#[derive(FromRow)]
struct ItemRow {
    #[sqlx(flatten)]
    key: Key,
    rank: i32,
    parent_rank: i32,
    title: String,
    kind: String,
    version: i64,
    changed_at: Timestamp,
    project_id: Option<Uuid>,
    parent_id: Option<Uuid>,
    active_version: Option<i64>,
    activation_no: Option<i64>,
    withdrawn: bool,
    path: Value,
    excerpt: Option<String>,
}

impl ItemRow {
    fn view(&self, actor: &Actor, searching: bool) -> Value {
        let role = as_role(self.rank);
        let mut allowed = actions(actor, role, as_role(self.parent_rank), &self.kind);
        if self.withdrawn {
            // The Owner can still withdraw other, unaffected packages in History.
            allowed.retain(|action| !matches!(*action, "view" | "share"));
        }
        let mut item = json!({
            "id":self.key.id,"title":self.title,"kind":self.kind,"version":self.version,
            "project_id":self.project_id,"parent_id":self.parent_id,"changed_at":self.changed_at,
            "active_version":self.active_version,"path":self.path,"role":role,"allowed_actions":allowed,
        });
        if self.withdrawn {
            item["live_withdrawn"] = json!(true);
        }
        if searching {
            let reason = match self.key.tier {
                1 => "exact",
                2 => "prefix",
                3 => "words",
                4 => "substring",
                5 => "similar",
                _ => "body",
            };
            item["match_reason"] = json!(reason);
            item["excerpt"] = json!(self.excerpt);
        }
        item
    }
}

pub(super) enum Source<'a> {
    One(Uuid),
    BrowserPage(Uuid),
    Shared,
    Recent,
    Search(super::search::Terms<'a>),
}

impl Source<'_> {
    fn sql(&self) -> &'static str {
        match self {
            Self::One(_) | Self::BrowserPage(_) => {
                "SELECT id,0,NULL::timestamptz FROM items WHERE id=$11"
            }
            Self::Recent => "SELECT item_id,0,opened_at FROM recent_items WHERE user_id=$1",
            Self::Shared => {
                "SELECT i.id, CASE WHEN i.kind='folder' THEN 0 ELSE 1 END, NULL::timestamptz
                FROM direct d JOIN items i ON i.id=d.item_id JOIN roots r ON r.id=i.project_id
                WHERE r.rank=0 AND item_role($1,i.project_id,i.parent_id)=0"
            }
            Self::Search(_) => include_str!("search.sql"),
        }
    }
}

async fn rows(
    db: &mut PgConnection,
    actor: &Actor,
    source: Source<'_>,
    limit: i64,
    start: Option<&Key>,
) -> Result<Vec<ItemRow>> {
    let mut sql = include_str!("items.sql").replace("/* source */", source.sql());
    // An editor can open metadata at a known address to recover an older
    // version. No listing, search or agent request takes this route.
    if actor.session && matches!(source, Source::BrowserPage(_)) {
        sql = sql.replace("/* browser history */ false", "true");
    }
    let (term, folder) = match &source {
        Source::Search(s) => (s.term, s.folder),
        _ => ("", None),
    };
    let query = sqlx::query_as::<_, ItemRow>(sqlx::AssertSqlSafe(sql))
        .bind(actor.user_id)
        .bind(project_scope(actor))
        .bind(term)
        .bind(folder)
        .bind(limit)
        .bind(start.map(|k| k.tier))
        .bind(start.map(|k| k.score))
        .bind(start.map(|k| &k.title_key))
        .bind(start.map(|k| k.id))
        .bind(start.and_then(|k| k.at));
    let query = match source {
        Source::One(id) | Source::BrowserPage(id) => query.bind(id),
        Source::Shared | Source::Recent => query,
        Source::Search(s) => query
            .bind(s.project)
            .bind(s.prefix)
            .bind(s.words)
            .bind(s.substring)
            .bind(s.fuzzy)
            .bind(s.body)
            .bind(s.kind),
    };
    Ok(query.fetch_all(db).await?)
}

pub(super) async fn listing(
    db: &mut PgConnection,
    actor: &Actor,
    source: Source<'_>,
    paging: Pagination,
) -> Result<Value> {
    let searching = matches!(source, Source::Search(_));
    let mut rows = rows(db, actor, source, paging.limit + 1, paging.start.as_ref()).await?;
    let next = paging.finish(&mut rows, |r| r.key.clone())?;
    let items = rows
        .iter()
        .map(|row| row.view(actor, searching))
        .collect::<Vec<_>>();
    Ok(json!({"items":items,"next_cursor":next}))
}

pub(super) async fn item(
    db: &mut PgConnection,
    actor: &Actor,
    id: Uuid,
    kind: Option<&str>,
) -> Result<Value> {
    let source = if kind == Some("page") && actor.session {
        Source::BrowserPage(id)
    } else {
        Source::One(id)
    };
    rows(db, actor, source, 1, None)
        .await?
        .pop()
        .filter(|r| kind.is_none_or(|k| k == r.kind))
        .map(|r| {
            let mut item = r.view(actor, false);
            if kind == Some("page") {
                item["activation_no"] = json!(r.activation_no);
            }
            item
        })
        .ok_or_else(Error::missing)
}

/// Called only after an authorized browser read. Link and agent traffic does
/// not become part of another person's reading history.
pub async fn recent(db: &mut PgConnection, user: Uuid, id: Uuid) -> Result<()> {
    // Two tabs may open the same item under overlapping repeatable-read
    // snapshots. If another tab recorded the visit first, keep the newer row
    // and the original authorization snapshot for this read.
    sqlx::query("SAVEPOINT record_visit")
        .execute(&mut *db)
        .await?;
    let visit = sqlx::query(
        "INSERT INTO recent_items (user_id,item_id,opened_at) VALUES ($1,$2,statement_timestamp())
        ON CONFLICT (user_id,item_id) DO UPDATE SET opened_at=excluded.opened_at",
    )
    .bind(user)
    .bind(id)
    .execute(&mut *db)
    .await;
    match visit {
        Err(sqlx::Error::Database(e)) if e.code().as_deref() == Some("40001") => {
            sqlx::query("ROLLBACK TO SAVEPOINT record_visit")
                .execute(&mut *db)
                .await?;
        }
        Err(e) => return Err(e.into()),
        Ok(_) => (),
    }
    sqlx::query("RELEASE SAVEPOINT record_visit")
        .execute(db)
        .await?;
    Ok(())
}

pub(super) async fn page(db: &mut PgConnection, actor: &Actor, id: Uuid) -> Result<Value> {
    let view = item(db, actor, id, Some("page")).await?;
    if actor.session && view["live_withdrawn"] != true {
        recent(db, actor.user_id, id).await?;
    }
    Ok(view)
}

pub(super) async fn children(
    app: &App,
    db: &mut PgConnection,
    actor: &Actor,
    params: Listing,
) -> Result<Value> {
    let paging = Pagination::new(
        app,
        actor,
        "children",
        json!([params.shared, params.project_id, params.parent_id]),
        params.limit,
        params.cursor.as_deref(),
    )?;
    if params.shared.unwrap_or_default() {
        actor.require_multi()?;
        if params.parent_id.is_some() || params.project_id.is_some() {
            return Err(Error::bad("Choose either a project or shared items."));
        }
        let mut response = listing(db, actor, Source::Shared, paging).await?;
        response["path"] = Value::Array(Vec::new());
        response["project"] = Value::Null;
        response["folder"] = Value::Null;
        return Ok(response);
    }
    if params.parent_id.is_none() && params.project_id.is_none() {
        return Err(Error::bad("Choose a project or parent folder."));
    }
    if let Some(project_id) = params.project_id
        && !actor.allows(project_id)
    {
        return Err(Error::missing());
    }
    let parent_pred = if params.parent_id.is_some() {
        "i.parent_id = $4"
    } else {
        "i.parent_id IS NULL"
    };
    let cursor_pred = if paging.start.is_some() {
        "AND (i.kind, i.title_key, i.id) > ($6::text::item_kind, $7::text, $8::uuid)"
    } else {
        ""
    };
    let sql = include_str!("children.sql")
        .replace("/* parent predicate */", parent_pred)
        .replace("/* cursor predicate */", cursor_pred);
    let mut query = sqlx::query_as::<_, ChildrenPage>(sqlx::AssertSqlSafe(sql))
        .bind(actor.user_id)
        .bind(project_scope(actor))
        .bind(params.project_id)
        .bind(params.parent_id)
        .bind(paging.limit + 1);
    if let Some(start) = paging.start.as_ref() {
        let kind = if start.tier == 0 { "folder" } else { "page" };
        query = query.bind(kind).bind(&start.title_key).bind(start.id);
    }
    let page = query
        .fetch_optional(&mut *db)
        .await?
        .ok_or_else(Error::missing)?;
    if let Some(parent) = params.parent_id
        && actor.session
        && paging.start.is_none()
    {
        recent(db, actor.user_id, parent).await?;
    }
    let root = (page.project_rank > 0).then(|| {
        ProjectRow {
            id: page.project_id,
            name: page.project_name.clone(),
            shared: page.project_shared,
            owner_id: page.project_owner_id,
            tree_version: page.project_tree_version,
            access_version: page.project_access_version,
            rank: page.project_rank,
        }
        .view(actor)
    });
    let visible_project = (page.project_rank > 0).then_some(page.project_id);
    let mut path = Vec::new();
    let current = if let Some(folder_id) = page.folder_id {
        let title = page.folder_title.ok_or_else(Error::internal)?;
        let version = page.folder_version.ok_or_else(Error::internal)?;
        let changed_at = page.folder_changed_at.ok_or_else(Error::internal)?;
        let parent_rank = page.folder_parent_rank.ok_or_else(Error::internal)?;
        let folder_path = page.folder_path.unwrap_or_else(|| Value::Array(Vec::new()));
        path = folder_path.as_array().cloned().unwrap_or_default();
        path.push(json!({"id":folder_id,"kind":"folder","title":title}));
        let role = as_role(page.container_rank);
        let allowed = actions(actor, role, as_role(parent_rank), "folder");
        Some(json!({
            "id":folder_id,"title":title,"kind":"folder","version":version,
            "project_id":visible_project,
            "parent_id":(parent_rank > 0).then_some(page.folder_parent_id).flatten(),
            "changed_at":changed_at,"active_version":Value::Null,"path":folder_path,
            "role":role,"allowed_actions":allowed,
        }))
    } else {
        path.push(json!({"id":page.project_id,"kind":"project","title":page.project_name}));
        None
    };
    let mut rows = page.children.0;
    let next = paging.finish(&mut rows, |r| Key {
        tier: i32::from(r.kind != "folder"),
        title_key: r.title_key.clone(),
        id: r.id,
        ..Key::default()
    })?;
    let child_path = Value::Array(path.clone());
    let container_role = as_role(page.container_rank);
    let items = rows
        .iter()
        .map(|row| {
            let role = as_role(row.rank);
            let allowed = actions(actor, role, container_role, &row.kind);
            json!({
                "id":row.id,"title":row.title,"kind":row.kind,"version":row.version,
                "project_id":visible_project,"parent_id":params.parent_id,
                "changed_at":row.changed_at,"active_version":row.active_version,"path":child_path,
                "role":role,"allowed_actions":allowed,
            })
        })
        .collect::<Vec<_>>();
    Ok(json!({
        "items":items,
        "next_cursor":next,
        "path":Value::Array(path),
        "project":root,
        "folder":current,
    }))
}

pub(super) async fn recents(
    app: &App,
    db: &mut PgConnection,
    actor: &Actor,
    params: PageSize,
) -> Result<Value> {
    let paging = Pagination::new(
        app,
        actor,
        "recent",
        Value::Null,
        params.limit,
        params.cursor.as_deref(),
    )?;
    listing(db, actor, Source::Recent, paging).await
}

pub(super) async fn trash(
    app: &App,
    db: &mut PgConnection,
    actor: &Actor,
    params: Trash,
) -> Result<Value> {
    if let Some(project) = params.project_id {
        require(db, actor, project, None, Role::Owner).await?;
    }
    let paging = Pagination::new(
        app,
        actor,
        "trash",
        json!(params.project_id),
        params.limit,
        params.cursor.as_deref(),
    )?;
    let start = paging.start.as_ref();
    #[derive(FromRow)]
    struct Batch {
        id: Uuid,
        at: Timestamp,
        view: Value,
    }
    // Private discards participate in the same purge, but only their total
    // is visible. Keep them out of item metadata and pagination cursors.
    let scope = "FROM trash_batches b JOIN items r ON r.id=b.root_id AND r.trash_id=b.id
         JOIN projects p ON p.id=b.project_id
         JOIN project_owners o ON o.project_id=b.project_id AND o.user_id=$1
         CROSS JOIN site cfg
         WHERE b.restored_at IS NULL AND p.suspended_at IS NULL AND (cfg.multi_user OR NOT p.shared)
          AND ($2::uuid IS NULL OR b.project_id=$2)
          AND EXISTS (SELECT FROM effective_principals($1) WHERE id=$1)";
    let discarded: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT count(*) {scope} AND b.private_discard"
    )))
    .bind(actor.user_id)
    .bind(params.project_id)
    .fetch_one(&mut *db)
    .await?;
    let mut result=sqlx::query_as::<_,Batch>(sqlx::AssertSqlSafe(format!(
        "SELECT b.id,b.trashed_at AS at,jsonb_build_object(
            'batch_id',b.id,'id',r.id,'kind',r.kind,'title',r.title,'project_id',b.project_id,
            'parent_id',r.parent_id,'trashed_at',b.trashed_at,'count',(SELECT count(*) FROM items WHERE trash_id=b.id)
         ) AS view
         {scope} AND NOT b.private_discard
          AND ($3::uuid IS NULL OR (b.trashed_at,b.id)<($4::timestamptz,$3))
         ORDER BY b.trashed_at DESC,b.id DESC LIMIT $5"
    )))
    .bind(actor.user_id).bind(params.project_id)
    .bind(start.map(|k| k.id)).bind(start.and_then(|k| k.at)).bind(paging.limit+1)
    .fetch_all(db).await?;
    let next = paging.finish(&mut result, |batch| Key {
        id: batch.id,
        at: Some(batch.at),
        ..Key::default()
    })?;
    let items = result.into_iter().map(|b| b.view).collect::<Vec<_>>();
    Ok(json!({"items":items,"next_cursor":next,"discarded_private_pages":discarded}))
}

pub(super) async fn access(db: &mut PgConnection, actor: &Actor, params: Access) -> Result<Value> {
    let id = params.item_id;
    let project = containing_project(db, id).await?;
    let own_role = role(db, actor, project, Some(id)).await?;
    let item = item(db, actor, id, None).await?;
    let user = params.user_id.unwrap_or(actor.user_id);
    if user != actor.user_id && own_role != Role::Owner {
        return Err(Error::forbidden());
    }
    let rank: i32 = sqlx::query_scalar("SELECT item_role($1,$2,$3)")
        .bind(user)
        .bind(project)
        .bind(id)
        .fetch_one(&mut *db)
        .await?;
    let sources: Vec<Value> = if rank == 0 {
        Vec::new()
    } else {
        sqlx::query_scalar(
            "WITH RECURSIVE subjects AS MATERIALIZED (SELECT id FROM effective_principals($1)),
            ancestors AS (
                SELECT id,title,parent_id FROM items WHERE id=$3
                UNION SELECT p.id,p.title,p.parent_id FROM ancestors a JOIN items p ON p.id=a.parent_id
            ), sources AS (
                SELECT user_id AS who,'owner' AS role,'ownership' AS via FROM project_owners
                   WHERE project_id=$2 AND user_id=$1
                UNION ALL SELECT principal_id,role::text,'project' FROM project_members WHERE project_id=$2 AND role<>'owner'
                UNION ALL SELECT principal_id,role::text,CASE WHEN item_id=$3 THEN 'item' ELSE 'folder · '||a.title END
                    FROM item_grants g JOIN ancestors a ON a.id=g.item_id
            )
            SELECT jsonb_build_object('kind',p.kind,'display_name',p.display_name,
                'role',s.role,'via',s.via)
            FROM sources s JOIN subjects e ON e.id=s.who JOIN principals p ON p.id=e.id
            ORDER BY s.via,p.display_name,p.id",
        ).bind(user).bind(project).bind(id).fetch_all(db).await?
    };
    Ok(json!({"item_id":id,"role":as_role(rank),"sources":sources,
              "allowed_actions":if user==actor.user_id {item["allowed_actions"].clone()} else {json!([])}}))
}
