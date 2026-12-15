//! Opt-in release workload. Only the disposable PostgreSQL cluster and loopback
//! listeners are used. A bad response or missing authorization check fails the
//! run. Durations characterize this environment and are never assertions.
#[path = "support/backup.rs"]
mod backup;
#[path = "support/postgres.rs"]
mod fixture;
#[path = "support/search_plan.rs"]
mod search_plan;

use axum::{body::Bytes, serve::ListenerExt};
use fixture::Postgres;
use futures_util::{StreamExt, stream};
use pages::{App, Config, auth, digest, postgres, server};
use rand::{RngCore, SeedableRng, rngs::StdRng};
use reqwest::{Client, RequestBuilder};
use serde_json::{Value, json};
use sqlx::{Connection, PgConnection, PgPool};
use std::{
    fs,
    time::{Duration, Instant},
};
use tokio::{net::TcpListener, task::JoinHandle};
use uuid::Uuid;

const N: usize = 20;
const MIB: usize = 1024 * 1024;
fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

// Local fixture administrator only. Isolate server counters from monitoring by
// selecting the runtime role, suppressing all SQL text in performance output.
async fn restart(pg: &mut Postgres) {
    pg.runtime.close().await;
    pg.owner.close().await;
    pg.cluster.stop();
    pg.cluster.start();
    pg.owner = postgres::connect(&pg.owner_url).await.unwrap();
    pg.runtime = postgres::connect(&pg.runtime_url).await.unwrap();
}
async fn reset(admin: &mut PgConnection) {
    sqlx::query("SELECT pg_stat_statements_reset()")
        .execute(admin)
        .await
        .unwrap();
}
async fn metrics(admin: &mut PgConnection, label: &str) {
    let (calls, elapsed, hit, read, temp): (i64, f64, i64, i64, i64) = sqlx::query_as(
        "SELECT sum(calls)::bigint,sum(total_exec_time),sum(shared_blks_hit)::bigint,
         sum(shared_blks_read)::bigint,sum(temp_blks_written)::bigint
         FROM pg_stat_statements WHERE userid='pages_runtime'::regrole
         AND dbid=(SELECT oid FROM pg_database WHERE datname='pages')",
    )
    .fetch_one(admin)
    .await
    .unwrap();
    eprintln!(
        "DB {label}: calls={calls} exec_ms={elapsed:.2} hits={hit} reads={read} temp_writes={temp}"
    );
}
async fn lsn(pg: &Postgres) -> String {
    sqlx::query_scalar("SELECT pg_current_wal_insert_lsn()::text")
        .fetch_one(&pg.owner)
        .await
        .unwrap()
}
async fn wal(pg: &Postgres, start: &str, label: &str) {
    let bytes: i64 = sqlx::query_scalar(
        "SELECT pg_wal_lsn_diff(pg_current_wal_insert_lsn(),$1::text::pg_lsn)::bigint",
    )
    .bind(start)
    .fetch_one(&pg.owner)
    .await
    .unwrap();
    eprintln!("WAL {label} {bytes} bytes");
}
fn report(label: &str, times: &[Duration]) {
    let mut sorted = times.to_vec();
    sorted.sort();
    let size = sorted.len();
    let pct = |p: usize| sorted[(size * p).div_ceil(100) - 1].as_secs_f64() * 1000.;
    eprintln!(
        "HTTP {label} n={size} p50={:.2} p95={:.2} max={:.2} ms",
        pct(50),
        pct(95),
        pct(100)
    );
}
async fn observe<T>(pool: &PgPool, f: impl Future<Output = T>) -> T {
    let mut samples = Vec::new();
    let mut timer = tokio::time::interval(Duration::from_millis(2));
    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    tokio::pin!(f);
    let result = loop {
        tokio::select! {
            v=&mut f =>break v,
            _=timer.tick()=>samples.push((pool.size() as usize).saturating_sub(pool.num_idle()))
        }
    };
    samples.sort();
    if !samples.is_empty() {
        eprintln!(
            "POOL checked out p50={} max={} saturated={}/{}",
            samples[samples.len() / 2],
            samples.last().unwrap(),
            samples.iter().filter(|v| **v >= 8).count(),
            samples.len()
        );
    }
    result
}

