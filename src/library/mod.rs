//! Library reads and mutations. The operation layer owns authentication, transactions,
//! the site and actor locks, audit and replay. All SQL below shares that transaction.

pub(crate) mod confirmation;
mod navigation;
mod organize;
mod search;

use crate::{Actor, App, Error, Result, Role, parse};
use serde::Deserialize;
use serde_json::Value;
use sqlx::PgConnection;
use uuid::Uuid;

/// The strongest currently applicable role, including item grants. An unlisted
/// page can have a role. Draft routes must additionally check draft visibility.
pub async fn role(
    db: &mut PgConnection,
    actor: &Actor,
    project_id: Uuid,
    item_id: Option<Uuid>,
) -> Result<Role> {
    if actor.discovery || !actor.allows(project_id) {
        return Ok(Role::None);
    }
    let rank: i32 = sqlx::query_scalar("SELECT item_role($1,$2,$3)")
        .bind(actor.user_id)
        .bind(project_id)
        .bind(item_id)
        .fetch_one(db)
        .await?;
    Ok(as_role(rank))
}

fn as_role(rank: i32) -> Role {
    match rank {
        1 => Role::Viewer,
        2 => Role::Contributor,
        3 => Role::Manager,
        4 => Role::Owner,
        _ => Role::None,
    }
}

/// Eligible for management from Closed drafts. This never grants access by
/// itself. The caller must establish the project owner and hold the project
/// lock for any mutation. Include already trashed items for restoration.
pub async fn rejected_only(db: &mut PgConnection, page: Uuid) -> Result<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT FROM page_heads h JOIN submissions s ON s.page_id=h.page_id
            WHERE h.page_id=$1 AND h.live_no IS NULL AND s.state='rejected')
         AND NOT EXISTS (SELECT FROM submissions WHERE page_id=$1 AND state IN ('pending','working'))",
    )
    .bind(page)
    .fetch_one(db)
    .await?)
}

async fn require(
    db: &mut PgConnection,
    actor: &Actor,
    project_id: Uuid,
    item_id: Option<Uuid>,
    minimum: Role,
) -> Result<Role> {
    match role(db, actor, project_id, item_id).await? {
        Role::None => Err(Error::missing()),
        actual if actual < minimum => Err(Error::forbidden()),
        actual => Ok(actual),
    }
}

async fn containing_project(db: &mut PgConnection, item: Uuid) -> Result<Uuid> {
    sqlx::query_scalar("SELECT project_id FROM items WHERE id=$1")
        .bind(item)
        .fetch_optional(db)
        .await?
        .ok_or_else(Error::missing)
}

async fn destination(
    db: &mut PgConnection,
    actor: &Actor,
    project_id: Option<Uuid>,
    parent_id: Option<Uuid>,
    minimum: Role,
) -> Result<Uuid> {
    let project = if let Some(parent) = parent_id {
        let containing: Uuid = sqlx::query_scalar(
            "SELECT project_id FROM items WHERE id=$1 AND kind='folder' AND trash_id IS NULL",
        )
        .bind(parent)
        .fetch_optional(&mut *db)
        .await?
        .ok_or_else(Error::missing)?;
        if project_id.is_some_and(|id| id != containing) {
            return Err(Error::missing());
        }
        containing
    } else {
        project_id.ok_or_else(|| Error::bad("Choose a project or parent folder."))?
    };
    require(db, actor, project, parent_id, minimum).await?;
    Ok(project)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Page {
    page_id: Uuid,
}

pub use crate::publishing::rebuild;

pub async fn run(
    app: &App,
    db: &mut PgConnection,
    actor: &Actor,
    op: &str,
    input: &Value,
) -> Result<Value> {
    if actor.discovery {
        return Err(Error::forbidden());
    }
    match op {
        "list_projects" | "list_items" | "search_pages" | "get_page" => {
            if !actor.has("browse") {
                return Err(Error::forbidden());
            }
        }
        "create_folder" => {
            if !actor.has("organize") {
                return Err(Error::forbidden());
            }
        }
        _ => actor.require_session()?,
    }
    match op {
        "list_projects" => navigation::projects(app, db, actor, parse(input)?).await,
        "list_items" => navigation::children(app, db, actor, parse(input)?).await,
        "get_page" => navigation::page(db, actor, parse::<Page>(input)?.page_id).await,
        "item_access" => navigation::access(db, actor, parse(input)?).await,
        "recent" => navigation::recents(app, db, actor, parse(input)?).await,
        "trash_list" => navigation::trash(app, db, actor, parse(input)?).await,
        "search_pages" => search::search(app, db, actor, parse(input)?).await,
        "create_folder" => organize::create(db, actor, parse(input)?).await,
        "rename_item" => organize::rename(db, actor, parse(input)?).await,
        "move_preview" | "move" | "trash_preview" | "trash" | "restore_preview"
        | "restore_trash" => organize::change(app, db, actor, op, input).await,
        "empty_preview" | "empty_trash" => {
            organize::empty(db, actor, parse(input)?, op == "empty_preview").await
        }
        _ => Err(Error::missing()),
    }
}
