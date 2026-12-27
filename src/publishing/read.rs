use super::*;
use crate::{
    contracts::input::{Files, Submission, Versions},
    library::confirmation,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use jiff_sqlx::Timestamp;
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
    pub base_version: Option<i64>,
    pub active_version: Option<i64>,
    pub version_no: Option<i64>,
    pub activation_no: i64,
    pub base_activation: i64,
    pub submitted_at: Timestamp,
    pub blocked: bool,
    pub withdrawn: bool,
    pub is_owner: bool,
    pub author_authorized: bool,
    pub live_withdrawn: bool,
    pub submitted_by: Uuid,
    expected_version: i64,
    project_visible: bool,
    parent_id: Option<Uuid>,
    title: String,
    author: String,
    credential: String,
    pub agent: bool,
    policy_allows: bool,
    message: String,
}

impl Draft {
    pub(super) fn json(&self, app: &App, actor: &Actor) -> Value {
        let origin = &app.config.management_origin;
        let version_url = self
            .version_no
            .map(|_| format!("{origin}/versions/{}", self.submission_id));
        let viewer = (self.active_version.is_some() && !self.live_withdrawn)
            .then(|| format!("{origin}/p/{}", self.page_id));
        let available = !self.withdrawn && self.status != "discarded";
        let own = self.user_id == actor.user_id;
        let owner = actor.session && self.is_owner;
        let can_activate = available
            && match self.status.as_str() {
                "saved" => {
                    !self.blocked
                        && (actor.session
                            || (actor.credential_id == self.submitted_by
                                && actor.has("activate")
                                && self.base_activation == self.activation_no
                                && self.policy_allows))
                }
                "previous" => actor.session,
                _ => false,
            };
        json!({
            "project_id":self.project_visible.then_some(self.project_id),"parent_id":self.parent_id,
            "page_id":self.page_id,"title":self.title,"submission_id":self.submission_id,
            "status":self.status,"author":self.author,"credential":self.credential,"message":self.message,
            "base_version":self.base_version,"base_activation":self.base_activation,
            "version_no":self.version_no,"active_version":self.active_version,"activation_no":self.activation_no,
            "submitted_at":self.submitted_at,"manifest_hash":self.manifest_hash,"agent":self.agent,
            "can_edit":actor.session && available,"can_activate":can_activate,
            "can_discard":actor.session && ((self.status=="saved" && (own || self.is_owner))
                || (self.status=="working" && own)),
            "can_manage_policy":owner && (self.active_version.is_some() || self.status=="saved"),
            "can_withdraw":owner && self.active_version.is_some(),
            "can_trash":owner && self.active_version.is_none() && self.version_no.is_some(),
            "expected_version":self.expected_version,"live_withdrawn":self.live_withdrawn,
            "version_url":version_url,"viewer_url":viewer,"withdrawn":self.withdrawn
        })
    }
}

