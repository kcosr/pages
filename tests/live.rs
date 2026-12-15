//! Start the built host against an isolated database and drive the browser
//! without consulting a developer's service configuration.
#[path = "support/postgres.rs"]
mod fixture;
use fixture::Postgres;
use pages::{digest, secret};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Seek},
    net::TcpListener,
    path::Path,
    process::{Child, Command},
    time::Duration,
};
use uuid::Uuid;
struct Host(Child);
impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn pages(root: &Path, pg: &Postgres) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_pages"));
    c.env_clear()
        .current_dir(root)
        .env("PATH", std::env::var_os("PATH").unwrap())
        .env("HOME", root)
        .env("PAGES_OWNER_DATABASE_URL", &pg.owner_url);
    c
}
async fn ready(host: &mut Host, url: &str) {
    for _ in 0..150 {
        assert!(
            host.0.try_wait().unwrap().is_none(),
            "Pages stopped before becoming ready"
        );
        if reqwest::get(url)
            .await
            .is_ok_and(|r| r.status().is_success())
        {
            return;
        }
        tokio::time::sleep(Duration::from_millis(80)).await
    }
    panic!("Pages did not become ready")
}

async fn check_link_logs(pg: &Postgres, mut capture: fs::File, expected: usize) {
    // The database keeps digests after revocation. Match against every
    // possible token in the logs without exporting raw secrets from the
    // browser, printing the captured logs or putting either into an error.
    let hashes: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT secret_hash::bytea FROM share_links WHERE revoked_at IS NOT NULL",
    )
    .fetch_all(&pg.runtime)
    .await
    .unwrap();
    assert_eq!(hashes.len(), expected);
    capture.rewind().unwrap();
    let mut logs = String::new();
    capture.read_to_string(&mut logs).unwrap();
    for event in ["create_link", "revoke_link"] {
        assert_eq!(
            logs.matches(&format!("\"operation\":\"{event}\"")).count(),
            expected
        );
    }
    let width = secret().len();
    for word in logs
        .as_bytes()
        .split(|b| !b.is_ascii_alphanumeric() && !matches!(b, b'-' | b'_'))
    {
        for candidate in word.windows(width) {
            assert!(
                !hashes.contains(&digest(candidate)),
                "A sharing secret appeared in server logs"
            );
        }
    }
}