struct Host {
    origin: String,
    content: String,
    http: Client,
    blobs: std::sync::Arc<pages::viewer::BlobCache>,
    listeners: [JoinHandle<()>; 2],
}
// Only this disposable harness exposes Server-Timing. Resource Timing in
// Chromium can then separate the actual HTTP handler from network and paint.
async fn timed(
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let start = Instant::now();
    let mut response = next.run(request).await;
    let ms = start.elapsed().as_secs_f64() * 1000.;
    response.headers_mut().insert(
        "server-timing",
        format!("handler;dur={ms:.2}").parse().unwrap(),
    );
    response
}
impl Drop for Host {
    fn drop(&mut self) {
        for h in &self.listeners {
            h.abort();
        }
    }
}
impl Host {
    async fn start(pg: &Postgres) -> Self {
        Self::start_listener(pg, false).await
    }
    async fn start_listener(pg: &Postgres, no_delay: bool) -> Self {
        let control = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let assets = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut cfg = Config::test();
        cfg.management_bind = control.local_addr().unwrap();
        cfg.content_bind = assets.local_addr().unwrap();
        cfg.management_origin = format!("http://localhost:{}", cfg.management_bind.port());
        cfg.content_origin = format!("http://{}", cfg.content_bind);
        cfg.validate().unwrap();
        let (origin, content) = (cfg.management_origin.clone(), cfg.content_origin.clone());
        let app = App::test_config(pg.runtime.clone(), cfg);
        let blobs = app.blobs.clone();
        let private = server::management(app.clone()).layer(axum::middleware::from_fn(timed));
        let public = server::content(app);
        let control = control.tap_io(move |stream| {
            if no_delay {
                stream.set_nodelay(true).unwrap();
            }
        });
        let listeners = [
            tokio::spawn(async move { axum::serve(control, private).await.unwrap() }),
            tokio::spawn(async move { axum::serve(assets, public).await.unwrap() }),
        ];
        let http = Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(90))
            .build()
            .unwrap();
        Self {
            origin,
            content,
            http,
            blobs,
            listeners,
        }
    }
    async fn session(&self, pg: &Postgres, person: u128) -> Api<'_> {
        let set = auth::issue_session(&mut pg.runtime.acquire().await.unwrap(), id(person))
            .await
            .unwrap();
        let cookie = set.split(';').next().unwrap().to_owned();
        let info = json_response(
            self.http
                .get(format!("{}/api/v1/session", self.origin))
                .header("cookie", &cookie),
        )
        .await;
        Api {
            host: self,
            credentials: Credentials::Session(
                cookie,
                info["csrf_token"].as_str().unwrap().to_owned(),
            ),
            project: info["project_id"].as_str().unwrap().to_owned(),
        }
    }
    fn agent(&self) -> Api<'_> {
        // The synthetic API token belongs to the owner in support/content.sql.
        Api {
            host: self,
            credentials: Credentials::Agent,
            project: id(6).to_string(),
        }
    }
}
enum Credentials {
    Session(String, String),
    Agent,
}
struct Api<'a> {
    host: &'a Host,
    credentials: Credentials,
    project: String,
}
async fn json_response(request: RequestBuilder) -> Value {
    let result = request.send().await.unwrap();
    let status = result.status();
    let value: Value = result.json().await.unwrap();
    assert!(
        status.is_success(),
        "HTTP {status}, code {}",
        value["error"]["code"]
    );
    value
}
impl Api<'_> {
    fn request(&self, method: reqwest::Method, path: &str) -> RequestBuilder {
        let req = self
            .host
            .http
            .request(method, format!("{}/api/v1{path}", self.host.origin));
        match &self.credentials {
            Credentials::Agent => req.bearer_auth("secret"),
            Credentials::Session(cookie, csrf) => req
                .header("Origin", &self.host.origin)
                .header("Cookie", cookie)
                .header("X-CSRF-Token", csrf),
        }
    }
    async fn get(&self, path: &str) -> Value {
        json_response(self.request(reqwest::Method::GET, path)).await
    }
    async fn post(&self, path: &str, mut data: Value) -> Value {
        if path != "/views" {
            data["operation_id"] = json!(Uuid::new_v4())
        }
        json_response(self.request(reqwest::Method::POST, path).json(&data)).await
    }
    async fn navigate(&self, path: &str, count: usize) -> Duration {
        let start = Instant::now();
        let result = self.get(path).await;
        assert_eq!(result["items"].as_array().unwrap().len(), count);
        start.elapsed()
    }
}
async fn render_rows(reader: &Api<'_>) {
    let Credentials::Session(cookie, _) = &reader.credentials else {
        unreachable!()
    };
    let status = tokio::process::Command::new("node")
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap())
        .env("HOME", std::env::var_os("HOME").unwrap())
        .env("PAGES_PERF_ORIGIN", &reader.host.origin)
        .env("PAGES_PERF_COOKIE", cookie)
        .arg("tests/performance/browser.mjs")
        .status()
        .await
        .unwrap();
    assert!(status.success(), "Browser measurement failed");
}
async fn series(admin: &mut PgConnection, api: &Api<'_>, label: &str, path: &str, count: usize) {
    reset(admin).await;
    let mut samples = Vec::new();
    for _ in 0..N {
        samples.push(api.navigate(path, count).await);
    }
    report(label, &samples);
    metrics(admin, label).await;
}

