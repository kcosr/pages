//! Aggregate only on an explicit request to the loopback health listener.
//! Never return URLs, identifiers, search terms or file contents.
use crate::{App, Result};
use axum::{Json, http::header, response::IntoResponse};
use serde_json::{Value, json};
use std::time::Instant;

pub(crate) async fn metrics(app: App) -> Result<impl IntoResponse> {
    let start = Instant::now();
    let mut connection = app.pool.acquire().await?;
    let wait_us = start.elapsed().as_micros() as u64;
    let storage:Value=sqlx::query_scalar(
        "WITH sizes AS (SELECT octet_length(b.bytes)::bigint AS bytes,
           EXISTS(SELECT FROM package_files f WHERE f.digest=b.digest) AS retained FROM blobs b)
         SELECT jsonb_build_object(
           'retained_blob_bytes',coalesce(sum(bytes) FILTER (WHERE retained),0),
           'orphan_blob_bytes',coalesce(sum(bytes) FILTER (WHERE NOT retained),0),
           'logical_package_bytes',(SELECT coalesce(sum(octet_length(b.bytes)::bigint),0) FROM blobs b JOIN package_files f USING(digest)),
           'staged_bytes',(SELECT coalesce(sum(octet_length(bytes)),0) FROM upload_chunks),
           'reserved_bytes',(SELECT coalesce(sum(total_bytes),0) FROM uploads WHERE consumed_by IS NULL AND expires_at>now()),
           'pending_reviews',(SELECT count(*) FROM submissions WHERE state='pending'),
           'oldest_pending_seconds',(SELECT coalesce(extract(epoch FROM now()-min(submitted_at))::bigint,0) FROM submissions WHERE state='pending'),
           'library_items',(SELECT count(*) FROM items WHERE listed AND trash_id IS NULL),
           'indexed_pages',(SELECT count(*) FROM page_text),
           'index_failures',(SELECT count(*) FROM page_text_errors),
           'directory_refresh_due',(SELECT count(*) FROM entra_users WHERE next_refresh_at<=now() AND blocked_at IS NULL),
           'directory_failures',(SELECT count(*) FROM entra_users WHERE last_error_code IS NOT NULL),
           'expired_claims',(SELECT count(*) FROM entra_users WHERE observation_source='claims' AND valid_until<=now())
         ) FROM sizes")
        .fetch_one(&mut *connection).await?;
    drop(connection);
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({
            "database":storage,"pool":{"max":app.config.pool_size,"connections":app.pool.size(),
            "idle":app.pool.num_idle(),"acquire_us":wait_us}
        })),
    ))
}
