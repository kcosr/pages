use super::{Client, client, form, invalid, parse_scope, response, valid_redirect};
use crate::{Actor, App, Error, Result, account, audit, digest, parse, secret};
use axum::{
    extract::{Request, State},
    http::{HeaderMap, header},
    response::{IntoResponse, Redirect, Response},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgConnection;
use std::collections::HashMap;
use url::Url;
use uuid::Uuid;

pub(super) async fn start(State(app): State<App>, request: Request) -> Response {
    let result = match admit(&app, request.headers()).await {
        Ok(user) => begin(&app, request.uri().query().unwrap_or_default(), user).await,
        Err(e) if e.code == "rate_limited" => Err(Error::new(
            429,
            "temporarily_unavailable",
            "Too many authorization starts.",
        )),
        Err(e) => Err(e),
    };
    response(result)
}

// A verified account has its own pending slots, so unrelated anonymous
// traffic cannot block a signed-in person behind a shared address.
async fn admit(app: &App, h: &HeaderMap) -> Result<Option<Uuid>> {
    if let Ok(Some(_)) = crate::auth::cookie(h)
        && let Ok(actor) = crate::auth::authenticate(app, h, false, "/api/v1").await
        && actor.session
    {
        crate::auth::throttle(
            &app.pool,
            "oauth-signed-in",
            &actor.user_id.to_string(),
            10,
            60,
        )
        .await?;
        return Ok(Some(actor.user_id));
    }
    // Only an authenticated proxy can supply a source. Mapped addresses
    // share their IPv4 bucket and rotating IPv6 identifiers share a /64.
    let source = match h
        .get("x-pages-client-ip")
        .and_then(|ip| ip.to_str().ok()?.parse::<std::net::IpAddr>().ok())
        .map(|ip| ip.to_canonical())
    {
        None => "local".to_owned(),
        Some(std::net::IpAddr::V4(v)) => v.to_string(),
        Some(std::net::IpAddr::V6(v)) => format!(
            "{}/64",
            std::net::Ipv6Addr::from(u128::from(v) & (u128::MAX << 64))
        ),
    };
    crate::auth::throttle(&app.pool, "oauth-authorization", &source, 30, 60).await?;
    Ok(None)
}

// RFC 8252 permits the ephemeral port selected by a native client to
// change. Never normalize a path, authority or query into a match.
fn registered(c: &Client, uri: &str) -> bool {
    if uri == c.redirect_uri {
        return true;
    }
    if c.secret_hash.is_some() {
        return false;
    }
    for host in ["http://127.0.0.1", "http://[::1]"] {
        if let Some(suffix) = c.redirect_uri.strip_prefix(host)
            && (suffix.is_empty() || suffix.starts_with(['/', '?']))
            && let Some(port) = uri
                .strip_prefix(host)
                .and_then(|s| s.strip_prefix(':'))
                .and_then(|s| s.strip_suffix(suffix))
            && port
                .parse::<u16>()
                .is_ok_and(|n| n > 0 && n.to_string() == port)
        {
            return true;
        }
    }
    false
}

struct Parameters {
    resource: String,
    scopes: Vec<String>,
    challenge: Vec<u8>,
}
fn validate(args: &HashMap<String, String>, c: &Client, issuer: &str) -> Result<Parameters> {
    let get = |k: &str| args.get(k).map(String::as_str);
    if get("response_type") != Some("code") {
        return Err(invalid("unsupported_response_type"));
    }
    if get("response_mode").is_some_and(|m| m != "query")
        || get("code_challenge_method") != Some("S256")
        || get("request").is_some()
        || get("request_uri").is_some()
    {
        return Err(invalid("invalid_request"));
    }
    let challenge = URL_SAFE_NO_PAD
        .decode(get("code_challenge").unwrap_or_default())
        .ok()
        .filter(|v| v.len() == 32)
        .ok_or_else(|| invalid("invalid_request"))?;
    let scopes = parse_scope(get("scope").unwrap_or("browse"))?;
    if !scopes.iter().all(|s| c.scopes.contains(s)) {
        return Err(invalid("invalid_scope"));
    }
    let resource = get("resource").map_or_else(|| format!("{issuer}/mcp"), str::to_owned);
    if !super::resource_allowed(issuer, &resource) {
        return Err(invalid("invalid_target"));
    }
    Ok(Parameters {
        resource,
        scopes,
        challenge,
    })
}

fn callback(mut url: Url, issuer: &str, state: Option<&str>, result: (&str, &str)) -> String {
    url.query_pairs_mut()
        .append_pair(result.0, result.1)
        .append_pair("iss", issuer);
    if let Some(state) = state {
        url.query_pairs_mut().append_pair("state", state);
    }
    url.into()
}

async fn begin(app: &App, query: &str, initiated_by: Option<Uuid>) -> Result<Response> {
    let args = form(query.as_bytes())?;
    let issuer = &app.config.management_origin;
    let client_id = args
        .get("client_id")
        .ok_or_else(|| invalid("invalid_request"))?;
    let redirect = args
        .get("redirect_uri")
        .ok_or_else(|| invalid("invalid_request"))?;
    let url = valid_redirect(redirect).map_err(|_| invalid("invalid_request"))?;
    let mut tx = app.pool.begin().await?;
    let c = client(&mut tx, client_id).await.map_err(|e| {
        if e.code == "invalid_client" {
            invalid("invalid_request")
        } else {
            e
        }
    })?;
    if !registered(&c, redirect) {
        return Err(invalid("invalid_request"));
    }
    let state = args.get("state").map(String::as_str);
    let params = match validate(&args, &c, issuer) {
        Ok(p) => p,
        Err(e) => {
            return Ok(
                Redirect::to(&callback(url, issuer, state, ("error", &e.code))).into_response(),
            );
        }
    };
    // Serialize the count and insert within a single admission bucket.
    // Anonymous callers cannot reserve slots in any account's bucket.
    sqlx::query(
        "SELECT pg_advisory_xact_lock(170113,hashtext(coalesce($1::uuid::text,'anonymous')))",
    )
    .bind(initiated_by)
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM oauth_requests WHERE id IN
        (SELECT id FROM oauth_requests WHERE redeemed_by IS NULL AND expires_at<=statement_timestamp()
        ORDER BY expires_at LIMIT 16 FOR UPDATE SKIP LOCKED)").execute(&mut *tx).await?;
    let full: bool = if let Some(id) = initiated_by {
        sqlx::query_scalar(
            "SELECT EXISTS (SELECT FROM oauth_requests WHERE
          initiated_by=$1 AND redeemed_by IS NULL AND expires_at>statement_timestamp() OFFSET 31)",
        )
        .bind(id)
        .fetch_one(&mut *tx)
        .await?
    } else {
        sqlx::query_scalar("SELECT EXISTS (SELECT FROM oauth_requests WHERE
          initiated_by IS NULL AND redeemed_by IS NULL AND expires_at>statement_timestamp() OFFSET 1023)")
          .fetch_one(&mut *tx).await?
    };
    if full {
        return Err(Error::new(
            429,
            "temporarily_unavailable",
            "Too many pending connections.",
        ));
    }
    let binding = secret();
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO oauth_requests
        (client_id,redirect_uri,resource,scopes,state,challenge,browser_hash,initiated_by,expires_at)
        VALUES ($1,$2,$3,$4,$5,$6,$7,$8,statement_timestamp()+interval '10 minutes') RETURNING id",
    )
    .bind(client_id)
    .bind(redirect)
    .bind(params.resource)
    .bind(params.scopes)
    .bind(state)
    .bind(params.challenge)
    .bind(digest(binding.as_bytes()))
    .bind(initiated_by)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    let cookie = format!(
        "__Host-pages-oauth-{id}={binding}; Max-Age=600; Secure; HttpOnly; SameSite=Lax; Path=/"
    );
    Ok((
        [(header::SET_COOKIE, cookie)],
        Redirect::to(&format!("/authorize/{id}")),
    )
        .into_response())
}

