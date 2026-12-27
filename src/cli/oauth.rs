//! Installed Pages client. Login and refresh use the REST resource only.
use super::{
    callback::Callback,
    client::{Endpoint, valid_token},
    credentials::{Grant, Store},
};
use crate::{Error, Result, digest, secret};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use jiff::Timestamp;
use reqwest::Client;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;

const CLIENT_ID: &str = "pages-cli";

fn sign_in() -> Error {
    Error::new(
        401,
        "unauthorized",
        "Run pages login for this origin, or provide a scoped API token if enabled.",
    )
}

fn invalid_response() -> Error {
    Error::new(
        503,
        "unavailable",
        "The Pages authorization server returned an invalid response.",
    )
}

#[derive(Deserialize)]
struct Tokens {
    access_token: String,
    refresh_token: String,
    token_type: String,
    expires_in: i64,
    scope: String,
    resource: String,
}

// Only an explicit rejection or a failure before dispatch leaves the grant safe to reuse.
enum ExchangeFailure {
    NotConsumed(Error),
    InvalidGrant,
    Ambiguous,
}

impl ExchangeFailure {
    fn login_error(self) -> Error {
        match self {
            Self::NotConsumed(error) => error,
            Self::InvalidGrant => sign_in(),
            Self::Ambiguous => invalid_response(),
        }
    }
}

async fn exchange(
    http: &Client,
    origin: &str,
    scope: &str,
    fields: &[(&str, &str)],
) -> std::result::Result<Grant, ExchangeFailure> {
    use ExchangeFailure::*;
    let resource = format!("{origin}/api/v1");
    let mut body = vec![("client_id", CLIENT_ID), ("resource", resource.as_str())];
    body.extend_from_slice(fields);
    let start = Timestamp::now().as_second();
    let mut response = http
        .post(format!("{origin}/oauth/token"))
        .form(&body)
        .send()
        .await
        .map_err(|error| {
            if error.is_connect() && !error.is_timeout() {
                NotConsumed(Error::unavailable())
            } else {
                Ambiguous
            }
        })?;
    let status = response.status();
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Err(NotConsumed(Error::new(
            429,
            "rate_limited",
            "Too many authorization requests. Retry later.",
        )));
    }
    if status.is_redirection()
        || status.is_server_error()
        || status == reqwest::StatusCode::REQUEST_TIMEOUT
    {
        return Err(Ambiguous);
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| Ambiguous)? {
        if bytes.len() + chunk.len() > 64 * 1024 {
            return Err(Ambiguous);
        }
        bytes.extend_from_slice(&chunk);
    }
    if !status.is_success() {
        let data = serde_json::from_slice::<Value>(&bytes).unwrap_or_default();
        // OAuth failure payloads can include sensitive details. Never copy them into a log.
        let rejection = match data["error"].as_str() {
            Some("invalid_grant") => return Err(InvalidGrant),
            Some("access_denied" | "unauthorized_client" | "invalid_client") => Error::new(
                403,
                "forbidden",
                "Authorization failed. Check this site's Pages CLI client and permissions.",
            ),
            Some("invalid_request" | "invalid_scope" | "invalid_target") => {
                Error::bad("Check the Pages origin, CLI client and requested scopes.")
            }
            _ => Error::bad("The Pages authorization server rejected this request."),
        };
        return Err(NotConsumed(rejection));
    }
    let reply: Tokens = serde_json::from_slice(&bytes).map_err(|_| Ambiguous)?;
    if !reply.token_type.eq_ignore_ascii_case("bearer")
        || !valid_token(&reply.access_token)
        || !valid_token(&reply.refresh_token)
        || reply.access_token == reply.refresh_token
        || reply.resource != resource
        || reply.scope.split(' ').collect::<BTreeSet<_>>()
            != scope.split(' ').collect::<BTreeSet<_>>()
        || !(1..=86400).contains(&reply.expires_in)
    {
        return Err(Ambiguous);
    }
    Ok(Grant {
        access_token: reply.access_token,
        refresh_token: reply.refresh_token,
        expires_at: start + reply.expires_in,
        scope: reply.scope,
        resource,
        refreshing: false,
    })
}

async fn revoke(http: &Client, origin: &str, grant: &Grant) -> Result<()> {
    let response = http
        .post(format!("{origin}/oauth/revoke"))
        .form(&[
            ("client_id", CLIENT_ID),
            ("token", grant.refresh_token.as_str()),
            ("token_type_hint", "refresh_token"),
        ])
        .send()
        .await;
    if !response.is_ok_and(|r| r.status().is_success()) {
        return Err(Error::new(
            503,
            "unavailable",
            "Could not confirm revocation. Saved credentials were kept. Retry pages logout or revoke the connection in Pages.",
        ));
    }
    Ok(())
}

