//! Credential-bound staging. Each index is write-once. Delivery order cannot
//! change the canonical concatenation the seal verifies.
use super::{
    package::{Manifest, decode},
    preparation::Source,
    *,
};
use crate::contracts::input::{Chunk, Seal, StartUpload, Upload};
use axum::body::Body;
use chrono::{DateTime, Utc};
use futures_util::StreamExt;
use serde_json::json;
use tokio::time::{Duration, Instant, timeout};

pub(crate) const MAX_OUTSTANDING: i64 = 256 * 1024 * 1024;
pub(crate) const MAX_HANDLES: i64 = 16;
const BATCH: usize = 16 * CHUNK_SIZE;

#[derive(sqlx::FromRow)]
struct Staged {
    id: Uuid,
    project_id: Uuid,
    target_page_id: Option<Uuid>,
    parent_id: Option<Uuid>,
    total_bytes: i64,
    manifest_hash: Vec<u8>,
    expires_at: DateTime<Utc>,
    expired: bool,
    sealed: bool,
    consumed: bool,
}

impl Staged {
    async fn fetch(db: &mut PgConnection, actor: &Actor, id: Uuid, lock: bool) -> Result<Self> {
        let sql = "SELECT id,project_id,target_page_id,parent_id,total_bytes,manifest_hash::bytea AS manifest_hash,
             expires_at, expires_at<=clock_timestamp() AS expired,
             sealed_at IS NOT NULL AS sealed, consumed_by IS NOT NULL AS consumed
             FROM uploads WHERE id=$1 AND credential_id=$2 AND user_id=$3";
        let row: Self = sqlx::query_as(&format!("{sql} {}", if lock { "FOR UPDATE" } else { "" }))
            .bind(id)
            .bind(actor.credential_id)
            .bind(actor.user_id)
            .fetch_one(&mut *db)
            .await?;
        if !actor.allows(row.project_id) {
            return Err(Error::missing());
        }
        if row.expired {
            return Err(Error::conflict(
                "upload_expired",
                "The upload expired. Start a new upload.",
            ));
        }
        if row.consumed {
            return Err(Error::conflict(
                "upload_consumed",
                "This upload was already submitted. Check the original operation.",
            ));
        }
        Ok(row)
    }

    async fn authorized(
        db: &mut PgConnection,
        actor: &Actor,
        id: Uuid,
        write: bool,
    ) -> Result<Self> {
        require_scope(actor, "submit")?;
        if !write {
            let row = Self::fetch(db, actor, id, false).await?;
            required_role(
                db,
                actor,
                row.project_id,
                row.parent_id.or(row.target_page_id),
                Role::Contributor,
            )
            .await?;
            return Ok(row);
        }
        // Preserve exact lock order (projects FOR SHARE before uploads FOR UPDATE)
        // and error precedence (actor scope, upload expiry/consumption, suspended
        // project, then contributor role) in two queries instead of four.
        let (project_id, expired, consumed, active_project): (Uuid, bool, bool, bool) =
            sqlx::query_as(
                "SELECT u.project_id, u.expires_at<=clock_timestamp(), u.consumed_by IS NOT NULL,
                        p.suspended_at IS NULL
                 FROM uploads u
                 JOIN projects p ON p.id=u.project_id
                 WHERE u.id=$1 AND u.credential_id=$2 AND u.user_id=$3
                 FOR SHARE OF p",
            )
            .bind(id)
            .bind(actor.credential_id)
            .bind(actor.user_id)
            .fetch_one(&mut *db)
            .await?;
        if !actor.allows(project_id) {
            return Err(Error::missing());
        }
        if expired {
            return Err(Error::conflict(
                "upload_expired",
                "The upload expired. Start a new upload.",
            ));
        }
        if consumed {
            return Err(Error::conflict(
                "upload_consumed",
                "This upload was already submitted. Check the original operation.",
            ));
        }
        if !active_project {
            return Err(Error::missing());
        }
        #[derive(sqlx::FromRow)]
        struct Locked {
            #[sqlx(flatten)]
            staged: Staged,
            rank: i32,
        }
        let locked: Locked = sqlx::query_as(
            "SELECT id,project_id,target_page_id,parent_id,total_bytes,manifest_hash::bytea AS manifest_hash,
                    expires_at, expires_at<=clock_timestamp() AS expired,
                    sealed_at IS NOT NULL AS sealed, consumed_by IS NOT NULL AS consumed,
                    item_role($3,project_id,coalesce(parent_id,target_page_id)) AS rank
             FROM uploads WHERE id=$1 AND credential_id=$2 AND user_id=$3 FOR UPDATE",
        )
        .bind(id)
        .bind(actor.credential_id)
        .bind(actor.user_id)
        .fetch_one(&mut *db)
        .await?;
        let role = match locked.rank {
            1 => Role::Viewer,
            2 => Role::Contributor,
            3 => Role::Manager,
            4 => Role::Owner,
            _ => return Err(Error::missing()),
        };
        if role < Role::Contributor {
            return Err(Error::forbidden());
        }
        if locked.staged.expired {
            return Err(Error::conflict(
                "upload_expired",
                "The upload expired. Start a new upload.",
            ));
        }
        if locked.staged.consumed {
            return Err(Error::conflict(
                "upload_consumed",
                "This upload was already submitted. Check the original operation.",
            ));
        }
        Ok(locked.staged)
    }

