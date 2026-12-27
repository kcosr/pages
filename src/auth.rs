//! Browser sessions, optional manual API tokens and delegated OAuth access.
use crate::{Actor, App, Error, Result, audit, digest, secret};
use argon2::{
    Argon2, PasswordHasher, PasswordVerifier,
    password_hash::{PasswordHash, SaltString, rand_core::OsRng},
};
use axum::http::{HeaderMap, header};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use hmac::{Hmac, Mac};
use jiff_sqlx::Timestamp;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::Sha256;
use sqlx::{PgConnection, PgPool};
use std::{
    net::IpAddr,
    sync::{LazyLock, Mutex},
    time::Duration,
};
use tokio::sync::{Semaphore, SemaphorePermit};
use uuid::Uuid;

const SESSION: &str = "__Host-pages";
pub const LOGOUT: &str = "__Host-pages=; Max-Age=0; Secure; HttpOnly; SameSite=Lax; Path=/";
static HASHES: LazyLock<Semaphore> = LazyLock::new(|| Semaphore::new(4));

fn csrf(raw: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(raw.as_bytes()).expect("valid HMAC key");
    mac.update(b"pages/csrf/v1");
    URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes())
}
pub fn cookie(headers: &HeaderMap) -> Result<Option<&str>> {
    let mut val = None;
    for h in headers.get_all(header::COOKIE) {
        let cookies = h.to_str().map_err(|_| Error::unauthorized())?;
        for part in cookies.split(';') {
            if let Some((name, value)) = part.trim().split_once('=')
                && name == SESSION
            {
                if val.is_some() || value.is_empty() {
                    return Err(Error::unauthorized());
                }
                val = Some(value)
            }
        }
    }
    Ok(val)
}
pub fn origin(app: &App, headers: &HeaderMap, required: bool) -> Result<()> {
    if headers.get_all(header::ORIGIN).iter().count() > 1 {
        return Err(Error::forbidden());
    }
    match headers.get(header::ORIGIN) {
        None if !required => Ok(()),
        Some(origin) if origin == app.config.management_origin.as_str() => Ok(()),
        _ => Err(Error::forbidden()),
    }
}
pub async fn hash_password(password: &str) -> Result<String> {
    if !(12..=1024).contains(&password.len()) || password.trim().is_empty() {
        return Err(Error::bad(
            "Use a password of at least 12 characters, up to 1024 bytes.",
        ));
    }
    let p = password.to_owned();
    let permit = HASHES.acquire().await.map_err(|_| Error::unavailable())?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        Argon2::default()
            .hash_password(p.as_bytes(), &SaltString::generate(&mut OsRng))
            .map(|h| h.to_string())
            .map_err(|_| Error::internal())
    })
    .await
    .map_err(|_| Error::internal())?
}
pub async fn check_password(hash: Option<String>, password: String) -> Result<()> {
    verify_password(hash, password, None).await
}

async fn verify_password(
    hash: Option<String>,
    password: String,
    delayed: Option<(PendingLogin, SemaphorePermit<'static>)>,
) -> Result<()> {
    let invalid = if delayed.is_some() {
        rate_limited
    } else {
        Error::unauthorized
    };
    if password.len() > 1024 {
        return Err(invalid());
    }
    let permit = HASHES.acquire().await.map_err(|_| Error::unavailable())?;
    let ok = tokio::task::spawn_blocking(move || {
        // A disconnected client cannot release capacity while Argon2 is running.
        let _permits = (permit, delayed);
        if let Some(hash) = hash
            && let Ok(encoded) = PasswordHash::new(&hash)
        {
            return Argon2::default()
                .verify_password(password.as_bytes(), &encoded)
                .is_ok();
        }
        let _ =
            Argon2::default().hash_password(password.as_bytes(), &SaltString::generate(&mut OsRng));
        false
    })
    .await
    .map_err(|_| Error::internal())?;
    ok.then_some(()).ok_or_else(invalid)
}

pub async fn create_user(
    db: &mut PgConnection,
    login: &str,
    display: &str,
    verifier: &str,
    admin: bool,
) -> Result<Uuid> {
    if display.trim().is_empty()
        || display.chars().count() > 200
        || login.is_empty()
        || login.len() > 64
        || !login.starts_with(|c: char| c.is_ascii_alphanumeric())
        || !login
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"_.-".contains(&c))
    {
        return Err(Error::bad(
            "Choose a name and a lowercase login using letters, digits, dots, dashes or underscores.",
        ));
    }
    let user = sqlx::query_scalar(
        "INSERT INTO principals(kind,display_name) VALUES('user',$1) RETURNING id",
    )
    .bind(display.trim())
    .fetch_one(&mut *db)
    .await?;
    sqlx::query(
        "INSERT INTO users(id,local_login,password_hash,administrator) VALUES($1,$2,$3,$4)",
    )
    .bind(user)
    .bind(login)
    .bind(verifier)
    .bind(admin)
    .execute(&mut *db)
    .await?;
    sqlx::query("INSERT INTO projects(name,owner_id,shared) VALUES('My pages',$1,false)")
        .bind(user)
        .execute(db)
        .await?;
    Ok(user)
}

