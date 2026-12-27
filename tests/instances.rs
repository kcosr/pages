//! Exercise two actual workers at distinct loopback sockets. Each request carries
//! the same public Host, Origin and trusted hop key a terminating proxy would send.
//! The database, application credentials and request bodies are unique to the test.
#[path = "support/backup.rs"]
mod backup;
#[path = "support/postgres.rs"]
mod fixture;

use base64::{Engine, engine::general_purpose::STANDARD};
use fixture::Postgres;
use pages::{digest, postgres, secret};
use reqwest::{Client, Method, RequestBuilder, Response};
use serde_json::{Value, json};
use std::{
    fs,
    net::{SocketAddr, TcpListener},
    os::unix::fs::PermissionsExt,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
use tempfile::TempDir;
use tokio::time::sleep;
use uuid::Uuid;

const HOST: &str = "pages.example.test";
const ORIGIN: &str = "https://pages.example.test";
const CONTENT: &str = "objects.example.net";
const POLL: Duration = Duration::from_millis(25);

struct Installation {
    root: TempDir,
    password: String,
    proxy: String,
}

impl Installation {
    fn new(owner_url: &str, runtime_url: &str) -> Self {
        let root = tempfile::tempdir().unwrap();
        let password = secret();
        let proxy = secret();
        let cursor = secret();
        for (name, value) in [
            ("password", password.as_str()),
            ("proxy", proxy.as_str()),
            ("cursor", cursor.as_str()),
            ("owner", owner_url),
            ("runtime", runtime_url),
        ] {
            let file = root.path().join(name);
            fs::write(&file, value).unwrap();
            fs::set_permissions(file, fs::Permissions::from_mode(0o600)).unwrap();
        }
        let setup = Self {
            root,
            password,
            proxy,
        };
        setup.owner(&["db", "migrate"]);
        setup.owner(&[
            "admin",
            "bootstrap",
            "--login",
            "ada",
            "--name",
            "Ada",
            "--password-file",
            "password",
        ]);
        setup
    }

    fn binary(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_pages"));
        cmd.env_clear()
            .current_dir(self.root.path())
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("HOME", self.root.path());
        cmd
    }

    fn owner(&self, args: &[&str]) {
        let output = self
            .binary()
            .env("PAGES_OWNER_DATABASE_URL_FILE", "owner")
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "Operator command failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn launch(&self, name: &str) -> Node {
        let sockets: [TcpListener; 3] =
            std::array::from_fn(|_| TcpListener::bind("127.0.0.1:0").unwrap());
        let [web, content, health] = sockets.each_ref().map(|s| s.local_addr().unwrap());
        let dir = self.root.path().join(name);
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("pages.toml"),format!(
            "management_origin='{ORIGIN}'\ncontent_origin='https://{CONTENT}'\nmanagement_bind='{web}'\ncontent_bind='{content}'\nhealth_bind='{health}'\npool_size=4\n"
        )).unwrap();
        let log = fs::File::create(dir.join("host.log")).unwrap();
        let mut cmd = self.binary();
        cmd.current_dir(&dir)
            .env("DATABASE_URL_FILE", self.root.path().join("runtime"))
            .env("PAGES_PROXY_KEY_FILE", self.root.path().join("proxy"))
            .env("PAGES_CURSOR_KEY_FILE", self.root.path().join("cursor"))
            .stdout(log.try_clone().unwrap())
            .stderr(log)
            .arg("serve");
        drop(sockets);
        let process = cmd.spawn().unwrap();
        Node {
            process,
            web,
            content,
            health,
            proxy: self.proxy.clone(),
            client: Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(20))
                .build()
                .unwrap(),
        }
    }
}

struct Node {
    process: Child,
    web: SocketAddr,
    content: SocketAddr,
    health: SocketAddr,
    client: Client,
    proxy: String,
}

impl Drop for Node {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

enum Auth {
    Anonymous,
    Browser { cookie: String, csrf: String },
    Agent(String),
}

// Keep request URLs, response bodies and credentials out of panic messages.
async fn response(request: RequestBuilder) -> Response {
    request
        .send()
        .await
        .unwrap_or_else(|err| panic!("{}", err.without_url()))
}

async fn expect(request: RequestBuilder, status: u16) {
    let result = response(request).await;
    assert_eq!(result.status().as_u16(), status);
}

async fn value(request: RequestBuilder) -> Value {
    let result = response(request).await;
    let status = result.status();
    let data: Value = result
        .json()
        .await
        .unwrap_or_else(|_| panic!("Expected JSON, got HTTP {status}"));
    assert!(
        status.is_success(),
        "HTTP {status} ({})",
        data["error"]["code"]
    );
    data
}

fn field<'a>(data: &'a Value, key: &str) -> &'a str {
    data[key]
        .as_str()
        .unwrap_or_else(|| panic!("Missing {key}"))
}

impl Node {
    fn health(&self, name: &str) -> RequestBuilder {
        self.client.get(format!("http://{}/{name}", self.health))
    }

