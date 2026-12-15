//! The client and owner are checked on every exchange. All nodes serialize
//! rotation on the same credential, which also owns uploads and receipts.
use super::{
    Client, LIFETIME, client, form, invalid, parse_scope, resource_allowed, response, secret_header,
};
use crate::{App, Result, digest, secret};
use axum::{
    Json,
    body::to_bytes,
    extract::{Request, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::{DateTime, Utc};
use serde_json::json;
use sqlx::PgConnection;
use std::collections::HashMap;
use subtle::ConstantTimeEq;
use uuid::Uuid;

type Params = HashMap<String, String>;

pub(super) async fn exchange(State(app): State<App>, request: Request) -> Response {
    response(perform(&app, request, false).await)
}
pub(super) async fn revoke(State(app): State<App>, request: Request) -> Response {
    response(perform(&app, request, true).await)
}

fn required<'a>(args: &'a Params, key: &str) -> Result<&'a str> {
    args.get(key)
        .filter(|s| !s.is_empty())
        .map(String::as_str)
        .ok_or_else(|| invalid("invalid_request"))
}

fn basic(value: &str) -> Result<(String, String)> {
    let fail = || invalid("invalid_client");
    let (_, encoded) = value
        .split_once(' ')
        .filter(|(typ, _)| typ.eq_ignore_ascii_case("Basic"))
        .ok_or_else(fail)?;
    let pair =
        String::from_utf8(STANDARD.decode(encoded).map_err(|_| fail())?).map_err(|_| fail())?;
    let (id, key) = pair.split_once(':').ok_or_else(fail)?;
    let decode = |s: &str| {
        percent_encoding::percent_decode_str(s)
            .decode_utf8()
            .map(|s| s.into_owned())
            .map_err(|_| fail())
    };
    Ok((decode(id)?, decode(key)?))
}

async fn authenticate_client(
    db: &mut PgConnection,
    headers: &HeaderMap,
    args: &Params,
) -> Result<Client> {
    let (id, key) = match secret_header(headers)? {
        Some(header) => {
            let (id, key) = basic(header)?;
            if args.contains_key("client_secret") || args.get("client_id").is_some_and(|s| s != &id)
            {
                return Err(invalid("invalid_request"));
            }
            (id, Some(key))
        }
        None => (
            required(args, "client_id")?.to_owned(),
            args.get("client_secret").cloned(),
        ),
    };
    let c = client(db, &id).await?;
    match (&c.secret_hash, key) {
        (None, None) => Ok(c),
        (Some(expected), Some(plain)) if bool::from(expected.ct_eq(&digest(plain.as_bytes()))) => {
            Ok(c)
        }
        _ => Err(invalid("invalid_client")),
    }
}

async fn perform(app: &App, request: Request, revoke: bool) -> Result<Response> {
    let (parts, body) = request.into_parts();
    let headers = &parts.headers;
    if parts.uri.query().is_some()
        || headers.contains_key(header::COOKIE)
        || headers.get_all(header::CONTENT_TYPE).iter().count() != 1
        || !headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|s| {
                s.split(';')
                    .next()
                    .unwrap()
                    .trim()
                    .eq_ignore_ascii_case("application/x-www-form-urlencoded")
            })
    {
        return Err(invalid("invalid_request"));
    }
    let args = form(
        &to_bytes(body, 16384)
            .await
            .map_err(|_| invalid("invalid_request"))?,
    )?;
    let mut tx = app.pool.begin().await?;
    sqlx::query("SELECT singleton FROM site FOR SHARE")
        .fetch_one(&mut *tx)
        .await?;
    let c = authenticate_client(&mut tx, headers, &args).await?;
    if revoke {
        revoke_token(&mut tx, &c, required(&args, "token")?).await?;
        tx.commit().await?;
        return Ok(StatusCode::OK.into_response());
    }
    let issuer = &app.config.management_origin;
    let grant = match required(&args, "grant_type")? {
        "authorization_code" => redeem(&mut tx, &c, issuer, &args).await?,
        "refresh_token" => rotate(&mut tx, &c, issuer, &args).await?,
        _ => return Err(invalid("unsupported_grant_type")),
    };
    // A proven replay must commit revocation even though it returns an error.
    let Some(grant) = grant else {
        tx.commit().await?;
        return Err(invalid("invalid_grant"));
    };
    let reply = mint(&mut tx, grant).await?;
    tx.commit().await?;
    Ok(reply)
}

fn check_request(issuer: &str, args: &Params, resource: &str, scopes: &[String]) -> Result<()> {
    if !resource_allowed(issuer, resource) || args.get("resource").is_some_and(|s| s != resource) {
        return Err(invalid("invalid_target"));
    }
    if let Some(raw) = args.get("scope") {
        let requested = parse_scope(raw)?;
        if requested.len() != scopes.len() || !requested.iter().all(|s| scopes.contains(s)) {
            return Err(invalid("invalid_scope"));
        }
    }
    Ok(())
}

