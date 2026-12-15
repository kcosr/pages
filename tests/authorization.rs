//! Consent, resource boundaries and single-use credentials through the real
//! Pages listener and the restricted PostgreSQL runtime role.
mod cli_support;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use cli_support::{PROJECT, Site};
use pages::{digest, secret};
use reqwest::{RequestBuilder, Response, Url, header, redirect::Policy};
use serde_json::{Value, json};
use std::collections::HashMap;
use uuid::Uuid;

const REDIRECT: &str = "http://127.0.0.1:35002/oauth/callback";
const SESSION: &str = "__Host-pages=browser";
const APP: &str = "/api/v1/admin/oauth/clients";
const STATE: &str = "session+1&branch/#=?";

async fn site() -> Site {
    let mut s = Site::new().await;
    s.client = reqwest::Client::builder()
        .no_proxy()
        .redirect(Policy::none())
        .build()
        .unwrap();
    sqlx::query("UPDATE site SET allow_api_tokens=false")
        .execute(&s.pg.owner)
        .await
        .unwrap();
    s
}
async fn send(request: RequestBuilder, status: u16) -> Response {
    let r = request.send().await.unwrap();
    assert_eq!(r.status(), status, "{}", r.url().path());
    assert!(
        r.headers()[header::CACHE_CONTROL]
            .to_str()
            .unwrap()
            .contains("no-store")
    );
    r
}
async fn json(req: RequestBuilder, status: u16) -> Value {
    send(req, status).await.json().await.unwrap()
}
fn session(s: &Site, req: RequestBuilder, cookie: &str) -> RequestBuilder {
    req.header("origin", &s.public)
        .header("cookie", cookie)
        .header("x-csrf-token", "csrf")
}
fn api(s: &Site, path: &str, token: &Value) -> RequestBuilder {
    s.client
        .get(format!("{}/api/v1/{path}", s.public))
        .bearer_auth(token["access_token"].as_str().unwrap())
}
fn parameters(s: &Site, verifier: &str) -> Value {
    json!({"response_type":"code","client_id":"pages-cli","redirect_uri":REDIRECT,
        "resource":format!("{}/api/v1",s.public),"scope":"browse submit","state":STATE,
        "code_challenge":URL_SAFE_NO_PAD.encode(digest(verifier.as_bytes())),"code_challenge_method":"S256"})
}
fn start(s: &Site, params: &Value) -> RequestBuilder {
    s.client
        .get(format!("{}/oauth/authorize", s.public))
        .query(params)
}
fn callback(url: &str) -> HashMap<String, String> {
    Url::parse(url)
        .unwrap()
        .query_pairs()
        .into_owned()
        .collect()
}