// Private editing is session-only, even for an agent acting for the author.
// A numbered version can be inspected by an editor. Agent status requests
// remain limited to submissions on behalf of the agent's user.
const DRAFT:&str="SELECT i.project_id,i.id AS page_id,s.id AS submission_id,s.package_id,
    encode(pkg.manifest_hash,'hex') AS manifest_hash,c.user_id,s.submitted_by,c.kind<>'session' AS agent,
    CASE WHEN s.state='activated' THEN CASE WHEN h.active_version=s.version_no THEN 'active' ELSE 'previous' END
         ELSE s.state::text END AS status, i.version AS expected_version,
    s.base_version AS base_version,h.active_version AS active_version,s.version_no,s.base_activation,h.activation_no,
    s.submitted_at, (a.disabled_at IS NOT NULL OR e.blocked_at IS NOT NULL
       OR coalesce(c.revocation_reason='security',false)) AS blocked,
    EXISTS(SELECT 1 FROM withdrawals WHERE package_id=s.package_id) AS withdrawn,
    (access.role=4) AS is_owner,
    CASE WHEN $2 THEN false ELSE effective_activation_policy(i.project_id,i.id)='allow' END AS policy_allows,
    (item_role(c.user_id,i.project_id,i.id)>=3) AS author_authorized,
    EXISTS(SELECT 1 FROM publications lp JOIN submissions ls ON ls.id=lp.submission_id
      JOIN withdrawals w ON w.package_id=ls.package_id WHERE lp.page_id=i.id AND lp.version_no=h.active_version) AS live_withdrawn,
    item_role($1,i.project_id,NULL)>0 AS project_visible,
    CASE WHEN i.parent_id IS NOT NULL AND item_role($1,i.project_id,i.parent_id)>0 THEN i.parent_id END AS parent_id,
    i.title,a.display_name AS author,c.label AS credential,s.message
    FROM submissions s JOIN credentials c ON c.id=s.submitted_by
    JOIN principals a ON a.id=c.user_id LEFT JOIN entra_users e ON e.user_id=c.user_id
    JOIN items i ON s.page_id=i.id JOIN page_heads h ON h.page_id=i.id
    JOIN packages pkg ON s.package_id=pkg.id
    CROSS JOIN LATERAL (SELECT item_role($1,i.project_id,i.id) AS role OFFSET 0) access
    WHERE ($2 OR (i.project_id=ANY($3::uuid[]) AND c.user_id=$1))
      AND i.trash_id IS NULL AND access.role>=3
      AND (s.version_no IS NOT NULL OR ($2 AND c.user_id=$1 AND s.state='working'))
      AND (s.state<>'discarded' OR c.user_id=$1 OR ($2 AND access.role=4))";