    async fn status(&self, db: &mut PgConnection, actor: &Actor) -> Result<Value> {
        let chunks: Vec<i32> = sqlx::query_scalar(
            "SELECT chunk_no FROM upload_chunks WHERE upload_id=$1 ORDER BY chunk_no",
        )
        .bind(self.id)
        .fetch_all(&mut *db)
        .await?;
        let visible = library::role(db, actor, self.project_id, None).await? != Role::None;
        Ok(
            json!({"upload_id":self.id,"project_id":visible.then_some(self.project_id),
             "chunk_size":CHUNK_SIZE,"total_bytes":self.total_bytes,"expires_at":self.expires_at,
             "received_chunks":chunks,"manifest_hash":hex::encode(&self.manifest_hash),"sealed":self.sealed}),
        )
    }

    async fn put(&self, db: &mut PgConnection, index: usize, data: &[u8]) -> Result<()> {
        let start = index
            .checked_mul(CHUNK_SIZE)
            .ok_or_else(|| Error::bad("Invalid chunk index."))?;
        let total = self.total_bytes as usize;
        if start >= total || data.len() != (total - start).min(CHUNK_SIZE) {
            return Err(Error::bad(
                "This chunk index or byte length does not match the manifest.",
            ));
        }
        self.put_batch(db, index, data).await
    }

    // The upload row is locked. A retry or a mix of MCP chunks and direct
    // streaming may have already stored a subset of this consecutive window.
    async fn put_batch(&self, db: &mut PgConnection, index: usize, data: &[u8]) -> Result<()> {
        let parts: Vec<&[u8]> = data.chunks(CHUNK_SIZE).collect();
        let count = parts.len() as u64;
        if !self.sealed
            && sqlx::query(
                "INSERT INTO upload_chunks(upload_id,chunk_no,bytes)
                 SELECT $1,$2::int+part.n::int-1,part.bytes
                 FROM unnest($3::bytea[]) WITH ORDINALITY part(bytes,n)
                 ON CONFLICT DO NOTHING",
            )
            .bind(self.id)
            .bind(index as i32)
            .bind(&parts)
            .execute(&mut *db)
            .await?
            .rows_affected()
                == count
        {
            return Ok(());
        }
        let matches: bool = sqlx::query_scalar(
            "SELECT count(*)=cardinality($3::bytea[])
             FROM unnest($3::bytea[]) WITH ORDINALITY part(bytes,n)
             JOIN upload_chunks c ON c.upload_id=$1 AND c.chunk_no=$2::int+part.n::int-1 AND c.bytes=part.bytes",
        )
        .bind(self.id)
        .bind(index as i32)
        .bind(&parts)
        .fetch_one(db)
        .await?;
        if !matches {
            return Err(Error::conflict(
                "chunk_conflict",
                "This index already holds different bytes. Start a new upload.",
            ));
        }
        Ok(())
    }
}

