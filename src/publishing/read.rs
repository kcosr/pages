use super::*;
use crate::{
    contracts::input::{Files, Revisions, Submission},
    library::confirmation,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::json;
use sqlx::Row;

#[derive(sqlx::FromRow)]
pub(super) struct Draft {
    pub project_id: Uuid,
    pub page_id: Uuid,
    pub submission_id: Uuid,
    pub package_id: Uuid,
    pub manifest_hash: String,
    pub user_id: Uuid,
    pub status: String,
    pub base_revision: Option<i64>,
    pub live_revision: Option<i64>,
    pub published_revision: Option<i64>,
    pub submitted_at: DateTime<Utc>,
    pub blocked: bool,
    pub withdrawn: bool,
    pub can_review: bool,
    pub author_authorized: bool,
    pub live_withdrawn: bool,
    project_visible: bool,
    parent_id: Option<Uuid>,
    title: String,
    author: String,
    credential: String,
    message: String,
    review_reason: Option<String>,
    decision_note: Option<String>,
}

impl Draft {
    pub(super) fn json(&self, app: &App, actor: &Actor) -> Value {
        let origin = &app.config.management_origin;
        let review =
            (self.status == "pending").then(|| format!("{origin}/review/{}", self.submission_id));
        let viewer = (self.live_revision.is_some() && !self.live_withdrawn)
            .then(|| format!("{origin}/p/{}", self.page_id));
        json!({
            "project_id":self.project_visible.then_some(self.project_id), "parent_id":self.parent_id,
            "page_id":self.page_id,"title":self.title,"submission_id":self.submission_id,
            "status":self.status,"author":self.author,"credential":self.credential,"message":self.message,
            "base_revision":self.base_revision,"published_revision":self.published_revision,"live_revision":self.live_revision,
            "submitted_at":self.submitted_at,"review_reason":self.review_reason,"manifest_hash":self.manifest_hash,
            "decision_note":self.decision_note,"can_review":self.can_review && self.status=="pending",
            "can_edit":actor.session && self.user_id==actor.user_id && !self.withdrawn,
            "review_url":review,"viewer_url":viewer,"withdrawn":self.withdrawn
        })
    }
}

// Keep visibility checks in this same query for lists, direct links and
// mutation responses. A published history view is a different authorization.
const DRAFT:&str="SELECT i.project_id,i.id AS page_id,s.id AS submission_id,s.package_id,
    encode(pkg.manifest_hash,'hex') AS manifest_hash,c.user_id,s.state::text AS status,
    s.base_no AS base_revision,h.live_no AS live_revision,p.revision_no AS published_revision,
    coalesce(s.review_requested_at,s.submitted_at) AS submitted_at, (a.disabled_at IS NOT NULL OR e.blocked_at IS NOT NULL
       OR coalesce(c.revocation_reason='security',false)) AS blocked,
    EXISTS(SELECT 1 FROM withdrawals WHERE package_id=s.package_id) AS withdrawn,
    (access.role>=3 AND $2) AS can_review,
    (item_role(c.user_id,i.project_id,i.id)>=2) AS author_authorized,
    EXISTS(SELECT 1 FROM publications lp JOIN submissions ls ON ls.id=lp.submission_id
      JOIN withdrawals w ON w.package_id=ls.package_id WHERE lp.page_id=i.id AND lp.revision_no=h.live_no) AS live_withdrawn,
    item_role($1,i.project_id,NULL)>0 AS project_visible,
    CASE WHEN i.parent_id IS NOT NULL AND item_role($1,i.project_id,i.parent_id)>0 THEN i.parent_id END AS parent_id,
    i.title,a.display_name AS author,c.label AS credential,s.message,s.review_reason,s.decision_note
    FROM submissions s JOIN credentials c ON c.id=s.submitted_by
    JOIN principals a ON a.id=c.user_id LEFT JOIN entra_users e ON e.user_id=c.user_id
    JOIN items i ON s.page_id=i.id JOIN page_heads h ON h.page_id=i.id
    JOIN packages pkg ON s.package_id=pkg.id LEFT JOIN publications p ON p.submission_id=s.id
    CROSS JOIN LATERAL (SELECT item_role($1,i.project_id,i.id) AS role OFFSET 0) access
    WHERE ($2 OR i.project_id=ANY($3::uuid[]))
      AND i.trash_id IS NULL AND access.role>=2
      AND (c.user_id=$1 OR ($2 AND access.role>=3 AND s.state<>'working'))
      AND ($2 OR s.state<>'working')
      AND NOT (s.state='superseded' AND s.review_reason='editor' AND s.review_requested_at IS NULL)";

pub(super) async fn draft(db: &mut PgConnection, actor: &Actor, id: Uuid) -> Result<Draft> {
    require_scope(actor, "submit")?;
    Ok(sqlx::query_as(&format!("{DRAFT} AND s.id=$4"))
        .bind(actor.user_id)
        .bind(actor.session)
        .bind(&actor.projects)
        .bind(id)
        .fetch_one(db)
        .await?)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Filter {
    status: Option<String>,
    project_id: Option<Uuid>,
    page_id: Option<Uuid>,
    limit: Option<u32>,
    cursor: Option<String>,
}

async fn drafts(app: &App, db: &mut PgConnection, actor: &Actor, input: &Value) -> Result<Value> {
    actor.require_session()?;
    let filter: Filter = parse(input)?;
    let status = filter.status.as_deref().unwrap_or("pending");
    let condition = match status {
        "pending" => "s.state='pending'",
        "working" => "s.state='working'",
        "closed" => {
            "s.state IN ('published','rejected','superseded') AND s.review_reason IS NOT NULL"
        }
        _ => return Err(Error::bad("Choose pending, working or closed.")),
    };
    let limit = i64::from(filter.limit.unwrap_or(50).clamp(1, 100));
    let mac = confirmation::signer(
        app,
        actor,
        "drafts",
        &json!([status, filter.project_id, filter.page_id]),
    )?;
    let start: Option<(DateTime<Utc>, Uuid)> = filter
        .cursor
        .as_ref()
        .map(|v| {
            confirmation::decode(mac.clone(), v).ok_or_else(|| Error::bad("Invalid draft cursor."))
        })
        .transpose()?;
    let mut rows:Vec<Draft>=sqlx::query_as(&format!("{DRAFT} AND {condition} AND ($4::uuid IS NULL OR i.project_id=$4)
        AND ($5::uuid IS NULL OR i.id=$5) AND ($6::timestamptz IS NULL OR (coalesce(s.review_requested_at,s.submitted_at),s.id)<($6,$7))
        ORDER BY coalesce(s.review_requested_at,s.submitted_at) DESC,s.id DESC LIMIT $8"))
        .bind(actor.user_id).bind(actor.session).bind(&actor.projects)
        .bind(filter.project_id).bind(filter.page_id).bind(start.map(|p|p.0)).bind(start.map(|p|p.1))
        .bind(limit+1).fetch_all(db).await?;
    let next = if rows.len() > limit as usize {
        rows.pop();
        let row = rows.last().ok_or_else(Error::internal)?;
        Some(confirmation::encode(
            mac,
            &(row.submitted_at, row.submission_id),
        )?)
    } else {
        None
    };
    Ok(
        json!({"items":rows.iter().map(|d|d.json(app,actor)).collect::<Vec<_>>(),"next_cursor":next}),
    )
}

pub(super) async fn publication(
    db: &mut PgConnection,
    page: Uuid,
    revision: i64,
) -> Result<(Uuid, bool)> {
    Ok(sqlx::query_as("SELECT s.package_id,w.package_id IS NOT NULL FROM publications p
        JOIN submissions s ON p.submission_id=s.id LEFT JOIN withdrawals w ON w.package_id=s.package_id
        WHERE p.page_id=$1 AND p.revision_no=$2")
        .bind(page).bind(revision).fetch_one(db).await?)
}

async fn source(db: &mut PgConnection, actor: &Actor, page: Uuid) -> Result<()> {
    require_scope(actor, "source")?;
    let project = project_for(db, page, "page").await?;
    required_role(db, actor, project, Some(page), Role::Contributor).await?;
    let listed: bool = sqlx::query_scalar("SELECT listed FROM page_heads WHERE page_id=$1")
        .bind(page)
        .fetch_one(db)
        .await?;
    listed.then_some(()).ok_or_else(Error::missing)
}

async fn revisions(app: &App, db: &mut PgConnection, actor: &Actor, r: Revisions) -> Result<Value> {
    source(db, actor, r.page_id).await?;
    let limit = i64::from(r.limit.unwrap_or(50).clamp(1, 100));
    let mac = confirmation::signer(app, actor, "revisions", &json!(r.page_id))?;
    let cursor: Option<i64> = r
        .cursor
        .map(|s| {
            confirmation::decode(mac.clone(), &s)
                .ok_or_else(|| Error::bad("Invalid revision cursor."))
        })
        .transpose()?;
    let mut rows:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object(
         'revision',p.revision_no,'submission_id',s.id,'author',a.display_name,'publisher',d.display_name,
         'published_at',p.published_at,'message',CASE WHEN w.package_id IS NULL THEN s.message END,
         'withdrawn',w.package_id IS NOT NULL,'restore_revision',s.restore_no,'manifest_hash',encode(pkg.manifest_hash,'hex'))
         FROM publications p JOIN submissions s ON p.submission_id=s.id
         JOIN packages pkg ON s.package_id=pkg.id LEFT JOIN withdrawals w ON w.package_id=pkg.id
         JOIN credentials c ON c.id=s.submitted_by JOIN principals a ON c.user_id=a.id
         JOIN credentials r ON r.id=s.decided_by JOIN principals d ON r.user_id=d.id
         WHERE p.page_id=$1 AND ($2::bigint IS NULL OR p.revision_no<$2)
         ORDER BY p.revision_no DESC LIMIT $3")
        .bind(r.page_id).bind(cursor).bind(limit+1).fetch_all(db).await?;
    let next = if rows.len() > limit as usize {
        rows.pop();
        let revision = rows.last().ok_or_else(Error::internal)?["revision"]
            .as_i64()
            .ok_or_else(Error::internal)?;
        Some(confirmation::encode(mac, &revision)?)
    } else {
        None
    };
    Ok(json!({"items":rows,"next_cursor":next}))
}

pub(super) async fn manifest(db: &mut PgConnection, package: Uuid) -> Result<Vec<Value>> {
    Ok(sqlx::query_scalar("SELECT jsonb_build_object('path',path,'size',octet_length(bytes),
       'sha256',encode(f.digest,'hex'),'media_type',media_type)
       FROM package_files f JOIN blobs b USING(digest) WHERE package_id=$1 ORDER BY path COLLATE \"C\"")
        .bind(package).fetch_all(db).await?)
}

async fn files(
    db: &mut PgConnection,
    package: Uuid,
    path: Option<String>,
    offset: Option<u64>,
    limit: Option<u32>,
) -> Result<Value> {
    let Some(path) = path else {
        if offset.is_some() || limit.is_some() {
            return Err(Error::bad("A byte range requires a file path."));
        }
        let hash: String =
            sqlx::query_scalar("SELECT encode(manifest_hash,'hex') FROM packages WHERE id=$1")
                .bind(package)
                .fetch_one(&mut *db)
                .await?;
        return Ok(json!({"manifest_hash":hash,"files":manifest(db,package).await?}));
    };
    let offset = i32::try_from(offset.unwrap_or(0))
        .ok()
        .filter(|n| *n <= FILE_LIMIT as i32)
        .ok_or_else(|| Error::bad("Invalid file offset."))?;
    let limit = limit.unwrap_or(CHUNK_SIZE as u32);
    if limit == 0 || limit > CHUNK_SIZE as u32 {
        return Err(Error::bad("Read between 1 and 49,152 bytes at a time."));
    }
    let path = validate_path(&path)?;
    let file=sqlx::query("SELECT f.media_type,encode(f.digest,'hex') AS sha256,octet_length(b.bytes) AS size,
       substring(b.bytes FROM $3::int FOR $4::int) AS part FROM package_files f JOIN blobs b USING(digest)
       WHERE package_id=$1 AND path=$2")
        .bind(package).bind(&path).bind(offset+1).bind(limit as i32).fetch_one(db).await?;
    let size: i32 = file.try_get("size")?;
    if offset > size {
        return Err(Error::bad("File offset is past the end."));
    }
    let data: &[u8] = file.try_get("part")?;
    let end = offset + data.len() as i32;
    Ok(
        json!({"path":path,"size":size,"media_type":file.try_get::<String,_>("media_type")?,
        "sha256":file.try_get::<String,_>("sha256")?,"data_base64":STANDARD.encode(data),
        "offset":offset,"next_offset":(end<size).then_some(end)}),
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DraftFiles {
    submission_id: Uuid,
    path: Option<String>,
    offset: Option<u64>,
    limit: Option<u32>,
}

pub(super) async fn handle(
    app: &App,
    db: &mut PgConnection,
    actor: &Actor,
    op: &str,
    input: &Value,
    prepared: Option<Prepared>,
) -> Result<Value> {
    match op {
        "drafts" => drafts(app, db, actor, input).await,
        "list_revisions" => revisions(app, db, actor, parse(input)?).await,
        "read_page_files" => {
            let r: Files = parse(input)?;
            source(db, actor, r.page_id).await?;
            let (package, blocked) = publication(db, r.page_id, parse(&input["revision"])?).await?;
            if blocked {
                return Err(Error::missing());
            }
            files(db, package, r.path, r.offset, r.limit).await
        }
        "submission_files" | "editor_files" => {
            actor.require_session()?;
            let r: DraftFiles = parse(input)?;
            let d = draft(db, actor, r.submission_id).await?;
            if d.withdrawn || (op == "editor_files") != (d.status == "working") {
                return Err(Error::missing());
            }
            files(db, d.package_id, r.path, r.offset, r.limit).await
        }
        "get_submission" | "editor_get" | "review" => {
            if op != "get_submission" {
                actor.require_session()?;
            }
            let r: Submission = parse(input)?;
            let d = draft(db, actor, r.submission_id).await?;
            if (op == "editor_get") != (d.status == "working") {
                return Err(Error::missing());
            }
            let mut value = d.json(app, actor);
            if op == "editor_get" {
                if d.withdrawn {
                    return Err(Error::missing());
                }
                value["files"] = json!(manifest(db, d.package_id).await?);
                value["warnings"] = json!(prepared.ok_or_else(stale)?.warnings);
            } else if op == "review" {
                decisions::review(db, actor, &d, &mut value, prepared).await?;
            }
            Ok(value)
        }
        _ => Err(Error::missing()),
    }
}