struct Flow {
    cookie: String,
    path: String,
    verifier: String,
    params: Value,
}
impl Flow {
    async fn new(s: &Site, client: Option<(&str, &str)>) -> Self {
        let verifier = secret();
        let mut params = parameters(s, &verifier);
        if let Some((id, url)) = client {
            params["client_id"] = json!(id);
            params["redirect_uri"] = json!(url);
        }
        let r = send(start(s, &params), 303).await;
        let id = r.headers()[header::LOCATION]
            .to_str()
            .unwrap()
            .strip_prefix("/authorize/")
            .unwrap();
        let cookie = r.headers()[header::SET_COOKIE].to_str().unwrap();
        for flag in [
            "Secure",
            "HttpOnly",
            "SameSite=Lax",
            "Path=/",
            "Max-Age=600",
        ] {
            assert!(cookie.contains(flag))
        }
        Self {
            cookie: format!("{SESSION}; {}", cookie.split(';').next().unwrap()),
            path: format!("{}/api/v1/oauth/requests/{id}", s.public),
            verifier,
            params,
        }
    }
    fn decide(&self, s: &Site, projects: &[Uuid]) -> RequestBuilder {
        session(s, s.client.post(&self.path), &self.cookie)
            .json(&json!({"approve":true,"project_ids":projects}))
    }
    async fn approve(&self, s: &Site) -> Value {
        self.approve_project(s, PROJECT).await
    }
    async fn approve_project(&self, s: &Site, project: Uuid) -> Value {
        let r = send(self.decide(s, &[project]), 200).await;
        let expired = r.headers()[header::SET_COOKIE].to_str().unwrap();
        assert!(
            expired.contains("Max-Age=0")
                && expired.contains("Secure")
                && expired.contains("HttpOnly")
        );
        assert!(self.cookie.contains(expired.split('=').next().unwrap()));
        let reply: Value = r.json().await.unwrap();
        let url = reply["redirect_uri"].as_str().unwrap();
        assert!(url.starts_with(self.params["redirect_uri"].as_str().unwrap()));
        let query = callback(url);
        assert_eq!(query["iss"], s.public);
        assert_eq!(query["state"], STATE);
        json!({"grant_type":"authorization_code","code":query["code"],"client_id":self.params["client_id"],
            "code_verifier":self.verifier,"resource":self.params["resource"],"redirect_uri":self.params["redirect_uri"]})
    }
}
fn exchange(s: &Site, args: &Value) -> RequestBuilder {
    s.client
        .post(format!("{}/oauth/token", s.public))
        .form(args)
}
fn rotate(s: &Site, tokens: &Value) -> RequestBuilder {
    exchange(
        s,
        &json!({"client_id":"pages-cli","grant_type":"refresh_token","refresh_token":tokens["refresh_token"]}),
    )
}
async fn connect(s: &Site) -> Value {
    let code = Flow::new(s, None).await.approve(s).await;
    json(exchange(s, &code), 200).await
}

#[tokio::test]
async fn discovery_exact_redirects_proof_and_browser_binding() {
    let s = site().await;
    for (path, resource) in [("/api/v1/projects", "/api/v1"), ("/mcp", "/mcp")] {
        let url = format!("{}{path}", s.public);
        let req = if path == "/mcp" {
            s.client.post(url)
        } else {
            s.client.get(url)
        };
        let r = send(req, 401).await;
        let metadata = format!(
            "{}/.well-known/oauth-protected-resource{resource}",
            s.public
        );
        assert_eq!(
            r.headers()[header::WWW_AUTHENTICATE],
            format!("Bearer resource_metadata=\"{metadata}\"")
        );
        let data = json(s.client.get(metadata), 200).await;
        assert_eq!(data["resource"], format!("{}{resource}", s.public));
        assert_eq!(data["authorization_servers"], json!([s.public]));
    }
    let meta = json(
        s.client.get(format!(
            "{}/.well-known/oauth-authorization-server",
            s.public
        )),
        200,
    )
    .await;
    assert_eq!(meta["code_challenge_methods_supported"], json!(["S256"]));
    assert_eq!(meta["issuer"], s.public);
    assert!(meta.get("registration_endpoint").is_none());
    let mut params = parameters(&s, &secret());
    for invalid in [
        "http://localhost:35002/oauth/callback",
        "http://127.0.0.1.attacker.test/oauth/callback",
        "http://127.0.0.1:42/other/../oauth/callback",
        "http://127.0.0.1:42/oauth/callback?other=x",
        "http://127.0.0.1:42/oauth/callback#fragment",
        "http://127.0.0.1:0/oauth/callback",
    ] {
        params["redirect_uri"] = json!(invalid);
        assert!(
            !send(start(&s, &params), 400)
                .await
                .headers()
                .contains_key(header::LOCATION)
        );
    }
    let params = parameters(&s, &secret());
    send(start(&s, &params).query(&[("client_id", "other")]), 400).await;
    for (key, wrong, expected) in [
        ("response_type", "token", "unsupported_response_type"),
        ("code_challenge_method", "plain", "invalid_request"),
        ("code_challenge", "short", "invalid_request"),
        ("scope", "activate", "invalid_scope"),
        ("scope", "browse browse", "invalid_scope"),
        ("scope", "admin", "invalid_scope"),
        ("resource", "https://elsewhere.test/mcp", "invalid_target"),
    ] {
        let mut p = params.clone();
        p[key] = json!(wrong);
        let r = send(start(&s, &p), 303).await;
        let args = callback(r.headers()[header::LOCATION].to_str().unwrap());
        assert_eq!(args["state"], STATE);
        assert_eq!(args["error"], expected);
        assert_eq!(args["iss"], s.public);
    }
    let flow = Flow::new(&s, None).await;
    let other = Flow::new(&s, None).await;
    for cookie in [SESSION, &other.cookie] {
        send(s.client.get(&flow.path).header("cookie", cookie), 404).await;
    }
    send(
        s.client
            .get(&flow.path)
            .header("cookie", &flow.cookie)
            .query(&[("binding", "x")]),
        403,
    )
    .await;
    let preview = json(s.client.get(&flow.path).header("cookie", &flow.cookie), 200).await;
    assert_eq!(preview["client_id"], "pages-cli");
    assert_eq!(preview["scopes"], json!(["browse", "submit"]));
    assert!(preview.get("state").is_none());
    send(
        s.client
            .post(&flow.path)
            .header("origin", &s.public)
            .header("cookie", &flow.cookie)
            .json(&json!({"approve":true,"project_ids":[PROJECT]})),
        403,
    )
    .await;
    send(flow.decide(&s, &[]), 400).await;
    send(flow.decide(&s, &[PROJECT, PROJECT]), 400).await;
    send(flow.decide(&s, &[Uuid::new_v4()]), 404).await;
    let denied = send(
        session(&s, s.client.post(&flow.path), &flow.cookie)
            .json(&json!({"approve":false,"project_ids":[]})),
        200,
    )
    .await;
    assert!(
        denied.headers()[header::SET_COOKIE]
            .to_str()
            .unwrap()
            .contains("Max-Age=0")
    );
    let denied: Value = denied.json().await.unwrap();
    let result = callback(denied["redirect_uri"].as_str().unwrap());
    assert_eq!(result["error"], "access_denied");
    assert!(!result.contains_key("code"));
    send(flow.decide(&s, &[PROJECT]), 404).await;
    sqlx::query("UPDATE oauth_requests SET expires_at=now()")
        .execute(&s.pg.owner)
        .await
        .unwrap();
    send(other.decide(&s, &[PROJECT]), 404).await;
}

