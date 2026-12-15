//! The README installation and example publication, from an empty database.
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
use uuid::Uuid;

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
    builder.send().await.unwrap().error_for_status().unwrap()
}

#[tokio::test]
async fn fresh_owner_publishes_the_readme_example() {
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
    let authenticated = |path: &str| {
        post(path)
            .header("cookie", &cookie)
            .header("x-csrf-token", session["csrf_token"].as_str().unwrap())
    };
    let token: Value = request(authenticated("account/tokens").json(&json!({
        "operation_id":Uuid::new_v4(),"label":"Quick start","ingress":"direct",
        "project_ids":[session["project_id"]],"scopes":["browse","submit","publish"]
    })))
    .await
    .json()
    .await
    .unwrap();
    let path = dir.join(".config/pages/token");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    private(&path, token["secret"].as_str().unwrap());

    // Publish in a separate shell with no bootstrap, server or database keys.
    let name = "Through Webb’s eyes";
    let result = run(pages(dir)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .env("PAGES_URL", &origin)
        .env("PAGES_TOKEN_FILE", path)
        .args(["publish", "examples/webb", "--name", name, "--json"]));
    let receipt: Value = serde_json::from_slice(&result).unwrap();
    assert_eq!(receipt["status"], "published");
    assert_eq!(receipt["published_revision"], 1);
    let page = receipt["page_id"].as_str().unwrap();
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
    assert_eq!(view["revision"], 1);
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
