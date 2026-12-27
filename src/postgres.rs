//! PostgreSQL connection policy and the stopped, checksummed schema upgrade.
//! The server never runs migrations on a runtime connection.

use crate::{Error, Result};
use sha2::{Digest, Sha256};
use sqlx::{
    ConnectOptions, PgConnection, PgPool,
    postgres::{PgConnectOptions, PgPoolOptions, PgSslMode},
};
use std::time::Duration;
use uuid::Uuid;

const BASELINE: &[&str] = &[
    include_str!("../migrations/001_installation.sql"),
    include_str!("../migrations/002_identity.sql"),
    include_str!("../migrations/003_library.sql"),
    include_str!("../migrations/004_publishing.sql"),
    include_str!("../migrations/005_delivery.sql"),
    include_str!("../migrations/006_authority.sql"),
];
// Keep the atomic first installation fixed. Add each released migration after
// that point here so the minimum accepted ledger never moves with VERSION.
const UPGRADES: &[&str] = &[include_str!("../migrations/007_private_discards.sql")];
pub const VERSION: i64 = (BASELINE.len() + UPGRADES.len()) as i64;
const CATALOG: &str = include_str!("postgres/catalog.sql");

fn migration_manifest() -> Vec<&'static str> {
    [BASELINE, UPGRADES].concat()
}

fn incompatible(reason: &str) -> Error {
    Error::new(503, "database_incompatible", reason)
}

pub async fn connect(url: &str) -> Result<PgPool> {
    connect_with_limit(url, 8).await
}

pub fn options(url: &str) -> Result<PgConnectOptions> {
    let invalid = || Error::bad("Invalid PostgreSQL connection settings");
    let address = url::Url::parse(url).map_err(|_| invalid())?;
    if !matches!(address.scheme(), "postgres" | "postgresql")
        || address.username().is_empty()
        || address.path().trim_start_matches('/').is_empty()
        || address.host_str().is_none()
        || address.fragment().is_some()
        || address.query_pairs().any(|(key, value)| {
            !matches!(
                key.as_ref(),
                "sslmode" | "sslrootcert" | "sslcert" | "sslkey"
            ) && !(key == "host" && value.starts_with('/'))
        })
    {
        return Err(invalid());
    }
    let options: PgConnectOptions = url.parse().map_err(|_| invalid())?;
    if options.get_options().is_some() {
        return Err(invalid());
    }
    if options.get_socket().is_none() {
        // SQLx 0.9 resolves TCP connections through PGHOSTADDR even if the URL
        // supplies an explicit host. Keep the endpoint in the reviewed URL.
        if std::env::var_os("PGHOSTADDR").is_some_and(|value| !value.is_empty()) {
            return Err(Error::bad("Unset PGHOSTADDR for Pages TCP connections"));
        }
        if !matches!(options.get_ssl_mode(), PgSslMode::VerifyFull) {
            return Err(Error::bad(
                "PostgreSQL TCP connections require sslmode=verify-full",
            ));
        }
    }
    Ok(options
        .application_name("pages")
        .options([
            ("search_path", "pg_catalog,pages,pg_temp"),
            ("statement_timeout", "30s"),
            ("lock_timeout", "5s"),
            ("idle_in_transaction_session_timeout", "30s"),
            ("timezone", "UTC"),
        ])
        .disable_statement_logging())
}

pub async fn connect_with_limit(url: &str, limit: u32) -> Result<PgPool> {
    if !(1..=256).contains(&limit) {
        return Err(Error::bad("Database pool limit must be between 1 and 256"));
    }
    let options = options(url)?;
    Ok(PgPoolOptions::new()
        .max_connections(limit)
        .acquire_timeout(Duration::from_secs(10))
        .idle_timeout(Duration::from_secs(300))
        .max_lifetime(Duration::from_secs(1800))
        .connect_with(options)
        .await?)
}

