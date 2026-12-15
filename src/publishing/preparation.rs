use super::{
    package::{self, Entry, Manifest},
    *,
};
use crate::digest;
use serde_json::json;
use sqlx::Row;
use std::collections::BTreeMap;
use tokio::sync::{Semaphore, SemaphorePermit};

// Large uploads and saved submissions can each materialize 25 MiB. Keep the
// permit through validation and the protected write so lock waits cannot leave an
// unbounded number of complete packages resident.
static LARGE_PACKAGES: Semaphore = Semaphore::const_new(4);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Source {
    Inline,
    Upload(Uuid),
    Stored(Uuid),
}

/// Checked, bounded bytes and their inert projection. A prepared package
/// authorizes nothing. Recheck the bound source under the write locks.
pub struct Prepared {
    _slot: Option<SemaphorePermit<'static>>,
    pub(super) source: Source,
    pub(super) manifest: Manifest,
    pub(super) bytes: Vec<u8>,
    pub(super) warnings: Vec<String>,
    pub(super) body: Option<index::Projection>,
}

impl Prepared {
    fn checked(
        slot: Option<SemaphorePermit<'static>>,
        source: Source,
        manifest: Manifest,
        bytes: Vec<u8>,
        index_text: bool,
    ) -> Result<Self> {
        if manifest.size != bytes.len() {
            return Err(Error::conflict(
                "upload_incomplete",
                "Upload all chunks before sealing.",
            ));
        }
        let mut offset = 0;
        let mut warnings = Vec::new();
        let mut html = Vec::new();
        for file in &manifest.entries {
            let file_bytes = &bytes[offset..offset + file.size];
            if hex::encode(digest(file_bytes)) != file.sha256 {
                return Err(Error::bad(
                    "A file digest differs from the upload manifest. Start a new upload.",
                ));
            }
            offset += file.size;
            let mime = media_type(&file.path)?;
            if package::is_text(mime) {
                let text = std::str::from_utf8(file_bytes)
                    .map_err(|_| Error::bad("Use UTF-8 for text documents and scripts."))?;
                if text.contains('\0') {
                    return Err(Error::bad("Text files cannot contain null characters."));
                }
                if matches!(
                    mime,
                    "text/html" | "text/javascript" | "text/css" | "image/svg+xml"
                ) {
                    package::lint(&file.path, text, &mut warnings);
                }
                if mime == "text/html" && index_text {
                    if file.path == "index.html" {
                        html.insert(0, file_bytes);
                    } else {
                        html.push(file_bytes);
                    }
                }
            }
        }
        let body = index_text.then(|| index::project(html));
        Ok(Self {
            _slot: slot,
            source,
            manifest,
            bytes,
            warnings,
            body,
        })
    }
    pub(super) async fn pin(&self, db: &mut PgConnection) -> Result<()> {
        const INSERT_BATCH_BYTES: usize = 2 * 1024 * 1024;
        let mut unique: BTreeMap<Vec<u8>, &[u8]> = BTreeMap::new();
        let mut offset = 0;
        for file in &self.manifest.entries {
            let hash = hex::decode(&file.sha256).map_err(|_| Error::internal())?;
            unique.insert(hash, &self.bytes[offset..offset + file.size]);
            offset += file.size;
        }
        // Keep digests in ascending bytea order to match collect_blobs' lock order.
        let mut remaining: Vec<Vec<u8>> = unique.keys().cloned().collect();
        for _ in 0..3 {
            if remaining.is_empty() {
                return Ok(());
            }
            let pinned: Vec<(Vec<u8>, bool)> = sqlx::query_as(
                "WITH ordered AS (
                     SELECT digest FROM unnest($1::bytea[]) WITH ORDINALITY AS t(digest, ord)
                     ORDER BY ord OFFSET 0
                 )
                 SELECT digest::bytea, pin_blob(digest) FROM ordered",
            )
            .bind(&remaining)
            .fetch_all(&mut *db)
            .await?;
            let missing: Vec<Vec<u8>> = pinned
                .into_iter()
                .filter_map(|(digest, ok)| (!ok).then_some(digest))
                .collect();
            if missing.is_empty() {
                return Ok(());
            }
            // Insert missing blobs in bounded batches while preserving digest order.
            // Any row that hits ON CONFLICT DO NOTHING (raced with another uploader)
            // remains for the next attempt to take a fresh key-share lock via pin_blob.
            let mut conflicts = Vec::new();
            let mut idx = 0;
            while idx < missing.len() {
                let mut batch_digests = Vec::new();
                let mut batch_bytes = Vec::new();
                let mut batch_size = 0usize;
                while idx < missing.len() {
                    let digest = &missing[idx];
                    let bytes = unique[digest];
                    if !batch_digests.is_empty()
                        && batch_size.saturating_add(bytes.len()) > INSERT_BATCH_BYTES
                    {
                        break;
                    }
                    batch_digests.push(digest.clone());
                    batch_bytes.push(bytes);
                    batch_size = batch_size.saturating_add(bytes.len());
                    idx += 1;
                }
                let inserted: Vec<Vec<u8>> = sqlx::query_scalar(
                    "INSERT INTO blobs(digest,bytes)
                     SELECT d, b
                     FROM unnest($1::bytea[], $2::bytea[]) AS t(d, b)
                     ON CONFLICT DO NOTHING
                     RETURNING digest::bytea",
                )
                .bind(&batch_digests)
                .bind(&batch_bytes)
                .fetch_all(&mut *db)
                .await?;
                if inserted.len() != batch_digests.len() {
                    let inserted_set: std::collections::HashSet<&[u8]> =
                        inserted.iter().map(Vec::as_slice).collect();
                    for digest in batch_digests {
                        if !inserted_set.contains(digest.as_slice()) {
                            conflicts.push(digest);
                        }
                    }
                }
            }
            remaining = conflicts;
        }
        if remaining.is_empty() {
            Ok(())
        } else {
            Err(Error::unavailable())
        }
    }
}

