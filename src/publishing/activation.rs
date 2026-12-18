use super::{
    preparation::{Source, with_receipt},
    read::Draft,
    *,
};
use crate::{contracts::input::Activate, library::confirmation};
use serde::Deserialize;
use serde_json::json;
use sqlx::Row;

/// Only owners see individual grant sources. Editors can see how many grants
/// and live links will follow the next activation.
async fn audience(db: &mut PgConnection, draft: &Draft) -> Result<Value> {
    Ok(sqlx::query_scalar("WITH RECURSIVE path AS (
            SELECT id,parent_id FROM items WHERE id=$1
            UNION SELECT i.id,i.parent_id FROM items i JOIN path ON path.parent_id=i.id
        ), grants AS (
            SELECT owner_id AS principal_id,'owner'::grant_role AS role FROM projects WHERE id=$2 AND shared
            UNION SELECT principal_id,role FROM project_members WHERE project_id=$2
            UNION SELECT principal_id,role FROM item_grants g JOIN path ON g.item_id=path.id
        ), links AS (
            SELECT id FROM share_links WHERE page_id=$1 AND snapshot_no IS NULL
              AND revoked_at IS NULL AND (expires_at IS NULL OR expires_at>statement_timestamp())
        )
        SELECT jsonb_build_object('shared',shared OR EXISTS(SELECT FROM grants) OR EXISTS(SELECT FROM links),
          'live_links',(SELECT count(*) FROM links),'grant_count',(SELECT count(*) FROM grants),
          'grants',ARRAY(SELECT jsonb_build_object('name',p.display_name,'role',g.role)
            FROM grants g JOIN principals p ON p.id=g.principal_id WHERE $3 ORDER BY p.id,g.role))
        FROM projects WHERE id=$2").bind(draft.page_id).bind(draft.project_id).bind(draft.is_owner)
        .fetch_one(db).await?)
}

async fn comparison(db: &mut PgConnection, draft: &Draft) -> Result<Vec<Value>> {
    if draft.withdrawn {
        return Ok(Vec::new());
    }
    let old = if let Some(version_no) = draft.active_version {
        let (package, blocked) = read::publication(db, draft.page_id, version_no).await?;
        (!blocked).then_some(package)
    } else {
        None
    };
    let rows = sqlx::query(
        "WITH before AS (SELECT * FROM package_files WHERE package_id=$1),
              after AS (SELECT * FROM package_files WHERE package_id=$2)
            SELECT path,coalesce(a.media_type,b.media_type) AS mime,
               octet_length(bb.bytes) AS old_size,octet_length(ab.bytes) AS new_size,
               encode(b.digest,'hex') AS old_hash,encode(a.digest,'hex') AS new_hash,
               CASE WHEN a.digest IS DISTINCT FROM b.digest
                    THEN substring(bb.bytes FROM 1 FOR 8192) END AS old_sample,
               CASE WHEN a.digest IS DISTINCT FROM b.digest
                    THEN substring(ab.bytes FROM 1 FOR 8192) END AS new_sample
              FROM before b FULL JOIN after a USING(path)
              LEFT JOIN blobs bb ON bb.digest=b.digest LEFT JOIN blobs ab ON ab.digest=a.digest
              ORDER BY path COLLATE \"C\"",
    )
    .bind(old)
    .bind(draft.package_id)
    .fetch_all(db)
    .await?;
    let mut budget = 128 * 1024;
    let mut files = Vec::with_capacity(rows.len());
    for row in rows {
        let mime: String = row.try_get("mime")?;
        let old: Option<String> = row.try_get("old_hash")?;
        let new: Option<String> = row.try_get("new_hash")?;
        let previous: Option<i32> = row.try_get("old_size")?;
        let size: Option<i32> = row.try_get("new_size")?;
        let change = match (&old, &new) {
            (None, _) => "added",
            (_, None) => "removed",
            (a, b) if a == b => "unchanged",
            _ => "changed",
        };
        let mut file = json!({"path":row.try_get::<String,_>("path")?,"media_type":mime,"change":change,
            "size":size.or(previous),"sha256":new.or(old.clone()),"old_size":previous,"old_sha256":old});
        if package::is_text(&mime) && change != "unchanged" {
            for (sample, key, len) in [
                ("old_sample", "old_text", previous),
                ("new_sample", "new_text", size),
            ] {
                if let Some(bytes) = row.try_get::<Option<&[u8]>, _>(sample)? {
                    let mut n = budget.min(bytes.len());
                    // The byte budget can split a UTF-8 scalar. Never invent
                    // a replacement character in a source comparison.
                    if let Err(error) = std::str::from_utf8(&bytes[..n]) {
                        n = error.valid_up_to();
                    }
                    if n > 0 || bytes.is_empty() {
                        file[key] =
                            json!(std::str::from_utf8(&bytes[..n]).map_err(|_| Error::internal())?);
                    }
                    if n < len.unwrap_or(0) as usize {
                        file["truncated"] = json!(true);
                    }
                    budget -= n;
                }
            }
        }
        files.push(file);
    }
    Ok(files)
}