#[tokio::test]
async fn code_exchange_is_single_use_and_bound_to_the_original_resource() {
    let s = site().await;
    let f = Flow::new(&s, None).await;
    let params = f.approve(&s).await;
    send(f.decide(&s, &[PROJECT]), 404).await;
    let secret = secret();
    for (key, wrong, reason) in [
        ("code_verifier", secret.as_str(), "invalid_grant"),
        ("code_verifier", "short", "invalid_grant"),
        (
            "redirect_uri",
            "http://127.0.0.1:42/oauth/callback",
            "invalid_grant",
        ),
        ("scope", "browse submit activate", "invalid_scope"),
        ("resource", &format!("{}/mcp", s.public), "invalid_target"),
    ] {
        let mut bad = params.clone();
        bad[key] = json!(wrong);
        assert_eq!(json(exchange(&s, &bad), 400).await["error"], reason);
    }
    send(
        exchange(&s, &params).basic_auth("pages-cli", Some("x")),
        401,
    )
    .await;
    send(exchange(&s, &params).header("cookie", SESSION), 400).await;
    send(exchange(&s, &params).query(&[("token", "unknown")]), 400).await;
    send(
        s.client
            .post(format!("{}/oauth/token", s.public))
            .json(&params),
        400,
    )
    .await;
    send(
        s.client
            .post(format!("{}/oauth/token", s.public))
            .header("content-type", "application/x-www-form-urlencoded")
            .body("client_id=pages-cli&client_id=pages-cli"),
        400,
    )
    .await;
    let grant = json(exchange(&s, &params), 200).await;
    assert_eq!(grant["expires_in"], 900);
    assert_eq!(grant["resource"], params["resource"]);
    assert_eq!(grant["scope"], "browse submit");
    assert_eq!(grant["token_type"], "Bearer");
    let list = json(api(&s, "projects", &grant), 200).await;
    assert_eq!(list["items"].as_array().unwrap().len(), 1);
    assert_eq!(list["items"][0]["id"], json!(PROJECT));
    for path in [
        "admin/oauth/clients",
        "account/tokens",
        "account/connections",
    ] {
        send(api(&s, path, &grant), 403).await;
    }
    send(
        s.rpc(grant["access_token"].as_str().unwrap(), json!({})),
        401,
    )
    .await;
    send(
        api(
            &s,
            "projects",
            &json!({"access_token":grant["refresh_token"]}),
        ),
        401,
    )
    .await;
    assert_eq!(
        json(exchange(&s, &params), 400).await["error"],
        "invalid_grant"
    );
    send(api(&s, "projects", &grant), 401).await;
    send(rotate(&s, &grant), 400).await;
    let expired = Flow::new(&s, None).await.approve(&s).await;
    sqlx::query("UPDATE oauth_requests SET expires_at=now()")
        .execute(&s.pg.owner)
        .await
        .unwrap();
    send(exchange(&s, &expired), 400).await;
    let stale = Flow::new(&s, None).await.approve(&s).await;
    sqlx::query("UPDATE users SET security_version=security_version+1")
        .execute(&s.pg.owner)
        .await
        .unwrap();
    send(exchange(&s, &stale), 400).await;
}