#[tokio::test]
async fn isolated_installation() {
    let pg = Postgres::new().await;
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let password = secret();
    let file = dir.join("owner.pass");
    fs::write(&file, &password).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
    }
    let bootstrap = || {
        pages(dir, &pg)
            .args([
                "admin",
                "bootstrap",
                "--login",
                "ada",
                "--name",
                "Ada",
                "--password-file",
                "owner.pass",
            ])
            .output()
            .unwrap()
    };
    let (a, b) = std::thread::scope(|s| {
        let a = s.spawn(bootstrap);
        let b = s.spawn(bootstrap);
        (
            a.join().unwrap().status.success(),
            b.join().unwrap().status.success(),
        )
    });
    assert_ne!(a, b, "exactly one owner should be created");
    let profile = std::env::var("PAGES_UI_SCENARIO").unwrap_or_default();
    if matches!(profile.as_str(), "team" | "guide-team" | "reader") {
        assert!(
            pages(dir, &pg)
                .args(["admin", "enable-multi-user", "--confirm"])
                .status()
                .unwrap()
                .success()
        );
    }
    let listeners: [TcpListener; 6] =
        std::array::from_fn(|_| TcpListener::bind("127.0.0.1:0").unwrap());
    let [web, content, health, broker, tls_web, tls_content] =
        listeners.each_ref().map(|l| l.local_addr().unwrap());
    let tls = profile == "browser";
    let proxy_key = secret();
    let (origin, content_origin) = if tls {
        (
            format!("https://localhost:{}", tls_web.port()),
            format!("https://{tls_content}"),
        )
    } else {
        (
            format!("http://localhost:{}", web.port()),
            format!("http://{content}"),
        )
    };
    fs::write(dir.join("pages.toml"),format!("management_origin='{origin}'\ncontent_origin='{content_origin}'\nmanagement_bind='{web}'\ncontent_bind='{content}'\nhealth_bind='{health}'\n")).unwrap();
    let broker_origin = format!("http://127.0.0.2:{}", broker.port());
    if profile == "guide" || profile == "guide-team" {
        let path = dir.join("pages.toml");
        let mut text = fs::read_to_string(&path).unwrap();
        text.push_str(&format!(
            "broker_origin='{broker_origin}'\nbroker_bind='127.0.0.2:{}'\n",
            broker.port()
        ));
        fs::write(path, text).unwrap();
    }
    drop(listeners);
    let mut serve = pages(dir, &pg);
    let capture = matches!(profile.as_str(), "web" | "team").then(|| {
        let log = tempfile::tempfile_in(dir).unwrap();
        serve
            .stdout(log.try_clone().unwrap())
            .stderr(log.try_clone().unwrap());
        log
    });
    let mut host = Host(
        serve
            .env_remove("PAGES_OWNER_DATABASE_URL")
            .env("DATABASE_URL", &pg.runtime_url)
            .env("PAGES_CURSOR_KEY", secret())
            .env("PAGES_PROXY_KEY", &proxy_key)
            .arg("serve")
            .spawn()
            .unwrap(),
    );
    ready(&mut host, &format!("http://{health}/ready")).await;
    let measures: Value = reqwest::get(format!("http://{health}/metrics"))
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(measures["database"]["retained_blob_bytes"], 0);
    assert_eq!(measures["database"]["orphan_blob_bytes"], 0);
    assert!(measures["pool"]["connections"].is_number());
    let mut defaults = reqwest::header::HeaderMap::new();
    let base = if tls {
        defaults.insert(
            "host",
            origin.strip_prefix("https://").unwrap().parse().unwrap(),
        );
        defaults.insert("x-pages-proxy-key", proxy_key.parse().unwrap());
        format!("http://{web}/api/v1")
    } else {
        format!("{origin}/api/v1")
    };
    let client = reqwest::Client::builder()
        .default_headers(defaults)
        .no_proxy()
        .build()
        .unwrap();
    let url = format!("{base}/session");
    let pre = client
        .get(&url)
        .header("x-forwarded-user", "ada")
        .send()
        .await
        .unwrap();
    assert_eq!(pre.status(), 403);
    let id = pre.headers()["x-request-id"].to_str().unwrap().to_owned();
    assert_eq!(
        pre.json::<Value>().await.unwrap()["error"]["request_id"],
        id
    );
    let response = client
        .post(&url)
        .header("origin", &origin)
        .json(&json!({"login":"ada","password":password}))
        .send()
        .await
        .unwrap();
    assert!(
        response.status().is_success(),
        "{:?}",
        response.text().await.unwrap()
    );
    let cookie = response.headers()["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned();
    let session: Value = response.json().await.unwrap();
    if profile == "web" {
        let diagnostics = client
            .get(format!("{base}/admin/diagnostics"))
            .header("cookie", &cookie)
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json::<Value>()
            .await
            .unwrap();
        assert_eq!(diagnostics["broker_listener"], false);
        assert_eq!(diagnostics["migration"], pages::postgres::VERSION);
        assert_eq!(diagnostics["database_ready"], true);
        let binary = fs::read(env!("CARGO_BIN_EXE_pages")).unwrap();
        assert_eq!(
            diagnostics["executable_sha256"],
            hex::encode(digest(&binary))
        );
    }
    let project = session["project_id"].as_str().unwrap();
    let tok = format!("{base}/account/tokens");
    let body = json!({"operation_id":Uuid::new_v4(),"label":"Guide","scopes":["browse","source","submit","publish","organize"],"project_ids":[project],"ingress":"direct","expires_days":2});
    let create = || {
        client
            .post(&tok)
            .header("origin", &origin)
            .header("cookie", &cookie)
            .json(&body)
    };
    assert_eq!(create().send().await.unwrap().status(), 403);
    let csrf = session["csrf_token"].as_str().unwrap();
    let token: Value = create()
        .header("x-csrf-token", csrf)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(
        token["secret"].is_string(),
        "failed token issuance {}",
        token["error"]
    );
    let replay: Value = create()
        .header("x-csrf-token", csrf)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(replay["secret"].is_null());
    let token = token["secret"].as_str().unwrap();
    let headers = client
        .get(format!("{base}/projects"))
        .bearer_auth(token)
        .send()
        .await
        .unwrap();
    assert_eq!(headers.status(), 200);
    if !profile.is_empty() {
        let script = match profile.as_str() {
            "guide" | "guide-team" => "tests/guide/capture.mjs",
            "web" | "team" => "web/test/service.mjs",
            "reader" => "web/test/reader.mjs",
            "browser" => "web/test/browser.mjs",
            "journey" => "tests/guide/journey.mjs",
            _ => panic!("Unknown browser scenario"),
        };
        let mut command = Command::new("node");
        command
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("HOME", std::env::var_os("HOME").unwrap())
            .env("PAGES_GUIDE_ORIGIN", &origin)
            .env("PAGES_GUIDE_BROKER_ORIGIN", &broker_origin)
            .env("PAGES_FIXTURE_CONTENT", &content_origin)
            .env("PAGES_WEB_UPSTREAM", format!("http://{web}"))
            .env("PAGES_CONTENT_UPSTREAM", format!("http://{content}"))
            .env("PAGES_PROXY_KEY", &proxy_key)
            .env("PAGES_FIXTURE_LOGIN", "ada")
            .env("PAGES_FIXTURE_PROJECT", project)
            .env("PAGES_FIXTURE_PASSWORD", &password)
            .env("PAGES_URL", &origin)
            .env("PAGES_TOKEN", token)
            .env("PAGES_UI_SCENARIO", &profile)
            .env(
                "PAGES_CAPTURE",
                std::env::var_os("PAGES_CAPTURE").unwrap_or_default(),
            )
            .env("PAGES_FIXTURE_TMP", dir)
            .env("PAGES_BINARY", env!("CARGO_BIN_EXE_pages"))
            .arg(script);
        for name in [
            "PLAYWRIGHT_BROWSERS_PATH",
            "PAGES_BROWSER_ENGINES",
            "PAGES_WEBKIT_EXECUTABLE",
            "LD_LIBRARY_PATH",
        ] {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        if let Some(chapter) = std::env::var_os("PAGES_GUIDE_FILTER") {
            command.arg(chapter);
        }
        let ok = command.status().unwrap().success();
        assert!(ok, "Browser scenario failed");
    }
    assert!(
        client
            .delete(&url)
            .header("origin", &origin)
            .header("cookie", &cookie)
            .header("x-csrf-token", csrf)
            .send()
            .await
            .unwrap()
            .status()
            .is_success()
    );
    assert_eq!(
        client
            .get(&url)
            .header("cookie", &cookie)
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    if let Some(log) = capture {
        drop(host);
        check_link_logs(&pg, log, if profile == "team" { 2 } else { 1 }).await;
    }
}