// Real, sorted 25 MiB package. The CSS comments contain reproducible,
// high-entropy text to avoid benchmarking compression of all-zero buffers.
struct Package {
    manifest: Value,
    body: Bytes,
}
impl Package {
    fn new(seed: u64) -> Self {
        let mut body = Vec::with_capacity(25 * MIB);
        let mut entries = Vec::new();
        let mut random = StdRng::seed_from_u64(seed);
        let mut html = String::from("<!doctype html><title>Asset benchmark</title>");
        for index in 0..50 {
            let path = format!("asset-{index:02}.css");
            html.push_str(&format!("<link rel=stylesheet href='{path}'>"));
        }
        html.push_str("<h1>Zirconium</h1>");
        for index in 0..50 {
            let path = format!("asset-{index:02}.css");
            let mut css = vec![0; MIB / 2 - if index == 0 { html.len() } else { 0 }];
            random.fill_bytes(&mut css);
            for c in &mut css {
                *c = b'A' + *c % 26;
            }
            css[..2].copy_from_slice(b"/*");
            let end = css.len();
            css[end - 2..].copy_from_slice(b"*/");
            entries.push(json!({"path":path,"size":css.len(),"sha256":hex::encode(digest(&css))}));
            body.extend(css);
        }
        entries.push(json!({"path":"index.html","size":html.len(),"sha256":hex::encode(digest(html.as_bytes()))}));
        body.extend(html.as_bytes());
        assert_eq!(body.len(), 25 * MIB);
        Self {
            manifest: json!(entries),
            body: body.into(),
        }
    }
    async fn upload_and_activate(&self, api: &Api<'_>, sequence: usize) -> (Uuid, Duration) {
        let start = Instant::now();
        let begin = api
            .post(
                "/uploads",
                json!({"project_id":api.project,"manifest":self.manifest}),
            )
            .await;
        let uid = begin["upload_id"].as_str().unwrap();
        let reserved = start.elapsed();
        json_response(
            api.request(reqwest::Method::PUT, &format!("/uploads/{uid}/bytes"))
                .header("Content-Type", "application/octet-stream")
                .body(self.body.clone()),
        )
        .await;
        let staged = start.elapsed();
        let seal = api.post(&format!("/uploads/{uid}/seal"), json!({})).await;
        assert_eq!(seal["sealed"], true);
        let sealed = start.elapsed();
        let submission =
            json!({"project_id":api.project,"upload_id":uid,"title":format!("Bundle {sequence}")});
        let version = api.post("/pages", submission).await;
        assert_eq!(version["status"], "saved");
        assert!(version["active_version"].is_null());
        let saved = start.elapsed();
        let page = version["page_id"].as_str().unwrap();
        let receipt = api
            .post(
                &format!("/pages/{page}/activations"),
                json!({"version_no":version["version_no"],"expected_activation":0}),
            )
            .await;
        let elapsed = start.elapsed();
        assert_eq!(receipt["status"], "active");
        eprintln!(
            "UPLOAD stage={:?} seal={:?} save={:?} activate={:?}",
            staged - reserved,
            sealed - staged,
            saved - sealed,
            elapsed - saved
        );
        (
            receipt["page_id"].as_str().unwrap().parse().unwrap(),
            elapsed,
        )
    }
    async fn view(&self, api: &Api<'_>, page: Uuid) -> (Duration, Duration) {
        let start = Instant::now();
        let v = api.post("/views", json!({"page_id":page})).await;
        let ticket = v["ticket"].as_str().unwrap();
        let fetch = |path: String, expected: Bytes| async move {
            let url = format!("{}/v/{ticket}/{path}", api.host.content);
            let resp = api
                .host
                .http
                .get(url)
                .send()
                .await
                .expect("Local asset request");
            assert_eq!(resp.status(), 200);
            let bytes = resp.bytes().await.unwrap();
            assert!(bytes == expected, "Asset mismatch");
        };
        let entries = self.manifest.as_array().unwrap();
        let html = entries.last().unwrap()["size"].as_u64().unwrap() as usize;
        fetch(
            "index.html".into(),
            self.body.slice(self.body.len() - html..),
        )
        .await;
        let first = start.elapsed();
        let mut off = 0;
        let assets = entries[..50].iter().map(|e| {
            let end = off + e["size"].as_u64().unwrap() as usize;
            let req = fetch(
                e["path"].as_str().unwrap().to_owned(),
                self.body.slice(off..end),
            );
            off = end;
            req
        });
        stream::iter(assets)
            .buffer_unordered(6)
            .collect::<Vec<_>>()
            .await;
        (first, start.elapsed())
    }
}