#[tokio::test]
async fn rotation_preserves_uploads_and_reuse_revokes_every_copy() {
    let s = site().await;
    let first = connect(&s).await;
    let info = json(
        s.client
            .post(format!("{}/api/v1/uploads", s.public))
            .bearer_auth(first["access_token"].as_str().unwrap())
            .json(
                &json!({"operation_id":Uuid::new_v4(),"project_id":PROJECT,"parent_id":null,
        "manifest":[{"path":"index.html","size":2,"sha256":hex::encode(digest(b"ok"))}]}),
            ),
        200,
    )
    .await;
    let path = format!("uploads/{}", info["upload_id"].as_str().unwrap());
    for (key, excess) in [
        ("scope", "browse submit activate".to_string()),
        ("resource", format!("{}/mcp", s.public)),
    ] {
        let mut params = json!({"client_id":"pages-cli","grant_type":"refresh_token","refresh_token":first["refresh_token"]});
        params[key] = json!(excess);
        send(exchange(&s, &params), 400).await;
    }
    let replacement = json(rotate(&s, &first), 200).await;
    assert_ne!(replacement["refresh_token"], first["refresh_token"]);
    send(api(&s, &path, &first), 401).await;
    send(api(&s, &path, &replacement), 200).await;
    let unrelated = connect(&s).await;
    send(api(&s, &path, &unrelated), 404).await;
    let (a, b) = tokio::join!(
        rotate(&s, &replacement).send(),
        rotate(&s, &replacement).send()
    );
    let (a, b) = (a.unwrap(), b.unwrap());
    let (ok, error) = if a.status() == 200 { (a, b) } else { (b, a) };
    assert_eq!(ok.status(), 200);
    assert_eq!(error.status(), 400);
    let raced: Value = ok.json().await.unwrap();
    send(api(&s, "projects", &raced), 401).await;
    send(rotate(&s, &raced), 400).await;
    let new = json(rotate(&s, &unrelated), 200).await;
    // An interrupted refresh leaves only the old secret on disk. Logout
    // can revoke the connection without replaying that rotation.
    for token in [json!("unknown"), unrelated["refresh_token"].clone()] {
        send(
            s.client
                .post(format!("{}/oauth/revoke", s.public))
                .form(&json!({"client_id":"pages-cli","token":token})),
            200,
        )
        .await;
    }
    send(api(&s, "projects", &new), 401).await;
    let active = connect(&s).await;
    sqlx::query("UPDATE oauth_tokens SET access_expires_at=now()")
        .execute(&s.pg.owner)
        .await
        .unwrap();
    send(api(&s, "projects", &active), 401).await;
    let last = json(rotate(&s, &active), 200).await;
    sqlx::query("UPDATE principals SET disabled_at=now() WHERE id=$1")
        .bind(Uuid::from_u128(1))
        .execute(&s.pg.owner)
        .await
        .unwrap();
    send(api(&s, "projects", &last), 401).await;
    send(rotate(&s, &last), 400).await;
}

