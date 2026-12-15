//! Run the actual CLI as an unprivileged process. Only scoped tokens, no DB config.
mod cli_support;
#[path = "cli_support/oauth.rs"]
mod oauth;
use base64::{Engine, engine::general_purpose::STANDARD};
use cli_support::{PROJECT, Site};
use serde_json::Value;
use std::{fs, path::Path};
use tempfile::tempdir;
use tokio::process::Command;
use uuid::Uuid;

fn command(root: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_pages"));
    cmd.current_dir(root)
        .env_clear()
        .env("HOME", root)
        .env("XDG_STATE_HOME", root.join("state"))
        .env("TOKIO_WORKER_THREADS", "2")
        .kill_on_drop(true);
    cmd
}

async fn run(root: &Path, token: &str, mut cmd: Command, args: &[&str], code: i32) -> Value {
    let result = cmd.args(args).arg("--json").output().await.unwrap();
    let out = String::from_utf8(result.stdout).unwrap();
    let err = String::from_utf8(result.stderr).unwrap();
    assert!(!out.contains(token) && !err.contains(token));
    assert_eq!(
        result.status.code(),
        Some(code),
        "{args:?} failed in {root:?}, {err}"
    );
    if code == 0 {
        serde_json::from_str(&out).unwrap()
    } else {
        assert!(out.is_empty());
        serde_json::from_str(err.lines().last().unwrap()).unwrap()
    }
}

impl Site {
    async fn cli(&self, root: &Path, args: &[&str], code: i32) -> Value {
        let mut cmd = command(root);
        cmd.env("PAGES_TOKEN", &self.direct)
            .env("PAGES_URL", &self.public);
        run(root, &self.direct, cmd, args, code).await
    }
}