async fn plans(pg: &Postgres) {
    fn key_nodes(plan: &Value, out: &mut Vec<String>) {
        let kind = plan["Node Type"].as_str().unwrap();
        if let Some(name) = plan["Index Name"]
            .as_str()
            .or_else(|| plan["Relation Name"].as_str())
            && (plan["Actual Rows"].as_u64().unwrap_or_default() > 500
                || name.contains("title")
                || name.contains("text")
                || name == "published_words")
        {
            out.push(format!("{kind} on {name} [{} rows]", plan["Actual Rows"]));
        }
        if let Some(children) = plan["Plans"].as_array() {
            for child in children {
                key_nodes(child, out)
            }
        }
    }
    for term in ["qu", "re", "zirconium"] {
        let plan = search_plan::search_plan(&pg.runtime, id(2), term).await;
        let mut nodes = Vec::new();
        key_nodes(&plan[0]["Plan"], &mut nodes);
        eprintln!(
            "EXPLAIN {term}: {} ms, temp_blocks={}, {}",
            plan[0]["Execution Time"],
            plan[0]["Plan"]["Temp Written Blocks"],
            nodes.join(", ")
        );
        if term == "qu" {
            assert!(plan.to_string().contains("item_title_prefix"));
        }
        if std::env::var_os("PAGES_PERF_EXPLAIN").is_some() {
            eprintln!("{plan}");
        }
    }
}
async fn concurrent(
    pg: &Postgres,
    host: &Host,
    admin: &mut PgConnection,
    reader: &Api<'_>,
    path: &str,
) {
    let author = host.agent();
    let owner = host.session(pg, 1).await;
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM items WHERE title LIKE 'Report %' ORDER BY title LIMIT 20",
    )
    .fetch_all(&pg.owner)
    .await
    .unwrap();
    let (author, owner) = (&author, &owner);
    let updates = stream::iter(ids)
        .map(|page| async move {
            let start = Instant::now();
            let input = json!({
                "files":[{"path":"index.html","text":format!("<p>New {page}</p>")}],
                "expected_active_version":1
            });
            let proposal = author
                .post(&format!("/pages/{page}/versions"), input)
                .await;
            let saved = start.elapsed();
            assert_eq!(proposal["status"], "saved");
            let target = format!(
                "/submissions/{}",
                proposal["submission_id"].as_str().unwrap()
            );
            let detail = owner.get(&format!("{target}/version")).await;
            let inspected = start.elapsed();
            let activation = json!({"version_no":detail["version_no"],"expected_activation":detail["activation_no"]});
            let active = owner
                .post(&format!("/pages/{page}/activations"), activation)
                .await;
            assert_eq!(active["status"], "active");
            (saved, inspected - saved, start.elapsed() - inspected)
        })
        .buffer_unordered(4)
        .collect::<Vec<_>>();
    let browsing = stream::iter(0..160)
        .map(|_| reader.navigate(path, 50))
        .buffer_unordered(8)
        .collect::<Vec<_>>();
    reset(admin).await;
    let (changes, reads) = observe(&pg.runtime, async { tokio::join!(updates, browsing) }).await;
    report(
        "parallel save",
        &changes.iter().map(|v| v.0).collect::<Vec<_>>(),
    );
    report(
        "parallel version detail",
        &changes.iter().map(|v| v.1).collect::<Vec<_>>(),
    );
    report(
        "parallel activation",
        &changes.iter().map(|v| v.2).collect::<Vec<_>>(),
    );
    report("parallel folder", &reads);
    let updated: i64 = sqlx::query_scalar("SELECT count(*) FROM page_heads WHERE active_version=2")
        .fetch_one(&pg.owner)
        .await
        .unwrap();
    assert_eq!(updated, N as i64);
    metrics(admin, "parallel").await;
}