pub(super) async fn detail(
    db: &mut PgConnection,
    _actor: &Actor,
    draft: &Draft,
    value: &mut Value,
    prepared: Option<Prepared>,
) -> Result<()> {
    value["audience"] = audience(db, draft).await?;
    value["author_warning"] = if draft.blocked && draft.status == "saved" {
        json!("The author or credential has been blocked. This version cannot be activated.")
    } else if !draft.author_authorized {
        json!("The author no longer has edit access.")
    } else {
        Value::Null
    };
    if draft.withdrawn || draft.status == "discarded" {
        value["files"] = json!([]);
        value["warnings"] = json!([]);
    } else {
        let checked = prepared.ok_or_else(stale)?;
        if checked.source != Source::Stored(draft.package_id) {
            return Err(stale());
        }
        value["files"] = json!(comparison(db, draft).await?);
        value["warnings"] = json!(checked.warnings);
    }
    Ok(())
}

async fn lock_draft(
    db: &mut PgConnection,
    actor: &Actor,
    id: Uuid,
    changes_tree: bool,
) -> Result<Draft> {
    let (project, page, first): (Uuid, Uuid, bool) = sqlx::query_as(
        "SELECT i.project_id,i.id,h.active_version IS NULL FROM submissions s JOIN page_heads h ON h.page_id=s.page_id
           JOIN items i ON s.page_id=i.id WHERE s.id=$1",
    )
    .bind(id)
    .fetch_one(&mut *db)
    .await?;
    if !actor.allows(project) {
        return Err(Error::missing());
    }
    lock_project(db, project, changes_tree && first).await?;
    lock_page(db, project, page).await?;
    sqlx::query("SELECT id FROM submissions WHERE id=$1 FOR UPDATE")
        .bind(id)
        .fetch_one(&mut *db)
        .await?;
    read::draft(db, actor, id).await
}

