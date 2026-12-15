//! Package preparation, immutable submissions and publication. The shared
//! executor owns authentication, receipts, audit and transaction boundaries.
mod decisions;
mod index;
mod package;
mod preparation;
mod read;
mod submit;
mod uploads;

use crate::{Actor, App, Error, Result, Role, library, parse};
pub use index::{backfill, rebuild, remove_text};
pub use package::{
    CHUNK_SIZE, FILE_COUNT, FILE_LIMIT, INLINE_LIMIT, PACKAGE_LIMIT, media_type, validate_path,
};
pub use preparation::{Prepared, prepare};
use serde_json::Value;
use sqlx::PgConnection;
pub(crate) use submit::RETAINED_LIMIT;
pub use submit::ensure_capacity;
pub use uploads::upload_stream;
pub(crate) use uploads::{MAX_HANDLES, MAX_OUTSTANDING};
use uuid::Uuid;

pub async fn run(
    app: &App,
    db: &mut PgConnection,
    actor: &Actor,
    op: &str,
    input: &Value,
    prepared: Option<Prepared>,
) -> Result<Value> {
    if actor.discovery {
        return Err(Error::forbidden());
    }
    match op {
        "start_upload" | "get_upload" | "put_upload_chunk" | "seal_upload" => {
            uploads::handle(db, actor, op, input, prepared).await
        }
        "create_page" | "update_page" | "restore_revision" | "editor_save" => {
            submit::handle(app, db, actor, op, input, prepared).await
        }
        "get_submission" | "drafts" | "review" | "editor_get" | "list_revisions"
        | "read_page_files" | "submission_files" | "editor_files" => {
            read::handle(app, db, actor, op, input, prepared).await
        }
        "publish" | "reject" | "withdraw_preview" | "withdraw" | "editor_discard"
        | "editor_submit" => decisions::handle(app, db, actor, op, input, prepared).await,
        _ => Err(Error::missing()),
    }
}

fn require_scope(actor: &Actor, scope: &str) -> Result<()> {
    actor.has(scope).then_some(()).ok_or_else(Error::forbidden)
}

async fn required_role(
    db: &mut PgConnection,
    actor: &Actor,
    project: Uuid,
    item: Option<Uuid>,
    minimum: Role,
) -> Result<Role> {
    match library::role(db, actor, project, item).await? {
        Role::None => Err(Error::missing()),
        role if role < minimum => Err(Error::forbidden()),
        role => Ok(role),
    }
}

async fn lock_project(db: &mut PgConnection, project: Uuid, exclusive: bool) -> Result<()> {
    let query = if exclusive {
        "SELECT id FROM projects WHERE id=$1 AND suspended_at IS NULL FOR UPDATE"
    } else {
        "SELECT id FROM projects WHERE id=$1 AND suspended_at IS NULL FOR SHARE"
    };
    sqlx::query(query).bind(project).fetch_one(db).await?;
    Ok(())
}

async fn project_for(db: &mut PgConnection, item: Uuid, kind: &str) -> Result<Uuid> {
    Ok(sqlx::query_scalar(
        "SELECT project_id FROM items WHERE id=$1 AND kind::text=$2 AND trash_id IS NULL",
    )
    .bind(item)
    .bind(kind)
    .fetch_one(db)
    .await?)
}

async fn destination(
    db: &mut PgConnection,
    actor: &Actor,
    project: Option<Uuid>,
    parent: Option<Uuid>,
    target: Option<Uuid>,
    exclusive: bool,
) -> Result<Uuid> {
    let id = match (parent, target) {
        (Some(_), Some(_)) => {
            return Err(Error::bad(
                "Select a destination folder or a specific page.",
            ));
        }
        (Some(item), None) => project_for(db, item, "folder").await?,
        (None, Some(item)) => project_for(db, item, "page").await?,
        (None, None) => project.ok_or_else(|| Error::bad("Select a project or a destination."))?,
    };
    if project.is_some_and(|project| project != id) || !actor.allows(id) {
        return Err(Error::missing());
    }
    lock_project(db, id, exclusive).await?;
    let role = required_role(db, actor, id, parent.or(target), Role::Contributor).await?;
    if let Some(target) = target {
        check_proposal_visibility(db, actor, target, role).await?;
    }
    Ok(id)
}

/// A known UUID alone cannot expose someone else's private editor work.
async fn check_proposal_visibility(
    db: &mut PgConnection,
    actor: &Actor,
    page: Uuid,
    role: Role,
) -> Result<()> {
    let visible: bool = sqlx::query_scalar(
        "SELECT h.listed OR EXISTS (
         SELECT 1 FROM submissions s JOIN credentials c ON s.submitted_by=c.id
         WHERE s.page_id=h.page_id
          AND NOT (s.state='superseded' AND s.review_reason='editor' AND s.review_requested_at IS NULL)
          AND ((s.state<>'working' AND (c.user_id=$2 OR $3))
            OR ($4 AND c.user_id=$2))) FROM page_heads h WHERE h.page_id=$1",
    )
    .bind(page)
    .bind(actor.user_id)
    .bind(role >= Role::Manager)
    .bind(actor.session)
    .fetch_one(db)
    .await?;
    visible.then_some(()).ok_or_else(Error::missing)
}

async fn lock_page(db: &mut PgConnection, project: Uuid, page: Uuid) -> Result<Option<i64>> {
    sqlx::query(
        "SELECT id FROM items WHERE project_id=$1 AND id=$2 AND trash_id IS NULL FOR UPDATE",
    )
    .bind(project)
    .bind(page)
    .fetch_one(&mut *db)
    .await?;
    Ok(
        sqlx::query_scalar("SELECT live_no FROM page_heads WHERE page_id=$1 FOR UPDATE")
            .bind(page)
            .fetch_one(db)
            .await?,
    )
}

fn stale() -> Error {
    Error::conflict(
        "review_stale",
        "The proposal, published revision or audience changed. Review it again.",
    )
}
fn withdrawn() -> Error {
    Error::conflict(
        "package_withdrawn",
        "This package was withdrawn. Choose a different package.",
    )
}
fn check_base(current: Option<i64>, expected: Option<i64>) -> Result<()> {
    if current != expected {
        let current = current.map_or_else(|| "none".to_string(), |v| v.to_string());
        return Err(Error::conflict(
            "revision_conflict",
            format!("The live revision is {current}. Reload and reapply the change."),
        ));
    }
    Ok(())
}

/// Reproduce the server's sealed digest before handing a staged upload to an agent.
pub fn manifest_hash(input: &Value) -> Result<String> {
    Ok(hex::encode(package::Manifest::checked(parse(input)?)?.hash))
}
