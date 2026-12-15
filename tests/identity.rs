//! Local identity from the operator and the public HTTP boundary.
#[path = "support/api_tokens.rs"]
mod api_tokens;
mod cli_support;
use cli_support::{PROJECT, Site, postgres::Postgres};
use pages::{App, Config, secret};
use reqwest::{Client, RequestBuilder};
use serde_json::{Value, json};
use std::{os::unix::fs::PermissionsExt, process::Command, time::Duration};
use tokio::net::TcpListener;
use uuid::Uuid;

async fn status(req: RequestBuilder, expected: u16) {
    let res = req.send().await.unwrap();
    assert_eq!(
        res.status(),
        expected,
        "unexpected response to {}",
        res.url().path()
    );
}

async fn saturate_login(pg: &Postgres, login: &str) {
    for _ in 0..10 {
        pages::auth::throttle(&pg.runtime, "login", login, 10, 300)
            .await
            .unwrap();
    }
}

async fn login_attempts(pg: &Postgres, login: &str) -> Option<i32> {
    sqlx::query_scalar("SELECT attempts FROM rate_windows WHERE bucket=$1")
        .bind(pages::digest(format!("pages/login/{login}").as_bytes()))
        .fetch_optional(&pg.runtime)
        .await
        .unwrap()
}

#[tokio::test]
async fn diagnostics_are_session_admin_only_and_redacted() {
    let s = Site::new().await;
    let url = format!("{}/api/v1/admin/diagnostics", s.public);
    let get = || s.client.get(&url);
    let admin = || get().header("cookie", "__Host-pages=browser");
    status(get(), 401).await;
    status(get().bearer_auth(&s.direct), 403).await;
    status(admin().query(&[("detail", "secret")]), 400).await;
    let details: Value = admin()
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    let sha = details["executable_sha256"].as_str().unwrap();
    assert_eq!(hex::decode(sha).unwrap().len(), 32);
    assert_eq!(
        details,
        json!({
            "version":env!("CARGO_PKG_VERSION"), "executable_sha256":sha,
            "migration":pages::postgres::VERSION, "required_migration":pages::postgres::VERSION,
            "database_ready":true,"microsoft":"off","graph_failures":0
        })
    );
    sqlx::query("UPDATE users SET administrator=false WHERE id=$1")
        .bind(Uuid::from_u128(1))
        .execute(&s.pg.owner)
        .await
        .unwrap();
    status(admin(), 403).await;
}