async fn check_endpoint(db: &mut PgConnection, owner: bool) -> Result<()> {
    let accepted: bool = sqlx::query_scalar(
        "SELECT current_user = $1 AND session_user = current_user
        AND current_setting('server_version_num')::int >= 160000
        AND current_setting('server_encoding') = 'UTF8'
        AND current_setting('client_encoding') = 'UTF8'
        AND current_setting('transaction_read_only') = 'off' AND NOT pg_is_in_recovery()
        AND (SELECT count(*) = 3 FROM pg_roles WHERE rolname IN
            ('pages_runtime','pages_owner','pages_maintenance') AND NOT rolsuper
            AND NOT rolcreatedb AND NOT rolcreaterole AND NOT rolreplication AND NOT rolbypassrls
            AND rolcanlogin = (rolname <> 'pages_maintenance'))
        AND NOT EXISTS (SELECT FROM pg_auth_members
            WHERE member IN ('pages_runtime'::regrole,'pages_maintenance'::regrole))
        AND NOT has_database_privilege('pages_runtime',current_database(),'CREATE')
        AND pg_has_role('pages_owner','pages_maintenance','SET')",
    )
    .bind(if owner {
        "pages_owner"
    } else {
        "pages_runtime"
    })
    .fetch_one(db)
    .await?;
    if !accepted {
        return Err(incompatible(
            "Expected a writable UTF-8 PostgreSQL 16+ database with the documented Pages roles",
        ));
    }
    Ok(())
}

async fn validate_ledger(
    db: &mut PgConnection,
    migrations: &[&str],
    complete: bool,
) -> Result<usize> {
    let rows: Vec<(i64, Vec<u8>, Vec<u8>)> = sqlx::query_as(
        "SELECT version,checksum,catalog_hash FROM pages.installed_schema ORDER BY version LIMIT $1",
    ).bind(migrations.len() as i64 + 1).fetch_all(&mut *db).await?;
    if rows.is_empty()
        || rows.len() > migrations.len()
        || (complete && rows.len() != migrations.len())
        || rows
            .iter()
            .zip(migrations)
            .enumerate()
            .any(|(index, ((n, checksum, _), sql))| {
                *n != (index + 1) as i64 || *checksum != Sha256::digest(sql.as_bytes()).to_vec()
            })
    {
        return Err(incompatible(
            "Missing, incompatible or changed database migration",
        ));
    }
    let current: Vec<u8> = sqlx::query_scalar(CATALOG).fetch_one(db).await?;
    if rows
        .last()
        .is_none_or(|(_, _, recorded)| *recorded != current)
    {
        return Err(incompatible(
            "Database catalog differs from the installed migration",
        ));
    }
    Ok(rows.len())
}

async fn check_invariants(db: &mut PgConnection) -> Result<()> {
    let valid: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT FROM pg_extension WHERE extname = 'pg_trgm'
            AND extnamespace = 'pages'::regnamespace)
         AND NOT has_schema_privilege('pages_runtime','pages','CREATE')
         AND NOT has_schema_privilege('pages_maintenance','pages','CREATE')
         AND NOT has_table_privilege('pages_runtime','pages.schema_migrations','SELECT')
         AND NOT has_table_privilege('pages_runtime','pages.recovery_operators','SELECT')
         AND NOT has_table_privilege('pages_runtime','pages.recovery_operators','INSERT')
         AND NOT has_column_privilege('pages_runtime','pages.site','multi_user','UPDATE')
         AND has_column_privilege('pages_runtime','pages.site','allow_team_activation','UPDATE')
         AND EXISTS (SELECT FROM pages.site WHERE singleton AND (multi_user OR (
            (SELECT count(*) FROM pages.users) <= 1
            AND NOT EXISTS (SELECT FROM pages.users u JOIN pages.principals p USING(id)
                WHERE NOT u.administrator OR u.local_login IS NULL OR p.disabled_at IS NOT NULL)
            AND (SELECT count(*) FROM pages.users) = (SELECT count(*) FROM pages.projects)
            AND NOT EXISTS (SELECT FROM pages.projects WHERE shared OR suspended_at IS NOT NULL)
            AND NOT EXISTS (SELECT FROM pages.groups)
            AND NOT EXISTS (SELECT FROM pages.item_grants)
            AND NOT EXISTS (SELECT FROM pages.share_links WHERE restricted)
         )))",
    )
    .fetch_one(db)
    .await?;
    if valid {
        Ok(())
    } else {
        Err(incompatible(
            "Database extensions, privileges or single-user data are inconsistent",
        ))
    }
}

