#[path = "../../tests/microsoft/acceptance.rs"]
mod acceptance;
#[path = "../../tests/microsoft/provider.rs"]
pub(super) mod peer;

use super::{
    directory,
    provider::{Person, SessionContext},
    *,
};
use crate::postgres::fixture;
use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
    response::Response,
};
use serde_json::{Value, json};
use std::{collections::HashMap, sync::Arc};
use tower::ServiceExt;

#[test]
fn seal_binds_context_and_supports_key_rotation() {
    let current = peer::configured_provider(vec![[2; 32], [1; 32]]);
    let old = peer::configured_provider(vec![[1; 32]]);
    let retired = peer::configured_provider(vec![[2; 32]]);
    let sealed = old.seal(b"browser", b"nonce and verifier").unwrap();
    assert_eq!(
        current.open(b"browser", &sealed).unwrap(),
        b"nonce and verifier"
    );
    assert!(current.open(b"changed", &sealed).is_err());
    assert!(retired.open(b"browser", &sealed).is_err());
    let sealed = current.seal(b"browser", b"nonce and verifier").unwrap();
    assert!(retired.open(b"browser", &sealed).is_ok());
    assert!(old.open(b"browser", &sealed).is_err());
}

#[tokio::test]
async fn signed_exchange_key_rollover_and_graph_bounds() {
    let (reg, provider, mock) = peer::fixture().await;
    let flow = SessionContext {
        nonce: "nonce".into(),
        verifier: "verifier".into(),
    };
    let exchange = || {
        provider.exchange(
            reg,
            &flow,
            "https://pages.example.test/auth/microsoft/callback",
            "fixture",
            false,
        )
    };
    let id = exchange().await.unwrap();
    mock.lock().unwrap().kid = "rotated".into();
    assert!(exchange().await.is_ok());
    mock.lock().unwrap().bad_signature = true;
    assert!(exchange().await.is_err());
    assert_eq!(mock.lock().unwrap().key_reads, 2);
    assert_eq!(mock.lock().unwrap().graph_calls, 0);
    let groups: Vec<_> = (0..43).map(|_| Uuid::new_v4()).collect();
    mock.lock().unwrap().graph_groups = groups.clone();
    let Person::Active { observation, .. } =
        provider.person(reg, id.object, &groups).await.unwrap()
    else {
        panic!()
    };
    assert_eq!(observation.memberships, groups);
    assert_eq!(mock.lock().unwrap().jobs, vec![20, 20, 3]);
    mock.lock().unwrap().fail_batch = 5;
    assert!(provider.person(reg, id.object, &groups).await.is_err());
    assert_eq!(
        mock.lock().unwrap().token_grants,
        vec![
            "authorization_code",
            "authorization_code",
            "authorization_code",
            "client_credentials"
        ]
    );
    mock.lock().unwrap().hidden = true;
    assert!(provider.check_directory(reg, &groups).await.is_err());
    mock.lock().unwrap().fail_user = 429;
    assert_eq!(
        provider
            .person(reg, id.object, &[])
            .await
            .err()
            .unwrap()
            .after,
        Some(42)
    );
    mock.lock().unwrap().fail_user = 404;
    assert!(provider.person(reg, id.object, &[]).await.is_err());
    mock.lock().unwrap().fail_user = 0;
    mock.lock().unwrap().missing = Some(id.object);
    assert!(matches!(
        provider.person(reg, id.object, &[]).await,
        Ok(Person::Blocked)
    ));
}

