//! On-demand administrator diagnostics and private aggregate health metrics.
//! Never return URLs, user identifiers, search terms or file contents.
use crate::{Actor, App, Error, Result};
use axum::{Json, http::header, response::IntoResponse};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs::File, time::Instant};
use tokio::sync::OnceCell;

// Match scripts/build-info even in a checkout without Git metadata. On Linux
// use the executing inode, including while an upgrade replaces the filename.
static EXECUTABLE: OnceCell<Option<String>> = OnceCell::const_new();

fn executable_digest() -> std::io::Result<String> {
    #[cfg(target_os = "linux")]
    let mut file = File::open("/proc/self/exe")?;
    #[cfg(not(target_os = "linux"))]
    let mut file = File::open(std::env::current_exe()?)?;
    let mut hash = Sha256::new();
    std::io::copy(&mut file, &mut hash)?;
    Ok(hex::encode(hash.finalize()))
}

pub(crate) async fn diagnostics(
    app: &App,
    db: &mut sqlx::PgConnection,
    actor: &Actor,
    input: &Value,
) -> Result<Value> {
    actor.require_admin()?;
    if input != &json!({}) {
        return Err(Error::bad("Diagnostics takes no parameters."));
    }
    let digest = EXECUTABLE
        .get_or_init(|| async {
            tokio::task::spawn_blocking(executable_digest)
                .await
                .ok()?
                .ok()
        })
        .await;
    let (migration, ready) = crate::postgres::state(&mut *db).await?;
    let microsoft = crate::microsoft::configuration(app, &mut *db).await?;
    let failures = if microsoft == "graph" {
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM entra_users WHERE last_error_code IS NOT NULL",
        )
        .fetch_one(db)
        .await?
    } else {
        0
    };
    Ok(json!({
        "version":env!("CARGO_PKG_VERSION"),"executable_sha256":digest,
        "migration":migration,"required_migration":crate::postgres::VERSION,
        "database_ready":ready,
        "microsoft":microsoft,"graph_failures":failures
    }))
}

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
    let (cache_hits, cache_misses, cache_bytes, cache_entries) = app.blobs.stats();
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({
            "database":storage,
            "pool":{"max":app.config.pool_size,"connections":app.pool.size(),
                "idle":app.pool.num_idle(),"acquire_us":wait_us},
            "blob_cache":{"hits":cache_hits,"misses":cache_misses,
                "bytes":cache_bytes,"entries":cache_entries}
        })),
    ))
}
