//! Fully local HTTP acceptance. Bind real management, content, and managed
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
    async fn token(&self, project: &Value, ingress: &str, scopes: &[&str]) -> String {
        let token = self
            .write(
                Method::POST,
                "/account/tokens",
                json!({"ingress":ingress,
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

#[tokio::test]
async fn two_people_restricted_link_and_unattended_agents_in_both_modes() {
    let (pg, mut app, reg, mock) = database().await;
    let config = Arc::make_mut(&mut app.config);
    config.content_origin = "https://content.example.test".into();
    config.broker_origin = Some("https://managed.example.test".into());
    let password = crate::secret();
    let verifier = auth::hash_password(&password).await.unwrap();
    auth::create_user(
        &mut pg.runtime.acquire().await.unwrap(),
        "owner",
        "Owner",
        &verifier,
        true,
    )
    .await
    .unwrap();
    let public = Endpoint::run(server::management(app.clone()), "pages.example.test").await;
    let managed = Endpoint::run(server::broker(app.clone()), "managed.example.test").await;
    let content = Endpoint::run(server::content(app.clone()), "content.example.test").await;
    let local = || {
        public
            .api(Method::POST, "/session")
            .json(&json!({"login":"owner","password":password}))
    };
    let sign_in = send(local(), 200).await;
    let owner = Browser {
        site: &public,
        cookie: cookie(&sign_in),
        info: sign_in.json().await.unwrap(),
    };
    assert_eq!(owner.get("/auth/options").await["microsoft_enabled"], false);
    let sleeper = microsoft::start_worker(app.clone());
    tokio::task::yield_now().await;
    assert!(!sleeper.is_finished());
    sleeper.abort();
    assert_eq!(mock.lock().unwrap().graph_calls, 0);
    sqlx::query("UPDATE site SET multi_user=true")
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
    let publish = owner
        .token(
            id,
            "direct",
            &["browse", "source", "submit", "publish", "publish_shared"],
        )
        .await;
    let package = json!({"title":"Observation","project_id":id,"operation_id":Uuid::new_v4(),
         "files":[{"path":"index.html","text":"<main>Private</main>"}]});
    let publish_result = read(
        public
            .api(Method::POST, "/pages")
            .bearer_auth(&publish)
            .json(&package),
        200,
    )
    .await;
    assert_eq!(publish_result["live_revision"], 1);
    let members = format!("/projects/{}/members", text(id));
    owner.write(Method::PUT,&members,json!({"access_version":owner.get(&members).await["access_version"],
        "grants":[{"principal_id":group,"role":"contributor"},{"principal_id":local_group["id"],"role":"viewer"}]})).await;
    let links = format!("/pages/{}/links", text(&publish_result["page_id"]));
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
    let invited_agent = alex.token(id, "direct", &["browse", "submit"]).await;
    let bearer = taylor.token(id, "direct", &["browse", "submit"]).await;
    let managed_token = taylor.token(id, "broker", &["browse"]).await;
    let projects = || public.api(Method::GET, "/projects").bearer_auth(&bearer);
    let via_broker = || managed.mcp(&managed_token);
    assert!(has(&read(projects(), 200).await, id));
    assert!(has(
        &read(via_broker(), 200).await["result"]["structuredContent"],
        id
    ));
    send(public.mcp(&managed_token), 401).await;
    send(managed.mcp(&bearer), 401).await;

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
    send(via_broker(), 403).await;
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
    send(via_broker(), 200).await;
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
    send(via_broker(), 401).await;
    assert!(has(&alex.get("/projects").await, id));
    mock.lock().unwrap().memberships.insert(second, vec![child]);
    refresh().await;
    last = synced(&app, person, last).await;
    send(projects(), 200).await;
    send(via_broker(), 200).await;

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
    send(via_broker(), 401).await;
    mock.lock().unwrap().disabled = None;
    refresh().await;
    synced(&app, person, last).await;
    send(projects(), 401).await;
    send(via_broker(), 401).await;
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
