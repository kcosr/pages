//! Exercise the installed CLI with a controlled loopback authorization server.
//! tests/quickstart.rs covers real Pages consent and publishing.
use super::command;
use axum::{
    Form, Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex},
    time::Duration,
};
use tempfile::tempdir;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, BufReader},
    net::TcpListener,
    task::JoinHandle,
    time::timeout,
};
use url::Url;

type Fields = HashMap<String, String>;
type Shared = Arc<Mutex<Endpoints>>;
#[derive(Default)]
struct Endpoints {
    exchanges: Vec<Fields>,
    revocations: Vec<Fields>,
    requests: Vec<String>,
    response: Option<(StatusCode, Value)>,
    fail_revoke: bool,
}

async fn exchange(
    State(state): State<Shared>,
    headers: HeaderMap,
    Form(form): Form<Fields>,
) -> (StatusCode, Json<Value>) {
    assert!(!headers.contains_key("authorization"));
    let mut log = state.lock().unwrap();
    log.exchanges.push(form.clone());
    let n = log.exchanges.len();
    if let Some((status, response)) = &log.response {
        return (*status, Json(response.clone()));
    }
    (
        StatusCode::OK,
        Json(json!({
            "token_type":"Bearer","access_token":format!("hidden-access-{n}"),
            "refresh_token":format!("hidden-refresh-{n}"),"expires_in":900,
            "resource":form["resource"],"scope":"browse submit"
        })),
    )
}

async fn revoke(
    State(state): State<Shared>,
    headers: HeaderMap,
    Form(form): Form<Fields>,
) -> StatusCode {
    assert!(!headers.contains_key("authorization"));
    let mut log = state.lock().unwrap();
    log.revocations.push(form);
    if log.fail_revoke {
        StatusCode::SERVICE_UNAVAILABLE
    } else {
        StatusCode::OK
    }
}

async fn projects(State(state): State<Shared>, headers: HeaderMap) -> Json<Value> {
    state
        .lock()
        .unwrap()
        .requests
        .push(headers["authorization"].to_str().unwrap().to_owned());
    Json(json!({"items":[],"next_cursor":null}))
}

struct Server {
    url: String,
    log: Shared,
    handle: JoinHandle<()>,
}
impl Drop for Server {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

impl Server {
    async fn start() -> Self {
        let log = Shared::default();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let handle = Self::serve(listener, log.clone());
        Self { url, log, handle }
    }