pub(super) async fn handle(
    db: &mut PgConnection,
    actor: &Actor,
    op: &str,
    input: &Value,
    prepared: Option<Prepared>,
) -> Result<Value> {
    require_scope(actor, "submit")?;
    let mut upload = match op {
        "start_upload" => {
            let request: StartUpload = parse(input)?;
            let manifest = Manifest::checked(parse(&input["manifest"])?)?;
            let project = destination(
                db,
                actor,
                request.project_id,
                request.parent_id,
                request.target_page_id,
                false,
            )
            .await?;
            // All credentials for this user draw from a single budget.
            sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,31))")
                .bind(actor.user_id.to_string())
                .execute(&mut *db)
                .await?;
            let (count,total):(i64,i64)=sqlx::query_as("SELECT count(*),coalesce(sum(total_bytes),0)::bigint
                 FROM uploads WHERE user_id=$1 AND consumed_by IS NULL AND expires_at>clock_timestamp()")
                 .bind(actor.user_id).fetch_one(&mut *db).await?;
            if count >= MAX_HANDLES || total + manifest.size as i64 > MAX_OUTSTANDING {
                return Err(Error::new(
                    429,
                    "upload_quota",
                    "Finish current uploads or wait for expiry. Limit 16 uploads and 256 MiB outstanding per person.",
                ));
            }
            let id=sqlx::query_scalar("INSERT INTO uploads(credential_id,user_id,project_id,target_page_id,parent_id,
                   manifest,manifest_hash,total_bytes,expires_at)
                   VALUES($1,$2,$3,$4,$5,$6,$7,$8,clock_timestamp()+interval '30 minutes') RETURNING id")
                .bind(actor.credential_id).bind(actor.user_id).bind(project).bind(request.target_page_id).bind(request.parent_id)
                .bind(json!(manifest.entries)).bind(&manifest.hash).bind(manifest.size as i64).fetch_one(&mut *db).await?;
            Staged::fetch(db, actor, id, false).await?
        }
        "get_upload" => {
            let request: Upload = parse(input)?;
            Staged::authorized(db, actor, request.upload_id, false).await?
        }
        "put_upload_chunk" => {
            let request: Chunk = parse(input)?;
            let upload = Staged::authorized(db, actor, request.upload_id, true).await?;
            upload
                .put(db, request.index as usize, &decode(&request.data_base64)?)
                .await?;
            upload
        }
        "seal_upload" => {
            let request: Seal = parse(input)?;
            let upload = Staged::authorized(db, actor, request.upload_id, true).await?;
            if !upload.sealed {
                let prepared = prepared.ok_or_else(|| {
                    Error::conflict("upload_incomplete", "Upload all chunks before sealing.")
                })?;
                if prepared.source != Source::Upload(upload.id)
                    || prepared.manifest.hash != upload.manifest_hash
                {
                    return Err(Error::bad("Invalid upload manifest."));
                }
                prepared.pin(db).await?;
                sqlx::query("UPDATE uploads SET sealed_at=clock_timestamp() WHERE id=$1")
                    .bind(upload.id)
                    .execute(&mut *db)
                    .await?;
            }
            upload
        }
        _ => return Err(Error::missing()),
    };
    if op == "seal_upload" {
        upload.sealed = true;
    }
    upload.status(db, actor).await
}