#[tokio::test]
async fn listener_and_credential_boundaries() {
    let s = Site::new().await;
    let root = format!("{}/api/v1", s.public);
    let projects = || s.client.get(format!("{root}/projects"));
    let session = || projects().header("cookie", "__Host-pages=browser");
    status(projects(), 401).await;
    status(session().header("host", "wrong.invalid"), 400).await;
    status(session().header("x-pages-proxy-key", secret()), 403).await;
    status(session().header("x-pages-user", "ada"), 403).await;
    status(session().header("x-pages-client-ip", "127.0.0.1"), 403).await;
    status(session().bearer_auth(&s.direct), 401).await;
    status(projects().bearer_auth(secret()), 401).await;
    status(projects().bearer_auth(&s.direct), 200).await;
    let forbidden_project = Uuid::from_u128(7);
    let items = || {
        s.client
            .get(format!("{root}/items?project_id={forbidden_project}"))
    };
    status(items().header("cookie", "__Host-pages=browser"), 200).await;
    status(items().bearer_auth(&s.direct), 404).await;
    status(
        s.client
            .post(format!("{root}/folders"))
            .bearer_auth(&s.reader)
            .json(&json!({"operation_id":Uuid::new_v4(),"project_id":PROJECT,"title":"Forbidden"})),
        403,
    )
    .await;
    status(
        s.client
            .post(format!("{root}/folders"))
            .bearer_auth(&s.direct)
            .header("content-type", "application/json")
            .body(r#"{"title":"first","title":"last"}"#),
        400,
    )
    .await;
    let revoke = || {
        s.client
            .post(format!(
                "{root}/account/tokens/{}/revoke",
                Uuid::from_u128(5)
            ))
            .header("cookie", "__Host-pages=browser")
            .header("origin", &s.public)
            .json(&json!({"operation_id":Uuid::new_v4(),"security":true}))
    };
    status(revoke().header("x-csrf-token", "wrong"), 403).await;
    status(revoke().header("x-csrf-token", "csrf"), 200).await;
    status(projects().bearer_auth("secret"), 401).await;
    sqlx::query(
        "UPDATE credentials SET authenticated_at=now()-interval '6 minutes' WHERE kind='session'",
    )
    .execute(&s.pg.owner)
    .await
    .unwrap();
    let settings = s
        .client
        .get(format!("{root}/admin/settings"))
        .header("cookie", "__Host-pages=browser")
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    status(s.client.put(format!("{root}/admin/settings")).header("cookie","__Host-pages=browser").header("origin",&s.public).header("x-csrf-token","csrf")
        .json(&json!({"operation_id":Uuid::new_v4(),"access_version":settings["access_version"],"allow_api_tokens":false,"public_links":false,"index_text":false,"allow_empty_trash":true})),403).await;
    status(session(), 200).await;
    sqlx::query(
        "UPDATE credentials SET last_used_at=now()-interval '31 minutes' WHERE kind='session'",
    )
    .execute(&s.pg.owner)
    .await
    .unwrap();
    status(session(), 401).await;
    sqlx::query("UPDATE credentials SET issued_at=now()-interval '9 hours',expires_at=now()-interval '1 hour',last_used_at=now() WHERE kind='session'")
        .execute(&s.pg.owner).await.unwrap();
    status(session(), 401).await;
}

#[tokio::test]
async fn disable_fences_a_write_already_authenticated() {
    let s = Site::new().await;
    // The bearer has been used, so the next request bypasses last-use updates.
    let projects = || {
        s.client
            .get(format!("{}/api/v1/projects", s.public))
            .bearer_auth(&s.direct)
    };
    status(projects(), 200).await;
    let mut tx = s.pg.owner.begin().await.unwrap();
    let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    sqlx::query("UPDATE users SET security_version=security_version+1 WHERE id=$1")
        .bind(Uuid::from_u128(1))
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("UPDATE principals SET disabled_at=now() WHERE id=$1")
        .bind(Uuid::from_u128(1))
        .execute(&mut *tx)
        .await
        .unwrap();
    let pending = s
        .client
        .post(format!("{}/api/v1/folders", s.public))
        .bearer_auth(&s.direct)
        .json(
            &json!({"project_id":PROJECT,"operation_id":Uuid::new_v4(),"title":"Must not exist"}),
        );
    let task = tokio::spawn(status(pending, 401));
    tokio::time::timeout(Duration::from_secs(4), async {
        loop {
            if sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS (SELECT FROM pg_stat_activity WHERE $1=ANY(pg_blocking_pids(pid)))",
            )
            .bind(pid)
            .fetch_one(&s.pg.owner)
            .await
            .unwrap()
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the writer must wait on the disable transaction");
    tx.commit().await.unwrap();
    task.await.unwrap();
    status(projects(), 401).await;
    assert!(
        !sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT FROM items WHERE title='Must not exist')"
        )
        .fetch_one(&s.pg.owner)
        .await
        .unwrap()
    );
}

struct Session {
    cookie: String,
    csrf: String,
    data: Value,
}
impl Session {
    fn write(&self, r: RequestBuilder, origin: &str, mut body: Value) -> RequestBuilder {
        body["operation_id"] = json!(Uuid::new_v4());
        r.header("cookie", &self.cookie)
            .header("origin", origin)
            .header("x-csrf-token", &self.csrf)
            .json(&body)
    }
}
async fn json_ok(r: RequestBuilder) -> Value {
    let res = r.send().await.unwrap();
    let code = res.status();
    let v: Value = res.json().await.unwrap();
    assert!(code.is_success(), "{code} {}", v["error"]);
    v
}

#[tokio::test]
async fn recover_credentials_enable_teams_and_keep_personal_content_private() {
    let pg = Postgres::new().await;
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("operator-pass");
    let reset = |args: &[&str], password: &str| {
        std::fs::write(&path, password).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_pages"));
        cmd.env_clear()
            .current_dir(root.path())
            .env("PAGES_OWNER_DATABASE_URL", &pg.owner_url)
            .arg("admin")
            .args(args);
        if args[0] != "enable-multi-user" {
            cmd.arg("--password-file").arg(&path);
        }
        let out = cmd.output().unwrap();
        assert!(!String::from_utf8_lossy(&out.stdout).contains(password));
        assert!(!String::from_utf8_lossy(&out.stderr).contains(password));
        out.status.success()
    };
    let initial = secret();
    let changed = secret();
    let recovered = secret();
    assert!(reset(&["bootstrap"], &initial));
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://localhost:{}", l.local_addr().unwrap().port());
    let api = format!("{origin}/api/v1");
    let mut cfg = Config::test();
    cfg.management_origin = origin.clone();
    let app = App::test_config(pg.runtime.clone(), cfg);
    let server = tokio::spawn(async move {
        axum::serve(l, pages::server::management(app))
            .await
            .unwrap()
    });
    let client = Client::builder().no_proxy().build().unwrap();
    let get = |path: &str| client.get(format!("{api}{path}"));
    let post = |path: &str| client.post(format!("{api}{path}"));
    let login = |name: &str, password: &str| {
        post("/session")
            .header("origin", &origin)
            .json(&json!({"login":name,"password":password}))
    };
    let sign_in = |req: RequestBuilder| async move {
        let res = req.send().await.unwrap().error_for_status().unwrap();
        let cookie = res.headers()["set-cookie"]
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_owned();
        let data: Value = res.json().await.unwrap();
        Session {
            cookie,
            csrf: data["csrf_token"].as_str().unwrap().to_owned(),
            data,
        }
    };
    let current = |s: &Session| get("/session").header("cookie", &s.cookie);
    let owner = sign_in(login("owner", &initial)).await;
    assert_eq!(owner.data["multi_user"], false);
    assert_eq!(owner.data["allow_api_tokens"], false);
    let project = &owner.data["project_id"];
    let issue = |s: &Session| {
        s.write(
            post("/account/tokens"),
            &origin,
            json!({"label":"Scope test","scopes":["browse"],"project_ids":[project]}),
        )
    };
    let policy =
        |enabled| api_tokens::set(&client, &api, &origin, &owner.cookie, &owner.csrf, enabled);
    status(issue(&owner), 403).await;
    assert_eq!(policy(true).await["active_api_tokens"], 0);
    for scopes in [
        json!([]),
        json!(["browse", "browse"]),
        json!(["administrator"]),
        json!(["publish"]),
        json!(["submit", "publish_shared"]),
    ] {
        status(
            owner.write(
                post("/account/tokens"),
                &origin,
                json!({"label":"Invalid permissions","project_ids":[project],"scopes":scopes}),
            ),
            400,
        )
        .await;
    }
    let token = json_ok(issue(&owner)).await;
    let agent = || get("/projects").bearer_auth(token["secret"].as_str().unwrap());
    let ping = || {
        client
            .post(format!("{origin}/mcp"))
            .bearer_auth(token["secret"].as_str().unwrap())
            .header("accept", "application/json, text/event-stream")
            .header("mcp-protocol-version", "2025-11-25")
            .json(&json!({"jsonrpc":"2.0","id":1,"method":"ping"}))
    };
    status(agent(), 200).await;
    status(ping(), 200).await;
    assert_eq!(policy(false).await["active_api_tokens"], 1);
    assert_eq!(json_ok(current(&owner)).await["allow_api_tokens"], false);
    status(issue(&owner), 403).await;
    status(agent(), 401).await;
    status(ping(), 401).await;
    let tokens = json_ok(get("/account/tokens").header("cookie", &owner.cookie)).await;
    let rows = tokens["items"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["id"], token["id"]);
    assert!(rows[0]["revoked_at"].is_null());
    let fields: std::collections::BTreeSet<_> = rows[0]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        fields,
        std::collections::BTreeSet::from([
            "id",
            "label",
            "scopes",
            "issued_at",
            "last_used_at",
            "expires_at",
            "revoked_at",
            "project_ids"
        ])
    );
    assert_eq!(policy(true).await["active_api_tokens"], 1);
    assert_eq!(json_ok(current(&owner)).await["allow_api_tokens"], true);
    status(agent(), 200).await;
    status(ping(), 200).await;
    for p in [
        "/admin/users",
        "/admin/groups",
        "/admin/directory",
        "/admin/recoveries",
    ] {
        status(get(p).header("cookie", &owner.cookie), 404).await;
    }
    for p in ["/admin/users", "/admin/groups", "/projects"] {
        status(owner.write(post(p), &origin, json!({})), 404).await;
    }
    status(
        owner.write(
            client.put(format!("{api}/items/{}/grants", Uuid::new_v4())),
            &origin,
            json!({}),
        ),
        404,
    )
    .await;
    let change = |previous: &str| {
        owner.write(
            post("/account/password"),
            &origin,
            json!({"current_password":previous,"password":changed}),
        )
    };
    status(change("wrong current password"), 403).await;
    status(current(&owner), 200).await;
    status(change(&initial), 200).await;
    status(current(&owner), 401).await;
    status(agent(), 401).await;
    status(login("owner", &initial), 401).await;
    let second = sign_in(login("owner", &changed)).await;
    saturate_login(&pg, "owner").await;
    assert!(!reset(
        &["reset-admin-password", "--login", "owner"],
        &initial
    ));
    assert_eq!(login_attempts(&pg, "owner").await, Some(10));
    assert!(reset(&["reset-owner-password"], &recovered));
    assert_eq!(login_attempts(&pg, "owner").await, None);
    status(current(&second), 401).await;
    status(login("owner", &changed), 401).await;
    let owner = sign_in(login("owner", &recovered)).await;
    let page=json_ok(owner.write(post("/pages"),&origin,json!({"project_id":project,"title":"Night journal","files":[{"path":"index.html","text":"<h1>Personal</h1>"}]}))).await;
    let submission = page["submission_id"].as_str().unwrap();
    let review =
        json_ok(get(&format!("/submissions/{submission}/review")).header("cookie", &owner.cookie))
            .await;
    json_ok(owner.write(
        post(&format!("/submissions/{submission}/publish")),
        &origin,
        json!({"preconditions":review["preconditions"]}),
    ))
    .await;
    let page_path = format!("/pages/{}", page["page_id"].as_str().unwrap());
    let read = |s: &Session| get(&page_path).header("cookie", &s.cookie);
    status(read(&owner), 200).await;
    let token = json_ok(issue(&owner)).await;
    let agent_page = || get(&page_path).bearer_auth(token["secret"].as_str().unwrap());
    status(agent_page(), 200).await;
    assert!(!reset(&["enable-multi-user"], &initial));
    assert!(reset(&["enable-multi-user", "--confirm"], &initial));
    assert_eq!(json_ok(current(&owner)).await["multi_user"], true);
    status(read(&owner), 200).await;
    status(agent_page(), 200).await;
    let team_password = secret();
    json_ok(owner.write(post("/admin/users"),&origin,json!({"local_login":"sam","display_name":"Sam","password":team_password,"administrator":true}))).await;
    let sam = sign_in(login("sam", &team_password)).await;
    assert_eq!(sam.data["administrator"], true);
    status(read(&sam), 404).await;
    status(
        get(&format!("/items?project_id={}", project.as_str().unwrap()))
            .header("cookie", &sam.cookie),
        404,
    )
    .await;
    assert!(!reset(&["reset-owner-password"], &initial));
    saturate_login(&pg, "owner").await;
    saturate_login(&pg, "sam").await;
    assert!(reset(
        &["reset-admin-password", "--login", "owner"],
        &initial
    ));
    assert_eq!(login_attempts(&pg, "owner").await, None);
    assert_eq!(login_attempts(&pg, "sam").await, Some(10));
    status(current(&owner), 401).await;
    status(agent_page(), 401).await;
    status(current(&sam), 200).await;
    status(login("owner", &initial), 200).await;
    server.abort();
}