async fn restore(pg: &mut Postgres, page: Uuid) {
    pg.owner.close().await;
    pg.runtime.close().await;
    pg.cluster.stop();
    let data = pg.cluster.root().join("data");
    let start = Instant::now();
    let saved = backup::capture(&data);
    eprintln!(
        "BACKUP {} bytes elapsed {:?}",
        saved.bytes(),
        start.elapsed()
    );
    fs::rename(&data, pg.cluster.root().join("original")).unwrap();
    let start = Instant::now();
    saved.restore(&data);
    let unpack = start.elapsed();
    pg.cluster.start();
    let restarted = start.elapsed();
    let owner = postgres::connect(&pg.owner_url).await.unwrap();
    postgres::verify_owner(&owner).await.unwrap();
    sqlx::raw_sql(include_str!("../docs/operators/revoke-restored.sql"))
        .execute(&owner)
        .await
        .unwrap();
    let runtime = postgres::connect(&pg.runtime_url).await.unwrap();
    postgres::verify(&runtime).await.unwrap();
    let (files, size): (i64, i64) = sqlx::query_as(
        "SELECT count(*),sum(octet_length(bytes)) FROM packages p
         JOIN package_files f ON f.package_id=p.id JOIN blobs b ON b.digest=f.digest
         WHERE page_id=$1 AND sha256(bytes)=b.digest",
    )
    .bind(page)
    .fetch_one(&runtime)
    .await
    .unwrap();
    assert_eq!((files, size), (51, (25 * MIB) as i64));
    let state: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM page_heads WHERE active_version=2),
                (SELECT count(*) FROM credentials WHERE revoked_at IS NULL),
                (SELECT count(*) FROM view_tickets)",
    )
    .fetch_one(&runtime)
    .await
    .unwrap();
    assert_eq!(state, (N as i64, 0, 0));
    eprintln!(
        "RESTORE unpack={unpack:?} through_start={restarted:?} through_check={:?}",
        start.elapsed()
    );
    owner.close().await;
    runtime.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "Real PostgreSQL workload, 50k pages, 25 MiB uploads and encrypted restore"]
