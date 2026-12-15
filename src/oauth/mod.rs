//! Pages is the authorization server for its own resources. The Microsoft
//! login provider, if configured, only establishes the human's Pages session.
mod authorize;
mod clients;
mod tokens;

use crate::{Actor, App, Error, Result};
use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde_json::{Value, json};
use sqlx::PgConnection;
use std::collections::HashSet;
use url::Url;

pub(crate) use authorize::{bind_browser, clear_browser};
const SCOPES: [&str; 6] = [
    "browse",
    "source",
    "submit",
    "publish",
    "publish_shared",
    "organize",
];
const LIFETIME: i64 = 900;

pub(crate) fn check_scopes(scopes: &[String]) -> Result<()> {
    let set: HashSet<_> = scopes.iter().map(String::as_str).collect();
    if set.is_empty()
        || set.len() != scopes.len()
        || !set.iter().all(|s| SCOPES.contains(s))
        || set.contains("publish_shared") && !set.contains("publish")
        || set.contains("publish") && !set.contains("submit")
    {
        return Err(Error::bad(
            "Choose valid, distinct permissions. Publish requires Submit and shared publication requires Publish.",
        ));
    }
    Ok(())
}

fn resource_allowed(issuer: &str, resource: &str) -> bool {
    matches!(resource.strip_prefix(issuer), Some("/mcp" | "/api/v1"))
}

fn parse_scope(value: &str) -> Result<Vec<String>> {
    let scopes: Vec<_> = value.split(' ').map(String::from).collect();
    check_scopes(&scopes).map_err(|_| invalid("invalid_scope"))?;
    Ok(scopes)
}
fn invalid(code: &str) -> Error {
    Error::new(
        if code == "invalid_client" { 401 } else { 400 },
        code,
        "The OAuth request was not accepted.",
    )
}

fn response(result: Result<Response>) -> Response {
    let err = match result {
        Ok(r) => return r,
        Err(e) => e,
    };
    let mut res = (
        err.status,
        Json(json!({"error":if err.status.is_server_error() {"server_error"} else {&err.code}})),
    )
        .into_response();
    if res.status() == StatusCode::UNAUTHORIZED {
        res.headers_mut().insert(
            header::WWW_AUTHENTICATE,
            header::HeaderValue::from_static("Basic realm=\"Pages\""),
        );
    }
    res
}

// Validate duplicate fields even when clients add extension parameters.
fn form(bytes: &[u8]) -> Result<std::collections::HashMap<String, String>> {
    if bytes.len() > 16384 {
        return Err(invalid("invalid_request"));
    }
    let mut args = std::collections::HashMap::new();
    for (name, value) in url::form_urlencoded::parse(bytes) {
        if name.is_empty()
            || value.len() > 4096
            || value.contains('\u{fffd}')
            || value.chars().any(char::is_control)
            || args.insert(name.into_owned(), value.into_owned()).is_some()
        {
            return Err(invalid("invalid_request"));
        }
    }
    Ok(args)
}

#[derive(sqlx::FromRow)]
struct Client {
    client_id: String,
    name: String,
    redirect_uri: String,
    secret_hash: Option<Vec<u8>>,
    scopes: Vec<String>,
}

async fn client(db: &mut PgConnection, id: &str) -> Result<Client> {
    sqlx::query_as(
        "SELECT client_id,name,redirect_uri,client_secret_hash::bytea AS secret_hash,scopes
        FROM oauth_clients WHERE client_id=$1 AND enabled FOR SHARE",
    )
    .bind(id)
    .fetch_optional(db)
    .await?
    .ok_or_else(|| invalid("invalid_client"))
}

pub(crate) fn routes() -> Router<App> {
    Router::new()
        .route("/.well-known/oauth-authorization-server", get(metadata))
        .route("/.well-known/oauth-protected-resource", get(mcp_metadata))
        .route(
            "/.well-known/oauth-protected-resource/mcp",
            get(mcp_metadata),
        )
        .route(
            "/.well-known/oauth-protected-resource/api/v1",
            get(api_metadata),
        )
        .route("/oauth/authorize", get(authorize::start))
        .route("/oauth/token", post(tokens::exchange))
        .route("/oauth/revoke", post(tokens::revoke))
}

async fn metadata(State(app): State<App>) -> Json<Value> {
    let issuer = &app.config.management_origin;
    Json(json!({
        "issuer":issuer, "authorization_endpoint":format!("{issuer}/oauth/authorize"),
        "token_endpoint":format!("{issuer}/oauth/token"), "revocation_endpoint":format!("{issuer}/oauth/revoke"),
        "token_endpoint_auth_methods_supported":["none","client_secret_basic","client_secret_post"],
        "revocation_endpoint_auth_methods_supported":["none","client_secret_basic","client_secret_post"],
        "scopes_supported":SCOPES,"response_types_supported":["code"],"response_modes_supported":["query"],
        "grant_types_supported":["authorization_code","refresh_token"],
        "code_challenge_methods_supported":["S256"],"authorization_response_iss_parameter_supported":true
    }))
}
fn protected_resource(app: &App, path: &str) -> Json<Value> {
    let issuer = &app.config.management_origin;
    // The authorization server advertises its supported scopes. Don't prompt
    // every MCP client to request all of them on its first challenge.
    Json(
        json!({"resource":format!("{issuer}{path}"),"authorization_servers":[issuer],
    "resource_name":"Pages","bearer_methods_supported":["header"]}),
    )
}
async fn mcp_metadata(State(app): State<App>) -> Json<Value> {
    protected_resource(&app, "/mcp")
}
async fn api_metadata(State(app): State<App>) -> Json<Value> {
    protected_resource(&app, "/api/v1")
}

pub(super) async fn manage(
    db: &mut PgConnection,
    a: &Actor,
    op: &str,
    input: &Value,
) -> Result<Value> {
    a.require_session()?;
    match op {
        "consent" | "consent_decision" => authorize::consent(db, a, op, input).await,
        _ => clients::manage(db, a, op, input).await,
    }
}

fn valid_redirect(raw: &str) -> Result<Url> {
    let invalid = || {
        Error::bad(
            "Use an exact HTTPS callback address without embedded credentials or a fragment. HTTP requires a loopback host.",
        )
    };
    if raw.len() > 2048
        || !raw.is_ascii()
        || raw.bytes().any(|x| !x.is_ascii_graphic() || x == b'\\')
    {
        return Err(invalid());
    }
    let url = Url::parse(raw).map_err(|_| invalid())?;
    let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    if url.host().is_none()
        || !(url.scheme() == "https" || url.scheme() == "http" && local)
        || url.fragment().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || !raw.starts_with(&format!("{}://", url.scheme()))
        || raw
            .split("://")
            .nth(1)
            .and_then(|s| s.split(['/', '?']).next())
            .is_none_or(|s| s.contains('@'))
        || url.query_pairs().any(|(k, _)| {
            matches!(
                k.as_ref(),
                "state" | "iss" | "code" | "error" | "error_description" | "error_uri"
            )
        })
    {
        return Err(invalid());
    }
    Ok(url)
}

fn secret_header(headers: &HeaderMap) -> Result<Option<&str>> {
    if headers.get_all(header::AUTHORIZATION).iter().count() > 1 {
        return Err(invalid("invalid_request"));
    }
    headers
        .get(header::AUTHORIZATION)
        .map(|h| h.to_str().map_err(|_| invalid("invalid_request")))
        .transpose()
}