#[tokio::test]
async fn a_lost_http_write_queries_the_receipt_without_repeating_the_mutation() {
    use axum::{
        Json, Router,
        http::StatusCode,
        routing::{get, post},
    };
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    let root = tempdir().unwrap();
    let project = PROJECT.to_string();
    let token = pages::secret();
    for committed in [true, false] {
        let id = Uuid::new_v4().to_string();
        let path = root.path().join(format!("state/pages/pending/{id}.json"));
        let receipt = json!({"id":Uuid::new_v4(),"parent_id":null,"project_id":PROJECT,"kind":"folder","title":"Notes","version":1});
        let log = Arc::new(Mutex::new(Vec::new()));
        let writes = log.clone();
        let reads = log.clone();
        let accepted = receipt.clone();
        let expected = id.clone();
        let app = Router::new()
            .route(
                "/api/v1/folders",
                post(move |Json(payload): Json<Value>| async move {
                    assert_eq!(payload["operation_id"], expected);
                    writes.lock().unwrap().push("POST");
                    StatusCode::SERVICE_UNAVAILABLE
                }),
            )
            .route(
                &format!("/api/v1/operations/{id}"),
                get(move || async move {
                    let mut events = reads.lock().unwrap();
                    events.push("GET");
                    if committed && events.contains(&"POST") {
                        (StatusCode::OK, Json(accepted))
                    } else {
                        (
                            StatusCode::NOT_FOUND,
                            Json(json!({"error":{"code":"not_found"}})),
                        )
                    }
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let handle = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let args = [
            "folder",
            "create",
            "--name",
            "Notes",
            "--project",
            &project,
            "--operation-id",
            &id,
        ];
        let cli = |origin: &str| {
            let mut cmd = command(root.path());
            cmd.env("PAGES_URL", origin).env("PAGES_TOKEN", &token);
            cmd
        };
        let result = run(
            root.path(),
            &token,
            cli(&url),
            &args,
            if committed { 0 } else { 6 },
        )
        .await;
        handle.abort();
        assert_eq!(*log.lock().unwrap(), ["GET", "POST", "GET"]);
        if committed {
            assert_eq!(result, receipt);
            assert!(!path.exists());
        } else {
            assert_eq!(result["error"]["code"], "uncertain_outcome");
            let journal = fs::read_to_string(path).unwrap();
            assert!(
                !journal.contains(&token) && !journal.contains(&url) && !journal.contains("Notes")
            );
            let mismatch = run(root.path(), &token, cli("http://127.0.0.1:1"), &args, 4).await;
            assert_eq!(mismatch["error"]["code"], "operation_mismatch");
        }
    }
}

#[tokio::test]
async fn user_workflow_separates_versions_from_activation_and_replay() {
    let site = Site::new().await;
    let home = tempdir().unwrap();
    let root = home.path();
    let projects = site.cli(root, &["projects"], 0).await;
    assert_eq!(projects["items"][0]["id"], PROJECT.to_string());
    let folder = site
        .cli(root, &["folder", "create", "--name", "Reports"], 0)
        .await;
    let id = folder["id"].as_str().unwrap();
    let sub = site
        .cli(
            root,
            &["folder", "create", "--name", "Annual", "--parent", id],
            0,
        )
        .await;
    assert_eq!(sub["parent_id"], id);
    let file = root.join("page.html");
    fs::write(&file, b"<h1>Findings</h1>").unwrap();
    let operation = Uuid::new_v4().to_string();
    let create = [
        "create-page",
        "page.html",
        "--name",
        "Findings",
        "--folder",
        "/Reports/Annual",
        "--operation-id",
        &operation,
    ];
    let result = site.cli(root, &create, 0).await;
    assert_eq!(result["status"], "saved");
    assert_eq!(result["version_no"], 1);
    assert_eq!(result["activation_no"], 0);
    assert_eq!(result["can_activate"], false);
    assert!(result["active_version"].is_null());
    assert!(result["viewer_url"].is_null());
    assert!(
        result["version_url"]
            .as_str()
            .unwrap()
            .contains("/versions/")
    );
    assert_eq!(site.cli(root, &create, 0).await, result);
    assert_eq!(
        site.cli(root, &["receipt", "--operation", &operation], 0)
            .await,
        result
    );
    let page = result["page_id"].as_str().unwrap();
    let before = site
        .cli(root, &["list", "--folder", "reports/annual"], 0)
        .await;
    assert!(before["items"].as_array().unwrap().is_empty());
    let activate = [
        "activate-version",
        "--page",
        page,
        "--version",
        "1",
        "--expected-activation",
        "0",
    ];
    let denied = site.cli(root, &activate, 3).await;
    assert_eq!(denied["error"]["code"], "activation_denied");
    site.allow_activation().await;
    let activation_id = Uuid::new_v4().to_string();
    let mut first = activate.to_vec();
    first.extend(["--operation-id", &activation_id]);
    let active = site.cli(root, &first, 0).await;
    assert_eq!(active["status"], "active");
    assert_eq!(active["activation_no"], 1);
    assert_eq!(active["active_version"], 1);
    assert_eq!(active["viewer_url"], format!("{}/p/{page}", site.public));
    assert_eq!(site.cli(root, &first, 0).await, active);
    assert_eq!(site.cli(root, &create, 0).await, result);
    let list = site
        .cli(root, &["list", "--folder", "reports/annual"], 0)
        .await;
    assert_eq!(list["items"][0]["id"], page);
    let item = site.cli(root, &["get", "--page", page], 0).await;
    assert_eq!(item["parent_id"], sub["id"]);
    assert_eq!(item["active_version"], 1);
    assert_eq!(item["activation_no"], 1);
    let search = site
        .cli(
            root,
            &["search", "Findings", "--folder", id, "--kind", "page"],
            0,
        )
        .await;
    assert_eq!(search["items"][0]["id"], page);
    let history = site
        .cli(root, &["list-versions", "--page", page, "--limit", "1"], 0)
        .await;
    assert_eq!(history["items"][0]["version_no"], 1);
    let data = site
        .cli(
            root,
            &[
                "files",
                "--page",
                page,
                "--version",
                "1",
                "--path",
                "index.html",
                "--offset",
                "4",
                "--limit",
                "8",
            ],
            0,
        )
        .await;
    assert_eq!(data["data_base64"], STANDARD.encode("Findings"));
    assert_eq!(data["next_offset"], 12);
    fs::write(&file, b"<h1>Updated findings</h1>").unwrap();
    let conflict = site.cli(root, &create, 4).await;
    assert_eq!(conflict["error"]["code"], "operation_mismatch");
    let mut version = [
        "create-version",
        "page.html",
        "--page",
        page,
        "--expected-active-version",
        "2",
        "--message",
        "New data",
    ];
    let stale = site.cli(root, &version, 4).await;
    assert_eq!(stale["error"]["code"], "active_version_conflict");
    version[5] = "1";
    let saved = site.cli(root, &version, 0).await;
    assert_eq!(saved["status"], "saved");
    assert_eq!(saved["version_no"], 2);
    assert_eq!(saved["can_activate"], true);
    assert_eq!(saved["base_version"], 1);
    assert_eq!(saved["active_version"], 1);
    assert_eq!(saved["activation_no"], 1);
    let status = [
        "status",
        "--submission",
        saved["submission_id"].as_str().unwrap(),
    ];
    assert_eq!(site.cli(root, &status, 0).await["status"], "saved");
    let mut second = activate;
    second[4] = "2";
    let stale = site.cli(root, &second, 4).await;
    assert_eq!(stale["error"]["code"], "activation_conflict");
    second[6] = "1";
    let active = site.cli(root, &second, 0).await;
    assert_eq!(active["activation_no"], 2);
    assert_eq!(active["active_version"], 2);
    assert_eq!(site.cli(root, &status, 0).await["status"], "active");
    let versions = site.cli(root, &["list-versions", "--page", page], 0).await;
    assert_eq!(versions["items"][0]["status"], "active");
    assert_eq!(versions["items"][0]["message"], "New data");
    assert_eq!(versions["items"][1]["status"], "previous");

    let first = site
        .cli(root, &["create-page", "page.html", "--name", "Early"], 0)
        .await;
    let next = site
        .cli(
            root,
            &[
                "create-version",
                "page.html",
                "--page",
                first["page_id"].as_str().unwrap(),
                "--expected-active-version",
                "none",
            ],
            0,
        )
        .await;
    assert_eq!(next["version_no"], 2);
    assert_eq!(next["status"], "saved");
    assert_eq!(next["activation_no"], 0);
    assert!(next["active_version"].is_null());
}

#[tokio::test]
async fn streaming_upload_can_be_replayed_but_cannot_be_repurposed() {
    let mut site = Site::new().await;
    let home = tempdir().unwrap();
    let root = home.path();
    let pkg = root.join("report");
    fs::create_dir_all(pkg.join("assets")).unwrap();
    fs::write(
        pkg.join("index.html"),
        "<script src='assets/view.js'></script>",
    )
    .unwrap();
    fs::write(
        pkg.join("assets/view.js"),
        format!("/*{}*/", "a".repeat(180_000)),
    )
    .unwrap();
    let operation = Uuid::new_v4().to_string();
    let mut args = [
        "create-page",
        "report",
        "--operation-id",
        &operation,
        "--name",
        "Map",
    ];
    let result = site.cli(root, &args, 0).await;
    assert_eq!(result["status"], "saved");
    assert!(result["active_version"].is_null());
    assert!(result["upload_id"].is_string());
    assert_eq!(site.cli(root, &args, 0).await, result);
    assert!(
        !root
            .join(format!("state/pages/pending/{operation}.json"))
            .exists()
    );
    sqlx::query(
        "UPDATE credentials SET revoked_at=now(),revocation_reason='rotation' WHERE secret_hash=$1",
    )
    .bind(pages::digest(site.direct.as_bytes()))
    .execute(&site.pg.runtime)
    .await
    .unwrap();
    site.direct =
        cli_support::credential(&site.pg.runtime, 1, &["browse", "submit", "source"]).await;
    assert_eq!(site.cli(root, &args, 0).await, result);
    let manifest = site
        .cli(
            root,
            &[
                "files",
                "--page",
                result["page_id"].as_str().unwrap(),
                "--version",
                "1",
            ],
            0,
        )
        .await;
    assert_eq!(manifest["manifest_hash"], result["manifest_hash"]);
    assert_eq!(manifest["files"][0]["size"], 180004);
    args[5] = "Different title";
    let mismatch = site.cli(root, &args, 4).await;
    assert_eq!(mismatch["error"]["code"], "operation_mismatch");
    args[5] = "Map";
    fs::write(pkg.join("index.html"), "<h1>Changed</h1>").unwrap();
    let changed = site.cli(root, &args, 4).await;
    assert_eq!(changed["error"]["code"], "operation_mismatch");

    let next_operation = Uuid::new_v4().to_string();
    let version_args = [
        "create-version",
        "report",
        "--page",
        result["page_id"].as_str().unwrap(),
        "--expected-active-version",
        "none",
        "--operation-id",
        &next_operation,
    ];
    let saved = site.cli(root, &version_args, 0).await;
    assert_eq!(saved["status"], "saved");
    assert_eq!(saved["version_no"], 2);
    assert!(saved["upload_id"].is_string());
    assert_ne!(saved["upload_id"], result["upload_id"]);
    assert_ne!(saved["manifest_hash"], result["manifest_hash"]);
    assert_eq!(
        site.cli(root, &["receipt", "--operation", &next_operation], 0)
            .await,
        saved
    );
    assert_eq!(site.cli(root, &version_args, 0).await, saved);
    site.direct = cli_support::credential(&site.pg.runtime, 1, &["submit"]).await;
    assert_eq!(site.cli(root, &version_args, 0).await, saved);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM uploads")
        .fetch_one(&site.pg.runtime)
        .await
        .unwrap();
    assert_eq!(
        count, 2,
        "each save reserves exactly one upload despite replay"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn direct_profile_protects_tokens_and_rejects_insecure_origins() {
    use std::os::unix::fs::PermissionsExt;
    let site = Site::new().await;
    let home = tempdir().unwrap();
    let root = home.path();
    let key = root.join("token");
    fs::write(&key, &site.reader).unwrap();
    fs::write(
        root.join("client.toml"),
        format!("url = {:?}\ntoken_file = \"token\"\n", site.public),
    )
    .unwrap();
    let call = |code| {
        run(
            root,
            &site.reader,
            command(root),
            &["projects", "--profile", "client.toml"],
            code,
        )
    };
    fs::set_permissions(&key, fs::Permissions::from_mode(0o644)).unwrap();
    let refused = call(2).await;
    assert_eq!(refused["error"]["code"], "invalid_request");
    fs::set_permissions(&key, fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(call(0).await["items"][0]["id"], PROJECT.to_string());
    for origin in [
        "http://example.invalid",
        "https://example.invalid/mcp",
        "https://token@example.invalid",
    ] {
        let returned = run(
            root,
            &site.reader,
            command(root),
            &["projects", "--url", origin, "--token-file", "token"],
            2,
        )
        .await;
        assert_eq!(returned["error"]["code"], "invalid_request");
    }
}

#[cfg(unix)]
#[tokio::test]
async fn local_validation_rejects_accidental_inclusions_before_any_network_write() {
    let home = tempdir().unwrap();
    let root = home.path();
    let path = root.join("pkg");
    fs::create_dir(&path).unwrap();
    fs::write(path.join("index.html"), "<h1>Report</h1>").unwrap();
    let check = || async {
        let mut cmd = command(root);
        cmd.env("PAGES_TOKEN", "token123")
            .env("PAGES_URL", "http://127.0.0.1:1");
        let err = run(
            root,
            "token123",
            cmd,
            &[
                "create-page",
                "pkg",
                "--name",
                "Rejected",
                "--project",
                &PROJECT.to_string(),
            ],
            2,
        )
        .await;
        assert!(!root.join("state").exists());
        assert_eq!(err["error"]["code"], "invalid_request");
    };
    for file in [".env", "token.json", "bad%20path.js", "a.exe"] {
        fs::write(path.join(file), "secret").unwrap();
        check().await;
        fs::remove_file(path.join(file)).unwrap();
    }
    std::os::unix::fs::symlink(path.join("index.html"), path.join("link.html")).unwrap();
    check().await;
    fs::remove_file(path.join("link.html")).unwrap();
    fs::File::create(path.join("huge.png"))
        .unwrap()
        .set_len(10 * 1024 * 1024 + 1)
        .unwrap();
    check().await;
}

#[tokio::test]
async fn text_and_title_search_visibility_tracks_current_group_membership_on_all_routes() {
    use serde_json::json;
    let mut site = Site::new().await;
    sqlx::query("UPDATE site SET index_text=true")
        .execute(&site.pg.owner)
        .await
        .unwrap();
    let home = tempdir().unwrap();
    let root = home.path();
    site.allow_activation().await;
    let term = "stellarphotometry";
    let mut target = Uuid::nil();
    for title in ["Nightwatch", "Private notes"] {
        let result = site
            .mcp(
                "create_page",
                json!({"operation_id":Uuid::new_v4(),"title":title,"project_id":PROJECT,
            "files":[{"path":"index.html","text":format!("<p>{term} {title}</p>")}]}),
            )
            .await;
        assert_eq!(result["status"], "saved");
        let active=site.mcp("activate_version",json!({"operation_id":Uuid::new_v4(),"page_id":result["page_id"],"version_no":1,"expected_activation":0})).await;
        assert_eq!(active["status"], "active");
        if title == "Nightwatch" {
            target = pages::parse(&result["page_id"]).unwrap();
        }
    }
    site.direct = cli_support::credential(&site.pg.runtime, 2, &["browse"]).await;
    site.share_with_group(&site.direct, target).await;
    for authorized in [true, false] {
        if !authorized {
            site.remove_group_membership().await;
        }
        for (q, body) in [("Nightwatch", false), (term, true), (term, false)] {
            let mut query = json!({"q":q});
            let mut args = vec!["search", q];
            if body {
                query["include_text"] = json!(true);
                args.push("--include-text");
            }
            let result = site.cli(root, &args, 0).await;
            let from_mcp = site.mcp("search_pages", query.clone()).await;
            let http = site
                .client
                .get(format!("{}/api/v1/search", site.public))
                .bearer_auth(&site.direct)
                .query(&query)
                .send()
                .await
                .unwrap()
                .error_for_status()
                .unwrap()
                .json::<Value>()
                .await
                .unwrap();
            assert_eq!(result, from_mcp);
            assert_eq!(result, http);
            let visible = authorized && (body || q == "Nightwatch");
            assert_eq!(
                result["items"].as_array().unwrap().len(),
                usize::from(visible)
            );
            assert!(!result.to_string().contains("Private notes"));
            if visible {
                assert_eq!(result["items"][0]["id"], target.to_string());
                if body {
                    assert!(
                        result["items"][0]["excerpt"]
                            .as_str()
                            .unwrap()
                            .contains(term)
                    );
                }
            } else {
                assert!(!result.to_string().contains(term));
            }
        }
    }
}