pub async fn migrate(pool: &PgPool) -> Result<()> {
    migrate_to(pool, &migration_manifest()).await
}

async fn migrate_to(pool: &PgPool, migrations: &[&'static str]) -> Result<()> {
    let mut db = pool.begin().await?;
    check_endpoint(&mut db, true).await?;
    sqlx::query("SELECT pg_advisory_xact_lock(174468923, 1)")
        .execute(&mut *db)
        .await?;
    let fresh: bool = sqlx::query_scalar("SELECT to_regnamespace('pages') IS NULL")
        .fetch_one(&mut *db)
        .await?;
    let applied = if fresh {
        0
    } else {
        // A partial initial baseline cannot result from this atomic installer.
        let n = validate_ledger(&mut db, migrations, false).await?;
        if n < BASELINE.len() {
            return Err(incompatible("Incomplete initial installation"));
        }
        n
    };
    for (index, &sql) in migrations.iter().enumerate().skip(applied) {
        sqlx::query("SET LOCAL search_path = pages,pg_temp")
            .execute(&mut *db)
            .await?;
        sqlx::raw_sql(sql).execute(&mut *db).await?;
        sqlx::query("SET LOCAL search_path = pg_catalog,pages,pg_temp")
            .execute(&mut *db)
            .await?;
        let catalog: Vec<u8> = sqlx::query_scalar(CATALOG).fetch_one(&mut *db).await?;
        sqlx::query(
            "INSERT INTO pages.schema_migrations(version,checksum,operation_id,catalog_hash)
                     VALUES ($1,$2,$3,$4)",
        )
        .bind(index as i64 + 1)
        .bind(Sha256::digest(sql.as_bytes()).to_vec())
        .bind(Uuid::new_v4())
        .bind(catalog)
        .execute(&mut *db)
        .await?;
    }
    validate_ledger(&mut db, migrations, true).await?;
    check_invariants(&mut db).await?;
    db.commit().await?;
    Ok(())
}

async fn verify_as(pool: &PgPool, owner: bool, migrations: &[&str]) -> Result<()> {
    let mut db = pool
        .begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ")
        .await?;
    check_endpoint(&mut db, owner).await?;
    validate_ledger(&mut db, migrations, true).await?;
    check_invariants(&mut db).await?;
    db.commit().await?;
    Ok(())
}

/// Run at service startup, before accepting connections.
pub async fn verify(pool: &PgPool) -> Result<()> {
    verify_as(pool, false, &migration_manifest()).await
}

pub async fn verify_owner(pool: &PgPool) -> Result<()> {
    verify_as(pool, true, &migration_manifest()).await
}

/// Use the same actual schema and writability test for readiness and diagnostics.
pub(crate) async fn state<'a>(
    db: impl sqlx::Executor<'a, Database = sqlx::Postgres>,
) -> Result<(i64, bool)> {
    Ok(sqlx::query_as(
        "SELECT coalesce(max(version), 0), current_user = 'pages_runtime'
        AND current_setting('transaction_read_only') = 'off' AND NOT pg_is_in_recovery()
        AND count(*) = $1 AND coalesce(max(version), 0) = $1 FROM pages.installed_schema",
    )
    .bind(VERSION)
    .fetch_one(db)
    .await?)
}

/// The full catalog is checked at startup. Routine probes never scan user data.
pub async fn ready(pool: &PgPool) -> bool {
    matches!(state(pool).await, Ok((_, true)))
}

#[cfg(test)]
#[path = "../tests/support/postgres.rs"]
pub(crate) mod fixture;
#[cfg(test)]
mod upgrade_test;