    fn serve(listener: TcpListener, log: Shared) -> JoinHandle<()> {
        let app = Router::new()
            .route("/oauth/token", post(exchange))
            .route("/oauth/revoke", post(revoke))
            .route("/api/v1/projects", get(projects))
            .with_state(log);
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        })
    }

    fn offline_origin(&mut self, home: &Path) -> tokio::net::TcpSocket {
        // Move the synthetic grant to a fresh, reserved port. Nothing can
        // listen there until the test starts the server on this same socket.
        let socket = tokio::net::TcpSocket::new_v4().unwrap();
        socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        self.handle.abort();
        let original = self.credential(home);
        self.url = format!("http://{}", socket.local_addr().unwrap());
        let path = self.credential(home);
        fs::rename(original, &path).unwrap();
        let mut grant: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        grant["resource"] = json!(format!("{}/api/v1", self.url));
        grant["expires_at"] = json!(1);
        fs::write(path, serde_json::to_vec(&grant).unwrap()).unwrap();
        socket
    }

    fn credential(&self, home: &Path) -> PathBuf {
        let key = hex::encode(pages::digest(self.url.as_bytes()));
        home.join("state/pages/oauth").join(format!("{key}.json"))
    }

    fn expire(&self, home: &Path) {
        let path = self.credential(home);
        let mut value: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        value["expires_at"] = json!(1);
        fs::write(path, serde_json::to_vec(&value).unwrap()).unwrap();
    }

    async fn run(&self, home: &Path, args: &[&str], code: i32) -> Value {
        let mut cmd = command(home);
        cmd.env("PAGES_URL", &self.url);
        super::run(home, "hidden-", cmd, args, code).await
    }

    async fn login(&self, home: &Path, args: &[&str], response: &str, exit: i32) -> Fields {
        let mut child = command(home)
            .args([
                "login",
                "--json",
                "--no-browser",
                "--url",
                &format!("{}/", self.url),
            ])
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stderr = BufReader::new(child.stderr.take().unwrap());
        let url = timeout(Duration::from_secs(10), async {
            loop {
                let mut line = String::new();
                assert!(
                    stderr.read_line(&mut line).await.unwrap() > 0,
                    "login ended without an authorization URL"
                );
                assert!(!line.contains("hidden-"));
                if line.starts_with("http://") {
                    break Url::parse(line.trim()).unwrap();
                }
            }
        })
        .await
        .unwrap();
        assert_eq!(url.origin().ascii_serialization(), self.url);
        assert_eq!(url.path(), "/oauth/authorize");
        let params: Fields = url.query_pairs().into_owned().collect();
        assert_eq!(params["response_type"], "code");
        assert_eq!(params["client_id"], "pages-cli");
        assert_eq!(params["resource"], format!("{}/api/v1", self.url));
        assert_eq!(params["code_challenge_method"], "S256");
        assert_eq!(params["code_challenge"].len(), 43);
        assert!(params["state"].len() >= 43);
        assert!(!params.contains_key("code_verifier") && !params.contains_key("client_secret"));
        let redirect = Url::parse(&params["redirect_uri"]).unwrap();
        assert_eq!(redirect.scheme(), "http");
        assert_eq!(redirect.host_str(), Some("127.0.0.1"));
        assert!(redirect.port().is_some_and(|p| p > 0));
        assert_eq!(redirect.path(), "/oauth/callback");
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        let mut callback = redirect;
        callback
            .query_pairs_mut()
            .append_pair("state", &params["state"])
            .append_pair(
                "iss",
                if response == "wrong-issuer" {
                    "https://wrong.example"
                } else {
                    &self.url
                },
            );
        if response == "deny" {
            callback
                .query_pairs_mut()
                .append_pair("error", "access_denied")
                .append_pair("error_description", "hidden-denial");
        } else {
            callback
                .query_pairs_mut()
                .append_pair("code", "hidden-code");
        }
        if response == "probe" {
            let mut duplicate = callback.clone();
            duplicate.query_pairs_mut().append_pair("code", "duplicate");
            let mut unrelated = callback.clone();
            unrelated.set_query(Some("state=x&iss=x&code=unrelated"));
            for request in [
                http.get(duplicate),
                http.get(unrelated),
                http.get(callback.clone()).header("host", "wrong.example"),
                http.head(callback.clone()),
            ] {
                assert_eq!(
                    request.send().await.unwrap().status(),
                    StatusCode::BAD_REQUEST
                );
            }
        }
        let browser = http.get(callback).send().await.unwrap();
        assert_eq!(
            browser.status().is_success(),
            !matches!(response, "deny" | "wrong-issuer")
        );
        assert_eq!(browser.headers()["cache-control"], "no-store");
        assert!(!browser.text().await.unwrap().contains("hidden-"));
        let output = timeout(Duration::from_secs(10), child.wait_with_output())
            .await
            .unwrap()
            .unwrap();
        let out = String::from_utf8(output.stdout).unwrap();
        let mut err = String::new();
        stderr.read_to_string(&mut err).await.unwrap();
        assert!(!out.contains("hidden-") && !err.contains("hidden-"));
        assert_eq!(output.status.code(), Some(exit), "{err}");
        if exit == 0 {
            let value: Value = serde_json::from_str(&out).unwrap();
            assert_eq!(
                value,
                json!({"logged_in":true,"origin":self.url,"scope":params["scope"]})
            );
        } else {
            assert!(out.is_empty());
            let value: Value = serde_json::from_str(err.lines().last().unwrap()).unwrap();
            assert!(value["error"]["code"].is_string());
        }
        params
    }
}