pub(super) async fn login(
    endpoint: Endpoint,
    scopes: Vec<String>,
    no_browser: bool,
) -> Result<Value> {
    let (http, origin) = endpoint.oauth()?;
    crate::oauth::check_scopes(&scopes)?;
    let scope = scopes.join(" ");
    let resource = format!("{origin}/api/v1");
    // Validate local storage before opening a browser. Never hold a lock while awaiting consent.
    Store::lock(&origin).await?.read(&resource)?;
    let callback = Callback::bind().await?;
    let redirect = callback.uri();
    let state = secret();
    let verifier = secret();
    let challenge = URL_SAFE_NO_PAD.encode(digest(verifier.as_bytes()));
    let mut authorize = url::Url::parse(&format!("{origin}/oauth/authorize"))
        .map_err(|_| Error::bad("Invalid management origin."))?;
    authorize.query_pairs_mut().extend_pairs([
        ("client_id", CLIENT_ID),
        ("response_type", "code"),
        ("resource", &resource),
        ("redirect_uri", &redirect),
        ("scope", &scope),
        ("state", &state),
        ("code_challenge", &challenge),
        ("code_challenge_method", "S256"),
    ]);
    let code = callback
        .code(&origin, state, authorize.as_str(), no_browser)
        .await?;
    let store = Store::lock(&origin).await?;
    let previous = store.read(&resource)?;
    let grant = exchange(
        &http,
        &origin,
        &scope,
        &[
            ("grant_type", "authorization_code"),
            ("redirect_uri", &redirect),
            ("code", &code),
            ("code_verifier", &verifier),
        ],
    )
    .await
    .map_err(ExchangeFailure::login_error)?;
    if let Some(old) = previous
        && let Err(error) = revoke(&http, &origin, &old).await
    {
        let _ = revoke(&http, &origin, &grant).await;
        return Err(error);
    }
    if let Err(error) = store.replace(&grant) {
        let _ = revoke(&http, &origin, &grant).await;
        return Err(error);
    }
    Ok(json!({"logged_in":true, "origin":origin, "scope":grant.scope}))
}

pub(super) async fn logout(endpoint: Endpoint) -> Result<Value> {
    let (http, origin) = endpoint.oauth()?;
    let store = Store::lock(&origin).await?;
    if let Some(grant) = store.read(&format!("{origin}/api/v1"))? {
        revoke(&http, &origin, &grant).await?;
        store.remove()?;
    }
    Ok(json!({"logged_in":false, "origin":origin}))
}

pub(super) async fn access_token(http: &Client, origin: &str) -> Result<String> {
    let store = Store::lock(origin).await?;
    let mut grant = store
        .read(&format!("{origin}/api/v1"))?
        .ok_or_else(sign_in)?;
    if grant.refreshing {
        return Err(Error::new(
            401,
            "unauthorized",
            "A previous refresh was interrupted. Run pages login again.",
        ));
    }
    if grant.expires_at > Timestamp::now().as_second() + 30 {
        return Ok(grant.access_token);
    }
    // The refresh token can be spent exactly once. Record the attempt *before*
    // sending, so a crash or lost response can never lead to accidental reuse.
    grant.refreshing = true;
    store.replace(&grant)?;
    let rotated = exchange(
        http,
        origin,
        &grant.scope,
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", &grant.refresh_token),
        ],
    )
    .await;
    let rotated = match rotated {
        Ok(new)
            if new.refresh_token != grant.refresh_token
                && new.access_token != grant.access_token =>
        {
            new
        }
        Err(ExchangeFailure::InvalidGrant) => {
            store.remove()?;
            return Err(sign_in());
        }
        Err(ExchangeFailure::NotConsumed(error)) => {
            grant.refreshing = false;
            store.replace(&grant)?;
            return Err(error);
        }
        _ => {
            let mut error = Error::new(
                503,
                "unavailable",
                "Could not confirm token rotation. Run pages login again.",
            );
            error.retryable = false;
            return Err(error);
        }
    };
    if let Err(error) = store.replace(&rotated) {
        let _ = revoke(http, origin, &rotated).await;
        return Err(error);
    }
    Ok(rotated.access_token)
}