    async fn ready(&mut self) {
        let start = Instant::now();
        loop {
            assert!(
                self.process.try_wait().unwrap().is_none(),
                "worker exited before ready"
            );
            if self
                .health("ready")
                .send()
                .await
                .is_ok_and(|r| r.status().is_success())
            {
                return;
            }
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "worker did not become ready"
            );
            sleep(POLL).await;
        }
    }

    fn terminate(&self) {
        assert!(
            Command::new("kill")
                .args(["-TERM", &self.process.id().to_string()])
                .stdin(Stdio::null())
                .status()
                .unwrap()
                .success()
        );
    }

    async fn drained(&mut self) {
        let start = Instant::now();
        loop {
            if let Some(status) = self.process.try_wait().unwrap() {
                assert!(status.success(), "graceful shutdown failed");
                return;
            }
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "shutdown did not drain"
            );
            sleep(POLL).await;
        }
    }

    fn request(&self, auth: &Auth, method: Method, path: &str) -> RequestBuilder {
        let r = self
            .client
            .request(method, format!("http://{}/api/v1{path}", self.web))
            .header("host", HOST)
            .header("origin", ORIGIN)
            .header("x-pages-proxy-key", &self.proxy);
        match auth {
            Auth::Anonymous => r,
            Auth::Browser { cookie, csrf } => {
                r.header("cookie", cookie).header("x-csrf-token", csrf)
            }
            Auth::Agent(bearer) => r.bearer_auth(bearer),
        }
    }

    async fn get(&self, auth: &Auth, path: &str) -> Value {
        value(self.request(auth, Method::GET, path)).await
    }

    async fn post(&self, auth: &Auth, path: &str, data: Value) -> Value {
        value(self.request(auth, Method::POST, path).json(&data)).await
    }

    async fn put(&self, auth: &Auth, path: &str, data: Value) -> Value {
        value(self.request(auth, Method::PUT, path).json(&data)).await
    }

    async fn login(&self, user: &str, password: &str) -> (Auth, Value) {
        let result = response(
            self.request(&Auth::Anonymous, Method::POST, "/session")
                .json(&json!({"login":user,"password":password})),
        )
        .await;
        assert_eq!(result.status().as_u16(), 200);
        let cookie = result.headers()["set-cookie"].to_str().unwrap();
        assert!(cookie.contains("HttpOnly") && cookie.contains("Secure"));
        let cookie = cookie.split(';').next().unwrap().to_owned();
        let data: Value = result.json().await.unwrap();
        (
            Auth::Browser {
                cookie,
                csrf: field(&data, "csrf_token").into(),
            },
            data,
        )
    }

    async fn token(&self, owner: &Auth, project: &str) -> (Auth, String) {
        let created = self
            .post(
                owner,
                "/account/tokens",
                json!({"operation_id":Uuid::new_v4(),
            "label":"Cross-instance automation","project_ids":[project],"expires_days":1,
            "scopes":["browse","source","submit","activate","organize"]}),
            )
            .await;
        (
            Auth::Agent(field(&created, "secret").to_owned()),
            field(&created, "id").to_owned(),
        )
    }

    fn asset(&self, ticket: &Value) -> RequestBuilder {
        let url = field(ticket, "url");
        let path = url
            .strip_prefix(&format!("https://{CONTENT}/v/"))
            .expect("unexpected content origin");
        self.client
            .get(format!("http://{}/v/{path}", self.content))
            .header("host", CONTENT)
            .header("x-pages-proxy-key", &self.proxy)
    }

    async fn read(&self, ticket: &Value, expected: &str) {
        let result = response(self.asset(ticket)).await;
        assert_eq!(result.status().as_u16(), 200);
        assert_eq!(result.headers()["cache-control"], "private, no-store");
        assert!(result.text().await.unwrap() == expected);
    }

    async fn settings(&self, owner: &Auth, index: bool) {
        let state = self.get(owner, "/admin/settings").await;
        self.put(
            owner,
            "/admin/settings",
            json!({"operation_id":Uuid::new_v4(),"access_version":state["access_version"],
            "index_text":index,"public_links":true,"allow_api_tokens":true,"allow_empty_trash":false}),
        )
        .await;
    }
}

const ORIGINAL: &str = "<h1>Originalstar</h1>";
const UPDATED: &str = "<h1>Revisedstar</h1>";

fn activation(version: i64, expected: i64) -> Value {
    json!({"operation_id":Uuid::new_v4(),"version_no":version,"expected_activation":expected})
}

async fn activate_first(node: &Node, actor: &Auth, saved: &Value) -> Value {
    assert_eq!(saved["status"], "saved");
    assert_eq!(saved["version_no"], 1);
    assert_eq!(saved["activation_no"], 0);
    assert!(saved["viewer_url"].is_null());
    assert!(saved["active_version"].is_null());
    let page = field(saved, "page_id");
    let active = node
        .post(
            actor,
            &format!("/pages/{page}/activations"),
            activation(1, 0),
        )
        .await;
    assert_eq!(active["status"], "active");
    assert_eq!(active["active_version"], 1);
    assert_eq!(active["activation_no"], 1);
    assert_eq!(active["manifest_hash"], saved["manifest_hash"]);
    assert_eq!(active["viewer_url"], format!("{ORIGIN}/p/{page}"));
    active
}

async fn staged_activation(a: &Node, b: &Node, owner: &Auth, agent: &Auth, project: &str) -> Value {
    let notes = "A".repeat(100_000);
    let package = [("index.html", ORIGINAL), ("notes.txt", notes.as_str())];
    let manifest=package.map(|(path,text)|json!({"path":path,"size":text.len(),"sha256":hex::encode(digest(text.as_bytes()))}));
    let start = a
        .post(
            agent,
            "/uploads",
            json!({"operation_id":Uuid::new_v4(),"project_id":project,"manifest":manifest}),
        )
        .await;
    let upload = field(&start, "upload_id");
    let chunk_size = start["chunk_size"].as_u64().unwrap() as usize;
    let all = format!("{ORIGINAL}{notes}");
    let chunks = all.as_bytes().chunks(chunk_size);
    assert!(chunks.len() >= 2);
    let path = format!("/uploads/{upload}");
    for (i, bytes) in chunks.enumerate() {
        let worker = if i % 2 == 0 { b } else { a };
        worker
            .put(
                agent,
                &format!("{path}/chunks/{i}"),
                json!({"data_base64":STANDARD.encode(bytes)}),
            )
            .await;
    }
    assert_eq!(
        a.get(agent, &path).await["received_chunks"]
            .as_array()
            .unwrap()
            .len(),
        all.len().div_ceil(chunk_size)
    );
    let sealed = b
        .post(
            agent,
            &format!("{path}/seal"),
            json!({"operation_id":Uuid::new_v4()}),
        )
        .await;
    assert_eq!(sealed["sealed"], true);
    let create = json!({"operation_id":Uuid::new_v4(),"project_id":project,"title":"Observatory","upload_id":upload});
    let first = a.post(agent, "/pages", create.clone()).await;
    assert_eq!(first["status"], "saved");
    assert_eq!(first["manifest_hash"], sealed["manifest_hash"]);
    assert_eq!(b.post(agent, "/pages", create).await, first);
    let page = field(&first, "page_id");
    let url = format!("/pages/{page}/activations");
    expect(
        b.request(agent, Method::POST, &url).json(&activation(1, 0)),
        403,
    )
    .await;
    let policy = format!("/projects/{project}/activation-policy");
    let initial = b.get(owner, &policy).await;
    assert_eq!(initial["effective"], "human");
    a.put(owner,&policy,json!({"operation_id":Uuid::new_v4(),"policy":"allow","access_version":initial["access_version"]})).await;
    activate_first(b, agent, &first).await
}

