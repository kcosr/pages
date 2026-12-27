use crate::{Actor, App, Error, Result, digest};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as BASE64};
use hmac::{Hmac, Mac};
use jiff_sqlx::Timestamp;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use sha2::Sha256;
use uuid::Uuid;

/// Domain-separated MACs bind both pagination and short-lived previews to this
/// credential. No sensitive request text or hidden audience appears on the wire.
pub(crate) fn signer(
    app: &App,
    actor: &Actor,
    purpose: &str,
    context: &Value,
) -> Result<Hmac<Sha256>> {
    let mut mac = Hmac::<Sha256>::new_from_slice(app.config.cursor_key.as_bytes())
        .map_err(|_| Error::internal())?;
    mac.update(b"pages.library.v1");
    mac.update(actor.user_id.as_bytes());
    mac.update(actor.credential_id.as_bytes());
    mac.update(&digest(&serde_json::to_vec(&(
        &actor.projects,
        &actor.scopes,
    ))?));
    mac.update(&digest(purpose.as_bytes()));
    mac.update(&digest(&serde_json::to_vec(context)?));
    Ok(mac)
}

pub(crate) fn encode<T: Serialize>(mut mac: Hmac<Sha256>, value: &T) -> Result<String> {
    let bytes = serde_json::to_vec(value)?;
    mac.update(&bytes);
    Ok(format!(
        "{}.{}",
        BASE64.encode(bytes),
        BASE64.encode(mac.finalize().into_bytes())
    ))
}

pub(crate) fn decode<T: DeserializeOwned>(mut mac: Hmac<Sha256>, text: &str) -> Option<T> {
    if text.len() > 8192 {
        return None;
    }
    let (body, tag) = text.split_once('.')?;
    let bytes = BASE64.decode(body).ok()?;
    mac.update(&bytes);
    mac.verify_slice(&BASE64.decode(tag).ok()?).ok()?;
    serde_json::from_slice(&bytes).ok()
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, sqlx::FromRow)]
pub(super) struct Key {
    pub tier: i32,
    pub score: i32,
    pub title_key: String,
    pub id: Uuid,
    pub at: Option<Timestamp>,
}

pub(super) struct Pagination {
    pub start: Option<Key>,
    pub limit: i64,
    signer: Hmac<Sha256>,
}

impl Pagination {
    pub fn new(
        app: &App,
        actor: &Actor,
        operation: &str,
        context: Value,
        limit: Option<i64>,
        cursor: Option<&str>,
    ) -> Result<Self> {
        let signer = signer(app, actor, operation, &context)?;
        let start = cursor
            .map(|token| {
                decode(signer.clone(), token)
                    .ok_or_else(|| Error::bad("Invalid cursor. Start again with the same filters."))
            })
            .transpose()?;
        Ok(Self {
            start,
            limit: limit.unwrap_or(50).clamp(1, 100),
            signer,
        })
    }

    pub fn finish<T>(
        self,
        rows: &mut Vec<T>,
        key: impl FnOnce(&T) -> Key,
    ) -> Result<Option<String>> {
        if rows.len() <= self.limit as usize {
            return Ok(None);
        }
        rows.truncate(self.limit as usize);
        encode(self.signer, &key(rows.last().ok_or_else(Error::internal)?)).map(Some)
    }
}

pub(crate) fn issue(app: &App, actor: &Actor, impact: &Value) -> Result<String> {
    let mac = signer(app, actor, "confirm", impact)?;
    encode(mac, &(jiff::Timestamp::now().as_second() + 300))
}

pub(crate) fn verify(app: &App, actor: &Actor, impact: &Value, token: &str) -> Result<()> {
    let mac = signer(app, actor, "confirm", impact)?;
    if decode::<i64>(mac, token)
        .is_some_and(|deadline| deadline > jiff::Timestamp::now().as_second())
    {
        return Ok(());
    }
    Err(Error::conflict(
        "preview_stale",
        "The preview changed or expired. Review it again.",
    ))
}