// Keep network waits outside database transactions. The final window is only
// staged after EOF so a long, short or interrupted body cannot complete a new
// upload. Sealing still verifies the full manifest before any publication.
pub async fn upload_stream(app: &App, actor: &Actor, id: Uuid, body: Body) -> Result<Value> {
    use crate::{operations, registry};
    let status = operations::execute(app, actor, "get_upload", json!({"upload_id":id})).await?;
    let total = status["total_bytes"].as_u64().ok_or_else(Error::internal)? as usize;
    if total == 0 || total > PACKAGE_LIMIT {
        return Err(Error::internal());
    }
    let mismatch = || Error::bad("The byte count differs from the upload manifest.");
    let mut received = 0;
    let mut pending = Vec::with_capacity(total.min(BATCH));
    let mut stream = body.into_data_stream();
    let deadline = Instant::now() + Duration::from_secs(30 * 60);
    let mut first = 0;
    loop {
        let wait = deadline
            .saturating_duration_since(Instant::now())
            .min(Duration::from_secs(30));
        if wait.is_zero() {
            return Err(Error::conflict(
                "upload_expired",
                "The upload expired. Start a new upload.",
            ));
        }
        let next = timeout(wait, stream.next()).await.map_err(|_| {
            Error::new(
                408,
                "upload_timeout",
                "Restart the transfer with the same upload ID.",
            )
        })?;
        let eof = next.is_none();
        let frame = next
            .transpose()
            .map_err(|_| mismatch())?
            .unwrap_or_default();
        if frame.len() > total - received {
            return Err(if frame.len() > PACKAGE_LIMIT - received {
                package::too_large("Limit the full package to 25 MiB.")
            } else {
                mismatch()
            });
        }
        received += frame.len();
        if eof && received != total {
            return Err(mismatch());
        }
        let mut data = &frame[..];
        loop {
            let n = (BATCH - pending.len()).min(data.len());
            pending.extend_from_slice(&data[..n]);
            data = &data[n..];
            if !eof && (pending.len() < BATCH || first * CHUNK_SIZE + pending.len() == total) {
                break;
            }

            let mut tx = app.pool.begin().await?;
            operations::guard(
                &mut tx,
                actor,
                registry::lookup("upload_bytes")?,
                &json!({}),
            )
            .await?;
            let upload = Staged::authorized(&mut tx, actor, id, true).await?;
            if upload.total_bytes as usize != total {
                return Err(mismatch());
            }
            upload.put_batch(&mut tx, first, &pending).await?;
            if eof {
                let result = upload.status(&mut tx, actor).await?;
                operations::commit(tx).await?;
                return Ok(result);
            }
            operations::commit(tx).await?;
            first += pending.len() / CHUNK_SIZE;
            pending.clear();
            if data.is_empty() {
                break;
            }
        }
    }
}

pub(super) async fn verify(
    db: &mut PgConnection,
    actor: &Actor,
    id: Uuid,
    project: Uuid,
    parent: Option<Uuid>,
    target: Option<Uuid>,
    prepared: Option<&Prepared>,
) -> Result<()> {
    let upload = Staged::fetch(db, actor, id, true).await?;
    if upload.project_id != project || upload.target_page_id != target || upload.parent_id != parent
    {
        return Err(Error::missing());
    }
    if !upload.sealed {
        return Err(Error::conflict(
            "upload_unsealed",
            "Seal this upload before submitting.",
        ));
    }
    if !prepared
        .is_some_and(|p| p.source == Source::Upload(id) && p.manifest.hash == upload.manifest_hash)
    {
        return Err(Error::conflict(
            "upload_incomplete",
            "Upload state changed. Check the handle and retry.",
        ));
    }
    Ok(())
}

pub(super) async fn consume(db: &mut PgConnection, id: Uuid, submission: Uuid) -> Result<()> {
    if sqlx::query(
        "UPDATE uploads SET consumed_by=$2 WHERE id=$1 AND consumed_by IS NULL
          AND sealed_at IS NOT NULL AND expires_at>clock_timestamp()",
    )
    .bind(id)
    .bind(submission)
    .execute(&mut *db)
    .await?
    .rows_affected()
        != 1
    {
        return Err(Error::conflict(
            "upload_expired",
            "The upload expired. Start a new upload.",
        ));
    }
    sqlx::query("DELETE FROM upload_chunks WHERE upload_id=$1")
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}