async fn lock_user(db: &mut PgConnection, user: Uuid) -> Result<i64> {
    Ok(
        sqlx::query_scalar("SELECT security_version FROM users WHERE id=$1 FOR SHARE")
            .bind(user)
            .fetch_one(db)
            .await?,
    )
}
async fn admitted(db: &mut PgConnection, user: Uuid) -> Result<()> {
    let ok: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT FROM effective_principals($1) WHERE id=$1)")
            .bind(user)
            .fetch_one(db)
            .await?;
    if !ok {
        return Err(invalid("invalid_grant"));
    }
    Ok(())
}

#[derive(sqlx::FromRow)]
struct Code {
    id: Uuid,
    scopes: Vec<String>,
    project_ids: Vec<Uuid>,
    security_version: i64,
    resource: String,
    redeemed_by: Option<Uuid>,
    redirect_uri: String,
    challenge: Vec<u8>,
    expired: bool,
}
#[derive(sqlx::FromRow)]
struct Grant {
    id: Uuid,
    scopes: Vec<String>,
    resource: String,
    expires_at: DateTime<Utc>,
}

async fn redeem(
    db: &mut PgConnection,
    c: &Client,
    issuer: &str,
    args: &Params,
) -> Result<Option<Grant>> {
    let code = digest(required(args, "code")?.as_bytes());
    let user: Uuid = sqlx::query_scalar(
        "SELECT user_id FROM oauth_requests WHERE client_id=$1 AND code_hash=$2",
    )
    .bind(&c.client_id)
    .bind(&code)
    .fetch_optional(&mut *db)
    .await?
    .ok_or_else(|| invalid("invalid_grant"))?;
    let version = lock_user(db, user).await?;
    let r = sqlx::query_as::<_, Code>(
        "SELECT id,scopes,project_ids,security_version,resource,redeemed_by,redirect_uri,
        challenge::bytea AS challenge,expires_at<=statement_timestamp() AS expired
        FROM oauth_requests WHERE client_id=$1 AND code_hash=$2 AND user_id=$3 FOR UPDATE",
    )
    .bind(&c.client_id)
    .bind(code)
    .bind(user)
    .fetch_optional(&mut *db)
    .await?
    .ok_or_else(|| invalid("invalid_grant"))?;
    // After client authentication, knowledge of a redeemed high-entropy
    // code is enough to detect reuse, even with other malformed parameters.
    if let Some(id) = r.redeemed_by {
        invalidate(db, id, true).await?;
        return Ok(None);
    }
    let redirect = required(args, "redirect_uri")?;
    let verifier = required(args, "code_verifier")?;
    if !(43..=128).contains(&verifier.len())
        || !verifier
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b))
    {
        return Err(invalid("invalid_grant"));
    }
    if r.expired
        || redirect != r.redirect_uri
        || !bool::from(r.challenge.ct_eq(&digest(verifier.as_bytes())))
        || r.security_version != version
    {
        return Err(invalid("invalid_grant"));
    }
    check_request(issuer, args, &r.resource, &r.scopes)?;
    admitted(db, user).await?;
    let g = sqlx::query_as::<_, Grant>(
        "INSERT INTO credentials
        (user_id,kind,label,oauth_client_id,oauth_resource,scopes,security_version,expires_at)
        VALUES ($1,'oauth',$2,$3,$4,$5,$6,statement_timestamp()+interval '30 days')
        RETURNING id,scopes,oauth_resource AS resource,expires_at",
    )
    .bind(user)
    .bind(&c.name)
    .bind(&c.client_id)
    .bind(r.resource)
    .bind(r.scopes)
    .bind(version)
    .fetch_one(&mut *db)
    .await?;
    sqlx::query(
        "INSERT INTO credential_projects(credential_id,kind,project_id)
        SELECT $1,'oauth',unnest($2::uuid[])",
    )
    .bind(g.id)
    .bind(r.project_ids)
    .execute(&mut *db)
    .await?;
    // A redeemed code can never be exchanged again. Discard the caller's
    // state and keep the digest for reuse detection until the grant ends.
    sqlx::query("UPDATE oauth_requests SET redeemed_by=$2,expires_at=$3,state=NULL WHERE id=$1")
        .bind(r.id)
        .bind(g.id)
        .bind(g.expires_at)
        .execute(&mut *db)
        .await?;
    event(db, g.id, "oauth_connected").await?;
    Ok(Some(g))
}