/// CPU-intensive checks and indexing happen before the operation transaction.
/// A missing staged handle or changed state may indicate a prior commit.
/// Defer those errors to the transaction so its receipt can still replay.
pub async fn prepare(
    app: &App,
    actor: &Actor,
    op: &str,
    input: &Value,
) -> Result<Option<Prepared>> {
    if !matches!(
        op,
        "create_page"
            | "update_page"
            | "editor_save"
            | "seal_upload"
            | "restore_revision"
            | "editor_get"
            | "editor_submit"
            | "publish"
            | "review"
    ) {
        return Ok(None);
    }
    if matches!(
        op,
        "editor_save" | "editor_get" | "editor_submit" | "publish" | "review"
    ) {
        actor.require_session()?;
    }
    require_scope(actor, "submit")?;
    let slot = if input.get("files").is_none() {
        Some(
            LARGE_PACKAGES
                .acquire()
                .await
                .map_err(|_| Error::unavailable())?,
        )
    } else {
        None
    };
    let index_text: bool = sqlx::query_scalar("SELECT index_text FROM site")
        .fetch_one(&app.pool)
        .await?;
    let extract = index_text
        && matches!(
            op,
            "create_page" | "update_page" | "restore_revision" | "publish"
        );
    let (source, manifest, data) = if let Some(files) = input.get("files") {
        if input.get("upload_id").is_some() {
            return Err(Error::bad("Choose files or upload_id."));
        }
        let (manifest, data) = package::inline(parse(files)?)?;
        (Source::Inline, manifest, data)
    } else if let Some(id) = input.get("upload_id") {
        let id: Uuid = parse(id)?;
        let Some((manifest, data)) = upload_data(app, actor, id, op == "seal_upload").await? else {
            return Ok(None);
        };
        (Source::Upload(id), manifest, data)
    } else {
        let package: Option<Uuid> = if op == "restore_revision" {
            require_scope(actor, "source")?;
            let page: Uuid = parse(&input["page_id"])?;
            let revision: i64 = parse(&input["revision"])?;
            sqlx::query_scalar(
                "SELECT s.package_id FROM publications p JOIN items i ON p.page_id=i.id
                JOIN submissions s ON p.submission_id=s.id WHERE p.page_id=$1 AND p.revision_no=$2
                AND ($3 OR i.project_id=ANY($4)) AND item_role($5,i.project_id,i.id)>=3
                AND NOT EXISTS(SELECT 1 FROM withdrawals WHERE package_id=s.package_id)",
            )
            .bind(page)
            .bind(revision)
            .bind(actor.session)
            .bind(&actor.projects)
            .bind(actor.user_id)
            .fetch_optional(&app.pool)
            .await?
        } else if matches!(op, "editor_get" | "editor_submit" | "publish" | "review") {
            let id: Uuid = parse(&input["submission_id"])?;
            sqlx::query_scalar(
                "SELECT s.package_id FROM submissions s JOIN items i ON s.page_id=i.id
                JOIN credentials c ON s.submitted_by=c.id
                WHERE s.id=$1
                  AND NOT (s.state='superseded' AND s.review_reason='editor' AND s.review_requested_at IS NULL)
                  AND (c.user_id=$2 AND item_role($2,i.project_id,i.id)>=2
                  OR (s.state<>'working' AND item_role($2,i.project_id,i.id)>=3))
                AND NOT EXISTS(SELECT 1 FROM withdrawals WHERE package_id=s.package_id)",
            )
            .bind(id)
            .bind(actor.user_id)
            .fetch_optional(&app.pool)
            .await?
        } else {
            return Err(Error::bad("Choose files or upload_id."));
        };
        let Some(id) = package else { return Ok(None) };
        let rows=sqlx::query("SELECT path,encode(f.digest,'hex') AS sha256,b.bytes
            FROM package_files f JOIN blobs b USING(digest) WHERE f.package_id=$1 ORDER BY path COLLATE \"C\"")
            .bind(id).fetch_all(&app.pool).await?;
        if rows.is_empty() {
            return Ok(None);
        }
        let mut entries = Vec::with_capacity(rows.len());
        let mut data = Vec::new();
        for row in rows {
            let file: &[u8] = row.try_get("bytes")?;
            entries.push(Entry {
                path: row.try_get("path")?,
                size: file.len(),
                sha256: row.try_get("sha256")?,
            });
            data.extend_from_slice(file);
        }
        (Source::Stored(id), Manifest::checked(entries)?, data)
    };
    tokio::task::spawn_blocking(move || Prepared::checked(slot, source, manifest, data, extract))
        .await
        .map_err(|_| Error::internal())?
        .map(Some)
}