async fn pages_http_performance() {
    let mut pg = Postgres::new().await;
    let mut admin = pg.cluster.admin().await;
    sqlx::query("ALTER SYSTEM SET shared_preload_libraries='pg_stat_statements'")
        .execute(&mut admin)
        .await
        .unwrap();
    admin.close().await.unwrap();
    restart(&mut pg).await;
    let mut admin = pg.cluster.admin().await;
    sqlx::query("CREATE EXTENSION pg_stat_statements")
        .execute(&mut admin)
        .await
        .unwrap();
    sqlx::query("UPDATE site SET multi_user=true,index_text=true,allow_api_tokens=true")
        .execute(&pg.owner)
        .await
        .unwrap();
    sqlx::raw_sql(include_str!("support/content.sql"))
        .execute(&pg.runtime)
        .await
        .unwrap();
    sqlx::query("UPDATE projects SET agent_activation='allow' WHERE NOT shared")
        .execute(&pg.owner)
        .await
        .unwrap();
    let host = Host::start(&pg).await;
    let reader = host.session(&pg, 2).await;
    series(
        &mut admin,
        &reader,
        "empty root",
        &format!("/items?project_id={}", reader.project),
        0,
    )
    .await;
    series(&mut admin, &reader, "empty prefix", "/search?q=qu", 0).await;

    let start = lsn(&pg).await;
    let mut bundles = Vec::new();
    let mut uploaded = None;
    let agent = host.agent();
    reset(&mut admin).await;
    for n in 0..3 {
        let package = Package::new(n as u64);
        let (page, elapsed) = package.upload_and_activate(&agent, n).await;
        bundles.push(elapsed);
        uploaded = Some((page, package));
    }
    let (large, package) = uploaded.unwrap();
    report("25 MiB upload, save and activate", &bundles);
    metrics(&mut admin, "uploads").await;
    wal(&pg, &start, "three uploads").await;

    let start = lsn(&pg).await;
    sqlx::raw_sql(include_str!("performance/library.sql"))
        .execute(&pg.runtime)
        .await
        .unwrap();
    sqlx::raw_sql("VACUUM ANALYZE")
        .execute(&pg.owner)
        .await
        .unwrap();
    wal(&pg, &start, "50k library").await;
    let branch: Uuid = sqlx::query_scalar("SELECT id FROM items WHERE title='Branch 42'")
        .fetch_one(&pg.owner)
        .await
        .unwrap();
    let path = format!("/items?parent_id={branch}&limit=50");
    series(&mut admin, &reader, "single group folder", &path, 50).await;
    sqlx::raw_sql(include_str!("performance/groups.sql"))
        .execute(&pg.runtime)
        .await
        .unwrap();
    sqlx::raw_sql("ANALYZE").execute(&pg.owner).await.unwrap();
    plans(&pg).await;
    if std::env::var_os("PAGES_PERF_BROWSER").is_some() {
        reset(&mut admin).await;
        render_rows(&reader).await;
        metrics(&mut admin, "browser").await;
        if std::env::var_os("PAGES_PERF_NODELAY").is_some() {
            let alternate = Host::start_listener(&pg, true).await;
            let alternate_reader = alternate.session(&pg, 2).await;
            eprintln!("Repeat browser trial with TCP_NODELAY on management listener");
            reset(&mut admin).await;
            render_rows(&alternate_reader).await;
            metrics(&mut admin, "browser TCP_NODELAY").await;
        }
    }
    for count in [1, 50, 100] {
        series(
            &mut admin,
            &reader,
            &format!("overlap {count}"),
            &format!("/items?parent_id={branch}&limit={count}"),
            count,
        )
        .await;
    }
    let deep: Uuid = sqlx::query_scalar("SELECT id FROM items WHERE title='Depth 11'")
        .fetch_one(&pg.owner)
        .await
        .unwrap();
    series(
        &mut admin,
        &reader,
        "deep folder",
        &format!("/items?parent_id={deep}"),
        1,
    )
    .await;
    series(&mut admin, &reader, "selective", "/search?q=qu&limit=50", 1).await;
    series(&mut admin, &reader, "broad", "/search?q=re&limit=50", 50).await;
    series(
        &mut admin,
        &reader,
        "text",
        "/search?q=zirconium&include_text=true&limit=50",
        1,
    )
    .await;
    let start = lsn(&pg).await;
    concurrent(&pg, &host, &mut admin, &reader, &path).await;
    wal(&pg, &start, "concurrent").await;
    drop(host);
    admin.close().await.unwrap();
    restart(&mut pg).await;
    let mut admin = pg.cluster.admin().await;
    let host = Host::start(&pg).await;
    let reader = host.session(&pg, 2).await;
    reset(&mut admin).await;
    let (h0, m0, _, _) = host.blobs.stats();
    let cold = package.view(&reader, large).await;
    let (h1, m1, b1, e1) = host.blobs.stats();
    report("first index", &[cold.0]);
    report("first view", &[cold.1]);
    eprintln!(
        "CACHE first view: hits={} misses={} bytes={} entries={}",
        h1 - h0,
        m1 - m0,
        b1,
        e1
    );
    metrics(&mut admin, "first view").await;
    reset(&mut admin).await;
    let (h1, m1, _, _) = host.blobs.stats();
    let times = observe(&pg.runtime, async {
        let mut times = Vec::new();
        for _ in 0..N {
            times.push(package.view(&reader, large).await);
        }
        times
    })
    .await;
    let (h2, m2, b2, e2) = host.blobs.stats();
    report("warm index", &times.iter().map(|t| t.0).collect::<Vec<_>>());
    report("warm views", &times.iter().map(|t| t.1).collect::<Vec<_>>());
    eprintln!(
        "CACHE warm views: hits={} misses={} bytes={} entries={}",
        h2 - h1,
        m2 - m1,
        b2,
        e2
    );
    metrics(&mut admin, "warm views").await;
    reset(&mut admin).await;
    let ticket = reader.post("/views", json!({"page_id":large})).await;
    metrics(&mut admin, "ticket only").await;
    reset(&mut admin).await;
    let asset = host
        .http
        .get(ticket["url"].as_str().unwrap())
        .send()
        .await
        .unwrap();
    assert_eq!(asset.status(), 200);
    let size = asset.bytes().await.unwrap().len();
    assert_eq!(size as u64, package.manifest[50]["size"].as_u64().unwrap());
    metrics(&mut admin, "asset only").await;
    drop(host);
    admin.close().await.unwrap();
    restore(&mut pg, large).await;
    eprintln!("All HTTP requests and validation checks passed");
}
