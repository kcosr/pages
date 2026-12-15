//! Fully local HTTP acceptance. Bind real management and content
//! listeners on ephemeral loopback ports and use the shipped routers. The HTTP
//! client supplies the public Host that an HTTPS reverse proxy would preserve.
//! Provider, signing keys, application identities and database are disposable.
use super::{database, peer::Mock};
use crate::{
    App, auth,
    microsoft::{self, Microsoft},
    server,
};
use axum::Router;
use reqwest::{Client, Method, RequestBuilder, Response, redirect::Policy};
use serde_json::{Value, json};
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio::{
    net::TcpListener,
    sync::oneshot,
    task::JoinHandle,
    time::{sleep, timeout},
};
use uuid::Uuid;

struct Endpoint {
    client: Client,
    host: &'static str,
    base: String,
    task: JoinHandle<()>,
}
impl Drop for Endpoint {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Endpoint {
    async fn run(router: Router, host: &'static str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let task = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let client = Client::builder()
            .redirect(Policy::none())
            .no_proxy()
            .timeout(Duration::from_secs(12))
            .build()
            .unwrap();
        Self {
            client,
            host,
            base,
            task,
        }
    }
    fn req(&self, method: Method, path: &str) -> RequestBuilder {
        self.client
            .request(method, format!("{}{path}", self.base))
            .header("host", self.host)
    }
    fn api(&self, method: Method, path: &str) -> RequestBuilder {
        self.req(method, &format!("/api/v1{path}"))
            .header("origin", format!("https://{}", self.host))
    }
    async fn sign_in(&self, mock: &Mock, object: Uuid, groups: Vec<Uuid>) -> Browser<'_> {
        let launch = send(self.req(Method::GET, "/auth/microsoft/start"), 303).await;
        let url = url::Url::parse(launch.headers()["location"].to_str().unwrap()).unwrap();
        assert_eq!(url.host_str(), Some("login.microsoftonline.com"));
        let args: HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(args["scope"], "openid profile");
        assert_eq!(args["code_challenge_method"], "S256");
        {
            let mut s = mock.lock().unwrap();
            s.object = object;
            s.nonce = args["nonce"].clone();
            s.challenge = args["code_challenge"].clone();
            s.claims = json!({"groups":groups});
        }
        let callback = format!(
            "/auth/microsoft/callback?state={}&code=fixture",
            args["state"]
        );
        let delivered = send(
            self.req(Method::GET, &callback)
                .header("cookie", cookie(&launch)),
            303,
        )
        .await;
        assert_eq!(delivered.headers()["location"], "/");
        let cookie = cookie(&delivered);
        let info = read(
            self.api(Method::GET, "/session").header("cookie", &cookie),
            200,
        )
        .await;
        Browser {
            site: self,
            cookie,
            info,
        }
    }
    fn mcp(&self, token: &str) -> RequestBuilder {
        self.req(Method::POST,"/mcp").bearer_auth(token)
          .header("Accept","application/json, text/event-stream").header("MCP-Protocol-Version","2025-11-25")
          .json(&json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"list_projects","arguments":{}}}))
    }
}