#[tokio::test]
async fn login_is_bound_to_origin_and_proof_then_refreshes_once_across_processes() {
    let site = Server::start().await;
    let other = Server::start().await;
    let root = tempdir().unwrap();
    let home = root.path();
    let params = site.login(home, &[], "probe", 0).await;
    assert_eq!(params["scope"], "browse submit");
    {
        let log = site.log.lock().unwrap();
        assert_eq!(log.exchanges.len(), 1);
        let form = &log.exchanges[0];
        assert_eq!(form.len(), 6);
        assert_eq!(form["grant_type"], "authorization_code");
        assert_eq!(form["client_id"], "pages-cli");
        assert_eq!(form["resource"], params["resource"]);
        assert_eq!(form["redirect_uri"], params["redirect_uri"]);
        assert_eq!(form["code"], "hidden-code");
        let verifier = &form["code_verifier"];
        assert!((43..=128).contains(&verifier.len()));
        assert_eq!(
            URL_SAFE_NO_PAD.encode(pages::digest(verifier.as_bytes())),
            params["code_challenge"]
        );
    }
    site.run(home, &["projects"], 0).await;
    assert_eq!(
        other.run(home, &["projects"], 3).await["error"]["code"],
        "unauthorized"
    );
    assert!(other.log.lock().unwrap().requests.is_empty());
    site.expire(home);
    tokio::join!(
        site.run(home, &["projects"], 0),
        site.run(home, &["projects"], 0)
    );
    {
        let log = site.log.lock().unwrap();
        assert_eq!(log.exchanges.len(), 2);
        let refresh = &log.exchanges[1];
        assert_eq!(refresh.len(), 4);
        assert_eq!(refresh["grant_type"], "refresh_token");
        assert_eq!(refresh["client_id"], "pages-cli");
        assert_eq!(refresh["resource"], params["resource"]);
        assert_eq!(refresh["refresh_token"], "hidden-refresh-1");
        assert_eq!(
            log.requests,
            [
                "Bearer hidden-access-1",
                "Bearer hidden-access-2",
                "Bearer hidden-access-2"
            ]
        );
    }
    let path = site.credential(home);
    let contents = fs::read_to_string(&path).unwrap();
    assert!(contents.contains("hidden-refresh-2") && !contents.contains("hidden-refresh-1"));
    site.log.lock().unwrap().fail_revoke = true;
    site.run(home, &["logout"], 5).await;
    assert!(path.exists());
    site.log.lock().unwrap().fail_revoke = false;
    let result = site.run(home, &["logout"], 0).await;
    assert_eq!(result, json!({"logged_in":false,"origin":site.url}));
    assert!(!path.exists());
    site.run(home, &["logout"], 0).await;
    site.run(home, &["projects"], 3).await;
    let log = site.log.lock().unwrap();
    assert_eq!(log.revocations.len(), 2);
    let revoke = &log.revocations[1];
    assert_eq!(revoke["client_id"], "pages-cli");
    assert_eq!(revoke["token"], "hidden-refresh-2");
    assert_eq!(revoke["token_type_hint"], "refresh_token");
}

#[tokio::test]
async fn a_refused_refresh_can_resume_on_the_next_command() {
    let mut site = Server::start().await;
    let root = tempdir().unwrap();
    let home = root.path();
    site.login(home, &[], "allow", 0).await;
    let socket = site.offline_origin(home);
    let error = site.run(home, &["projects"], 5).await;
    assert_eq!(error["error"]["retryable"], true);
    site.handle = Server::serve(socket.listen(16).unwrap(), site.log.clone());
    site.run(home, &["projects"], 0).await;
    let log = site.log.lock().unwrap();
    assert_eq!(log.exchanges.len(), 2);
    assert_eq!(log.exchanges[1]["refresh_token"], "hidden-refresh-1");
    assert_eq!(log.requests, ["Bearer hidden-access-2"]);
}

#[tokio::test]
async fn a_rejected_refresh_is_retried_only_by_a_later_command() {
    for (status, error, exit) in [
        (StatusCode::TOO_MANY_REQUESTS, "rate_limited", 5),
        (StatusCode::BAD_REQUEST, "invalid_scope", 2),
        (StatusCode::UNAUTHORIZED, "invalid_client", 3),
    ] {
        let site = Server::start().await;
        let root = tempdir().unwrap();
        let home = root.path();
        site.login(home, &[], "allow", 0).await;
        site.expire(home);
        site.log.lock().unwrap().response = Some((status, json!({"error":error})));
        let failure = site.run(home, &["projects"], exit).await;
        if exit == 5 {
            assert_eq!(failure["error"]["code"], "rate_limited");
            assert_eq!(failure["error"]["retryable"], true);
        }
        assert_eq!(site.log.lock().unwrap().exchanges.len(), 2);
        site.log.lock().unwrap().response = None;
        site.run(home, &["projects"], 0).await;
        let log = site.log.lock().unwrap();
        assert_eq!(log.exchanges.len(), 3);
        assert_eq!(log.exchanges[1], log.exchanges[2]);
        assert_eq!(log.requests, ["Bearer hidden-access-3"]);
    }
}