// The opaque request ID in the return path survives either login method.
// Possession of the path alone never authorizes a consent response.
pub(crate) fn bind_browser(app: &App, headers: &HeaderMap, input: &mut Value) -> Result<Uuid> {
    let id: Uuid = parse(&input["id"])?;
    if input.get("binding").is_some() || input.get("issuer").is_some() {
        return Err(Error::forbidden());
    }
    let cookie = format!("__Host-pages-oauth-{id}=");
    let mut matches = headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|h| h.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|part| part.trim().strip_prefix(&cookie));
    let binding = matches.next().ok_or_else(Error::missing)?;
    if binding.is_empty() || matches.next().is_some() {
        return Err(Error::missing());
    }
    input["binding"] = json!(digest(binding.as_bytes()));
    input["issuer"] = json!(app.config.management_origin);
    Ok(id)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Consent {
    id: Uuid,
    binding: Vec<u8>,
    issuer: String,
    approve: Option<bool>,
    project_ids: Option<Vec<Uuid>>,
    operation_id: Option<Uuid>,
}
#[derive(sqlx::FromRow)]
struct Pending {
    client_id: String,
    name: String,
    confidential: bool,
    redirect_uri: String,
    resource: String,
    scopes: Vec<String>,
    state: Option<String>,
    expires_at: DateTime<Utc>,
}
pub(super) async fn consent(
    db: &mut PgConnection,
    a: &Actor,
    op: &str,
    input: &Value,
) -> Result<Value> {
    let Consent {
        id,
        binding,
        issuer,
        approve,
        project_ids,
        operation_id,
    } = parse(input)?;
    let row = sqlx::query_as::<_, Pending>(
        "SELECT r.client_id,c.name,c.client_secret_hash IS NOT NULL AS confidential,
            r.redirect_uri,r.resource,r.scopes,r.state,r.expires_at
        FROM oauth_requests r JOIN oauth_clients c ON c.client_id=r.client_id
        WHERE r.id=$1 AND r.browser_hash=$2 AND (r.initiated_by IS NULL OR r.initiated_by=$3) AND r.code_hash IS NULL AND c.enabled
        AND r.expires_at>statement_timestamp() FOR UPDATE OF r",
    )
    .bind(id)
    .bind(binding)
    .bind(a.user_id)
    .fetch_one(&mut *db)
    .await?;
    if !super::resource_allowed(&issuer, &row.resource) {
        return Err(Error::missing());
    }
    if op == "consent" {
        if approve.is_some() || project_ids.is_some() || operation_id.is_some() {
            return Err(Error::bad("Unexpected fields."));
        }
        return Ok(json!({"id":id,"name":row.name,"client_id":row.client_id,
            "client_type":if row.confidential{"confidential"}else{"public"},"redirect_uri":row.redirect_uri,
            "resource":row.resource,"scopes":row.scopes,"expires_at":row.expires_at}));
    }
    let projects = project_ids.unwrap_or_default();
    let approve = approve.ok_or_else(|| Error::bad("Approve or deny the request."))?;
    let code = secret();
    let result = if approve {
        account::check_projects(db, a, &projects).await?;
        sqlx::query("UPDATE oauth_requests SET user_id=$2,security_version=(SELECT security_version FROM users WHERE id=$2),
                project_ids=$3,code_hash=$4,expires_at=statement_timestamp()+interval '60 seconds'
            WHERE id=$1 AND expires_at>statement_timestamp() RETURNING id")
            .bind(id).bind(a.user_id).bind(&projects).bind(digest(code.as_bytes())).fetch_one(&mut *db).await?;
        ("code", code.as_str())
    } else {
        sqlx::query("DELETE FROM oauth_requests WHERE id=$1")
            .bind(id)
            .execute(&mut *db)
            .await?;
        ("error", "access_denied")
    };
    audit(
        db,
        Some(a),
        None,
        if approve {
            "oauth_approved"
        } else {
            "oauth_denied"
        },
        &json!({"client_id":row.client_id,"resource":row.resource,"scopes":row.scopes,
        "projects":if approve{projects}else{vec![]}}),
    )
    .await?;
    let url = callback(
        valid_redirect(&row.redirect_uri)?,
        &issuer,
        row.state.as_deref(),
        result,
    );
    Ok(json!({"redirect_uri":url}))
}

pub(crate) fn clear_browser(id: Uuid) -> String {
    format!("__Host-pages-oauth-{id}=; Max-Age=0; Secure; HttpOnly; SameSite=Lax; Path=/")
}