async fn invalidate(db: &mut PgConnection, id: Uuid) -> Result<()> {
    sqlx::query("DELETE FROM view_tickets WHERE draft_id=$1")
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

fn conflict() -> Error {
    Error::conflict(
        "activation_conflict",
        "The active version changed or the target is already active. Refresh before activating.",
    )
}

fn denied() -> Error {
    Error::new(
        403,
        "activation_denied",
        "This connection cannot activate that version. Ask a person with edit access to activate it.",
    )
}

// The project and page locks already fence moves, role changes and concurrent
// activation. Number the event independently of the immutable content version.
async fn activate_locked(
    db: &mut PgConnection,
    actor: &Actor,
    d: &Draft,
    expected: i64,
    prepared: &Prepared,
) -> Result<()> {
    let number = d.version_no.ok_or_else(Error::missing)?;
    if d.status == "discarded" {
        return Err(Error::missing());
    }
    if d.withdrawn {
        return Err(withdrawn());
    }
    if expected != d.activation_no || d.active_version == Some(number) {
        return Err(conflict());
    }
    let first_use = d.status == "saved";
    if first_use && d.blocked {
        return Err(Error::new(
            403,
            "author_blocked",
            "The author or their submitting credential is blocked.",
        ));
    }
    if !actor.session {
        if !first_use || actor.credential_id != d.submitted_by || !actor.has("activate") {
            return Err(denied());
        }
        if d.base_activation != expected {
            return Err(conflict());
        }
        if !sqlx::query_scalar::<_, bool>("SELECT effective_activation_policy($1,$2)='allow'")
            .bind(d.project_id)
            .bind(d.page_id)
            .fetch_one(&mut *db)
            .await?
        {
            return Err(denied());
        }
    }
    if prepared.source != Source::Stored(d.package_id) {
        return Err(stale());
    }
    let index_text: bool = sqlx::query_scalar("SELECT index_text FROM site")
        .fetch_one(&mut *db)
        .await?;
    let text = submit::projection(prepared, index_text)?;
    if first_use {
        sqlx::query(
            "UPDATE submissions SET state='activated' WHERE id=$1 AND state='saved' RETURNING id",
        )
        .bind(d.submission_id)
        .fetch_one(&mut *db)
        .await?;
        sqlx::query("INSERT INTO publications(page_id,version_no,submission_id) VALUES($1,$2,$3)")
            .bind(d.page_id)
            .bind(number)
            .bind(d.submission_id)
            .execute(&mut *db)
            .await?;
        invalidate(db, d.submission_id).await?;
    }
    sqlx::query("INSERT INTO activations(page_id,activation_no,version_no,activated_by) VALUES($1,$2,$3,$4)")
        .bind(d.page_id).bind(expected+1).bind(number).bind(actor.credential_id).execute(&mut *db).await?;
    if sqlx::query("UPDATE page_heads SET active_version=$2,activation_no=activation_no+1 WHERE page_id=$1 AND activation_no=$3")
        .bind(d.page_id).bind(number).bind(expected).execute(&mut *db).await?.rows_affected()!=1{
        return Err(conflict());
    }
    sqlx::query("UPDATE items SET listed=true,version=version+1,changed_at=clock_timestamp() WHERE id=$1 AND trash_id IS NULL RETURNING id")
        .bind(d.page_id).fetch_one(&mut *db).await?;
    if d.active_version.is_none() {
        sqlx::query("UPDATE projects SET tree_version=tree_version+1 WHERE id=$1")
            .bind(d.project_id)
            .execute(&mut *db)
            .await?;
    }
    if let Some(text) = text {
        index::replace_text(db, d.page_id, number, text).await?;
    } else {
        remove_text(db, d.page_id).await?;
    }
    Ok(())
}

async fn activate(
    app: &App,
    db: &mut PgConnection,
    actor: &Actor,
    r: Activate,
    prepared: Option<Prepared>,
) -> Result<Value> {
    require_scope(actor, "activate")?;
    let version = i64::try_from(r.version_no).map_err(|_| Error::bad("Invalid version."))?;
    let expected = i64::try_from(r.expected_activation)
        .map_err(|_| Error::bad("Invalid activation counter."))?;
    let id: Uuid =
        sqlx::query_scalar("SELECT id FROM submissions WHERE page_id=$1 AND version_no=$2")
            .bind(r.page_id)
            .bind(version)
            .fetch_one(&mut *db)
            .await?;
    let d = lock_draft(db, actor, id, true).await?;
    if d.withdrawn {
        return Err(withdrawn());
    }
    if d.status == "discarded" {
        return Err(Error::missing());
    }
    if !actor.session && (d.submitted_by != actor.credential_id || !d.agent) {
        return Err(denied());
    }
    if d.activation_no != expected || d.status == "active" {
        return Err(conflict());
    }
    if !actor.session && d.status != "saved" {
        return Err(denied());
    }
    let checked = prepared.ok_or_else(stale)?;
    activate_locked(db, actor, &d, expected, &checked).await?;
    let updated = read::draft(db, actor, id).await?;
    Ok(with_receipt(
        updated.json(app, actor),
        r.operation_id,
        &checked.warnings,
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Discard {
    operation_id: Uuid,
    submission_id: Uuid,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SaveVersion {
    operation_id: Uuid,
    submission_id: Uuid,
    manifest_hash: String,
    activate: bool,
}

pub(super) async fn close_working(
    db: &mut PgConnection,
    actor: &Actor,
    page: Uuid,
    id: Uuid,
) -> Result<()> {
    let changes=sqlx::query("UPDATE submissions s SET state='discarded' FROM credentials c
        WHERE s.id=$1 AND s.submitted_by=c.id AND c.user_id=$2 AND s.page_id=$3 AND s.state='working'")
        .bind(id).bind(actor.user_id).bind(page).execute(&mut *db).await?.rows_affected();
    if changes != 1 {
        return Err(stale());
    }
    invalidate(db, id).await
}

async fn save_version(
    app: &App,
    db: &mut PgConnection,
    actor: &Actor,
    r: SaveVersion,
    prepared: Option<Prepared>,
) -> Result<Value> {
    let d = lock_draft(db, actor, r.submission_id, r.activate).await?;
    if d.user_id != actor.user_id {
        return Err(Error::missing());
    }
    if d.status != "working" || d.manifest_hash != r.manifest_hash || d.blocked {
        return Err(stale());
    }
    if d.withdrawn {
        return Err(withdrawn());
    }
    if d.base_activation != d.activation_no {
        return Err(Error::conflict(
            "active_version_conflict",
            "The active version changed. Reapply your edits to the current version.",
        ));
    }
    check_base(d.active_version, d.base_version)?;
    let checked = prepared.ok_or_else(stale)?;
    if checked.source != Source::Stored(d.package_id) {
        return Err(stale());
    }
    let number = submit::next_version(db, d.page_id).await?;
    sqlx::query("UPDATE submissions SET state='saved',version_no=$2 WHERE id=$1 AND state='working' RETURNING id")
        .bind(r.submission_id).bind(number).fetch_one(&mut *db).await?;
    invalidate(db, r.submission_id).await?;
    let mut updated = read::draft(db, actor, d.submission_id).await?;
    if r.activate {
        activate_locked(db, actor, &updated, d.activation_no, &checked).await?;
        updated = read::draft(db, actor, d.submission_id).await?;
    }
    Ok(with_receipt(
        updated.json(app, actor),
        r.operation_id,
        &checked.warnings,
    ))
}

async fn discard(
    app: &App,
    db: &mut PgConnection,
    actor: &Actor,
    r: Discard,
    working: bool,
) -> Result<Value> {
    let mut d = lock_draft(db, actor, r.submission_id, working).await?;
    if working {
        if d.status != "working" || actor.user_id != d.user_id {
            return Err(Error::missing());
        }
        close_working(db, actor, d.page_id, d.submission_id).await?;
        if d.active_version.is_none() {
            crate::library::trash_private_discard(db, actor, d.project_id, d.page_id).await?;
        }
    } else {
        if d.status != "saved" {
            return Err(stale());
        }
        if !d.is_owner && actor.user_id != d.user_id {
            return Err(Error::forbidden());
        }
        sqlx::query(
            "UPDATE submissions SET state='discarded' WHERE id=$1 AND state='saved' RETURNING id",
        )
        .bind(r.submission_id)
        .fetch_one(&mut *db)
        .await?;
        invalidate(db, r.submission_id).await?;
    }
    d.status = "discarded".into();
    Ok(with_receipt(d.json(app, actor), r.operation_id, &[]))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WithdrawPreview {
    page_id: Uuid,
    version_no: i64,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Withdraw {
    operation_id: Uuid,
    page_id: Uuid,
    version_no: i64,
    reason: String,
    preconditions: Value,
}

async fn withdrawal(
    app: &App,
    db: &mut PgConnection,
    actor: &Actor,
    input: &Value,
    commit: bool,
) -> Result<Value> {
    let (page, version_no, request) = if commit {
        let r: Withdraw = parse(input)?;
        if r.reason.trim().is_empty() || r.reason.chars().count() > 500 || r.reason.contains('\0') {
            return Err(Error::bad(
                "Provide a withdrawal reason of at most 500 characters.",
            ));
        }
        (r.page_id, r.version_no, Some(r))
    } else {
        let r: WithdrawPreview = parse(input)?;
        (r.page_id, r.version_no, None)
    };
    let project = project_for(db, page, "page").await?;
    if commit {
        lock_project(db, project, true).await?;
        lock_page(db, project, page).await?;
    }
    required_role(db, actor, project, Some(page), Role::Owner).await?;
    let (package, blocked) = read::publication(db, page, version_no).await?;
    if blocked {
        return Err(withdrawn());
    }
    // Bind the confirmation to every readable numbered copy, including ones
    // that have never been active. Private edits must not change the preview.
    let versions: Vec<i64> = sqlx::query_scalar(
        "SELECT version_no FROM submissions WHERE page_id=$1 AND package_id=$2
         AND state IN ('saved','activated') ORDER BY version_no",
    )
    .bind(page)
    .bind(package)
    .fetch_all(&mut *db)
    .await?;
    let (head,version,tree,access):(i64,i64,i64,i64)=sqlx::query_as("SELECT h.active_version,i.version,p.tree_version,p.access_version
         FROM items i JOIN page_heads h ON i.id=h.page_id JOIN projects p ON i.project_id=p.id WHERE i.id=$1")
         .bind(page).fetch_one(&mut *db).await?;
    let links: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM share_links WHERE page_id=$1 AND revoked_at IS NULL
        AND coalesce(snapshot_no,$2)=ANY($3::bigint[]) ORDER BY id",
    )
    .bind(page)
    .bind(head)
    .bind(&versions)
    .fetch_all(&mut *db)
    .await?;
    let affected_head = versions.contains(&head);
    let impact = json!({"purpose":"withdrawal","project_id":project,"page_id":page,"version_no":version_no,"package_id":package,
        "versions":versions,"active_version":head,"item_version":version,"tree_version":tree,"access_version":access,"links":links});
    let mut result = json!({"page_id":page,"project_id":project,"versions":versions,"active_version":head,"affects_live":affected_head,"link_count":links.len()});
    let Some(r) = request else {
        result["preconditions"] =
            json!({"confirmation":confirmation::issue(app,actor,&impact)?,"item_version":version});
        return Ok(result);
    };
    confirmation::verify(
        app,
        actor,
        &impact,
        r.preconditions["confirmation"].as_str().ok_or_else(stale)?,
    )?;
    if r.preconditions["item_version"] != json!(version) {
        return Err(stale());
    }
    sqlx::query("INSERT INTO withdrawals(package_id,withdrawn_by,reason) VALUES($1,$2,$3)")
        .bind(package)
        .bind(actor.user_id)
        .bind(r.reason)
        .execute(&mut *db)
        .await?;
    sqlx::query("UPDATE share_links SET revoked_at=clock_timestamp() WHERE id=ANY($1::uuid[])")
        .bind(&links)
        .execute(&mut *db)
        .await?;
    sqlx::query(
        "DELETE FROM view_tickets WHERE page_id=$1 AND (version_no=ANY($2::bigint[]) OR
       link_id=ANY($3::uuid[]) OR draft_id IN (SELECT id FROM submissions WHERE package_id=$4))",
    )
    .bind(page)
    .bind(&versions)
    .bind(&links)
    .bind(package)
    .execute(&mut *db)
    .await?;
    if affected_head {
        remove_text(db, page).await?;
    }
    sqlx::query("UPDATE items SET version=version+1,changed_at=clock_timestamp() WHERE id=$1")
        .bind(page)
        .execute(&mut *db)
        .await?;
    sqlx::query("UPDATE projects SET tree_version=tree_version+1,access_version=access_version+1 WHERE id=$1").bind(project).execute(db).await?;
    result["operation_id"] = json!(r.operation_id);
    Ok(result)
}

pub(super) async fn handle(
    app: &App,
    db: &mut PgConnection,
    actor: &Actor,
    op: &str,
    input: &Value,
    prepared: Option<Prepared>,
) -> Result<Value> {
    if op == "activate_version" {
        return activate(app, db, actor, parse(input)?, prepared).await;
    }
    actor.require_session()?;
    match op {
        "editor_version" => save_version(app, db, actor, parse(input)?, prepared).await,
        "editor_discard" | "discard_version" => {
            discard(app, db, actor, parse(input)?, op == "editor_discard").await
        }
        "withdraw" | "withdraw_preview" => {
            withdrawal(app, db, actor, input, op == "withdraw").await
        }
        _ => Err(Error::missing()),
    }
}