pub(super) async fn draft(db: &mut PgConnection, actor: &Actor, id: Uuid) -> Result<Draft> {
    require_scope(actor, "submit")?;
    Ok(
        sqlx::query_as(sqlx::AssertSqlSafe(format!("{DRAFT} AND s.id=$4")))
            .bind(actor.user_id)
            .bind(actor.session)
            .bind(&actor.projects)
            .bind(id)
            .fetch_one(db)
            .await?,
    )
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
    let status = filter.status.as_deref().unwrap_or("all");
    let condition = match status {
        "all" => "s.state IN ('working','saved')",
        "saved" => "s.state='saved'",
        "working" => "s.state='working'",
        "discarded" => "s.state='discarded' AND access.role=4",
        _ => return Err(Error::bad("Choose working, saved, discarded or all.")),
    };
    let limit = i64::from(filter.limit.unwrap_or(50).clamp(1, 100));
    let mac = confirmation::signer(
        app,
        actor,
        "drafts",
        &json!([status, filter.project_id, filter.page_id]),
    )?;
    let start: Option<(Timestamp, Uuid)> = filter
        .cursor
        .as_ref()
        .map(|v| {
            confirmation::decode(mac.clone(), v).ok_or_else(|| Error::bad("Invalid draft cursor."))
        })
        .transpose()?;
    let mut rows:Vec<Draft>=sqlx::query_as(sqlx::AssertSqlSafe(format!("{DRAFT} AND {condition} AND ($4::uuid IS NULL OR i.project_id=$4)
        AND ($5::uuid IS NULL OR i.id=$5) AND ($6::timestamptz IS NULL OR (s.submitted_at,s.id)<($6,$7))
        ORDER BY s.submitted_at DESC,s.id DESC LIMIT $8")))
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
    version_no: i64,
) -> Result<(Uuid, bool)> {
    Ok(sqlx::query_as("SELECT s.package_id,w.package_id IS NOT NULL FROM publications p
        JOIN submissions s ON p.submission_id=s.id LEFT JOIN withdrawals w ON w.package_id=s.package_id
        WHERE p.page_id=$1 AND p.version_no=$2")
        .bind(page).bind(version_no).fetch_one(db).await?)
}

async fn source(db: &mut PgConnection, actor: &Actor, page: Uuid) -> Result<()> {
    require_scope(actor, "source")?;
    let project = project_for(db, page, "page").await?;
    required_role(db, actor, project, Some(page), Role::Editor).await?;
    let visible:bool=sqlx::query_scalar("SELECT EXISTS(SELECT FROM submissions WHERE page_id=$1 AND state IN ('saved','activated'))")
        .bind(page).fetch_one(db).await?;
    if !visible {
        return Err(Error::missing());
    }
    Ok(())
}

async fn history(
    app: &App,
    db: &mut PgConnection,
    actor: &Actor,
    r: Versions,
    events: bool,
) -> Result<Value> {
    source(db, actor, r.page_id).await?;
    let limit = i64::from(r.limit.unwrap_or(50).clamp(1, 100));
    let mac = confirmation::signer(
        app,
        actor,
        if events { "activations" } else { "versions" },
        &json!(r.page_id),
    )?;
    let cursor: Option<i64> = r
        .cursor
        .map(|s| {
            confirmation::decode(mac.clone(), &s)
                .ok_or_else(|| Error::bad("Invalid version cursor."))
        })
        .transpose()?;
    let sql = if events {
        "SELECT jsonb_build_object('activation_no',e.activation_no,'version_no',e.version_no,
          'actor',a.display_name,'credential',c.label,'agent',c.kind<>'session','activated_at',e.activated_at)
         FROM activations e JOIN credentials c ON c.id=e.activated_by JOIN principals a ON a.id=c.user_id
         WHERE e.page_id=$1 AND ($2::bigint IS NULL OR e.activation_no<$2)
         ORDER BY e.activation_no DESC LIMIT $3"
    } else {
        "SELECT jsonb_build_object(
         'version_no',s.version_no,'submission_id',s.id,'author',a.display_name,'credential',c.label,
         'agent',c.kind<>'session','submitted_at',s.submitted_at,'message',CASE WHEN w.package_id IS NULL THEN s.message END,
         'withdrawn',w.package_id IS NOT NULL,'manifest_hash',encode(pkg.manifest_hash,'hex'),
         'status',CASE WHEN h.active_version=s.version_no THEN 'active' WHEN s.state='activated' THEN 'previous' ELSE 'saved' END,
         'activation_no',h.activation_no,'active_version',h.active_version)
         FROM submissions s JOIN page_heads h ON s.page_id=h.page_id
         JOIN packages pkg ON s.package_id=pkg.id LEFT JOIN withdrawals w ON w.package_id=pkg.id
         JOIN credentials c ON c.id=s.submitted_by JOIN principals a ON c.user_id=a.id
         WHERE s.page_id=$1 AND s.state IN ('saved','activated') AND ($2::bigint IS NULL OR s.version_no<$2)
         ORDER BY s.version_no DESC LIMIT $3"
    };
    let mut rows: Vec<Value> = sqlx::query_scalar(sql)
        .bind(r.page_id)
        .bind(cursor)
        .bind(limit + 1)
        .fetch_all(db)
        .await?;
    let next = if rows.len() > limit as usize {
        rows.pop();
        let version_no = rows.last().ok_or_else(Error::internal)?[if events {
            "activation_no"
        } else {
            "version_no"
        }]
        .as_i64()
        .ok_or_else(Error::internal)?;
        Some(confirmation::encode(mac, &version_no)?)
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
        "list_versions" | "activations" => {
            history(app, db, actor, parse(input)?, op == "activations").await
        }
        "read_page_files" => {
            let r: Files = parse(input)?;
            source(db, actor, r.page_id).await?;
            let package = sqlx::query_scalar(
                "SELECT s.package_id FROM submissions s
                WHERE s.page_id=$1 AND s.version_no=$2 AND s.state IN ('saved','activated')
                AND NOT EXISTS (SELECT FROM withdrawals w WHERE w.package_id=s.package_id)",
            )
            .bind(r.page_id)
            .bind(parse::<i64>(&input["version_no"])?)
            .fetch_one(&mut *db)
            .await?;
            files(db, package, r.path, r.offset, r.limit).await
        }
        "submission_files" | "editor_files" => {
            actor.require_session()?;
            let r: DraftFiles = parse(input)?;
            let d = draft(db, actor, r.submission_id).await?;
            if d.withdrawn
                || d.status == "discarded"
                || (op == "editor_files") != (d.status == "working")
            {
                return Err(Error::missing());
            }
            files(db, d.package_id, r.path, r.offset, r.limit).await
        }
        "get_submission" | "editor_get" | "version_detail" => {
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
            } else if op == "version_detail" {
                activation::detail(db, actor, &d, &mut value, prepared).await?;
            }
            Ok(value)
        }
        _ => Err(Error::missing()),
    }
}