async fn cursor(a: &Node, b: &Node, agent: &Auth, project: &str, page: &str) {
    let folder = b
        .post(
            agent,
            "/folders",
            json!({"operation_id":Uuid::new_v4(),"project_id":project,"title":"Astronomy"}),
        )
        .await;
    let url = format!("/items?project_id={project}&limit=1");
    let first = a.get(agent, &url).await;
    let cursor = field(&first, "next_cursor");
    let second = value(
        b.request(agent, Method::GET, &url)
            .query(&[("cursor", cursor)]),
    )
    .await;
    assert_eq!(first["items"][0]["id"], folder["id"]);
    assert_eq!(second["items"][0]["id"], page);
    assert!(second["next_cursor"].is_null());
}

async fn link(worker: &Node, owner: &Auth, page: &str) -> Value {
    let path = format!("/pages/{page}/links");
    let state = worker.get(owner, &path).await;
    let mut request = json!({"access_version":state["access_version"],
        "restricted":false,"snapshot_no":1,"expires_at":null,"recipient_ids":[]});
    let preview = worker
        .post(
            owner,
            &format!("/pages/{page}/link-preview"),
            request.clone(),
        )
        .await;
    request["operation_id"] = json!(Uuid::new_v4());
    request["confirmation"] = preview["confirmation"].clone();
    worker.post(owner, &path, request).await
}

async fn grant(worker: &Node, owner: &Auth, page: &str, entries: Value) {
    let path = format!("/items/{page}/grants");
    let state = worker.get(owner, &path).await;
    worker
        .put(
            owner,
            &path,
            json!({"operation_id":Uuid::new_v4(),"access_version":state["access_version"],
        "grants":entries}),
        )
        .await;
}