#[tokio::test]
async fn registration_confidential_exchange_and_permanent_grant_invalidation() {
    let s = site().await;
    let register = |params: &Value| {
        session(&s, s.client.post(format!("{}{APP}", s.public)), SESSION).json(params)
    };
    let uri = "https://app.example.org/path?tenant=t1";
    let params = json!({"operation_id":Uuid::new_v4(),"name":"My app","client_type":"confidential",
        "redirect_uri":uri,"scopes":["browse","submit"]});
    for bad in [
        "https://user:secret@app.example.org/path",
        "http://public.example.org/callback",
        "https://app.example.org/callback#",
        "https://app.example.org/redirect?code=bad",
        "https://app.example.org/@me?%73tate=x",
        "javascript:alert(1)",
    ] {
        let mut input = params.clone();
        input["redirect_uri"] = json!(bad);
        send(register(&input), 400).await;
    }
    let created = json(register(&params), 200).await;
    let id = created["client_id"].as_str().unwrap();
    let password = created["client_secret"].as_str().unwrap();
    let replay = json(register(&params), 200).await;
    assert_eq!(replay["client_id"], id);
    assert!(replay.get("client_secret").is_none());
    let read = json(
        s.client
            .get(format!("{}{APP}", s.public))
            .header("cookie", SESSION),
        200,
    )
    .await;
    assert!(!read.to_string().contains(password));
    let mut excessive = parameters(&s, &secret());
    excessive["client_id"] = json!(id);
    excessive["redirect_uri"] = json!(uri);
    excessive["scope"] = json!("submit activate");
    let response = send(start(&s, &excessive), 303).await;
    assert_eq!(
        callback(response.headers()[header::LOCATION].to_str().unwrap())["error"],
        "invalid_scope"
    );
    let request = Flow::new(&s, Some((id, uri))).await;
    let code = request.approve(&s).await;
    send(exchange(&s, &code), 401).await;
    send(exchange(&s, &code).basic_auth(id, Some("wrong")), 401).await;
    let mut body = code.clone();
    body["client_secret"] = json!(password);
    send(exchange(&s, &body).basic_auth(id, Some(password)), 400).await;
    let connected = json(exchange(&s, &body), 200).await;
    let refresh = json!({"grant_type":"refresh_token","refresh_token":connected["refresh_token"]});
    let tokens = json(exchange(&s, &refresh).basic_auth(id, Some(password)), 200).await;
    let mut public = code.clone();
    public["client_id"] = json!("pages-cli");
    send(exchange(&s, &public), 400).await;
    send(rotate(&s, &tokens), 400).await;
    send(
        s.client
            .post(format!("{}/oauth/revoke", s.public))
            .form(&json!({"client_id":"pages-cli","token":tokens["refresh_token"]})),
        200,
    )
    .await;
    send(api(&s, "projects", &tokens), 200).await;
    let unapproved = Flow::new(&s, Some((id, uri))).await;
    let approved = Flow::new(&s, Some((id, uri))).await.approve(&s).await;
    let change = |enabled: bool| {
        session(&s, s.client.put(format!("{}{APP}/{id}", s.public)), SESSION)
            .json(&json!({"enabled":enabled,"operation_id":Uuid::new_v4()}))
    };
    send(change(false), 200).await;
    send(start(&s, &request.params), 400).await;
    send(change(true), 200).await;
    send(unapproved.decide(&s, &[PROJECT]), 404).await;
    send(exchange(&s, &approved).basic_auth(id, Some(password)), 400).await;
    send(api(&s, "projects", &tokens), 401).await;
    let log: String =
        sqlx::query_scalar("SELECT string_agg(event || details::text,',') FROM audit_events")
            .fetch_one(&s.pg.runtime)
            .await
            .unwrap();
    for value in [
        password,
        code["code"].as_str().unwrap(),
        tokens["access_token"].as_str().unwrap(),
        tokens["refresh_token"].as_str().unwrap(),
    ] {
        assert!(!log.contains(value));
    }
    sqlx::query(
        "UPDATE credentials SET authenticated_at=now()-interval '6 minutes' WHERE kind='session'",
    )
    .execute(&s.pg.owner)
    .await
    .unwrap();
    send(change(false), 403).await;
}