#[tokio::test]
async fn throttle_scopes_failures_to_a_login_across_instances() {
    let site = Site::new().await;
    saturate_login(&site.pg, "ada").await;
    let attempt = |login: &str| {
        site.client
            .post(format!("{}/api/v1/session", site.public))
            .header("origin", &site.public)
            .json(&json!({"login":login,"password":"wrong"}))
    };
    status(attempt(" ADA "), 429).await;
    status(attempt("different"), 401).await;
    sqlx::query("UPDATE rate_windows SET opens_at=now()-interval '1 second'")
        .execute(&site.pg.owner)
        .await
        .unwrap();
    status(attempt("ada"), 401).await;
}

#[tokio::test]
async fn throttled_login_accepts_correct_password_and_keeps_ordinary_logins_independent() {
    let site = Site::new().await;
    let password = secret();
    let hash = pages::auth::hash_password(&password).await.unwrap();
    sqlx::query("UPDATE users SET password_hash=$1 WHERE local_login IN ('ada','sam')")
        .bind(hash)
        .execute(&site.pg.runtime)
        .await
        .unwrap();
    let attempt = |login: &str, guess: &str| {
        site.client
            .post(format!("{}/api/v1/session", site.public))
            .header("origin", &site.public)
            .json(&json!({"login":login,"password":guess}))
    };
    saturate_login(&site.pg, "ada").await;
    let start = std::time::Instant::now();
    let (delayed, ordinary) = tokio::join!(
        async {
            status(attempt("ADA", "wrong"), 429).await;
            start.elapsed()
        },
        async {
            status(attempt("sam", &password), 200).await;
            start.elapsed()
        },
    );
    assert!(delayed >= Duration::from_secs(1));
    eprintln!("Over-limit password check {delayed:?}, concurrent ordinary check {ordinary:?}");
    assert_eq!(login_attempts(&site.pg, "ada").await, Some(10));
    let success = attempt(" ADA ", &password).send().await.unwrap();
    assert_eq!(success.status(), 200);
    assert!(success.headers().contains_key("set-cookie"));
    assert_eq!(success.json::<Value>().await.unwrap()["local_login"], "ada");
    assert_eq!(login_attempts(&site.pg, "ada").await, None);
}