async fn activate_and_enable(
    setup: &Installation,
    a: &Node,
    b: &Node,
    owner: &Auth,
    agent: &Auth,
    page: &str,
) {
    let path = format!("/pages/{page}/versions");
    let change = json!({"operation_id":Uuid::new_v4(),"expected_active_version":1,
        "files":[{"path":"index.html","text":UPDATED}]});
    let saved = b.post(agent, &path, change.clone()).await;
    assert_eq!(saved["status"], "saved");
    let submission = format!("/submissions/{}", field(&saved, "submission_id"));
    let work = a
        .post(
            owner,
            "/editor/drafts",
            json!({"operation_id":Uuid::new_v4(),"page_id":page,"expected_active_version":1,
        "files":[{"path":"index.html","text":"<h1>Private notes</h1>"}]}),
        )
        .await;
    let editor = format!("/editor/drafts/{}", field(&work, "submission_id"));
    let history = path.clone();
    let before = a.get(agent, &history).await;
    let scopes = b.get(owner, "/account/tokens").await;
    let original_view = b.post(owner, "/views", json!({"page_id":page})).await;
    let shared = link(a, owner, page).await;
    let raw = field(&shared, "url").split_once("/s#").unwrap().1;
    let redemption = json!({"secret":raw});
    let previous = a
        .post(&Auth::Anonymous, "/links/redeem", redemption.clone())
        .await;

    setup.owner(&["admin", "enable-multi-user", "--confirm"]);
    setup.owner(&["admin", "enable-multi-user", "--confirm"]);
    for node in [a, b] {
        assert_eq!(node.get(owner, "/session").await["multi_user"], true);
    }
    assert_eq!(b.get(agent, &history).await, before);
    let after = a.get(owner, "/account/tokens").await;
    for key in ["id", "scopes", "project_ids"] {
        assert_eq!(after["items"][0][key], scopes["items"][0][key]);
    }
    assert_eq!(b.get(owner, &editor).await["status"], "working");
    assert_eq!(a.get(agent, &submission).await["status"], "saved");
    a.read(&original_view, ORIGINAL).await;
    b.read(&previous, ORIGINAL).await;
    let snapshot = b
        .post(&Auth::Anonymous, "/links/redeem", redemption.clone())
        .await;
    a.read(&snapshot, ORIGINAL).await;

    let password = secret();
    let user = a
        .post(
            owner,
            "/admin/users",
            json!({"operation_id":Uuid::new_v4(),"local_login":"lin",
        "display_name":"Lin","administrator":false,"password":password}),
        )
        .await;
    let (reader, _) = b.login("lin", &password).await;
    let target = format!("/pages/{page}");
    expect(a.request(&reader, Method::GET, &target), 404).await;
    let view = json!({"page_id":page});
    expect(b.request(&reader, Method::POST, "/views").json(&view), 404).await;
    grant(
        a,
        owner,
        page,
        json!([{"principal_id":user["id"],"role":"viewer"}]),
    )
    .await;
    let ticket = b.post(&reader, "/views", view).await;
    a.read(&ticket, ORIGINAL).await;
    let renewed = a
        .post(&reader, "/views/renew", json!({"ticket":ticket["ticket"]}))
        .await;
    assert!(renewed["ticket"] == ticket["ticket"]);
    assert_eq!(renewed["version_no"], 1);
    grant(b, owner, page, json!([])).await;
    expect(a.asset(&ticket), 404).await;
    expect(a.request(&reader, Method::GET, &target), 404).await;
    expect(
        a.request(&reader, Method::POST, "/views/renew")
            .json(&json!({"ticket":ticket["ticket"]})),
        404,
    )
    .await;

    let detail = a.get(owner, &format!("{submission}/version")).await;
    assert_eq!(detail["can_activate"], true);
    assert_eq!(detail["version_no"], 2);
    let request = activation(2, 1);
    let activate = format!("/pages/{page}/activations");
    let (left, right) = tokio::join!(
        b.post(owner, &activate, request.clone()),
        a.post(owner, &activate, request)
    );
    assert_eq!(left, right);
    assert_eq!(left["activation_no"], 2);
    assert_eq!(a.get(agent, &submission).await["active_version"], 2);
    let events = b.get(owner, &activate).await;
    let events = events["items"].as_array().unwrap();
    assert_eq!(events.len(), 2);
    for (event, n, automated) in [(&events[0], 2, false), (&events[1], 1, true)] {
        assert_eq!(event["version_no"], n);
        assert_eq!(event["activation_no"], n);
        assert_eq!(event["agent"], automated);
    }
    assert_eq!(
        b.get(agent, &history).await["items"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(a.post(agent, &path, change.clone()).await, saved);
    assert_eq!(
        b.get(
            agent,
            &format!("/operations/{}", field(&change, "operation_id"))
        )
        .await,
        saved
    );
    expect(
        b.request(owner, Method::POST, "/views/renew")
            .json(&json!({"ticket":original_view["ticket"]})),
        409,
    )
    .await;
    b.read(&snapshot, ORIGINAL).await;
    let links = b.get(owner, &format!("/pages/{page}/links")).await;
    b.post(
        owner,
        &format!("/links/{}/revoke", field(&shared, "id")),
        json!({
        "operation_id":Uuid::new_v4(),"access_version":links["access_version"]}),
    )
    .await;
    expect(a.asset(&snapshot), 404).await;
    expect(
        a.request(&Auth::Anonymous, Method::POST, "/links/redeem")
            .json(&redemption),
        404,
    )
    .await;
}

async fn count(db: &sqlx::PgPool, query: &'static str) -> i64 {
    sqlx::query_scalar(query).fetch_one(db).await.unwrap()
}

// Wait for the actual database operation. Sleeping a fixed duration cannot
// establish whether shutdown interrupted work or the worker never started.
async fn wait_for(db: &sqlx::PgPool, query: &'static str, expected: i64) {
    wait_until(query, Duration::from_secs(4), async || {
        count(db, query).await == expected
    })
    .await;
}

async fn wait_until(description: &str, timeout: Duration, ready: impl AsyncFn() -> bool) {
    let start = Instant::now();
    while !ready().await {
        assert!(
            start.elapsed() < timeout,
            "state not observed: {description}"
        );
        sleep(POLL).await;
    }
}

async fn outage(
    pg: &mut Postgres,
    a: &mut Node,
    b: &mut Node,
    owner: &Auth,
    agent: &Auth,
    ticket: &Value,
) {
    // Interrupt the transaction after it has created the package and pinned
    // bytes, while PostgreSQL is waiting to insert the package's file rows.
    let objects = "SELECT (SELECT count(*) FROM packages) + (SELECT count(*) FROM blobs)
        + (SELECT count(*) FROM package_files) + (SELECT count(*) FROM submissions)";
    let before = count(&pg.runtime, objects).await;
    let mut gate = pg.owner.begin().await.unwrap();
    sqlx::query("LOCK TABLE package_files IN SHARE MODE")
        .execute(&mut *gate)
        .await
        .unwrap();
    let path = format!("/pages/{}/versions", field(ticket, "page_id"));
    let change = json!({"operation_id":Uuid::new_v4(),"expected_active_version":2,
        "files":[{"path":"index.html","text":"Save after interruption"}]});
    let request = tokio::spawn(response(
        a.request(agent, Method::POST, &path).json(&change),
    ));
    wait_for(
        &pg.runtime,
        "SELECT count(*) FROM pg_locks WHERE NOT granted
        AND relation='package_files'::regclass AND mode='RowExclusiveLock'",
        1,
    )
    .await;
    pg.cluster.stop();
    drop(gate);
    assert_eq!(request.await.unwrap().status().as_u16(), 503);
    tokio::join!(
        expect(a.health("live"), 200),
        expect(b.health("live"), 200),
        expect(a.health("ready"), 503),
        expect(b.health("ready"), 503),
        expect(a.request(owner, Method::GET, "/session"), 503),
        expect(b.asset(ticket), 503),
    );
    pg.cluster.start();
    tokio::join!(a.ready(), b.ready());
    assert_eq!(b.get(owner, "/session").await["multi_user"], true);
    assert_eq!(count(&pg.runtime, objects).await, before);
    let saved = b.post(agent, &path, change.clone()).await;
    assert_eq!(saved["status"], "saved");
    assert_eq!(saved["active_version"], 2);
    assert_eq!(a.post(agent, &path, change).await, saved);
    a.read(ticket, UPDATED).await;
}

async fn graceful_drain(pg: &Postgres, a: &mut Node, b: &Node, owner: &Auth, project: &str) {
    let mut lock = pg.owner.begin().await.unwrap();
    let blocker: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *lock)
        .await
        .unwrap();
    sqlx::query("SELECT singleton FROM site FOR UPDATE")
        .execute(&mut *lock)
        .await
        .unwrap();
    let create = json!({"operation_id":Uuid::new_v4(),"project_id":project,"title":"Final folder"});
    let inflight = tokio::spawn(value(
        a.request(owner, Method::POST, "/folders").json(&create),
    ));
    wait_until(
        "in-flight create waiting on site lock",
        Duration::from_secs(4),
        async || {
            sqlx::query_scalar(
                "SELECT count(*) = 1 FROM pg_stat_activity WHERE usename='pages_runtime'
                 AND $1 = ANY(pg_blocking_pids(pid))",
            )
            .bind(blocker)
            .fetch_one(&pg.runtime)
            .await
            .unwrap()
        },
    )
    .await;
    a.terminate();
    wait_until(
        "worker stopped accepting requests after SIGTERM",
        Duration::from_secs(4),
        async || tokio::net::TcpStream::connect(a.web).await.is_err(),
    )
    .await;
    lock.commit().await.unwrap();
    let accepted = inflight.await.unwrap();
    a.drained().await;
    assert_eq!(b.post(owner, "/folders", create).await, accepted);
}

// Hold the first worker at the page lock. The second worker skips its first
// pass, then takes over after a crash automatically frees the advisory lock.
async fn overlap(pg: &Postgres, setup: &Installation, owner: &Auth, ticket: &Value) {
    sqlx::raw_sql(
        "DELETE FROM page_text;
        INSERT INTO rate_windows VALUES (sha256('old'),now()-interval '1 hour',1),
                                        (sha256('keep'),now()+interval '1 hour',1)",
    )
    .execute(&pg.runtime)
    .await
    .unwrap();
    let mut lock = pg.owner.begin().await.unwrap();
    sqlx::query("SELECT page_id FROM page_heads FOR UPDATE")
        .execute(&mut *lock)
        .await
        .unwrap();
    let mut first = setup.launch("index-a");
    first.ready().await;
    let holder = "SELECT count(*) FROM pg_locks l JOIN pg_stat_activity a USING(pid)
            WHERE a.usename='pages_runtime' AND l.locktype='advisory' AND l.granted
              AND l.classid=174468923 AND l.objid=2 AND a.wait_event_type='Lock'
              AND a.query LIKE 'SELECT page_id FROM page_heads%FOR UPDATE%'";
    wait_for(&pg.runtime, holder, 1).await;
    sqlx::query("INSERT INTO rate_windows VALUES(sha256('second'),now()-interval '1 hour',1)")
        .execute(&pg.runtime)
        .await
        .unwrap();
    let mut second = setup.launch("index-b");
    // Its first cleanup runs before backfill. A fresh connection completing
    // ROLLBACK records the losing pg_try_advisory_xact_lock transaction. Delay
    // readiness probes until observed since they can reuse this connection.
    wait_for(
        &pg.runtime,
        "SELECT count(*) FROM rate_windows WHERE bucket=sha256('second')",
        0,
    )
    .await;
    wait_for(
        &pg.runtime,
        "SELECT count(*) FROM pg_stat_activity a WHERE a.usename='pages_runtime'
           AND a.state='idle' AND a.query='ROLLBACK' AND a.backend_start >
           (SELECT b.query_start FROM pg_stat_activity b JOIN pg_locks l USING(pid)
            WHERE l.locktype='advisory' AND l.granted AND l.classid=174468923 AND l.objid=2)",
        1,
    )
    .await;
    assert_eq!(count(&pg.runtime, holder).await, 1);
    assert_eq!(
        count(&pg.runtime, "SELECT count(*) FROM page_text").await,
        0
    );
    first.process.kill().unwrap();
    first.process.wait().unwrap();
    // Releasing the page lock before PostgreSQL notices the broken connection
    // is safe. The crashed worker cannot issue the projection write or COMMIT.
    lock.commit().await.unwrap();
    second.ready().await;
    let revised = "SELECT count(*) FROM page_text WHERE version_no=2 AND body='Revisedstar'";
    wait_until(revised, Duration::from_secs(15), async || {
        count(&pg.runtime, revised).await == 1
    })
    .await;
    assert_eq!(
        count(
            &pg.runtime,
            "SELECT count(*) FROM rate_windows WHERE bucket=sha256('old')"
        )
        .await,
        0
    );
    assert_eq!(
        count(
            &pg.runtime,
            "SELECT count(*) FROM rate_windows WHERE bucket=sha256('keep')"
        )
        .await,
        1
    );
    assert_eq!(
        count(&pg.runtime, "SELECT count(*) FROM publications").await,
        2
    );
    second.read(ticket, UPDATED).await;
    assert_eq!(
        second
            .get(owner, "/search?q=Revisedstar&include_text=true")
            .await["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    second.terminate();
    second.drained().await;
}

// The restored cluster has a separate socket directory, port, TLS trust root,
// and certificate. PostgreSQL role passwords come from the separate operator
// credential store. The authenticated archive key stays in the test process.
async fn restore(original: &Postgres, setup: &Installation) -> Postgres {
    let snapshot = backup::capture(&original.cluster.root().join("data"));
    assert!(snapshot.bytes() > 0);
    let mut fresh = Postgres::empty().await;
    fresh.runtime.close().await;
    fresh.owner.close().await;
    fresh.cluster.stop();
    let data = fresh.cluster.root().join("data");
    let empty = fresh.cluster.root().join("empty");
    fs::rename(&data, &empty).unwrap();
    snapshot.restore(&data);
    for name in ["server.crt", "server.key"] {
        fs::copy(empty.join(name), data.join(name)).unwrap();
    }
    fresh.cluster.start();
    for (file, url, old) in [
        ("owner", &mut fresh.owner_url, &original.owner_url),
        ("runtime", &mut fresh.runtime_url, &original.runtime_url),
    ] {
        let mut target = url::Url::parse(url).unwrap();
        target
            .set_password(url::Url::parse(old).unwrap().password())
            .unwrap();
        *url = target.to_string();
        fs::write(setup.root.path().join(file), url.as_bytes()).unwrap();
    }
    setup.owner(&["db", "migrate"]);
    fresh.owner = postgres::connect(&fresh.owner_url).await.unwrap();
    sqlx::raw_sql(include_str!("../docs/operators/revoke-restored.sql"))
        .execute(&fresh.owner)
        .await
        .unwrap();
    assert!(
        setup
            .binary()
            .env("DATABASE_URL_FILE", "runtime")
            .args(["db", "verify"])
            .status()
            .unwrap()
            .success()
    );
    fresh.runtime = postgres::connect(&fresh.runtime_url).await.unwrap();
    postgres::verify(&fresh.runtime).await.unwrap();
    assert_eq!(
        count(&fresh.runtime, "SELECT count(*) FROM publications").await,
        2
    );
    assert_eq!(
        count(
            &fresh.runtime,
            "SELECT count(*) FROM blobs WHERE digest<>sha256(bytes)"
        )
        .await,
        0
    );
    fresh
}

// The browser returns to a different worker for consent. The client and
// user need no affinity for refresh, publication checks or revocation.
async fn oauth_on_two_workers(a: &Node, b: &Node, owner: &Auth, project: &str, db: &sqlx::PgPool) {
    let Auth::Browser { cookie, csrf } = owner else {
        panic!()
    };
    let verifier = secret();
    let challenge =
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(digest(verifier.as_bytes()));
    let redirect = "http://127.0.0.1:54321/oauth/callback";
    let resource = format!("{ORIGIN}/api/v1");
    let start = |node: &Node, source: &str| {
        node.client
            .get(format!("http://{}/oauth/authorize", node.web))
            .header("host", HOST)
            .header("x-pages-proxy-key", &node.proxy)
            .header("x-pages-client-ip", source)
            .query(&[
                ("response_type", "code"),
                ("client_id", "pages-cli"),
                ("redirect_uri", redirect),
                ("resource", &resource),
                ("scope", "browse"),
                ("code_challenge_method", "S256"),
                ("code_challenge", &challenge),
            ])
    };
    // Fill all anonymous slots with four independent sources. Advance
    // just the rate windows, preserving the ten-minute request lifetime.
    let mut remaining = 1024;
    for round in 0..9 {
        if round > 0 {
            sqlx::query("UPDATE rate_windows SET opens_at=now()")
                .execute(db)
                .await
                .unwrap();
        }
        for ip in [
            "192.0.2.10",
            "2001:db8:12:34::1",
            "192.0.2.12",
            "192.0.2.13",
        ] {
            for _ in 0..remaining.min(30) {
                expect(start(b, ip), 303).await;
                remaining -= 1;
            }
        }
        if round == 0 {
            expect(start(a, "::ffff:192.0.2.10"), 429).await;
            expect(start(a, "2001:db8:12:34:aaaa::2"), 429).await;
        }
    }
    assert_eq!(remaining, 0);
    expect(start(a, "192.0.2.20"), 429).await;
    let begin = response(start(a, "192.0.2.20").header("cookie", cookie)).await;
    assert_eq!(begin.status(), 303);
    let id = begin.headers()["location"]
        .to_str()
        .unwrap()
        .strip_prefix("/authorize/")
        .unwrap();
    let binding = begin.headers()["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    let logged_in = Auth::Browser {
        cookie: format!("{cookie}; {binding}"),
        csrf: csrf.clone(),
    };
    let approval = b
        .post(
            &logged_in,
            &format!("/oauth/requests/{id}"),
            json!({"approve":true,"project_ids":[project]}),
        )
        .await;
    let url = url::Url::parse(field(&approval, "redirect_uri")).unwrap();
    let code = url.query_pairs().find(|(k, _)| k == "code").unwrap().1;
    let exchange = |n: &Node| {
        n.client
            .post(format!("http://{}/oauth/token", n.web))
            .header("host", HOST)
            .header("x-pages-proxy-key", &n.proxy)
    };
    let initial = value(exchange(a).form(&[
        ("grant_type", "authorization_code"),
        ("client_id", "pages-cli"),
        ("redirect_uri", redirect),
        ("code_verifier", &verifier),
        ("code", code.as_ref()),
    ]))
    .await;
    let original = Auth::Agent(field(&initial, "access_token").to_owned());
    b.get(&original, "/projects").await;
    let rotated = value(exchange(b).form(&[
        ("grant_type", "refresh_token"),
        ("client_id", "pages-cli"),
        ("refresh_token", field(&initial, "refresh_token")),
    ]))
    .await;
    let current = Auth::Agent(field(&rotated, "access_token").to_owned());
    expect(a.request(&original, Method::GET, "/projects"), 401).await;
    a.get(&current, "/projects").await;
    let apps = b.get(owner, "/account/connections").await;
    let grant = field(&apps["items"][0], "id");
    a.post(
        owner,
        &format!("/account/connections/{grant}/revoke"),
        json!({"operation_id":Uuid::new_v4()}),
    )
    .await;
    expect(b.request(&current, Method::GET, "/projects"), 401).await;
    expect(
        exchange(b).form(&[
            ("grant_type", "refresh_token"),
            ("client_id", "pages-cli"),
            ("refresh_token", field(&rotated, "refresh_token")),
        ]),
        400,
    )
    .await;
}

#[tokio::test]
async fn two_processes_share_authority_survive_loss_and_recover() {
    let mut pg = Postgres::empty().await;
    let setup = Installation::new(&pg.owner_url, &pg.runtime_url);
    let mut a = setup.launch("a");
    let mut b = setup.launch("b");
    tokio::join!(a.ready(), b.ready());
    expect(
        a.client
            .get(format!("http://{}/api/v1/session", a.web))
            .header("host", HOST),
        403,
    )
    .await;
    let (owner, session) = a.login("ada", &setup.password).await;
    let project = field(&session, "project_id");
    assert_eq!(session["multi_user"], false);
    assert_eq!(b.get(&owner, "/session").await["project_id"], project);
    oauth_on_two_workers(&a, &b, &owner, project, &pg.runtime).await;
    a.settings(&owner, false).await;
    let (agent, token_id) = b.token(&owner, project).await;
    let created = staged_activation(&a, &b, &owner, &agent, project).await;
    let page = field(&created, "page_id");
    cursor(&a, &b, &agent, project, page).await;
    activate_and_enable(&setup, &a, &b, &owner, &agent, page).await;
    let view = json!({"page_id":page});
    let ticket = a.post(&owner, "/views", view.clone()).await;
    b.read(&ticket, UPDATED).await;
    outage(&mut pg, &mut a, &mut b, &owner, &agent, &ticket).await;
    b.post(
        &owner,
        &format!("/account/tokens/{token_id}/revoke"),
        json!({"operation_id":Uuid::new_v4()}),
    )
    .await;
    expect(a.request(&agent, Method::GET, "/projects"), 401).await;

    // Set the counter to one below its threshold and consume the last attempt
    // through a different process. A guessed login never hits external systems.
    sqlx::query("INSERT INTO rate_windows VALUES (sha256('pages/login/nobody'),now()+interval '5 minutes',9)")
        .execute(&pg.runtime).await.unwrap();
    let credentials = json!({"login":"nobody","password":secret()});
    expect(
        a.request(&Auth::Anonymous, Method::POST, "/session")
            .json(&credentials),
        401,
    )
    .await;
    expect(
        b.request(&Auth::Anonymous, Method::POST, "/session")
            .json(&credentials),
        429,
    )
    .await;
    let (other, _) = b.login("ada", &setup.password).await;
    let closed = a.post(&other, "/views", view.clone()).await;
    expect(b.request(&other, Method::DELETE, "/session"), 204).await;
    expect(a.request(&other, Method::GET, "/session"), 401).await;
    expect(a.asset(&closed), 404).await;
    graceful_drain(&pg, &mut a, &b, &owner, project).await;
    let (issued, _) = b.token(&owner, project).await;
    let share = link(&b, &owner, page).await;
    let redemption = json!({"secret":field(&share,"url").split_once("/s#").unwrap().1});
    let snapshot = b
        .post(&Auth::Anonymous, "/links/redeem", redemption.clone())
        .await;
    b.read(&snapshot, ORIGINAL).await;
    b.settings(&owner, true).await;
    b.terminate();
    b.drained().await;
    overlap(&pg, &setup, &owner, &ticket).await;
    pg.runtime.close().await;
    pg.owner.close().await;
    pg.cluster.stop();

    let _restored = restore(&pg, &setup).await;
    let mut c = setup.launch("restored");
    c.ready().await;
    expect(c.request(&owner, Method::GET, "/session"), 401).await;
    expect(c.request(&issued, Method::GET, "/projects"), 401).await;
    expect(c.asset(&ticket), 404).await;
    expect(c.asset(&snapshot), 404).await;
    expect(
        c.request(&Auth::Anonymous, Method::POST, "/links/redeem")
            .json(&redemption),
        404,
    )
    .await;
    let (new_owner, _) = c.login("ada", &setup.password).await;
    c.read(&c.post(&new_owner, "/views", view).await, UPDATED)
        .await;
    let old = c
        .post(&new_owner, "/views", json!({"page_id":page,"version_no":1}))
        .await;
    c.read(&old, ORIGINAL).await;
    let (new_agent, _) = c.token(&new_owner, project).await;
    let saved = c
        .get(&new_agent, &format!("/pages/{page}/files?version_no=1"))
        .await;
    assert_eq!(saved["manifest_hash"], created["manifest_hash"]);
    let after = c
        .post(
            &new_agent,
            "/pages",
            json!({"operation_id":Uuid::new_v4(),"project_id":project,
        "title":"After recovery","files":[{"path":"index.html","text":"Recovered"}]}),
        )
        .await;
    activate_first(&c, &new_owner, &after).await;
    c.read(
        &c.post(&new_owner, "/views", json!({"page_id":after["page_id"]}))
            .await,
        "Recovered",
    )
    .await;
    c.terminate();
    c.drained().await;

    let Auth::Browser { cookie, csrf } = &owner else {
        unreachable!()
    };
    let Auth::Agent(token) = &agent else {
        unreachable!()
    };
    for node in ["a", "b", "index-a", "index-b", "restored"] {
        let log = fs::read_to_string(setup.root.path().join(node).join("host.log")).unwrap();
        assert!(log.contains("listener ready"));
        for private in [
            setup.proxy.as_str(),
            setup.password.as_str(),
            cookie.split_once('=').unwrap().1,
            csrf,
            token,
            field(&ticket, "ticket"),
            field(&redemption, "secret"),
            "Revisedstar",
            "Originalstar",
            "Private notes",
            "Save after interruption",
        ] {
            assert!(
                !log.contains(private),
                "private data appeared in a worker log"
            );
        }
    }
}

#[tokio::test]
async fn concurrent_activations_and_rollback_share_a_generation_across_instances() {
    let pg = Postgres::empty().await;
    let setup = Installation::new(&pg.owner_url, &pg.runtime_url);
    let mut a = setup.launch("a");
    let mut b = setup.launch("b");
    tokio::join!(a.ready(), b.ready());
    let (owner, session) = a.login("ada", &setup.password).await;
    let files = |body: &str| json!([{"path":"index.html","text":body}]);
    let first = a
        .post(
            &owner,
            "/pages",
            json!({
                "operation_id":Uuid::new_v4(),"project_id":session["project_id"],
                "title":"Station log","files":files("First")
            }),
        )
        .await;
    activate_first(&b, &owner, &first).await;
    let page = field(&first, "page_id");
    let target = format!("/pages/{page}");
    let versions = format!("{target}/versions");
    let activations = format!("{target}/activations");
    for (node, n, body) in [(&a, 2, "Second"), (&b, 3, "Third")] {
        let saved = node
            .post(
                &owner,
                &versions,
                json!({
                    "operation_id":Uuid::new_v4(),"expected_active_version":1,"files":files(body)
                }),
            )
            .await;
        assert_eq!(saved["version_no"], n);
        assert_eq!(saved["status"], "saved");
        assert_eq!(saved["active_version"], 1);
        assert_eq!(saved["activation_no"], 1);
    }
    let activate =
        |node: &Node, input: &Value| node.request(&owner, Method::POST, &activations).json(input);
    let second = activation(2, 1);
    let third = activation(3, 1);
    let (left, right) = tokio::join!(
        response(activate(&a, &second)),
        response(activate(&b, &third))
    );
    let (success, conflict, winner, body, retry) =
        match (left.status().as_u16(), right.status().as_u16()) {
            (200, 409) => (left, right, 2, "Second", second),
            (409, 200) => (right, left, 3, "Third", third),
            other => panic!("expected one successful activation and one conflict, got {other:?}"),
        };
    let receipt: Value = success.json().await.unwrap();
    assert_eq!(receipt["activation_no"], 2);
    assert_eq!(receipt["active_version"], winner);
    let conflict_code = |r: Response| async {
        assert_eq!(r.status(), 409);
        assert_eq!(
            r.json::<Value>().await.unwrap()["error"]["code"],
            "activation_conflict"
        );
    };
    conflict_code(conflict).await;
    let view = json!({"page_id":page});
    for (node, content) in [(&a, &b), (&b, &a)] {
        let current = node.get(&owner, &target).await;
        assert_eq!(current["active_version"], winner);
        assert_eq!(current["activation_no"], 2);
        content
            .read(&node.post(&owner, "/views", view.clone()).await, body)
            .await;
    }
    let restored = a.post(&owner, &activations, activation(1, 2)).await;
    assert_eq!(restored["activation_no"], 3);
    assert_eq!(restored["active_version"], 1);
    b.read(&a.post(&owner, "/views", view).await, "First").await;
    // The live version is 1 again, yet a stale action prepared at the first
    // activation is invalid. A receipt replay must have no additional effects.
    conflict_code(response(activate(&b, &activation(winner, 1))).await).await;
    conflict_code(response(activate(&b, &activation(1, 3))).await).await;
    assert_eq!(b.post(&owner, &activations, retry).await, receipt);
    let history = b.get(&owner, &activations).await;
    let events = history["items"].as_array().unwrap();
    assert_eq!(events.len(), 3);
    for (event, (number, version)) in events.iter().zip([(3, 1), (2, winner), (1, 1)]) {
        assert_eq!(event["activation_no"], number);
        assert_eq!(event["version_no"], version);
        assert_eq!(event["agent"], false);
    }
    let all = a.get(&owner, &versions).await;
    let items = all["items"].as_array().unwrap();
    assert_eq!(items.len(), 3);
    for (item, number) in items.iter().zip([3, 2, 1]) {
        assert_eq!(item["version_no"], number);
        let expected = if number == 1 {
            "active"
        } else if number == winner {
            "previous"
        } else {
            "saved"
        };
        assert_eq!(item["status"], expected);
    }
    a.terminate();
    b.terminate();
    tokio::join!(a.drained(), b.drained());
}

// Same PostgreSQL server and fixed application roles, two database URL paths.
// This demonstrates logical separation. The role passwords are cluster-wide.
#[tokio::test]
async fn named_test_and_production_databases_use_independent_libraries() {
    let pg = Postgres::empty().await;
    let mut admin = pg.cluster.admin().await;
    let mut installs = Vec::new();
    for name in ["pages_test", "pages_prod"] {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "CREATE DATABASE {name} OWNER pages_owner"
        )))
        .execute(&mut admin)
        .await
        .unwrap();
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "REVOKE ALL ON DATABASE {name} FROM PUBLIC;
            GRANT CONNECT ON DATABASE {name} TO pages_runtime;"
        )))
        .execute(&mut admin)
        .await
        .unwrap();
        let address = |raw: &str| {
            let mut url = url::Url::parse(raw).unwrap();
            url.set_path(name);
            url.to_string()
        };
        let (owner, runtime) = (address(&pg.owner_url), address(&pg.runtime_url));
        let setup = Installation::new(&owner, &runtime);
        let check = postgres::connect(&runtime).await.unwrap();
        postgres::verify(&check).await.unwrap();
        assert_eq!(
            sqlx::query_scalar::<_, String>("SELECT current_database()")
                .fetch_one(&check)
                .await
                .unwrap(),
            name
        );
        assert_eq!(
            count(&check, "SELECT count(*) FROM installed_schema").await,
            postgres::VERSION
        );
        check.close().await;
        installs.push(setup);
    }
    assert_eq!(
        count(
            &pg.runtime,
            "SELECT count(*) FROM pg_namespace WHERE nspname='pages'"
        )
        .await,
        0
    );
    let mut test = installs[0].launch("test");
    let mut prod = installs[1].launch("prod");
    tokio::join!(test.ready(), prod.ready());
    let (test_user, t) = test.login("ada", &installs[0].password).await;
    let (prod_user, p) = prod.login("ada", &installs[1].password).await;
    assert_ne!(t["user_id"], p["user_id"]);
    assert_ne!(t["project_id"], p["project_id"]);
    for (here, elsewhere, user, session, title) in [
        (&test, &prod, &test_user, &t, "Test field guide"),
        (&prod, &test, &prod_user, &p, "Production field guide"),
    ] {
        let project = field(session, "project_id");
        here.settings(user, false).await;
        let (token, _) = here.token(user, project).await;
        let entry = here
            .post(
                &token,
                "/pages",
                json!({"operation_id":Uuid::new_v4(),
            "project_id":project,"title":title,"files":[{"path":"index.html","text":title}]}),
            )
            .await;
        activate_first(here, user, &entry).await;
        let view = here
            .post(user, "/views", json!({"page_id":entry["page_id"]}))
            .await;
        here.read(&view, title).await;
        expect(elsewhere.request(user, Method::GET, "/session"), 401).await;
        expect(elsewhere.request(&token, Method::GET, "/projects"), 401).await;
        expect(elsewhere.asset(&view), 404).await;
    }
    for (here, user, session, expected) in [
        (&test, &test_user, &t, "Test field guide"),
        (&prod, &prod_user, &p, "Production field guide"),
    ] {
        let result = here
            .get(
                user,
                &format!("/items?project_id={}", field(session, "project_id")),
            )
            .await;
        assert_eq!(result["items"].as_array().unwrap().len(), 1);
        assert_eq!(result["items"][0]["title"], expected);
    }
    test.terminate();
    prod.terminate();
    tokio::join!(test.drained(), prod.drained());
}