async fn upload_data(
    app: &App,
    actor: &Actor,
    id: Uuid,
    sealing: bool,
) -> Result<Option<(Manifest, Vec<u8>)>> {
    let row=sqlx::query("SELECT manifest,total_bytes,project_id,coalesce(
              (SELECT string_agg(c.bytes,''::bytea ORDER BY c.chunk_no) FROM upload_chunks c
               WHERE c.upload_id=u.id),''::bytea) AS data
         FROM uploads u WHERE id=$1 AND credential_id=$2 AND user_id=$3
           AND ($4 OR sealed_at IS NOT NULL) AND consumed_by IS NULL AND expires_at>clock_timestamp()")
        .bind(id).bind(actor.credential_id).bind(actor.user_id).bind(sealing)
        .fetch_optional(&app.pool).await?;
    let Some(row) = row else { return Ok(None) };
    if !actor.allows(row.try_get("project_id")?) {
        return Ok(None);
    }
    let bytes: Vec<u8> = row.try_get("data")?;
    if bytes.len() as i64 != row.try_get::<i64, _>("total_bytes")? {
        return Ok(None);
    }
    let manifest: Value = row.try_get("manifest")?;
    Ok(Some((Manifest::checked(parse(&manifest)?)?, bytes)))
}

pub(super) fn with_receipt(mut value: Value, operation: Uuid, warnings: &[String]) -> Value {
    value["operation_id"] = json!(operation);
    value["warnings"] = json!(warnings);
    value
}