#[tokio::test]
async fn anonymous_requests_are_bounded_across_concurrent_starts() {
    let s = site().await;
    // A consumed request retained for replay detection takes no slot.
    let _grant = connect(&s).await;
    sqlx::query(
        "INSERT INTO oauth_requests
        (client_id,redirect_uri,resource,scopes,challenge,browser_hash,expires_at)
        SELECT 'pages-cli',$1,$2,ARRAY['browse'],sha256('v'),sha256('b'),now()+interval '10 minutes'
        FROM generate_series(1,1023)",
    )
    .bind(REDIRECT)
    .bind(format!("{}/mcp", s.public))
    .execute(&s.pg.runtime)
    .await
    .unwrap();
    let args = parameters(&s, &secret());
    let (a, b) = tokio::join!(start(&s, &args).send(), start(&s, &args).send());
    let (a, b) = (a.unwrap(), b.unwrap());
    let (ok, busy) = if a.status() == 303 { (a, b) } else { (b, a) };
    assert_eq!(ok.status(), 303);
    assert_eq!(busy.status(), 429);
    let message: Value = busy.json().await.unwrap();
    assert_eq!(message["error"], "temporarily_unavailable");
    sqlx::query(
        "UPDATE oauth_requests SET expires_at=now() WHERE id IN
        (SELECT id FROM oauth_requests WHERE redeemed_by IS NULL LIMIT 1)",
    )
    .execute(&s.pg.owner)
    .await
    .unwrap();
    send(start(&s, &args), 303).await;
}

#[tokio::test]
async fn redeemed_secrets_signal_reuse_even_if_other_fields_change() {
    let s = site().await;
    for field in ["code_verifier", "redirect_uri", "scope", "resource"] {
        let mut code = Flow::new(&s, None).await.approve(&s).await;
        let tokens = json(exchange(&s, &code), 200).await;
        let retained: bool = sqlx::query_scalar(
            "SELECT r.state IS NULL AND r.expires_at=c.expires_at
            AND r.expires_at>now()+interval '29 days' FROM oauth_requests r
            JOIN credentials c ON c.id=r.redeemed_by WHERE r.code_hash=$1",
        )
        .bind(digest(code["code"].as_str().unwrap().as_bytes()))
        .fetch_one(&s.pg.runtime)
        .await
        .unwrap();
        assert!(retained);
        code[field] = json!("altered");
        assert_eq!(
            json(exchange(&s, &code), 400).await["error"],
            "invalid_grant"
        );
        send(api(&s, "projects", &tokens), 401).await;
    }
    for field in ["scope", "resource"] {
        let first = connect(&s).await;
        let second = json(rotate(&s, &first), 200).await;
        let mut altered = json!({"client_id":"pages-cli","grant_type":"refresh_token","refresh_token":first["refresh_token"]});
        altered[field] = json!("altered");
        assert_eq!(
            json(exchange(&s, &altered), 400).await["error"],
            "invalid_grant"
        );
        send(api(&s, "projects", &second), 401).await;
        send(rotate(&s, &second), 400).await;
    }
}