async fn rotate(
    db: &mut PgConnection,
    c: &Client,
    issuer: &str,
    args: &Params,
) -> Result<Option<Grant>> {
    let hash = digest(required(args, "refresh_token")?.as_bytes());
    let (id,user):(Uuid,Uuid)=sqlx::query_as("SELECT c.id,c.user_id FROM credentials c
        JOIN oauth_tokens t ON t.credential_id=c.id WHERE t.refresh_hash=$1 AND c.oauth_client_id=$2")
        .bind(&hash).bind(&c.client_id).fetch_optional(&mut *db).await?.ok_or_else(||invalid("invalid_grant"))?;
    let version = lock_user(db, user).await?;
    let g = sqlx::query_as::<_, Grant>(
        "SELECT id,scopes,oauth_resource AS resource,expires_at
        FROM credentials WHERE id=$1 AND revoked_at IS NULL AND security_version=$2
        AND expires_at>statement_timestamp() FOR UPDATE",
    )
    .bind(id)
    .bind(version)
    .fetch_optional(&mut *db)
    .await?
    .ok_or_else(|| invalid("invalid_grant"))?;
    let current: bool = sqlx::query_scalar(
        "SELECT rotated_at IS NULL FROM oauth_tokens
        WHERE refresh_hash=$1 AND expires_at>statement_timestamp() FOR UPDATE",
    )
    .bind(&hash)
    .fetch_optional(&mut *db)
    .await?
    .ok_or_else(|| invalid("invalid_grant"))?;
    if !current {
        invalidate(db, id, true).await?;
        return Ok(None);
    }
    check_request(issuer, args, &g.resource, &g.scopes)?;
    admitted(db, user).await?;
    sqlx::query("UPDATE oauth_tokens SET rotated_at=statement_timestamp() WHERE refresh_hash=$1")
        .bind(hash)
        .execute(&mut *db)
        .await?;
    event(db, id, "oauth_refreshed").await?;
    Ok(Some(g))
}

async fn mint(db: &mut PgConnection, g: Grant) -> Result<Response> {
    let access = secret();
    let refresh = secret();
    // Use the database clock across replicas. Rotation never extends consent.
    let seconds: i64 = sqlx::query_scalar(
        "INSERT INTO oauth_tokens
        (credential_id,refresh_hash,access_hash,access_expires_at,expires_at)
        VALUES ($1,$2,$3,least(statement_timestamp()+$4*interval '1 second',$5),$5)
        RETURNING floor(extract(epoch FROM (access_expires_at-statement_timestamp())))::bigint",
    )
    .bind(g.id)
    .bind(digest(refresh.as_bytes()))
    .bind(digest(access.as_bytes()))
    .bind(LIFETIME as f64)
    .bind(g.expires_at)
    .fetch_one(db)
    .await?;
    if seconds <= 0 {
        return Err(invalid("invalid_grant"));
    }
    Ok(Json(
        json!({"access_token":access,"token_type":"Bearer","expires_in":seconds,
        "scope":g.scopes.join(" "),"resource":g.resource,"refresh_token":refresh}),
    )
    .into_response())
}

async fn revoke_token(db: &mut PgConnection, c: &Client, token: &str) -> Result<()> {
    let row: Option<(Uuid, Uuid)> = sqlx::query_as(
        "SELECT c.id,c.user_id FROM credentials c
        JOIN oauth_tokens t ON t.credential_id=c.id WHERE (t.refresh_hash=$1 OR (t.access_hash=$1 AND t.rotated_at IS NULL))
        AND c.oauth_client_id=$2 AND c.revoked_at IS NULL",
    )
    .bind(digest(token.as_bytes()))
    .bind(&c.client_id)
    .fetch_optional(&mut *db)
    .await?;
    if let Some((id, user)) = row {
        lock_user(db, user).await?;
        invalidate(db, id, false).await?;
    }
    Ok(())
}
async fn invalidate(db: &mut PgConnection, id: Uuid, replay: bool) -> Result<()> {
    let changed = sqlx::query(
        "UPDATE credentials SET revoked_at=now(),revocation_reason=$2
        WHERE id=$1 AND revoked_at IS NULL",
    )
    .bind(id)
    .bind(if replay { "security" } else { "logout" })
    .execute(&mut *db)
    .await?;
    if changed.rows_affected() == 1 {
        event(
            db,
            id,
            if replay {
                "oauth_reuse"
            } else {
                "oauth_revoked"
            },
        )
        .await?;
    }
    Ok(())
}

async fn event(db: &mut PgConnection, id: Uuid, action: &str) -> Result<()> {
    sqlx::query("INSERT INTO audit_events(actor_id,credential_id,event,details) SELECT user_id,id,$2,
        jsonb_build_object('client_id',oauth_client_id,'resource',oauth_resource) FROM credentials WHERE id=$1")
        .bind(id).bind(action).execute(db).await?;
    Ok(())
}
