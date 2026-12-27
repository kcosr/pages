//! Strict host, cookie and proxy boundaries for application and content origins.
use crate::{
    App, Error, Result, auth, execute, mcp, microsoft, parse, postgres, publishing,
    registry::{self, Domain, Operation},
    shell, viewer,
};
use axum::{
    Json, Router,
    body::{Body, to_bytes},
    extract::{Request, State},
    http::{HeaderMap, Method, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde_json::{Value, json};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{
    net::TcpListener,
    sync::{Semaphore, watch},
    task::JoinSet,
};
use uuid::Uuid;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Listener {
    Management,
    Content,
}

#[derive(Clone)]
struct Guard {
    kind: Listener,
    host: String,
    issuer: String,
    frame_origin: String,
    proxy_hash: Option<Vec<u8>>,
    pool: sqlx::PgPool,
    requests: Arc<Semaphore>,
}
impl Guard {
    fn new(app: &App, kind: Listener) -> Self {
        let config = &app.config;
        let origin = match kind {
            Listener::Management => &config.management_origin,
            Listener::Content => &config.content_origin,
        };
        Self {
            kind,
            host: origin.split_once("://").unwrap().1.into(),
            issuer: config.management_origin.clone(),
            frame_origin: config.content_origin.clone(),
            proxy_hash: config.proxy_hash.clone(),
            pool: app.pool.clone(),
            requests: Arc::new(Semaphore::new(96)),
        }
    }
    // Source throttling is available only through a proxy which overwrites the
    // address, authenticates with the configured key and owns the TLS boundary.
    async fn allow(&self, h: &HeaderMap, path: &str, method: &Method) -> Result<()> {
        validate_headers(self, h)?;
        let Some(source) = h.get("x-pages-client-ip") else {
            return Ok(());
        };
        if self.proxy_hash.is_none() || h.get_all("x-pages-client-ip").iter().count() != 1 {
            return Err(Error::forbidden());
        }
        let client = source
            .to_str()
            .ok()
            .and_then(|s| s.parse::<std::net::IpAddr>().ok())
            .ok_or_else(Error::forbidden)?;
        let (purpose, max) = match (path, method.as_str()) {
            // Authorization also bounds anonymous requests without a proxy IP.
            // Its handler can distinguish a verified session behind a shared address.
            ("/oauth/token" | "/oauth/revoke", "POST") => ("oauth-tokens", 600),
            ("/auth/microsoft/start", "GET") => ("oidc-start", 120),
            ("/auth/microsoft/callback", "GET") => ("oidc-callback", 120),
            ("/api/v1/links/redeem", "POST") => ("redeem", 300),
            ("/api/v1/session", "POST") => ("login-source", 60),
            _ => return Ok(()),
        };
        auth::throttle(&self.pool, purpose, &client.to_string(), max, 60).await?;
        Ok(())
    }
}

tokio::task_local! {
    pub(crate) static REQUEST_ID:Uuid;
}
fn validate_headers(g: &Guard, h: &HeaderMap) -> Result<()> {
    match (&g.proxy_hash, h.get("x-pages-proxy-key")) {
        (Some(expected), Some(k))
            if h.get_all("x-pages-proxy-key").iter().count() == 1
                && expected == &crate::digest(k.as_bytes()) => {}
        (None, None) => {}
        _ => return Err(Error::forbidden()),
    }
    if h.get_all(header::HOST).iter().count() != 1
        || h.get(header::HOST).is_none_or(|v| v != g.host.as_str())
    {
        return Err(Error::bad("Unexpected request host."));
    }
    for header in [
        "forwarded",
        "x-forwarded-host",
        "x-forwarded-user",
        "x-real-user",
        "x-auth-request-user",
        "x-pages-user",
        "x-authenticated-user",
    ] {
        if h.contains_key(header) {
            return Err(Error::forbidden());
        }
    }
    if g.kind == Listener::Content
        && (h.contains_key(header::COOKIE) || h.contains_key(header::AUTHORIZATION))
    {
        return Err(Error::forbidden());
    }
    Ok(())
}

async fn boundary(State(g): State<Guard>, request: Request, next: Next) -> Response {
    REQUEST_ID
        .scope(Uuid::new_v4(), bounded_request(g, request, next))
        .await
}
async fn bounded_request(g: Guard, request: Request, next: Next) -> Response {
    let request_id = REQUEST_ID.get();
    let now = Instant::now();
    let resource = match request.uri().path() {
        "/mcp" => Some("/mcp"),
        p if p.starts_with("/api/v1/") => Some("/api/v1"),
        _ => None,
    };
    let mut response = match g.requests.try_acquire() {
        Ok(_permit) => match g
            .allow(request.headers(), request.uri().path(), request.method())
            .await
        {
            Ok(()) => next.run(request).await,
            Err(e) => e.into_response(),
        },
        Err(_) => Error::unavailable().into_response(),
    };
    if g.kind == Listener::Management
        && response.status() == StatusCode::UNAUTHORIZED
        && let Some(resource) = resource
    {
        let value = format!(
            "Bearer resource_metadata=\"{}/.well-known/oauth-protected-resource{}\"",
            g.issuer, resource
        );
        response
            .headers_mut()
            .insert(header::WWW_AUTHENTICATE, value.parse().unwrap());
    }
    let headers = response.headers_mut();
    headers.insert("x-request-id", request_id.to_string().parse().unwrap());
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, "nosniff".parse().unwrap());
    headers.insert(header::REFERRER_POLICY, "no-referrer".parse().unwrap());
    headers
        .entry(header::CACHE_CONTROL)
        .or_insert("private, no-store".parse().unwrap());
    headers.insert(
        "permissions-policy",
        "camera=(), microphone=(), geolocation=(), payment=(), usb=(), display-capture=()"
            .parse()
            .unwrap(),
    );
    if g.kind != Listener::Content {
        let csp = format!(
            "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self'; connect-src 'self'; frame-src {}; frame-ancestors 'none'; base-uri 'none'; object-src 'none'; form-action 'self'",
            g.frame_origin
        );
        headers.insert(header::CONTENT_SECURITY_POLICY, csp.parse().unwrap());
        headers.insert(header::X_FRAME_OPTIONS, "DENY".parse().unwrap());
    } else {
        headers.entry(header::CONTENT_SECURITY_POLICY).or_insert(
            "sandbox; default-src 'none'; frame-ancestors 'none'"
                .parse()
                .unwrap(),
        );
    }
    if response.status().is_server_error() {
        tracing::error!(%request_id,elapsed_ms=now.elapsed().as_millis() as u64,status=response.status().as_u16(),"service error")
    }
    response
}

fn typed(key: &str, raw: &str) -> Result<Value> {
    match key {
        "limit" | "index" | "offset" | "version_no" => raw
            .parse::<u64>()
            .map(Value::from)
            .map_err(|_| Error::bad("Expected an unsigned integer.")),
        "shared" | "include_text" | "recursive" | "folders_only" => raw
            .parse::<bool>()
            .map(Value::from)
            .map_err(|_| Error::bad("Expected true or false.")),
        _ => Ok(Value::String(raw.into())),
    }
}
fn route(method: &Method, path: &str) -> Result<(&'static Operation, Value)> {
    let path = path.strip_prefix("/api/v1").ok_or_else(Error::missing)?;
    let parts: Vec<_> = path.split('/').collect();
    let mut found = false;
    for op in registry::operations() {
        let pattern = op.path.split('/');
        if pattern.clone().count() != parts.len() {
            continue;
        }
        if !pattern
            .clone()
            .zip(&parts)
            .all(|(name, raw)| name == *raw || (name.starts_with('{') && !raw.is_empty()))
        {
            continue;
        }
        if op.method != method.as_str() {
            found = true;
            continue;
        }
        let mut values = json!({});
        for (name, raw) in pattern.zip(&parts) {
            if name.starts_with('{') {
                let key = &name[1..name.len() - 1];
                values[key] = typed(key, raw)?;
            }
        }
        return Ok((op, values));
    }
    if found {
        return Err(Error::new(405, "method_not_allowed", "Unsupported method."));
    }
    Err(Error::missing())
}

fn json_content(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| {
            v.split(';')
                .next()
                .unwrap()
                .trim()
                .eq_ignore_ascii_case("application/json")
        })
}
async fn bounded(body: Body, max: usize) -> Result<axum::body::Bytes> {
    to_bytes(body, max)
        .await
        .map_err(|_| Error::new(413, "too_large", "Request exceeds the permitted size."))
}
async fn api(State(app): State<App>, req: Request) -> Result<Response> {
    let (parts, body) = req.into_parts();
    let (spec, mut input) = route(&parts.method, parts.uri.path())?;
    let op = spec.name;
    let headers = &parts.headers;
    let write = parts.method != Method::GET;
    auth::origin(&app, headers, false)?;
    if write && parts.uri.query().is_some() {
        return Err(Error::bad("Pass mutation fields in the request body."));
    }
    if spec.domain == Domain::Upload {
        let a = auth::authenticate(&app, headers, true, "/api/v1").await?;
        if !a.has("submit") {
            return Err(Error::forbidden());
        }
        if headers
            .get(header::CONTENT_TYPE)
            .is_none_or(|v| v != "application/octet-stream")
        {
            return Err(Error::new(
                415,
                "unsupported_media_type",
                "Send application/octet-stream.",
            ));
        }
        static LARGE: Semaphore = Semaphore::const_new(4);
        let _slot = LARGE
            .try_acquire()
            .map_err(|_| Error::new(429, "upload_busy", "Retry shortly."))?;
        let result = publishing::upload_stream(&app, &a, parse(&input["upload_id"])?, body).await?;
        return Ok(Json(result).into_response());
    }
    let mut add = |key: String, v: Value| -> Result<()> {
        if input.get(&key).is_some() {
            return Err(Error::bad("A request field was supplied twice."));
        }
        input[key] = v;
        Ok(())
    };
    if write {
        let bytes = bounded(body, if op == "sign_in" { 8192 } else { 1024 * 1024 }).await?;
        if !bytes.is_empty() {
            if !json_content(headers) {
                return Err(Error::new(
                    415,
                    "unsupported_media_type",
                    "Send application/json.",
                ));
            }
            let Value::Object(obj) = crate::contracts::parse_json(&bytes)? else {
                return Err(Error::bad("Expected a JSON object."));
            };
            for (k, v) in obj {
                add(k, v)?;
            }
        }
    } else if let Some(query) = parts.uri.query() {
        for (k, v) in url::form_urlencoded::parse(query.as_bytes()) {
            let value = typed(&k, &v)?;
            add(k.into_owned(), value)?;
        }
    }
    if spec.domain == Domain::Session {
        if op != "sign_in" && input != json!({}) {
            return Err(Error::bad("Unexpected fields."));
        }
        if op == "options" {
            let flag: bool =
                sqlx::query_scalar("SELECT multi_user AND microsoft_enabled FROM site")
                    .fetch_one(&app.pool)
                    .await?;
            return Ok(Json(json!({"microsoft_enabled":flag})).into_response());
        }
        if op == "sign_in" {
            let (cookie, data) = auth::sign_in(&app, headers, &input).await?;
            return Ok(([(header::SET_COOKIE, cookie)], Json(data)).into_response());
        }
        let a = auth::authenticate(&app, headers, write, "/api/v1").await?;
        a.require_session()?;
        if op == "sign_out" {
            auth::logout(&app.pool, &a).await?;
            return Ok(
                (StatusCode::NO_CONTENT, [(header::SET_COOKIE, auth::LOGOUT)]).into_response(),
            );
        }
        let raw = auth::cookie(headers)?.ok_or_else(Error::unauthorized)?;
        let result = auth::session_info(&mut *app.pool.acquire().await?, a.user_id, raw).await?;
        return Ok(Json(result).into_response());
    }
    if spec.domain == Domain::View {
        auth::origin(&app, headers, true)?;
        if headers.contains_key(header::AUTHORIZATION) {
            return Err(Error::forbidden());
        }
        let a = if auth::cookie(headers)?.is_some() || op == "views" {
            Some(auth::authenticate(&app, headers, true, "/api/v1").await?)
        } else {
            None
        };
        return Ok(Json(viewer::view(&app, a.as_ref(), op, &input).await?).into_response());
    }
    let a = auth::authenticate(&app, headers, write, "/api/v1").await?;
    let consent = if matches!(op, "consent" | "consent_decision") {
        Some(crate::oauth::bind_browser(&app, headers, &mut input)?)
    } else {
        None
    };
    let data = Box::pin(execute(&app, &a, op, input)).await?;
    if let Some(id) = consent
        && op == "consent_decision"
    {
        return Ok((
            [(header::SET_COOKIE, crate::oauth::clear_browser(id))],
            Json(data),
        )
            .into_response());
    }
    Ok(Json(data).into_response())
}
async fn tool(State(app): State<App>, request: Request) -> Result<Response> {
    let (parts, body) = request.into_parts();
    auth::origin(&app, &parts.headers, false)?;
    if parts.uri.query().is_some() || parts.headers.contains_key(header::COOKIE) {
        return Err(Error::forbidden());
    }
    let a = auth::authenticate(&app, &parts.headers, false, "/mcp").await?;
    let bytes = bounded(body, 1024 * 1024).await?;
    Box::pin(mcp::handle(&app, &a, &parts.headers, &bytes)).await
}
async fn page(req: Request) -> Response {
    if req.uri().path().starts_with("/api/")
        || req.uri().path().starts_with("/auth/")
        || req.uri().path().starts_with("/oauth/")
        || req.uri().path().starts_with("/.well-known/")
    {
        return Error::missing().into_response();
    }
    if req.method() != Method::GET && req.method() != Method::HEAD {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    shell::get(req.uri().path())
}
pub fn management(app: App) -> Router {
    Router::new()
        .merge(microsoft::routes())
        .route("/api/v1/{*route}", axum::routing::any(api))
        .route("/mcp", post(tool))
        .merge(crate::oauth::routes())
        .fallback(page)
        .layer(middleware::from_fn_with_state(
            Guard::new(&app, Listener::Management),
            boundary,
        ))
        .with_state(app)
}
pub fn content(app: App) -> Router {
    Router::new()
        .route(
            "/v/{*path}",
            get(|State(app): State<App>, req: Request| async move {
                viewer::respond(&app, req).await
            }),
        )
        .layer(middleware::from_fn_with_state(
            Guard::new(&app, Listener::Content),
            boundary,
        ))
        .with_state(app)
}
pub fn health(app: App) -> Router {
    let monitoring = app.clone();
    Router::new()
        .route(
            "/metrics",
            get(move || async move { crate::monitor::metrics(monitoring).await }),
        )
        .route("/live", get(|| async { StatusCode::OK }))
        .route(
            "/ready",
            get(move || async move {
                if postgres::ready(&app.pool).await {
                    StatusCode::OK
                } else {
                    StatusCode::SERVICE_UNAVAILABLE
                }
            }),
        )
}

async fn cleanup(app: &App) -> Result<()> {
    let mut tx = app.pool.begin().await?;
    let acquired: bool = sqlx::query_scalar("SELECT pg_try_advisory_xact_lock(6136756215614)")
        .fetch_one(&mut *tx)
        .await?;
    if !acquired {
        return Ok(());
    }
    for table in [
        "view_tickets",
        "oidc_flows",
        "oauth_requests",
        "oauth_tokens",
        "uploads",
    ] {
        sqlx::query(sqlx::AssertSqlSafe(format!("DELETE FROM {table} WHERE ctid IN (SELECT ctid FROM {table} WHERE expires_at<now() ORDER BY expires_at LIMIT 200 FOR UPDATE SKIP LOCKED)"))).execute(&mut *tx).await?;
    }
    sqlx::query("DELETE FROM rate_windows WHERE bucket IN (SELECT bucket FROM rate_windows WHERE opens_at<now() LIMIT 500 FOR UPDATE SKIP LOCKED)").execute(&mut *tx).await?;
    sqlx::query("SELECT expire_purge_confirmations(200)")
        .execute(&mut *tx)
        .await?;
    let collected: i64 = sqlx::query_scalar("SELECT collect_blobs(64)")
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    if collected > 0 {
        app.blobs.clear();
    }
    Ok(())
}

pub async fn serve(app: App) -> Result<()> {
    let config = app.config.clone();
    if !sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT FROM users WHERE administrator)")
        .fetch_one(&app.pool)
        .await?
    {
        return Err(Error::bad(
            "Run pages admin bootstrap before serving requests.",
        ));
    }
    microsoft::check(&app).await?;
    let endpoints = [
        (config.management_bind, management(app.clone())),
        (config.content_bind, content(app.clone())),
        (config.health_bind, health(app.clone())),
    ];
    let (stop, rx) = watch::channel(false);
    let mut tasks = JoinSet::new();
    for (addr, router) in endpoints {
        let listener = TcpListener::bind(addr).await?;
        let mut rx = rx.clone();
        tracing::info!(%addr,"listener ready");
        tasks.spawn(async move {
            axum::serve(listener, router)
                .with_graceful_shutdown(async move {
                    let _ = rx.changed().await;
                })
                .await
        });
    }
    let workers = app.clone();
    let maintenance = tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(10));
        let mut count = 0;
        loop {
            ticker.tick().await;
            if count % 6 == 0 && cleanup(&workers).await.is_err() {
                tracing::warn!("maintenance pass failed");
            }
            if publishing::backfill(&workers.pool, 32).await.is_err() {
                tracing::warn!("index catch-up failed");
            }
            count += 1;
        }
    });
    let directory = microsoft::start_worker(app.clone());
    tokio::select! {
        _=shutdown()=>{},
        _=tasks.join_next()=>return Err(Error::unavailable())
    };
    stop.send_replace(true);
    maintenance.abort();
    directory.abort();
    let _ = tokio::time::timeout(Duration::from_secs(30), async {
        while tasks.join_next().await.is_some() {}
    })
    .await;
    tasks.shutdown().await;
    app.pool.close().await;
    Ok(())
}
async fn shutdown() {
    #[cfg(unix)]
    {
        let mut sig = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("SIGTERM");
        tokio::select! { _=tokio::signal::ctrl_c()=>{},_=sig.recv()=>{} }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
}