#[tokio::test]
async fn a_grant_cannot_preserve_lost_membership_after_refresh() {
    let s = site().await;
    let reader = Uuid::from_u128(2);
    let team = Uuid::from_u128(7);
    sqlx::query("INSERT INTO credentials(user_id,kind,label,secret_hash,security_version,csrf_hash,expires_at)
        VALUES ($1,'session','Member',sha256('member'),1,sha256('csrf'),now()+interval '1 hour')")
        .bind(reader).execute(&s.pg.runtime).await.unwrap();
    let mut f = Flow::new(&s, None).await;
    f.cookie = f.cookie.replace(SESSION, "__Host-pages=member");
    let code = f.approve_project(&s, team).await;
    let tokens = json(exchange(&s, &code), 200).await;
    let items = format!("items?project_id={team}");
    send(api(&s, &items, &tokens), 200).await;
    s.remove_group_membership().await;
    send(api(&s, &items, &tokens), 404).await;
    let again = json(rotate(&s, &tokens), 200).await;
    send(api(&s, &items, &again), 404).await;
    let visible = json(api(&s, "projects", &again), 200).await;
    assert_eq!(visible["items"], json!([]));
    let mut tx = s.pg.runtime.begin().await.unwrap();
    pages::auth::invalidate(&mut tx, reader, "security")
        .await
        .unwrap();
    tx.commit().await.unwrap();
    send(api(&s, "projects", &again), 401).await;
    send(rotate(&s, &again), 400).await;
}

#[tokio::test]
async fn operator_password_reset_revokes_connections_and_unredeemed_codes() {
    let s = site().await;
    let grant = connect(&s).await;
    let code = Flow::new(&s, None).await.approve(&s).await;
    let password = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(password.path(), secret()).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_pages"))
        .env_clear()
        .env("PAGES_OWNER_DATABASE_URL", &s.pg.owner_url)
        .args([
            "admin",
            "reset-admin-password",
            "--login",
            "ada",
            "--password-file",
        ])
        .arg(password.path())
        .output()
        .unwrap();
    assert!(output.status.success());
    send(api(&s, "projects", &grant), 401).await;
    send(rotate(&s, &grant), 400).await;
    send(exchange(&s, &code), 400).await;
}

#[tokio::test]
async fn anonymous_loopback_cannot_exhaust_consent_or_lock_out_signed_in_users() {
    let s = site().await;
    let params = parameters(&s, &secret());
    let bucket = digest(b"pages/oauth-authorization/local");
    // Advance the rate window without expiring any pending requests. This
    // covers the worst boundary overlap in a ten-minute consent lifetime.
    for _ in 0..11 {
        sqlx::query("UPDATE rate_windows SET opens_at=now() WHERE bucket=$1")
            .bind(&bucket)
            .execute(&s.pg.owner)
            .await
            .unwrap();
        for _ in 0..30 {
            send(start(&s, &params), 303).await;
        }
        let busy = json(start(&s, &params), 429).await;
        assert_eq!(busy["error"], "temporarily_unavailable");
    }
    send(
        start(&s, &params).header("cookie", "__Host-pages=unverified"),
        429,
    )
    .await;
    send(
        start(&s, &params).header("x-pages-client-ip", "192.0.2.10"),
        403,
    )
    .await;
    let occupied: i64 = sqlx::query_scalar("SELECT count(*) FROM oauth_requests")
        .fetch_one(&s.pg.runtime)
        .await
        .unwrap();
    assert_eq!(occupied, 330);
    let signed = digest(b"pages/oauth-signed-in/00000000-0000-0000-0000-000000000001");
    let signed_request = || start(&s, &params).header("cookie", SESSION);
    for round in 0..4 {
        sqlx::query("UPDATE rate_windows SET opens_at=now() WHERE bucket=$1")
            .bind(&signed)
            .execute(&s.pg.owner)
            .await
            .unwrap();
        for _ in 0..if round < 3 { 10 } else { 2 } {
            send(signed_request(), 303).await;
        }
        send(signed_request(), 429).await;
    }
    sqlx::query("INSERT INTO credentials(user_id,kind,label,secret_hash,security_version,csrf_hash,expires_at)
        VALUES ($1,'session','Member',sha256('another'),1,sha256('csrf'),now()+interval '1 hour')")
        .bind(Uuid::from_u128(2)).execute(&s.pg.runtime).await.unwrap();
    let reply = send(
        start(&s, &params).header("cookie", "__Host-pages=another"),
        303,
    )
    .await;
    let path = reply.headers()[header::LOCATION]
        .to_str()
        .unwrap()
        .strip_prefix("/authorize/")
        .unwrap();
    let cookie = reply.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    let preview = || {
        s.client
            .get(format!("{}/api/v1/oauth/requests/{path}", s.public))
    };
    send(
        preview().header("cookie", format!("{SESSION}; {cookie}")),
        404,
    )
    .await;
    send(
        preview().header("cookie", format!("__Host-pages=another; {cookie}")),
        200,
    )
    .await;
}