async fn request(app: &App, path: &str, cookie: &str) -> Response {
    crate::server::management(app.clone())
        .oneshot(
            Request::builder()
                .uri(path)
                .header(header::HOST, "pages.example.test")
                .header(header::COOKIE, cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap()
}

async fn begin(app: &App, mock: &peer::Mock) -> (String, String) {
    begin_return(app, mock, "/admin").await
}
async fn begin_return(app: &App, mock: &peer::Mock, path: &str) -> (String, String) {
    let res = request(app, &format!("/auth/microsoft/start?return_to={path}"), "").await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    let cookie = res.headers()[header::SET_COOKIE].to_str().unwrap();
    assert!(cookie.contains("Secure; HttpOnly; SameSite=Lax; Path=/; Max-Age=600"));
    let url = url::Url::parse(res.headers()[header::LOCATION].to_str().unwrap()).unwrap();
    let q: HashMap<_, _> = url.query_pairs().into_owned().collect();
    assert_eq!(q["scope"], "openid profile");
    assert_eq!(q["code_challenge_method"], "S256");
    let mut state = mock.lock().unwrap();
    state.nonce = q["nonce"].clone();
    state.challenge = q["code_challenge"].clone();
    (
        format!("/auth/microsoft/callback?state={}&code=unused", q["state"]),
        cookie.split(';').next().unwrap().to_owned(),
    )
}

async fn assert_status(response: Response, status: StatusCode) {
    if response.status() != status {
        let actual = response.status();
        let bytes = to_bytes(response.into_body(), 1 << 16).await.unwrap();
        panic!(
            "expected {status}, got {actual}, {}",
            String::from_utf8_lossy(&bytes)
        );
    }
}

pub(super) async fn database() -> (fixture::Postgres, App, Registration, peer::Mock) {
    let pg = fixture::Postgres::new().await;
    let (reg, provider, mock) = peer::fixture().await;
    let mut app = App::test(pg.runtime.clone());
    Arc::make_mut(&mut app.config).management_origin = "https://pages.example.test".into();
    app.microsoft = Arc::new(Microsoft {
        provider: Some(provider),
        ..Microsoft::default()
    });
    (pg, app, reg, mock)
}

pub(super) async fn seed(
    pg: &fixture::Postgres,
    app: &App,
    reg: Registration,
    group: Uuid,
    graph: bool,
) {
    sqlx::query("UPDATE site SET multi_user=true,microsoft_enabled=true,tenant_id=$1,client_id=$2,directory_enabled=$3,directory_key_hash=$4")
        .bind(reg.tenant).bind(reg.client).bind(graph).bind(&app.microsoft.require().unwrap().fingerprint).execute(&pg.owner).await.unwrap();
    sqlx::query("INSERT INTO principals(id,kind,display_name) VALUES($1,'group','Development')")
        .bind(group)
        .execute(&pg.runtime)
        .await
        .unwrap();
    sqlx::query("INSERT INTO groups(id,source) VALUES($1,'entra')")
        .bind(group)
        .execute(&pg.runtime)
        .await
        .unwrap();
    sqlx::query("INSERT INTO entra_groups(group_id,tenant_id,object_id,allow_sign_in) VALUES($1,$2,$1,true)")
        .bind(group).bind(reg.tenant).execute(&pg.runtime).await.unwrap();
}

async fn admitted(app: &App, user: Uuid) -> bool {
    sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM effective_principals($1))")
        .bind(user)
        .fetch_one(&app.pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn login_binds_browser_consumes_callbacks_and_replaces_membership() {
    let (pg, app, reg, mock) = database().await;
    let group = Uuid::new_v4();
    assert_status(
        request(&app, "/auth/microsoft/start", "").await,
        StatusCode::NOT_FOUND,
    )
    .await;
    assert_eq!(mock.lock().unwrap().key_reads, 0);
    seed(&pg, &app, reg, group, false).await;
    for path in [
        "%2F%2Finvalid",
        "%2F%5Cevil",
        "https%3A%2F%2Fexample.org",
        "%2F%23secret",
        "%2F%3Fkey%3Dsecret",
    ] {
        assert_status(
            request(&app, &format!("/auth/microsoft/start?return_to={path}"), "").await,
            StatusCode::BAD_REQUEST,
        )
        .await;
    }
    mock.lock().unwrap().claims = json!({"groups":[group]});
    let (url, cookie) = begin(&app, &mock).await;
    assert_status(
        request(&app, &url, "other=browser").await,
        StatusCode::UNAUTHORIZED,
    )
    .await;
    let error = url.replace("code=unused", "error=access_denied");
    assert_status(
        request(&app, &error, &cookie).await,
        StatusCode::UNAUTHORIZED,
    )
    .await;
    assert_status(request(&app, &url, &cookie).await, StatusCode::UNAUTHORIZED).await;
    assert_eq!(mock.lock().unwrap().exchanges, 0);
    let (url, cookie) = begin(&app, &mock).await;
    let failure = crate::server::management(app.clone())
        .oneshot(
            Request::builder()
                .uri(url.replace(
                    "code=unused",
                    "error=access_denied&error_description=private",
                ))
                .header(header::HOST, "pages.example.test")
                .header(header::ACCEPT, "text/html,application/xhtml+xml")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(failure.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        failure.headers()[header::LOCATION],
        "/?auth_error=microsoft"
    );
    assert_eq!(failure.headers()[header::REFERRER_POLICY], "no-referrer");
    assert_status(request(&app, &url, &cookie).await, StatusCode::UNAUTHORIZED).await;
    let (url, cookie) = begin(&app, &mock).await;
    let response = request(&app, &url, &cookie).await;
    assert_eq!(
        response
            .headers()
            .get(header::LOCATION)
            .and_then(|v| v.to_str().ok()),
        Some("/admin")
    );
    assert_eq!(response.headers()[header::REFERRER_POLICY], "no-referrer");
    assert_eq!(
        response
            .headers()
            .get_all(header::SET_COOKIE)
            .iter()
            .count(),
        2
    );
    assert_status(response, StatusCode::SEE_OTHER).await;
    assert_status(request(&app, &url, &cookie).await, StatusCode::UNAUTHORIZED).await;
    assert_eq!(mock.lock().unwrap().exchanges, 1);
    let id =
        sqlx::query_scalar::<_, Uuid>("SELECT user_id FROM entra_users WHERE admission='mapped'")
            .fetch_one(&app.pool)
            .await
            .unwrap();
    assert!(admitted(&app, id).await);
    sqlx::query("UPDATE entra_users SET observed_at=now()-interval '8 hours',valid_until=now()")
        .execute(&app.pool)
        .await
        .unwrap();
    assert!(!admitted(&app, id).await);
    let (url, cookie) = begin(&app, &mock).await;
    assert_status(request(&app, &url, &cookie).await, StatusCode::SEE_OTHER).await;
    assert!(admitted(&app, id).await);
    mock.lock().unwrap().claims = json!({"_claim_names":{"groups":"src1"},"_claim_sources":{"src1":{"endpoint":"https://never.example.test"}}});
    let (url, cookie) = begin(&app, &mock).await;
    assert_status(request(&app, &url, &cookie).await, StatusCode::FORBIDDEN).await;
    assert!(!admitted(&app, id).await);
    let (code, count): (String, i64) = sqlx::query_as(
        "SELECT last_error_code,(SELECT count(*) FROM entra_members) FROM entra_users",
    )
    .fetch_one(&app.pool)
    .await
    .unwrap();
    assert_eq!((code, count), ("groups_overage".into(), 0));
    sqlx::query("UPDATE entra_users SET admission='invited'")
        .execute(&app.pool)
        .await
        .unwrap();
    let (url, cookie) = begin(&app, &mock).await;
    assert_status(request(&app, &url, &cookie).await, StatusCode::SEE_OTHER).await;
    assert!(admitted(&app, id).await);
    assert_eq!(mock.lock().unwrap().graph_calls, 0);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM projects WHERE NOT shared")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(count, 1);
}

#[tokio::test]
async fn graph_initial_login_refresh_failure_removal_and_block() {
    let (pg, app, reg, mock) = database().await;
    let group = Uuid::new_v4();
    seed(&pg, &app, reg, group, true).await;
    mock.lock().unwrap().claims = json!({"groups":"ignored"});
    mock.lock().unwrap().graph_groups = vec![group];
    let (url, cookie) = begin(&app, &mock).await;
    assert_status(request(&app, &url, &cookie).await, StatusCode::SEE_OTHER).await;
    let id =
        sqlx::query_scalar::<_, Uuid>("SELECT user_id FROM entra_users WHERE admission='mapped'")
            .fetch_one(&app.pool)
            .await
            .unwrap();
    assert!(admitted(&app, id).await);
    mock.lock().unwrap().fail_user = 403;
    directory::tick(&app, true).await.unwrap();
    assert!(admitted(&app, id).await);
    let error: String = sqlx::query_scalar("SELECT last_error_code FROM entra_users")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(error, "microsoft_access_denied");
    mock.lock().unwrap().fail_user = 0;
    mock.lock().unwrap().graph_groups.clear();
    directory::tick(&app, true).await.unwrap();
    assert!(!admitted(&app, id).await);
    mock.lock().unwrap().graph_groups = vec![group];
    directory::tick(&app, true).await.unwrap();
    assert!(admitted(&app, id).await);
    let (before_block, cookie) = begin(&app, &mock).await;
    mock.lock().unwrap().active = false;
    directory::tick(&app, true).await.unwrap();
    assert!(!admitted(&app, id).await);
    let (revoked,suspended):(bool,bool)=sqlx::query_as("SELECT revoked_at IS NOT NULL,suspended_at IS NOT NULL
        FROM credentials JOIN projects ON projects.owner_id=credentials.user_id WHERE credentials.user_id=$1")
        .bind(id).fetch_one(&app.pool).await.unwrap();
    assert!(revoked && suspended);
    mock.lock().unwrap().active = true;
    directory::tick(&app, true).await.unwrap();
    assert!(admitted(&app, id).await);
    // Grant recovery requires a fresh flow, even for a confirmed Graph user.
    assert_status(
        request(&app, &before_block, &cookie).await,
        StatusCode::FORBIDDEN,
    )
    .await;
    assert!(
        sqlx::query_scalar::<_, bool>(
            "SELECT revoked_at IS NOT NULL FROM credentials WHERE user_id=$1"
        )
        .bind(id)
        .fetch_one(&app.pool)
        .await
        .unwrap()
    );
    assert!(
        sqlx::query_scalar::<_, bool>(
            "SELECT suspended_at IS NOT NULL FROM projects WHERE owner_id=$1"
        )
        .bind(id)
        .fetch_one(&app.pool)
        .await
        .unwrap()
    );
}

struct Admin<'a> {
    app: &'a App,
    headers: axum::http::HeaderMap,
}
impl<'a> Admin<'a> {
    async fn new(app: &'a App) -> Self {
        let mut tx = app.pool.begin().await.unwrap();
        let id = crate::auth::create_user(&mut tx, "owner", "Owner", "fixture-hash", true)
            .await
            .unwrap();
        let cookie = crate::auth::issue_session(&mut tx, id).await.unwrap();
        let pair = cookie.split(';').next().unwrap();
        let raw = pair.split_once('=').unwrap().1;
        let info = crate::auth::session_info(&mut tx, id, raw).await.unwrap();
        tx.commit().await.unwrap();
        let mut headers = axum::http::HeaderMap::new();
        headers.insert(header::HOST, "pages.example.test".parse().unwrap());
        headers.insert(header::CONTENT_TYPE, "application/json".parse().unwrap());
        headers.insert(header::COOKIE, pair.parse().unwrap());
        headers.insert(
            header::ORIGIN,
            app.config.management_origin.parse().unwrap(),
        );
        headers.insert(
            "x-csrf-token",
            info["csrf_token"].as_str().unwrap().parse().unwrap(),
        );
        Self { app, headers }
    }
    async fn request(&self, path: &str, body: &Value, status: u16) -> Value {
        let method = if body.is_null() {
            "GET"
        } else if path.is_empty() {
            "PUT"
        } else {
            "POST"
        };
        let mut body = body.clone();
        if method != "GET" && path != "/test" && body.get("operation_id").is_none() {
            body["operation_id"] = json!(Uuid::new_v4());
        }
        let mut req = Request::builder()
            .method(method)
            .uri(format!("/api/v1/admin/directory{path}"))
            .body(Body::from(body.to_string()))
            .unwrap();
        *req.headers_mut() = self.headers.clone();
        req.headers_mut()
            .insert("content-type", "application/json".parse().unwrap());
        let response = crate::server::management(self.app.clone())
            .oneshot(req)
            .await
            .unwrap();
        let actual = response.status().as_u16();
        let result: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 1 << 16).await.unwrap())
                .unwrap();
        assert_eq!(actual, status, "{method} {path}: {result}");
        result
    }
}

#[tokio::test]
async fn directory_settings_version_mappings_timers_and_revocation() {
    let (pg, app, reg, mock) = database().await;
    let mut admin = Admin::new(&app).await;
    admin.request("", &Value::Null, 404).await;
    sqlx::query("UPDATE site SET multi_user=true")
        .execute(&pg.owner)
        .await
        .unwrap();
    let initial = admin.request("", &Value::Null, 200).await;
    assert_eq!(initial["source"], "off");
    let group = Uuid::new_v4();
    let mut update = json!({"version":initial["version"],"tenant_id":reg.tenant,"client_id":reg.client,
        "settings":initial["settings"],"groups":[{"object_id":group,"display_name":"Staff","allow_sign_in":false,"enabled":true}]});
    let csrf = admin.headers.remove("x-csrf-token").unwrap();
    admin.request("", &update, 403).await;
    admin.headers.insert("x-csrf-token", csrf);
    update["settings"]["directory_enabled"] = json!(true);
    admin.request("", &update, 400).await;
    update["settings"]["directory_enabled"] = json!(false);
    update["settings"]["enabled"] = json!(true);
    let mut bad = update.clone();
    bad["settings"]["membership_renewal"] = json!(true);
    admin.request("", &bad, 400).await;
    let verified = admin
        .request(
            "/test",
            &json!({"tenant_id":reg.tenant,"client_id":reg.client,"directory_enabled":false}),
            200,
        )
        .await;
    assert_eq!(
        verified["callback"],
        "https://pages.example.test/auth/microsoft/callback"
    );
    let mut exact = update.clone();
    exact["operation_id"] = json!(Uuid::new_v4());
    let claims = admin.request("", &exact, 200).await;
    assert_eq!(claims, admin.request("", &exact, 200).await);
    exact["settings"]["enabled"] = json!(false);
    admin.request("", &exact, 409).await;
    admin.request("", &update, 409).await;
    update["version"] = claims["version"].clone();
    let object = mock.lock().unwrap().object;
    let invite = json!({"display_name":"Example","object_id":object});
    let invitation = admin.request("/invite", &invite, 200).await;
    admin.request("/invite", &invite, 409).await;
    let id = invitation["user_id"]
        .as_str()
        .unwrap()
        .parse::<Uuid>()
        .unwrap();
    let refresh = json!({"user_id":id});
    admin.request("/refresh", &refresh, 400).await;
    mock.lock().unwrap().claims = json!({"groups":[group]});
    let (path, cookie) = begin(&app, &mock).await;
    assert_status(request(&app, &path, &cookie).await, StatusCode::SEE_OTHER).await;
    let time = || {
        sqlx::query_scalar::<_, i32>(
            "SELECT extract(epoch FROM valid_until-observed_at)::int FROM entra_users",
        )
        .fetch_one(&app.pool)
    };
    assert_eq!(time().await.unwrap(), 28800);
    update["settings"]["external_membership_ttl"] = json!("15m");
    update["version"] = admin.request("", &update, 200).await["version"].clone();
    assert_eq!(time().await.unwrap(), 900);
    update["settings"]["external_membership_ttl"] = json!("never");
    update["version"] = admin.request("", &update, 200).await["version"].clone();
    assert_eq!(time().await.unwrap(), 900);
    assert_eq!(mock.lock().unwrap().graph_calls, 0);
    let (old_path, old_cookie) = begin(&app, &mock).await;
    mock.lock().unwrap().graph_groups = vec![group];
    update["settings"]["directory_enabled"] = json!(true);
    update["version"] = admin.request("", &update, 200).await["version"].clone();
    assert_status(
        request(&app, &old_path, &old_cookie).await,
        StatusCode::UNAUTHORIZED,
    )
    .await;
    assert!(admitted(&app, id).await);
    admin.request("/refresh", &refresh, 200).await;
    directory::tick(&app, false).await.unwrap();
    update["settings"]["directory_refresh_interval"] = json!("5m");
    admin.request("", &update, 200).await;
    let graph = admin.request("", &Value::Null, 200).await;
    assert_eq!(graph["users"][0]["source"], "graph");
    assert!(!graph["users"][0]["stale"].as_bool().unwrap());
    assert_eq!(
        sqlx::query_scalar::<_, i32>(
            "SELECT extract(epoch FROM next_refresh_at-last_attempt_at)::int FROM entra_users"
        )
        .fetch_one(&app.pool)
        .await
        .unwrap(),
        300
    );
    update["version"] = graph["version"].clone();
    update["settings"]["directory_enabled"] = json!(false);
    update["settings"]["enabled"] = json!(false);
    let disabled = admin.request("", &update, 200).await;
    assert_eq!(disabled["source"], "off");
    assert!(!admitted(&app, id).await);
    assert!(
        sqlx::query_scalar::<_, bool>(
            "SELECT revoked_at IS NOT NULL FROM credentials WHERE user_id=$1"
        )
        .bind(id)
        .fetch_one(&app.pool)
        .await
        .unwrap()
    );
    assert_eq!(admin.request("", &Value::Null, 200).await["source"], "off");
}

#[tokio::test]
async fn signed_microsoft_login_returns_to_pending_oauth_consent_without_auto_approval() {
    let (pg, app, reg, mock) = database().await;
    let group = Uuid::new_v4();
    seed(&pg, &app, reg, group, false).await;
    mock.lock().unwrap().claims = json!({"groups":[group]});
    let page=request(&app,&format!("/oauth/authorize?client_id=pages-cli&redirect_uri=http://127.0.0.1:4465/oauth/callback&response_type=code&code_challenge_method=S256&code_challenge={}",crate::secret()),"").await;
    assert_eq!(page.status(), StatusCode::SEE_OTHER);
    let path = page.headers()[header::LOCATION].to_str().unwrap();
    let binding = page.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    let id = path.strip_prefix("/authorize/").unwrap();
    let (callback, state) = begin_return(&app, &mock, path).await;
    let reply = request(&app, &callback, &format!("{binding}; {state}")).await;
    assert_eq!(reply.status(), StatusCode::SEE_OTHER);
    assert_eq!(reply.headers()[header::LOCATION], path);
    let session = reply
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find(|s| s.starts_with("__Host-pages="))
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    let api = format!("/api/v1/oauth/requests/{id}");
    assert_status(request(&app, &api, session).await, StatusCode::NOT_FOUND).await;
    let preview = request(&app, &api, &format!("{session}; {binding}")).await;
    assert_eq!(preview.status(), StatusCode::OK);
    let data: Value =
        serde_json::from_slice(&to_bytes(preview.into_body(), 4096).await.unwrap()).unwrap();
    assert_eq!(data["client_id"], "pages-cli");
    assert_eq!(data["resource"], "https://pages.example.test/mcp");
    assert_eq!(data["scopes"], json!(["browse"]));
    assert!(
        sqlx::query_scalar::<_, bool>(
            "SELECT code_hash IS NULL AND user_id IS NULL FROM oauth_requests"
        )
        .fetch_one(&app.pool)
        .await
        .unwrap()
    );
    assert_eq!(
        mock.lock().unwrap().token_grants,
        vec!["authorization_code"]
    );
    assert_eq!(mock.lock().unwrap().graph_calls, 0);
}