struct Browser<'a> {
    site: &'a Endpoint,
    cookie: String,
    info: Value,
}
impl Browser<'_> {
    fn req(&self, method: Method, path: &str) -> RequestBuilder {
        self.site
            .api(method, path)
            .header("cookie", &self.cookie)
            .header("x-csrf-token", text(&self.info["csrf_token"]))
    }
    async fn get(&self, path: &str) -> Value {
        read(self.req(Method::GET, path), 200).await
    }
    async fn write(&self, method: Method, path: &str, mut data: Value) -> Value {
        if path != "/admin/directory/test" && path != "/links/redeem" && !path.ends_with("-preview")
        {
            data["operation_id"] = json!(Uuid::new_v4());
        }
        read(self.req(method, path).json(&data), 200).await
    }
    async fn token(&self, project: &Value, scopes: &[&str]) -> String {
        let token = self
            .write(
                Method::POST,
                "/account/tokens",
                json!({
           "project_ids":[project],"scopes":scopes,"label":"Tenant acceptance"}),
            )
            .await;
        text(&token["secret"]).into()
    }
}
fn text(v: &Value) -> &str {
    v.as_str().unwrap()
}
fn cookie(r: &Response) -> String {
    r.headers()["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .into()
}
async fn send(request: RequestBuilder, status: u16) -> Response {
    let response = request.send().await.unwrap();
    if response.status().as_u16() != status {
        let actual = response.status();
        let detail = response.json::<Value>().await.unwrap_or_default();
        panic!("expected {status}, got {actual}, error {}", detail["error"]);
    }
    response
}
async fn read(request: RequestBuilder, status: u16) -> Value {
    send(request, status).await.json().await.unwrap()
}
fn has(items: &Value, id: &Value) -> bool {
    items["items"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["id"] == *id)
}
async fn synced(app: &App, id: &Value, after: i64) -> i64 {
    timeout(Duration::from_secs(6), async {
        loop {
            let seq: i64 =
                sqlx::query_scalar("SELECT applied_seq FROM entra_users WHERE user_id=$1")
                    .bind(text(id).parse::<Uuid>().unwrap())
                    .fetch_one(&app.pool)
                    .await
                    .unwrap();
            if seq > after {
                break seq;
            }
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("expected worker to persist a directory observation")
}

async fn local_owner<'a>(app: &App, public: &'a Endpoint) -> (Browser<'a>, String) {
    let password = crate::secret();
    let verifier = auth::hash_password(&password).await.unwrap();
    auth::create_user(
        &mut app.pool.acquire().await.unwrap(),
        "owner",
        "Owner",
        &verifier,
        true,
    )
    .await
    .unwrap();
    let sign_in = send(
        public
            .api(Method::POST, "/session")
            .json(&json!({"login":"owner","password":password})),
        200,
    )
    .await;
    let owner = Browser {
        site: public,
        cookie: cookie(&sign_in),
        info: sign_in.json().await.unwrap(),
    };
    (owner, password)
}

#[tokio::test]
async fn worker_started_in_single_user_mode_refreshes_after_teams_and_graph_are_enabled() {
    // The fixture injects a signed local provider at boot. A normal single-user
    // binary skips key loading and needs a restart to install credentials.
    let (pg, app, reg, mock) = database().await;
    let public = Endpoint::run(server::management(app.clone()), "pages.example.test").await;
    let (owner, _) = local_owner(&app, &public).await;
    assert_eq!(owner.info["multi_user"], false);

    // Queue the worker's first site read behind this lock before changing the
    // mode. This tests an already started worker without relying on a sleep.
    let mut held = pg.owner.begin().await.unwrap();
    let (multi, pid): (bool, i32) =
        sqlx::query_as("SELECT multi_user,pg_backend_pid() FROM site FOR UPDATE")
            .fetch_one(&mut *held)
            .await
            .unwrap();
    assert!(!multi);
    let worker = microsoft::start_worker(app.clone());
    timeout(Duration::from_secs(6), async {
        loop {
            assert!(!worker.is_finished(), "worker stopped before team setup");
            let waiting: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT FROM pg_stat_activity WHERE datname=current_database()
                AND $1=ANY(pg_blocking_pids(pid)))",
            )
            .bind(pid)
            .fetch_one(&pg.runtime)
            .await
            .unwrap();
            if waiting {
                break;
            }
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("worker must inspect the disabled site at startup");
    held.commit().await.unwrap();
    sqlx::query("UPDATE site SET multi_user=true, access_version=access_version+1")
        .execute(&pg.owner)
        .await
        .unwrap();
    assert_eq!(owner.get("/session").await["multi_user"], true);
    assert_eq!(mock.lock().unwrap().graph_calls, 0);

    let group = Uuid::new_v4();
    let object = Uuid::new_v4();
    let initial = owner.get("/admin/directory").await;
    let mut config = json!({"version":initial["version"],"settings":initial["settings"],
        "client_id":reg.client,"tenant_id":reg.tenant,"groups":[{"object_id":group,
        "display_name":"Readers","allow_sign_in":false,"enabled":true}]});
    config["settings"]["enabled"] = json!(true);
    config["version"] = owner
        .write(Method::PUT, "/admin/directory", config.clone())
        .await["version"]
        .clone();
    let person = owner
        .write(
            Method::POST,
            "/admin/directory/invite",
            json!({"display_name":"Reader","object_id":object}),
        )
        .await;
    let reader = public.sign_in(&mock, object, vec![]).await;
    assert_eq!(reader.info["user_id"], person["user_id"]);
    assert_eq!(reader.info["microsoft"]["source"], "claims");
    assert_eq!(owner.get("/admin/diagnostics").await["microsoft"], "claims");
    assert_eq!(mock.lock().unwrap().graph_calls, 0);
    assert_eq!(
        owner.get("/admin/groups").await["items"][0]["member_ids"],
        json!([])
    );
    let before: i64 = sqlx::query_scalar("SELECT applied_seq FROM entra_users WHERE object_id=$1")
        .bind(object)
        .fetch_one(&pg.runtime)
        .await
        .unwrap();

    // Change only what Graph reports. The original signed-in browser never
    // reauthenticates and nobody queues a manual refresh.
    mock.lock().unwrap().memberships.insert(object, vec![group]);
    config["settings"]["directory_enabled"] = json!(true);
    owner.write(Method::PUT, "/admin/directory", config).await;
    synced(&app, &person["user_id"], before).await;
    let person_status = &owner.get("/admin/directory").await["users"][0];
    assert_eq!(person_status["source"], "graph");
    assert!(person_status["observed_at"].is_string());
    assert!(person_status["next_refresh_at"].is_string());
    assert_eq!(person_status["last_error_code"], Value::Null);
    assert_eq!(
        owner.get("/admin/groups").await["items"][0]["member_ids"],
        json!([person["user_id"]])
    );
    assert_eq!(reader.get("/session").await["microsoft"]["source"], "graph");
    assert!(!worker.is_finished());
    worker.abort();
    let calls = mock.lock().unwrap().graph_calls;
    let status = owner.get("/admin/diagnostics").await;
    assert_eq!(status["microsoft"], "graph");
    assert_eq!(status["graph_failures"], 0);
    sqlx::query("UPDATE entra_users SET last_error_code='directory_incomplete' WHERE object_id=$1")
        .bind(object)
        .execute(&pg.owner)
        .await
        .unwrap();
    assert_eq!(owner.get("/admin/diagnostics").await["graph_failures"], 1);
    assert_eq!(mock.lock().unwrap().graph_calls, calls);
    let peer = mock.lock().unwrap();
    assert_eq!(peer.exchanges, 1);
    assert!(peer.graph_batches > 0);
}

#[tokio::test]
async fn two_people_restricted_link_and_unattended_agents_in_both_modes() {
    let (pg, mut app, reg, mock) = database().await;
    let config = Arc::make_mut(&mut app.config);
    config.content_origin = "https://content.example.test".into();
    let public = Endpoint::run(server::management(app.clone()), "pages.example.test").await;
    let content = Endpoint::run(server::content(app.clone()), "content.example.test").await;
    let (owner, password) = local_owner(&app, &public).await;
    assert_eq!(owner.get("/auth/options").await["microsoft_enabled"], false);
    assert_eq!(mock.lock().unwrap().graph_calls, 0);
    sqlx::query("UPDATE site SET multi_user=true,allow_api_tokens=true")
        .execute(&pg.owner)
        .await
        .unwrap();

    let first = Uuid::new_v4();
    let second = Uuid::new_v4();
    let child = Uuid::new_v4();
    let parent = Uuid::new_v4();
    let initial = owner.get("/admin/directory").await;
    let mut config = json!({"version":initial["version"],"settings":initial["settings"],
        "client_id":reg.client,"tenant_id":reg.tenant,"groups":[{"object_id":parent,
        "display_name":"Parent group","allow_sign_in":true,"enabled":true}]});
    config["settings"]["enabled"] = json!(true);
    config["version"] = owner
        .write(Method::PUT, "/admin/directory", config.clone())
        .await["version"]
        .clone();
    microsoft::check(&app).await.unwrap();
    let mut incomplete = app.clone();
    incomplete.microsoft = Arc::new(Microsoft::default());
    assert!(microsoft::check(&incomplete).await.is_err());
    let mut mismatch = super::peer::configured_provider(vec![[3; 32]]);
    mismatch.fingerprint = vec![0; 32];
    incomplete.microsoft = Arc::new(Microsoft {
        provider: Some(mismatch),
        ..Default::default()
    });
    assert_eq!(
        microsoft::check(&incomplete).await.unwrap_err().code,
        "microsoft_configuration_changed"
    );
    assert_eq!(owner.get("/admin/directory").await["source"], "claims");
    assert_eq!(mock.lock().unwrap().graph_calls, 0);
    let invited = owner
        .write(
            Method::POST,
            "/admin/directory/invite",
            json!({"display_name":"Invited","object_id":first}),
        )
        .await;
    let alex = public.sign_in(&mock, first, vec![child, parent]).await;
    assert_eq!(invited["user_id"], alex.info["user_id"]);
    let taylor = public.sign_in(&mock, second, vec![child, parent]).await;
    let person = &taylor.info["user_id"];
    let group = owner.get("/admin/groups").await["items"][0]["id"].clone();
    let local_group = owner
        .write(
            Method::POST,
            "/admin/groups",
            json!({"display_name":"Independent","member_ids":[invited["user_id"]]}),
        )
        .await;
    let project = owner
        .write(
            Method::POST,
            "/projects",
            json!({"name":"Pilot","owner_id":owner.info["user_id"]}),
        )
        .await;
    let id = &project["id"];
    let agent = owner
        .token(id, &["browse", "source", "submit", "activate"])
        .await;
    let package = json!({"title":"Observation","project_id":id,"operation_id":Uuid::new_v4(),
         "files":[{"path":"index.html","text":"<main>Private</main>"}]});
    let saved = read(
        public
            .api(Method::POST, "/pages")
            .bearer_auth(&agent)
            .json(&package),
        200,
    )
    .await;
    assert_eq!(saved["status"], "saved");
    assert!(saved["active_version"].is_null());
    let activations = format!("/pages/{}/activations", text(&saved["page_id"]));
    let activation = json!({"version_no":saved["version_no"],"expected_activation":0});
    let mut denied = activation.clone();
    denied["operation_id"] = json!(Uuid::new_v4());
    let failure = read(
        public
            .api(Method::POST, &activations)
            .bearer_auth(&agent)
            .json(&denied),
        403,
    )
    .await;
    assert_eq!(failure["error"]["code"], "activation_denied");
    let active = owner.write(Method::POST, &activations, activation).await;
    assert_eq!(active["active_version"], 1);
    let members = format!("/projects/{}/members", text(id));
    owner.write(Method::PUT,&members,json!({"access_version":owner.get(&members).await["access_version"],
        "grants":[{"principal_id":owner.info["user_id"],"role":"owner"},
            {"principal_id":group,"role":"editor"},{"principal_id":local_group["id"],"role":"viewer"}]})).await;
    let links = format!("/pages/{}/links", text(&saved["page_id"]));
    let mut input = json!({"access_version":owner.get(&links).await["access_version"],"restricted":true,
        "recipient_ids":[group],"snapshot_no":null,"expires_at":null});
    let link_preview = links.replace("/links", "/link-preview");
    let review = read(owner.req(Method::POST, &link_preview).json(&input), 200).await;
    assert_eq!(review["person_count"], 2);
    input["confirmation"] = review["confirmation"].clone();
    let link = owner.write(Method::POST, &links, input).await;
    let secret = json!({"secret":text(&link["url"]).split_once('#').unwrap().1});
    let redeem = |who: &Browser<'_>| who.req(Method::POST, "/links/redeem").json(&secret);
    let asset = |view: &Value| {
        content.req(
            Method::GET,
            url::Url::parse(text(&view["url"])).unwrap().path(),
        )
    };
    let first_ticket = read(redeem(&alex), 200).await;
    send(asset(&first_ticket), 200).await;
    let invited_agent = alex.token(id, &["browse", "submit"]).await;
    let bearer = taylor.token(id, &["browse", "submit"]).await;
    let reader = taylor.token(id, &["browse"]).await;
    let projects = || public.api(Method::GET, "/projects").bearer_auth(&bearer);
    let via_mcp = || public.mcp(&reader);
    assert!(has(&read(projects(), 200).await, id));
    assert!(has(
        &read(via_mcp(), 200).await["result"]["structuredContent"],
        id
    ));
    send(public.mcp(&bearer), 200).await;
    send(public.mcp(&pages::secret()), 401).await;

    // Move the observation boundary without sleeping or changing machine time.
    sqlx::query("UPDATE entra_users SET observed_at=now()-interval '8 hours',valid_until=now()")
        .execute(&pg.runtime)
        .await
        .unwrap();
    let draft = json!({"title":"Pilot draft","project_id":id,"operation_id":Uuid::new_v4(),"files":package["files"]});
    let submit = || {
        public
            .api(Method::POST, "/pages")
            .bearer_auth(&bearer)
            .json(&draft)
    };
    let expired_invited = read(
        public
            .api(Method::POST, "/pages")
            .bearer_auth(&invited_agent)
            .json(&draft),
        403,
    )
    .await;
    assert_eq!(
        expired_invited["error"]["code"],
        "microsoft_sign_in_required"
    );
    assert!(
        text(&expired_invited["error"]["message"])
            .contains("https://pages.example.test/auth/microsoft/start")
    );
    assert!(has(
        &read(
            public
                .api(Method::GET, "/projects")
                .bearer_auth(&invited_agent),
            200
        )
        .await,
        id
    ));
    let expired = read(submit(), 403).await;
    assert_eq!(expired["error"]["code"], "microsoft_sign_in_required");
    assert!(
        text(&expired["error"]["message"])
            .contains("https://pages.example.test/auth/microsoft/start")
    );
    send(via_mcp(), 403).await;
    assert!(has(&alex.get("/projects").await, id));
    send(asset(&first_ticket), 404).await;
    assert!(!redeem(&alex).send().await.unwrap().status().is_success());
    let taylor = public.sign_in(&mock, second, vec![parent, child]).await;
    let receipt = read(submit(), 200).await;
    assert!(receipt["submission_id"].is_string());
    assert_eq!(
        receipt["submission_id"],
        read(submit(), 200).await["submission_id"]
    );
    send(via_mcp(), 200).await;
    assert_eq!(mock.lock().unwrap().graph_calls, 0);

    // Graph only receives mapped group IDs. Its synthetic directory contains
    // one nested child and the matching transitive parent for both people.
    {
        let mut peer = mock.lock().unwrap();
        peer.parents.insert(child, parent);
        peer.memberships.insert(first, vec![child]);
        peer.memberships.insert(second, vec![child]);
    }
    config["settings"]["directory_enabled"] = json!(true);
    owner.write(Method::PUT, "/admin/directory", config).await;
    let before: i64 = sqlx::query_scalar("SELECT max(applied_seq) FROM entra_users")
        .fetch_one(&pg.runtime)
        .await
        .unwrap();
    let worker = microsoft::start_worker(app.clone());
    let mut last = synced(&app, person, before).await;
    synced(&app, &invited["user_id"], before).await;
    let refresh = || {
        owner.write(
            Method::POST,
            "/admin/directory/refresh",
            json!({"user_id":person}),
        )
    };
    let ticket = read(redeem(&taylor), 200).await;
    send(asset(&ticket), 200).await;
    mock.lock().unwrap().fail_user = 403;
    refresh().await;
    last = synced(&app, person, last).await;
    assert!(has(&read(projects(), 200).await, id));
    assert_eq!(
        owner.get("/admin/directory").await["users"]
            .as_array()
            .unwrap()
            .iter()
            .find(|u| u["user_id"] == *person)
            .unwrap()["last_error_code"],
        "microsoft_access_denied"
    );
    mock.lock().unwrap().fail_user = 0;
    mock.lock().unwrap().memberships.insert(second, vec![]);
    refresh().await;
    last = synced(&app, person, last).await;
    send(asset(&ticket), 404).await;
    send(projects(), 401).await;
    send(via_mcp(), 401).await;
    assert!(has(&alex.get("/projects").await, id));
    mock.lock().unwrap().memberships.insert(second, vec![child]);
    refresh().await;
    last = synced(&app, person, last).await;
    send(projects(), 200).await;
    send(via_mcp(), 200).await;

    // Sign-out while the remote response is outstanding cannot restore a
    // session. The worker holds no DB locks during this wait.
    let (notify, started) = oneshot::channel();
    let (finish, wait) = oneshot::channel();
    mock.lock().unwrap().hold_read = Some((second, notify, wait));
    refresh().await;
    timeout(Duration::from_secs(4), started)
        .await
        .unwrap()
        .unwrap();
    send(taylor.req(Method::DELETE, "/session"), 204).await;
    finish.send(()).unwrap();
    last = synced(&app, person, last).await;
    send(taylor.req(Method::GET, "/session"), 401).await;

    mock.lock().unwrap().disabled = Some(second);
    refresh().await;
    last = synced(&app, person, last).await;
    send(projects(), 401).await;
    send(via_mcp(), 401).await;
    mock.lock().unwrap().disabled = None;
    refresh().await;
    synced(&app, person, last).await;
    send(projects(), 401).await;
    send(via_mcp(), 401).await;
    worker.abort();
    let mut unavailable = app.clone();
    unavailable.microsoft = Arc::new(Microsoft::default());
    let recovery = Endpoint::run(server::management(unavailable), "pages.example.test").await;
    send(
        recovery
            .api(Method::POST, "/session")
            .json(&json!({"login":"owner","password":password})),
        200,
    )
    .await;
    let state = mock.lock().unwrap();
    assert!(state.token_grants.iter().any(|g| g == "client_credentials"));
    assert!(
        state
            .token_grants
            .iter()
            .all(|g| matches!(g.as_str(), "client_credentials" | "authorization_code"))
    );
}

// Local-only reverse proxy for the browser walkthrough. The provider already
// verifies PKCE and signs the authorization response. Return that code to
// Pages here so Chromium never navigates to the external authorization URL.
async fn guide_proxy(
    axum::extract::State((reg, mock)): axum::extract::State<(super::Registration, Mock)>,
    mut request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::http::{StatusCode, header};
    let headers = request.headers_mut();
    let host = headers[header::HOST].to_str().unwrap();
    assert!(
        host.strip_prefix("localhost:")
            .is_some_and(|s| s.parse::<u16>().is_ok())
    );
    if let Some(origin) = headers.get(header::ORIGIN) {
        assert_eq!(origin, &format!("http://{host}"));
        headers.insert(
            header::ORIGIN,
            "https://pages.example.test".parse().unwrap(),
        );
    }
    headers.insert(header::HOST, "pages.example.test".parse().unwrap());
    let start = request.uri().path() == "/auth/microsoft/start";
    if request.method() == Method::POST && request.uri().path() == "/api/v1/admin/directory/refresh"
    {
        // Only the next directory observation encounters upstream throttling.
        // The last good observation and the retry time must both stay visible.
        mock.lock().unwrap().fail_user = 429;
    }
    let mut response = next.run(request).await;
    if start && response.status() == StatusCode::SEE_OTHER {
        let location = response.headers()[header::LOCATION].to_str().unwrap();
        assert!(location.starts_with(&(reg.authorize() + "?")));
        let url = url::Url::parse(location).unwrap();
        let args: HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(args["scope"], "openid profile");
        assert_eq!(args["code_challenge_method"], "S256");
        let mut peer = mock.lock().unwrap();
        peer.challenge = args["code_challenge"].clone();
        peer.nonce = args["nonce"].clone();
        let callback = format!(
            "/auth/microsoft/callback?state={}&code=fixture",
            args["state"]
        );
        response
            .headers_mut()
            .insert(header::LOCATION, callback.parse().unwrap());
    }
    response
}

// Run with npm run guide:capture -- microsoft from web/. This launches the
// actual embedded application with a private database and signed local peer.
#[tokio::test]
async fn microsoft_guide() {
    if std::env::var("PAGES_UI_SCENARIO").as_deref() != Ok("guide-team")
        || std::env::var("PAGES_GUIDE_FILTER").as_deref() != Ok("microsoft")
    {
        return;
    }
    let pg = super::fixture::Postgres::new().await;
    let (reg, provider, mock) = super::peer::fixture_for(super::Registration {
        tenant: uuid::uuid!("11111111-1111-4111-8111-111111111111"),
        client: uuid::uuid!("22222222-2222-4222-8222-222222222222"),
    })
    .await;
    let group = uuid::uuid!("33333333-3333-4333-8333-333333333333");
    {
        let mut s = mock.lock().unwrap();
        s.object = uuid::uuid!("44444444-4444-4444-8444-444444444444");
        s.claims = json!({"name":"Mira Chen","groups":[group]});
        s.graph_name = "Mira Chen";
        s.graph_groups = vec![group];
    }
    let mut app = App::test(pg.runtime.clone());
    let config = Arc::make_mut(&mut app.config);
    config.management_origin = "https://pages.example.test".into();
    config.content_origin = "https://content.example.test".into();
    app.microsoft = Arc::new(Microsoft {
        provider: Some(provider),
        ..Default::default()
    });
    let password = crate::secret();
    let verifier = auth::hash_password(&password).await.unwrap();
    auth::create_user(
        &mut pg.runtime.acquire().await.unwrap(),
        "ada",
        "Ada",
        &verifier,
        true,
    )
    .await
    .unwrap();
    sqlx::query("UPDATE site SET multi_user=true")
        .execute(&pg.owner)
        .await
        .unwrap();
    let worker = microsoft::start_worker(app.clone());
    let router = server::management(app).layer(axum::middleware::from_fn_with_state(
        (reg, mock.clone()),
        guide_proxy,
    ));
    let site = Endpoint::run(router, "pages.example.test").await;
    let status = timeout(
        Duration::from_secs(90),
        tokio::process::Command::new("node")
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .arg("tests/guide/microsoft.mjs")
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("HOME", std::env::var_os("HOME").unwrap())
            .env(
                "PAGES_GUIDE_ORIGIN",
                site.base.replace("127.0.0.1", "localhost"),
            )
            .env("PAGES_FIXTURE_PASSWORD", password)
            .env(
                "PAGES_CAPTURE",
                std::env::var_os("PAGES_CAPTURE").unwrap_or_default(),
            )
            .env("PAGES_FIXTURE_TENANT", reg.tenant.to_string())
            .env("PAGES_FIXTURE_CLIENT", reg.client.to_string())
            .env("PAGES_FIXTURE_GROUP", group.to_string())
            .kill_on_drop(true)
            .status(),
    )
    .await
    .unwrap()
    .unwrap();
    worker.abort();
    assert!(status.success());
    let state = mock.lock().unwrap();
    assert_eq!(state.exchanges, 2);
    assert!(state.graph_batches > 0);
}
