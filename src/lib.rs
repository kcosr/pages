pub(crate) mod audit;
pub mod config;
mod error;
pub use config::Config;
pub use error::{Error, Result};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use jiff_sqlx::Timestamp;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::PgConnection;
use unicode_casefold::UnicodeCaseFold;
use unicode_normalization::UnicodeNormalization;
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq)]
pub struct Actor {
    pub user_id: Uuid,
    pub credential_id: Uuid,
    pub session: bool,
    pub oauth: Option<String>,
    pub admin: bool,
    pub multi_user: bool,
    pub scopes: Vec<String>,
    pub projects: Vec<Uuid>,
    pub login_at: Timestamp,
}
impl Actor {
    pub fn has(&self, scope: &str) -> bool {
        self.session || self.scopes.iter().any(|s| s == scope)
    }
    pub fn allows(&self, project: Uuid) -> bool {
        self.session || self.projects.contains(&project)
    }
    pub fn require_session(&self) -> Result<()> {
        self.session.then_some(()).ok_or_else(Error::forbidden)
    }
    pub fn require_admin(&self) -> Result<()> {
        self.require_session()?;
        self.admin.then_some(()).ok_or_else(Error::forbidden)
    }
    pub fn require_multi(&self) -> Result<()> {
        self.multi_user.then_some(()).ok_or_else(Error::missing)
    }
    pub fn require_fresh(&self) -> Result<()> {
        self.require_session()?;
        if self.login_at.to_jiff() < jiff::Timestamp::now() - jiff::SignedDuration::from_mins(5) {
            return Err(Error::new(
                403,
                "reauthenticate",
                "Sign in again and repeat this action within five minutes.",
            ));
        }
        Ok(())
    }
}
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    None,
    Viewer,
    Editor = 3,
    Owner = 4,
}

pub fn digest(bytes: &[u8]) -> Vec<u8> {
    Sha256::digest(bytes).to_vec()
}
pub fn secret() -> String {
    URL_SAFE_NO_PAD.encode(rand::random::<[u8; 32]>())
}
pub fn title_key(title: &str) -> Result<String> {
    if title.is_empty() || title.chars().count() > 180 || title.chars().any(char::is_control) {
        return Err(Error::bad(
            "Use 1–180 characters without control characters.",
        ));
    }
    let key: String = title
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .nfc()
        .case_fold()
        .nfc()
        .collect();
    if key.is_empty() || key.chars().count() > 540 {
        return Err(Error::bad("Choose a nonempty title."));
    }
    Ok(key)
}
pub fn parse<T: DeserializeOwned>(input: &Value) -> Result<T> {
    T::deserialize(input).map_err(Into::into)
}

pub async fn audit(
    db: &mut PgConnection,
    actor: Option<&Actor>,
    operation_id: Option<Uuid>,
    event: &str,
    details: &Value,
) -> Result<()> {
    sqlx::query("INSERT INTO audit_events(actor_id,credential_id,operation_id,event,details) VALUES($1,$2,$3,$4,$5)")
        .bind(actor.map(|a|a.user_id)).bind(actor.map(|a|a.credential_id)).bind(operation_id).bind(event).bind(details).execute(db).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stable_title_keys() {
        assert_eq!(
            title_key("  Straße    Café ").unwrap(),
            title_key("STRASSE Cafe\u{301}").unwrap()
        );
        for invalid in ["", "  ", "\u{0}"] {
            assert!(title_key(invalid).is_err());
        }
    }
    #[test]
    fn clean_errors() {
        let err = serde_json::from_str::<u32>("\"sensitive\"").unwrap_err();
        assert!(!Error::from(err).message.contains("sensitive"));
    }
}

pub mod contracts;
pub mod postgres;
pub mod shell;

#[cfg(test)]
extern crate self as pages;
pub mod cli;
pub mod library;
pub mod publishing;

#[derive(Clone)]
pub struct App {
    pub pool: sqlx::PgPool,
    pub config: std::sync::Arc<Config>,
    pub microsoft: std::sync::Arc<microsoft::Microsoft>,
    pub blobs: std::sync::Arc<viewer::BlobCache>,
}

impl App {
    pub fn test(pool: sqlx::PgPool) -> Self {
        Self::test_config(pool, Config::test())
    }
    pub fn test_config(pool: sqlx::PgPool, config: Config) -> Self {
        Self {
            pool,
            config: config.into(),
            microsoft: Default::default(),
            blobs: Default::default(),
        }
    }
}
pub mod auth;
pub mod microsoft;

pub mod account;
mod oauth;
pub mod operations;
pub mod registry;
pub mod sharing;
pub use operations::execute;
pub mod mcp;
mod monitor;
pub mod operator;
pub mod people;
pub mod recovery;
pub mod server;
pub mod viewer;
