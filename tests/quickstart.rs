//! The README installation and example activation, from an empty database.
//! Run under `cargo test --locked --release --test quickstart` to exercise
//! the optimized executable and its embedded web assets.
#[path = "support/postgres.rs"]
mod fixture;

use reqwest::{Client, RequestBuilder, Url};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    net::TcpListener,
    os::unix::fs::OpenOptionsExt,
    path::Path,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
use tokio::io::{AsyncBufReadExt, BufReader};

fn private(path: &Path, text: &str) {
    let mut file = fs::File::options()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(path)
        .unwrap();
    writeln!(file, "{text}").unwrap();
}

fn pages(home: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_pages"));
    cmd.env_clear().current_dir(home).env("HOME", home);
    cmd
}

fn run(command: &mut Command) -> Vec<u8> {
    let result = command.output().unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    result.stdout
}

struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

async fn request(builder: RequestBuilder) -> reqwest::Response {
    builder
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(reqwest::Error::without_url)
        .unwrap()
}

// Drive the browser side of the CLI's authorization code exchange. Keep all
// redirects local, forwarding cookies only to the original management host.
async fn authorize(cli: Command, client: &Client, origin: &str, cookie: &str, session: &Value) {
    let mut login = tokio::process::Command::from(cli)
        .args(["login", "--scope", "browse,submit,activate", "--no-browser"])
        .stderr(Stdio::piped())
        .stdout(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut stderr = BufReader::new(login.stderr.take().unwrap()).lines();
    let authorize = loop {
        let line = stderr
            .next_line()
            .await
            .unwrap()
            .expect("CLI authorization URL");
        if line.starts_with(&format!("{origin}/oauth/authorize?")) {
            break line;
        }
    };
    let start = request(client.get(authorize).header("cookie", cookie)).await;
    assert_eq!(start.status(), 303);
    let location = start.headers()["location"].to_str().unwrap();
    let id = location.strip_prefix("/authorize/").unwrap();
    let id = uuid::Uuid::parse_str(id).unwrap();
    let binding = start.headers()["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    let cookies = format!("{cookie}; {binding}");
    let consent = format!("{origin}/api/v1/oauth/requests/{id}");
    let details: Value = request(client.get(&consent).header("cookie", &cookies))
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(details["client_id"], "pages-cli");
    assert_eq!(details["resource"], format!("{origin}/api/v1"));
    let mut scopes: Vec<String> = serde_json::from_value(details["scopes"].clone()).unwrap();
    scopes.sort();
    assert_eq!(scopes, ["activate", "browse", "submit"]);
    let result: Value = request(
        client
            .post(&consent)
            .header("cookie", &cookies)
            .header("origin", origin)
            .header("x-csrf-token", session["csrf_token"].as_str().unwrap())
            .json(&json!({"approve":true,"project_ids":[session["project_id"]]})),
    )
    .await
    .json()
    .await
    .unwrap();
    let callback = Url::parse(result["redirect_uri"].as_str().unwrap()).unwrap();
    assert_eq!(callback.scheme(), "http");
    assert_eq!(callback.host_str(), Some("127.0.0.1"));
    assert_eq!(callback.path(), "/oauth/callback");
    assert!(callback.port().is_some());
    request(client.get(callback)).await;
    assert!(
        login.wait().await.unwrap().success(),
        "Pages CLI login failed"
    );
}

#[tokio::test]
async fn fresh_owner_saves_and_activates_the_readme_example() {
    let db = fixture::Postgres::empty().await;
    let home = tempfile::tempdir().unwrap();
    let dir = home.path();
    let listeners: [TcpListener; 3] =
        std::array::from_fn(|_| TcpListener::bind("127.0.0.1:0").unwrap());
    let [web, content, health] = listeners.each_ref().map(|l| l.local_addr().unwrap().port());
    let origin = format!("http://localhost:{web}");
    let config = include_str!("../docs/operators/local.toml")
        .replace(":3000", &format!(":{web}"))
        .replace(":3001", &format!(":{content}"))
        .replace(":3002", &format!(":{health}"));
    fs::write(dir.join("pages.toml"), config).unwrap();
    private(&dir.join("owner-url"), &db.owner_url);
    private(&dir.join("runtime-url"), &db.runtime_url);
    let owner = || {
        let mut cmd = pages(dir);
        cmd.env("PAGES_OWNER_DATABASE_URL_FILE", "owner-url");
        cmd
    };
    run(owner().args(["db", "migrate"]));
    // Use the installation guide's noninteractive password input. Let the
    // executable choose both defaults for the initial local administrator.
    let password = pages::secret();
    private(&dir.join("password"), &password);
    run(owner().args(["admin", "bootstrap", "--password-file", "password"]));
    fs::remove_file(dir.join("password")).unwrap();

    let cursor = hex::encode(rand::random::<[u8; 32]>());
    let runtime = || {
        let mut cmd = pages(dir);
        cmd.env("DATABASE_URL_FILE", "runtime-url")
            .env("PAGES_CURSOR_KEY", &cursor);
        cmd
    };
    run(runtime().args(["config", "check"]));
    run(runtime().args(["db", "verify"]));
    assert!(
        !runtime()
            .env("DATABASE_URL_FILE", "owner-url")
            .args(["db", "verify"])
            .output()
            .unwrap()
            .status
            .success()
    );

    drop(listeners);
    let mut server = Server(
        runtime()
            .arg("serve")
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let client = Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .build()
        .unwrap();
    let start = Instant::now();
    while !client
        .get(format!("http://127.0.0.1:{health}/ready"))
        .send()
        .await
        .is_ok_and(|r| r.status().is_success())
    {
        assert!(
            server.0.try_wait().unwrap().is_none(),
            "server exited at startup"
        );
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "server did not become ready"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let post = |path: &str| {
        client
            .post(format!("{origin}/api/v1/{path}"))
            .header("origin", &origin)
    };
    let login = request(post("session").json(&json!({"login":"owner","password":password}))).await;
    let cookie = login.headers()["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned();
    let session: Value = login.json().await.unwrap();
    assert_eq!(session["display_name"], "Owner");
    assert_eq!(session["multi_user"], false);
    assert_eq!(session["allow_api_tokens"], false);
    let authenticated = |path: &str| {
        post(path)
            .header("cookie", &cookie)
            .header("x-csrf-token", session["csrf_token"].as_str().unwrap())
    };
    // CLI commands use only a URL and a private, disposable home.
    let cli = || {
        let mut cmd = pages(dir);
        cmd.current_dir(env!("CARGO_MANIFEST_DIR"))
            .env("PAGES_URL", &origin);
        cmd
    };
    tokio::time::timeout(
        Duration::from_secs(20),
        authorize(cli(), &client, &origin, &cookie, &session),
    )
    .await
    .expect("CLI authorization timeout");
    let account = |section: &str| {
        client
            .get(format!("{origin}/api/v1/account/{section}"))
            .header("cookie", &cookie)
    };
    let manual: Value = request(account("tokens")).await.json().await.unwrap();
    assert_eq!(manual["items"], json!([]));
    let apps: Value = request(account("connections")).await.json().await.unwrap();
    let connections = apps["items"].as_array().unwrap();
    assert_eq!(connections.len(), 1);
    assert_eq!(connections[0]["client_id"], "pages-cli");
    assert_eq!(connections[0]["resource"], format!("{origin}/api/v1"));
    assert_eq!(
        connections[0]["project_ids"],
        json!([session["project_id"]])
    );
    // The team-wide switch is unavailable until an operator enables multiple users.
    assert_eq!(
        client
            .get(format!("{origin}/api/v1/admin/activation-policy"))
            .header("cookie", &cookie)
            .send()
            .await
            .unwrap()
            .status(),
        404
    );
    // The personal project owner opts in to agent activation.
    let policy_url = format!(
        "{origin}/api/v1/projects/{}/activation-policy",
        session["project_id"].as_str().unwrap()
    );
    let policy: Value = request(client.get(&policy_url).header("cookie", &cookie))
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(policy["effective"], "human");
    let allowed: Value=request(client.put(&policy_url)
        .header("origin", &origin)
        .header("cookie",&cookie)
        .header("x-csrf-token",session["csrf_token"].as_str().unwrap())
        .json(&json!({"operation_id":uuid::Uuid::new_v4(),"access_version":policy["access_version"],"policy":"allow"})))
        .await.json().await.unwrap();
    assert_eq!(allowed["effective"], "allow");
    let name = "Through Webb’s eyes";
    let result = run(cli().args(["create-page", "examples/webb", "--name", name, "--json"]));
    let saved: Value = serde_json::from_slice(&result).unwrap();
    assert_eq!(saved["status"], "saved");
    assert_eq!(saved["version_no"], 1);
    assert_eq!(saved["can_activate"], true);
    assert_eq!(saved["activation_no"], 0);
    assert!(saved["active_version"].is_null());
    let page = saved["page_id"].as_str().unwrap();
    let result = run(cli().args([
        "activate-version",
        "--page",
        page,
        "--version",
        "1",
        "--expected-activation",
        "0",
        "--json",
    ]));
    let receipt: Value = serde_json::from_slice(&result).unwrap();
    assert_eq!(receipt["status"], "active");
    assert_eq!(receipt["active_version"], 1);
    assert_eq!(receipt["activation_no"], 1);
    let viewer = receipt["viewer_url"].as_str().unwrap();
    assert_eq!(viewer, format!("{origin}/p/{page}"));
    let shell = request(client.get(viewer).header("cookie", &cookie))
        .await
        .text()
        .await
        .unwrap();
    let bundle = shell
        .split_once("src=\"/assets/")
        .unwrap()
        .1
        .split('"')
        .next()
        .unwrap();
    let script = request(client.get(format!("{origin}/assets/{bundle}"))).await;
    assert!(
        script.headers()["content-type"]
            .to_str()
            .unwrap()
            .contains("javascript")
    );
    assert!(!script.bytes().await.unwrap().is_empty());

    let view: Value = request(authenticated("views").json(&json!({"page_id":page})))
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(view["title"], name);
    assert_eq!(view["version_no"], 1);
    let index = Url::parse(view["url"].as_str().unwrap()).unwrap();
    assert_eq!(
        index.origin().ascii_serialization(),
        format!("http://127.0.0.1:{content}")
    );
    assert!(index.path().ends_with("/index.html"));
    // Resolve relative files exactly as the iframe does. Its origin receives
    // no management session, agent token or CSRF header.
    for item in fs::read_dir("examples/webb").unwrap() {
        let path = item.unwrap().path();
        let asset = index
            .join(path.file_name().unwrap().to_str().unwrap())
            .unwrap();
        let response = request(client.get(asset)).await;
        let body = response.bytes().await.unwrap();
        assert!(
            body == fs::read(&path).unwrap(),
            "asset mismatch for {}",
            path.display()
        );
    }
}