pub async fn issue_session(db: &mut PgConnection, user: Uuid) -> Result<String> {
    let raw = secret();
    let count=sqlx::query("INSERT INTO credentials(user_id,kind,label,secret_hash,csrf_hash,security_version,expires_at)
      SELECT id,'session','Browser',$2,$3,security_version,now()+interval '8 hours' FROM users
      WHERE id=$1 AND EXISTS (SELECT FROM effective_principals($1) WHERE id=$1)")
      .bind(user).bind(digest(raw.as_bytes())).bind(digest(csrf(&raw).as_bytes())).execute(db).await?.rows_affected();
    if count != 1 {
        return Err(Error::unauthorized());
    }
    Ok(format!(
        "{SESSION}={raw}; Secure; HttpOnly; SameSite=Lax; Path=/; Max-Age=28800"
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Login {
    login: String,
    password: String,
}

fn rate_limited() -> Error {
    Error::new(
        429,
        "rate_limited",
        "Too many attempts. Wait a few minutes before trying again.",
    )
}

fn rate_bucket(purpose: &str, key: &str) -> Vec<u8> {
    digest(format!("pages/{purpose}/{key}").as_bytes())
}

pub(crate) async fn clear_login_window(db: &mut PgConnection, login: &str) -> Result<()> {
    sqlx::query("DELETE FROM rate_windows WHERE bucket=$1")
        .bind(rate_bucket("login", login))
        .execute(db)
        .await?;
    Ok(())
}

/// Count attempts atomically across replicas. Keys are purpose-separated and
/// hashed before storage. Never keep login or link values in rate history.
pub async fn throttle(
    pool: &PgPool,
    purpose: &str,
    key: &str,
    max: i32,
    seconds: i32,
) -> Result<Vec<u8>> {
    let bucket = rate_bucket(purpose, key);
    let accepted=sqlx::query("INSERT INTO rate_windows AS w(bucket,opens_at,attempts)
        VALUES ($1,statement_timestamp()+$3::int*interval '1 second',1)
        ON CONFLICT(bucket) DO UPDATE SET
          attempts=CASE WHEN w.opens_at<=statement_timestamp() THEN 1 ELSE w.attempts+1 END,
          opens_at=CASE WHEN w.opens_at<=statement_timestamp() THEN excluded.opens_at ELSE w.opens_at END
        WHERE w.opens_at<=statement_timestamp() OR w.attempts<$2")
        .bind(&bucket).bind(max).bind(seconds).execute(pool).await?.rows_affected();
    if accepted == 0 {
        return Err(rate_limited());
    }
    Ok(bucket)
}

// A saturated login receives a slower password check, so a stream of failures
// cannot keep the owner out just by filling the shared five-minute window.
// Bound the work separately on each process. Never wait with a database
// connection or a general password-hashing permit held.
static DELAYED_CHECK: Semaphore = Semaphore::const_new(1);
static PENDING_LOGINS: Mutex<Vec<Option<IpAddr>>> = Mutex::new(Vec::new());
struct PendingLogin(Option<IpAddr>);

impl PendingLogin {
    async fn enter(headers: &HeaderMap) -> Result<(Self, SemaphorePermit<'static>)> {
        // The listener rejects this header unless the proxy authenticated it,
        // and applies its separate source limit before reaching sign_in.
        let source = headers
            .get("x-pages-client-ip")
            .map(|value| {
                value
                    .to_str()
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .ok_or_else(Error::forbidden)
            })
            .transpose()?;
        {
            let mut pending = PENDING_LOGINS.lock().map_err(|_| Error::internal())?;
            if pending.len() >= 4 || (source.is_some() && pending.contains(&source)) {
                return Err(rate_limited());
            }
            pending.push(source);
        }
        let ticket = Self(source);
        let active = DELAYED_CHECK
            .acquire()
            .await
            .map_err(|_| Error::unavailable())?;
        tokio::time::sleep(Duration::from_secs(1)).await;
        Ok((ticket, active))
    }
}
impl Drop for PendingLogin {
    fn drop(&mut self) {
        let mut pending = PENDING_LOGINS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(i) = pending.iter().position(|source| *source == self.0) {
            pending.swap_remove(i);
        }
    }
}

pub async fn sign_in(app: &App, headers: &HeaderMap, data: &Value) -> Result<(String, Value)> {
    origin(app, headers, true)?;
    if headers.contains_key(header::AUTHORIZATION) {
        return Err(Error::unauthorized());
    }
    let Login { login, password } = crate::parse(data)?;
    let login = login.trim().to_lowercase();
    let delayed = match throttle(&app.pool, "login", &login, 10, 300).await {
        Ok(_) => None,
        Err(e) if e.code == "rate_limited" => Some(PendingLogin::enter(headers).await?),
        Err(e) => return Err(e),
    };
    let row = sqlx::query_as::<_, (Uuid, Option<String>)>(
        "SELECT id,password_hash FROM users WHERE local_login=$1",
    )
    .bind(&login)
    .fetch_optional(&app.pool)
    .await?;
    verify_password(row.as_ref().and_then(|r| r.1.clone()), password, delayed).await?;
    let (user, hash) = row.ok_or_else(Error::unauthorized)?;
    let mut tx = app.pool.begin().await?;
    sqlx::query("SELECT singleton FROM site FOR SHARE")
        .fetch_one(&mut *tx)
        .await?;
    let valid = sqlx::query("SELECT id FROM users WHERE id=$1 AND password_hash=$2 FOR SHARE")
        .bind(user)
        .bind(hash)
        .fetch_optional(&mut *tx)
        .await?;
    if valid.is_none() {
        return Err(Error::unauthorized());
    }
    if let Some(old) = cookie(headers)? {
        sqlx::query("UPDATE credentials SET revoked_at=now(),revocation_reason='sign_out' WHERE kind='session' AND secret_hash=$1 AND revoked_at IS NULL")
          .bind(digest(old.as_bytes())).execute(&mut *tx).await?;
    }
    clear_login_window(&mut tx, &login).await?;
    let cookie = issue_session(&mut tx, user).await?;
    let raw = cookie.split_once('=').unwrap().1.split(';').next().unwrap();
    let result = session_info(&mut tx, user, raw).await?;
    audit(&mut tx, None, None, "sign_in", &json!({"user_id":user})).await?;
    tx.commit().await?;
    Ok((cookie, result))
}

pub async fn session_info(db: &mut PgConnection, user: Uuid, raw: &str) -> Result<Value> {
    let mut data:Value=sqlx::query_scalar("SELECT jsonb_build_object('user_id',u.id,'local_login',u.local_login,
         'administrator',u.administrator,'display_name',p.display_name,'project_id',pr.id,
         'multi_user',s.multi_user,'index_text',s.index_text,'allow_empty_trash',s.allow_empty_trash,
         'public_links',s.public_links,'allow_api_tokens',s.allow_api_tokens,'microsoft',(SELECT jsonb_build_object('source',observation_source,'observed_at',observed_at,'valid_until',valid_until) FROM entra_users e WHERE e.user_id=u.id))
        FROM users u JOIN principals p USING(id) CROSS JOIN site s
        LEFT JOIN projects pr ON pr.owner_id=u.id AND NOT pr.shared AND pr.suspended_at IS NULL
        WHERE u.id=$1 AND EXISTS (SELECT FROM effective_principals($1) WHERE id=$1)").bind(user).fetch_one(db).await?;
    data["csrf_token"] = json!(csrf(raw));
    Ok(data)
}

#[derive(sqlx::FromRow)]
struct Verified {
    id: Uuid,
    user_id: Uuid,
    kind: String,
    oauth: Option<String>,
    csrf_hash: Option<Vec<u8>>,
    scopes: Vec<String>,
    authenticated_at: Timestamp,
    administrator: bool,
    multi_user: bool,
    projects: Vec<Uuid>,
    admitted: bool,
    login_needed: bool,
    touch: bool,
}
const VERIFY:&str="SELECT c.id,c.user_id,c.kind::text,c.oauth_client_id AS oauth,c.csrf_hash,c.scopes,
    coalesce(t.minted_at,c.authenticated_at) AS authenticated_at,
    u.administrator,s.multi_user,ARRAY(SELECT project_id FROM credential_projects WHERE credential_id=c.id ORDER BY project_id) AS projects,
    EXISTS(SELECT FROM effective_principals(c.user_id) WHERE id=c.user_id) AS admitted,
    EXISTS(SELECT FROM entra_users e WHERE e.user_id=c.user_id AND e.blocked_at IS NULL
        AND s.microsoft_enabled AND NOT s.directory_enabled AND e.valid_until<=statement_timestamp()) AS login_needed,
    (c.last_used_at IS NULL OR c.last_used_at<statement_timestamp()-interval '60 seconds') AS touch
    FROM credentials c JOIN users u ON u.id=c.user_id CROSS JOIN site s
    LEFT JOIN oauth_clients oc ON oc.client_id=c.oauth_client_id
    LEFT JOIN oauth_tokens t ON t.credential_id=c.id AND t.rotated_at IS NULL
    WHERE c.revoked_at IS NULL AND c.security_version=u.security_version AND c.expires_at>statement_timestamp()
      AND (c.kind<>'session' OR coalesce(c.last_used_at,c.issued_at)>statement_timestamp()-interval '30 minutes')
      AND (c.kind<>'agent' OR s.allow_api_tokens)
      AND (c.kind<>'oauth' OR (oc.enabled AND t.access_expires_at>statement_timestamp()))";
impl Verified {
    fn actor(self) -> Result<Actor> {
        if !self.admitted {
            if self.login_needed {
                return Err(Error::new(
                    403,
                    "microsoft_sign_in_required",
                    "Sign in to Pages with Microsoft again.",
                ));
            }
            return Err(Error::unauthorized());
        }
        Ok(Actor {
            user_id: self.user_id,
            credential_id: self.id,
            session: self.kind == "session",
            oauth: self.oauth,
            admin: self.administrator,
            multi_user: self.multi_user,
            scopes: self.scopes,
            projects: self.projects,
            login_at: self.authenticated_at,
        })
    }
}
pub fn microsoft_sign_in_required(app: &App) -> Error {
    Error::new(
        403,
        "microsoft_sign_in_required",
        format!(
            "Sign in to Pages with Microsoft again at {}/auth/microsoft/start",
            app.config.management_origin
        ),
    )
}
pub async fn authenticate(
    app: &App,
    headers: &HeaderMap,
    write: bool,
    resource: &str,
) -> Result<Actor> {
    let bearer = headers.get(header::AUTHORIZATION);
    let browser = cookie(headers)?;
    if headers.get_all(header::AUTHORIZATION).iter().count() > 1
        || (bearer.is_some() && headers.contains_key(header::COOKIE))
    {
        return Err(Error::unauthorized());
    }
    let raw = if let Some(b) = bearer {
        b.to_str()
            .ok()
            .and_then(|s| s.strip_prefix("Bearer "))
            .filter(|s| !s.is_empty() && !s.contains(char::is_whitespace))
            .ok_or_else(Error::unauthorized)?
    } else {
        origin(app, headers, write)?;
        browser.ok_or_else(Error::unauthorized)?
    };
    // Each branch uses the unique digest index. Binding the absolute resource
    // keeps a token for another service or endpoint out of this request.
    let verified = sqlx::query_as::<_, Verified>(sqlx::AssertSqlSafe(format!("{VERIFY} AND c.id IN (
        SELECT id FROM credentials WHERE secret_hash=$1
        UNION ALL SELECT credential_id FROM oauth_tokens WHERE access_hash=$1 AND rotated_at IS NULL)
        AND (c.kind<>'oauth' OR (t.access_hash=$1 AND c.oauth_resource=$2))")))
        .bind(digest(raw.as_bytes()))
        .bind(format!("{}{resource}",app.config.management_origin))
        .fetch_optional(&app.pool)
        .await?
        .ok_or_else(Error::unauthorized)?;
    if browser.is_some() {
        if verified.kind != "session" {
            return Err(Error::unauthorized());
        }
        if write {
            let supplied = headers.get("x-csrf-token").ok_or_else(Error::forbidden)?;
            if headers.get_all("x-csrf-token").iter().count() != 1
                || Some(digest(supplied.as_bytes())) != verified.csrf_hash
            {
                return Err(Error::forbidden());
            }
        }
    } else if verified.kind == "session" {
        return Err(Error::unauthorized());
    }
    let touch = verified.touch;
    let actor = verified.actor().map_err(|e| {
        if e.code == "microsoft_sign_in_required" {
            microsoft_sign_in_required(app)
        } else {
            e
        }
    })?;
    if touch {
        sqlx::query("UPDATE credentials SET last_used_at=statement_timestamp() WHERE id=$1 AND revoked_at IS NULL
           AND (last_used_at IS NULL OR last_used_at<statement_timestamp()-interval '60 seconds')").bind(actor.credential_id).execute(&app.pool).await?;
    }
    Ok(actor)
}
pub async fn recheck(db: &mut PgConnection, actor: &Actor) -> Result<()> {
    let signed =
        sqlx::query_as::<_, Verified>(sqlx::AssertSqlSafe(format!("{VERIFY} AND c.id=$1")))
            .bind(actor.credential_id)
            .fetch_optional(db)
            .await?
            .ok_or_else(Error::unauthorized)?
            .actor()?;
    if &signed != actor {
        return Err(Error::unauthorized());
    }
    Ok(())
}
pub async fn admin(app: &App, headers: &HeaderMap, write: bool) -> Result<Actor> {
    let actor = authenticate(app, headers, write, "/api/v1").await?;
    actor.require_admin()?;
    actor.require_multi()?;
    Ok(actor)
}
pub async fn invalidate(db: &mut PgConnection, user_id: Uuid, reason: &str) -> Result<()> {
    sqlx::query("SELECT id FROM users WHERE id=$1 FOR UPDATE")
        .bind(user_id)
        .fetch_one(&mut *db)
        .await?;
    sqlx::query(
        "UPDATE entra_users SET sign_in_after_seq=nextval('observation_seq') WHERE user_id=$1",
    )
    .bind(user_id)
    .execute(&mut *db)
    .await?;
    sqlx::query("UPDATE users SET security_version=security_version+1 WHERE id=$1")
        .bind(user_id)
        .execute(&mut *db)
        .await?;
    sqlx::query("UPDATE credentials SET revoked_at=now(),revocation_reason=$2 WHERE user_id=$1 AND revoked_at IS NULL")
        .bind(user_id).bind(reason).execute(db).await?;
    Ok(())
}
pub async fn suspend_personal(db: &mut PgConnection, user_id: Uuid) -> Result<()> {
    if let Some(id)=sqlx::query_scalar::<_,Uuid>("UPDATE projects SET suspended_at=now(),suspension_reason='owner_disabled',
         access_version=access_version+1 WHERE owner_id=$1 AND NOT shared AND suspended_at IS NULL RETURNING id")
        .bind(user_id).fetch_optional(&mut *db).await?{
        sqlx::query("UPDATE share_links SET revoked_at=now() WHERE revoked_at IS NULL AND page_id IN (SELECT id FROM items WHERE project_id=$1)").bind(id).execute(&mut *db).await?;
        sqlx::query("DELETE FROM view_tickets WHERE page_id IN (SELECT id FROM items WHERE project_id=$1)").bind(id).execute(db).await?;
    }
    Ok(())
}
pub async fn logout(pool: &PgPool, actor: &Actor) -> Result<()> {
    actor.require_session()?;
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT singleton FROM site FOR SHARE")
        .fetch_one(&mut *tx)
        .await?;
    sqlx::query("SELECT id FROM users WHERE id=$1 FOR UPDATE")
        .bind(actor.user_id)
        .fetch_one(&mut *tx)
        .await?;
    sqlx::query("UPDATE credentials SET revoked_at=now(),revocation_reason='sign_out' WHERE id=$1 AND revoked_at IS NULL")
        .bind(actor.credential_id).execute(&mut *tx).await?;
    audit(&mut tx, Some(actor), None, "sign_out", &json!({})).await?;
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod login_tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;

    #[tokio::test]
    async fn trusted_source_budget_and_bounded_queue_are_independent_of_success() {
        let pg = crate::postgres::fixture::Postgres::new().await;
        let key = secret();
        let password = secret();
        let hash = hash_password(&password).await.unwrap();
        create_user(
            &mut pg.runtime.acquire().await.unwrap(),
            "ada",
            "Ada",
            &hash,
            true,
        )
        .await
        .unwrap();
        let mut cfg = crate::Config::test();
        cfg.proxy_hash = Some(digest(key.as_bytes()));
        let router = crate::server::management(App::test_config(pg.runtime.clone(), cfg));
        let attempt = |source: &str| {
            router.clone().oneshot(
                Request::post("/api/v1/session")
                    .header("host", "localhost:3000")
                    .header("origin", "http://localhost:3000")
                    .header("content-type", "application/json")
                    .header("x-pages-proxy-key", &key)
                    .header("x-pages-client-ip", source)
                    .body(Body::from(
                        json!({"login":"ada","password":password}).to_string(),
                    ))
                    .unwrap(),
            )
        };
        let source = "192.0.2.1";
        let bucket = rate_bucket("login-source", source);
        sqlx::query("INSERT INTO rate_windows VALUES ($1,now()+interval '1 minute',59)")
            .bind(&bucket)
            .execute(&pg.runtime)
            .await
            .unwrap();
        assert_eq!(attempt(source).await.unwrap().status(), 200);
        assert_eq!(attempt(source).await.unwrap().status(), 429);

        // Hold all delayed slots without wall-clock sleeps. Duplicate trusted
        // sources and a fifth request cannot occupy another slot.
        let mut queued = Vec::new();
        for addr in ["192.0.2.2", "192.0.2.3", "192.0.2.4", "192.0.2.5"] {
            let mut headers = HeaderMap::new();
            headers.insert("x-pages-client-ip", addr.parse().unwrap());
            let mut waiting = Box::pin(async move { PendingLogin::enter(&headers).await });
            assert!(futures_util::poll!(&mut waiting).is_pending());
            queued.push(waiting);
            if queued.len() == 1 {
                let mut duplicate = HeaderMap::new();
                duplicate.insert("x-pages-client-ip", addr.parse().unwrap());
                assert!(matches!(PendingLogin::enter(&duplicate).await,Err(e) if e.status==429));
            }
        }
        assert!(matches!(PendingLogin::enter(&HeaderMap::new()).await,Err(e) if e.status==429));
        // An ordinary login still succeeds even with every delayed slot occupied.
        assert_eq!(attempt("192.0.2.6").await.unwrap().status(), 200);
        drop(queued);
        assert!(PENDING_LOGINS.lock().unwrap().is_empty());
    }
}