#[tokio::test]
async fn a_lost_refresh_response_does_not_permit_retry_of_the_same_token() {
    let mut site = Server::start().await;
    let root = tempdir().unwrap();
    let home = root.path();
    site.login(home, &[], "allow", 0).await;
    let listener = site.offline_origin(home).listen(16).unwrap();
    let drop_response = async {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut data = [0; 5];
        stream.read_exact(&mut data).await.unwrap();
        assert_eq!(&data, b"POST ");
    };
    let ((), failure) = timeout(Duration::from_secs(10), async {
        tokio::join!(drop_response, site.run(home, &["projects"], 5))
    })
    .await
    .unwrap();
    assert_eq!(failure["error"]["retryable"], false);
    site.handle = Server::serve(listener, site.log.clone());
    site.run(home, &["projects"], 3).await;
    let log = site.log.lock().unwrap();
    assert_eq!(log.exchanges.len(), 1);
    assert!(log.requests.is_empty());
}

#[tokio::test]
async fn denial_mismatch_scope_and_interrupted_refresh_are_fail_closed() {
    let site = Server::start().await;
    let root = tempdir().unwrap();
    let home = root.path();
    site.login(home, &[], "wrong-issuer", 2).await;
    let params = site
        .login(
            home,
            &["--scope", "browse,submit", "--scope", "publish"],
            "deny",
            3,
        )
        .await;
    assert_eq!(params["scope"], "browse submit publish");
    for invalid in ["publish", "submit,publish_shared", "browse,browse"] {
        site.run(home, &["login", "--scope", invalid, "--no-browser"], 2)
            .await;
    }
    assert!(site.log.lock().unwrap().exchanges.is_empty());
    site.log.lock().unwrap().response = Some((
        StatusCode::OK,
        json!({
            "access_token":"hidden-ignored","refresh_token":"hidden-wrong","scope":"browse submit",
            "expires_in":900,"token_type":"Bearer","resource":format!("{}/mcp",site.url)
        }),
    ));
    site.login(home, &[], "allow", 5).await;
    assert!(!site.credential(home).exists());
    site.log.lock().unwrap().response = None;
    site.login(home, &[], "allow", 0).await;
    site.expire(home);
    site.log.lock().unwrap().response = Some((
        StatusCode::SERVICE_UNAVAILABLE,
        json!({"detail":"hidden-oauth-error"}),
    ));
    site.run(home, &["projects"], 5).await;
    site.run(home, &["projects"], 3).await;
    assert_eq!(
        site.log.lock().unwrap().exchanges.len(),
        3,
        "must not reuse a possibly consumed refresh token"
    );
    site.log.lock().unwrap().response = None;
    site.login(home, &[], "allow", 0).await;
    assert_eq!(site.log.lock().unwrap().revocations.len(), 1);
    site.expire(home);
    site.log.lock().unwrap().response = Some((
        StatusCode::BAD_REQUEST,
        json!({"error":"invalid_grant","error_description":"hidden-reason"}),
    ));
    site.run(home, &["projects"], 3).await;
    assert!(!site.credential(home).exists());
    assert!(site.log.lock().unwrap().requests.is_empty());
}

#[cfg(unix)]
#[tokio::test]
async fn private_storage_and_explicit_api_tokens_do_not_mix() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let site = Server::start().await;
    let root = tempdir().unwrap();
    let home = root.path();
    site.login(home, &[], "allow", 0).await;
    let path = site.credential(home);
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(
        fs::metadata(path.parent().unwrap())
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    site.run(home, &["projects"], 2).await;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    let target = home.join("private");
    fs::rename(&path, &target).unwrap();
    symlink(&target, &path).unwrap();
    site.run(home, &["projects"], 2).await;
    for (args, exit) in [
        (&["login", "--no-browser"][..], 2),
        (&["logout"][..], 2),
        (&["projects", "--token-file", "private"][..], 2),
        (&["projects"][..], 0),
    ] {
        let mut cmd = command(home);
        cmd.env("PAGES_URL", &site.url)
            .env("PAGES_TOKEN", "hidden-static");
        super::run(home, "hidden-", cmd, args, exit).await;
    }
    fs::write(
        home.join("profile.toml"),
        format!("url={:?}\ntoken_file=\"private\"", site.url),
    )
    .unwrap();
    site.run(home, &["logout", "--profile", "profile.toml"], 2)
        .await;
    let log = site.log.lock().unwrap();
    assert_eq!(log.requests, ["Bearer hidden-static"]);
    assert!(log.revocations.is_empty());
}
