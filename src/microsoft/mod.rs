//! Single-tenant Microsoft sign-in. Only this module contacts Microsoft.
//! Neither agent credentials nor ordinary authorization requests trigger refresh.
pub(crate) mod admin;
mod directory;
mod login;
mod provider;

#[cfg(test)]
mod tests;

use crate::{App, Error, Result};
use axum::{
    Router,
    routing::{get, post},
};
use chrono::{DateTime, Utc};
use provider::{Provider, Registration};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use tokio::sync::Notify;
use uuid::Uuid;

pub use directory::start_worker;

#[derive(Default)]
pub struct Microsoft {
    provider: Option<Provider>,
    pub(crate) wake: Notify,
}

impl Microsoft {
    pub fn from_env() -> Result<Self> {
        Ok(Self {
            provider: Provider::from_env()?,
            ..Self::default()
        })
    }

    fn require(&self) -> Result<&Provider> {
        self.provider.as_ref().ok_or_else(|| {
            Error::new(
                503,
                "microsoft_configuration_required",
                "Configure the Microsoft certificate, private key and flow key on the server.",
            )
        })
    }
}

pub fn routes() -> Router<App> {
    Router::new()
        .route("/auth/microsoft/start", get(login::start))
        .route("/auth/microsoft/callback", get(login::callback))
        .route_layer(axum::middleware::from_fn(login::browser_errors))
        .route("/api/v1/admin/directory/test", post(admin::test))
}

/// Check this instance's registration against the active site configuration
/// without a network request or exposing directory identifiers.
pub(crate) async fn configuration(app: &App, db: &mut PgConnection) -> Result<&'static str> {
    let site = Site::load(db, false).await?;
    if site.microsoft_enabled && site.registration(app).is_err() {
        return Ok("configuration_required");
    }
    Ok(site.source())
}

#[derive(sqlx::FromRow, Clone)]
struct Site {
    multi_user: bool,
    tenant_id: Option<Uuid>,
    client_id: Option<Uuid>,
    microsoft_enabled: bool,
    directory_enabled: bool,
    jit_provisioning: bool,
    flow_ttl_seconds: i32,
    max_pending_flows: i32,
    external_membership_ttl_seconds: Option<i32>,
    directory_refresh_interval_seconds: i32,
    directory_version: i64,
    directory_revision: i64,
    directory_key_hash: Option<Vec<u8>>,
}

impl Site {
    async fn load(db: &mut PgConnection, write: bool) -> Result<Self> {
        let sql = if write {
            "SELECT * FROM site WHERE singleton FOR UPDATE"
        } else {
            "SELECT * FROM site WHERE singleton FOR SHARE"
        };
        Ok(sqlx::query_as(sql).fetch_one(db).await?)
    }

    fn source(&self) -> &'static str {
        if self.directory_enabled {
            "graph"
        } else if self.microsoft_enabled {
            "claims"
        } else {
            "off"
        }
    }

    fn registration(&self, app: &App) -> Result<Registration> {
        if !self.multi_user || !self.microsoft_enabled {
            return Err(Error::missing());
        }
        let provider = app.microsoft.require()?;
        if !app.config.management_origin.starts_with("https://") {
            return Err(Error::bad(
                "Microsoft sign-in requires an HTTPS management origin.",
            ));
        }
        if self.directory_key_hash.as_deref() != Some(provider.fingerprint.as_slice()) {
            return Err(Error::new(
                503,
                "microsoft_configuration_changed",
                "Have a local administrator verify the updated certificate and save Microsoft settings.",
            ));
        }
        Ok(Registration {
            tenant: self.tenant_id.ok_or_else(Error::internal)?,
            client: self.client_id.ok_or_else(Error::internal)?,
        })
    }
}

/// Validate the local deployment without contacting Microsoft or changing
/// shared state. A misconfigured replica must never disable other replicas.
pub async fn check(app: &App) -> Result<()> {
    let site = Site::load(&mut *app.pool.acquire().await?, false).await?;
    if site.microsoft_enabled {
        site.registration(app)?;
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Mapping {
    object_id: Uuid,
    display_name: String,
    allow_sign_in: bool,
    enabled: bool,
}

async fn mappings(db: &mut PgConnection) -> Result<Vec<Mapping>> {
    let rows = sqlx::query_as::<_, (Uuid, String, bool, bool)>(
        "SELECT g.object_id,p.display_name,g.allow_sign_in,p.disabled_at IS NULL
         FROM entra_groups g JOIN principals p ON p.id=g.group_id ORDER BY g.object_id",
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(object_id, display_name, allow_sign_in, enabled)| Mapping {
                object_id,
                display_name,
                allow_sign_in,
                enabled,
            },
        )
        .collect())
}

fn enabled_groups(groups: &[Mapping]) -> Vec<Uuid> {
    groups
        .iter()
        .filter(|g| g.enabled)
        .map(|g| g.object_id)
        .collect()
}

fn retry_settings() -> Error {
    Error::conflict(
        "directory_changed",
        "Microsoft settings changed. Reload before trying again.",
    )
}

fn safe_name(name: &str) -> bool {
    !name.trim().is_empty() && name.chars().count() <= 200 && !name.chars().any(char::is_control)
}

fn callback_url(app: &App) -> String {
    format!("{}/auth/microsoft/callback", app.config.management_origin)
}

struct Observation {
    at: DateTime<Utc>,
    memberships: Vec<Uuid>,
    error: Option<&'static str>,
}
