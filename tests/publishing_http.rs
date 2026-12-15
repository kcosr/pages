//! Real HTTP requests to a restartable binary and a disposable PostgreSQL cluster.
#[path = "support/postgres.rs"]
mod fixture;

use pages::{auth, secret};
use reqwest::{
    Client, RequestBuilder,
    header::{AUTHORIZATION, COOKIE, HeaderMap, ORIGIN},
};
use serde_json::{Value, json};
use std::{net::TcpListener, time::Duration};
use tokio::process::{Child, Command};
use uuid::Uuid;

struct Server {
    origin: String,
    ready: String,
    key: String,
    root: tempfile::TempDir,
    pg: fixture::Postgres,
}

impl Server {
    async fn new(password: &str) -> Self {
        let pg = fixture::Postgres::new().await;
        let mut db = pg.runtime.begin().await.unwrap();
        let hash = auth::hash_password(password).await.unwrap();
        auth::create_user(&mut db, "ada", "Ada", &hash, true)
            .await
            .unwrap();
        db.commit().await.unwrap();
        let root = tempfile::tempdir().unwrap();
        let sockets: [TcpListener; 3] =
            std::array::from_fn(|_| TcpListener::bind("127.0.0.1:0").unwrap());
        let [web, content, health] = sockets.each_ref().map(|l| l.local_addr().unwrap());
        let origin = format!("http://localhost:{}", web.port());
        std::fs::write(root.path().join("pages.toml"),
            format!("management_origin='{origin}'\ncontent_origin='http://{content}'\nmanagement_bind='{web}'\ncontent_bind='{content}'\nhealth_bind='{health}'\n")).unwrap();
        Self {
            origin,
            ready: format!("http://{health}/ready"),
            key: secret(),
            root,
            pg,
        }
    }

    async fn serve(&self) -> Child {
        let mut process = Command::new(env!("CARGO_BIN_EXE_pages"));
        process
            .env_clear()
            .current_dir(self.root.path())
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("HOME", self.root.path())
            .env("PAGES_CURSOR_KEY", &self.key)
            .env("DATABASE_URL", &self.pg.runtime_url)
            .arg("serve")
            .kill_on_drop(true)
            .stdout(std::process::Stdio::null());
        let mut host = process.spawn().unwrap();
        let client = Client::builder().no_proxy().build().unwrap();
        for _ in 0..200 {
            assert!(host.try_wait().unwrap().is_none(), "host stopped");
            if client
                .get(&self.ready)
                .send()
                .await
                .is_ok_and(|r| r.status().is_success())
            {
                return host;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("host startup timeout")
    }

    fn as_user(&self, mut headers: HeaderMap) -> Api {
        headers.insert(ORIGIN, self.origin.parse().unwrap());
        Api {
            http: Client::builder()
                .default_headers(headers)
                .no_proxy()
                .pool_max_idle_per_host(0)
                .build()
                .unwrap(),
            root: format!("{}/api/v1", self.origin),
        }
    }

    async fn session(&self, password: &str) -> (Api, Value) {
        let anonymous = self.as_user(HeaderMap::new());
        let r = anonymous
            .post("/session", &json!({"login":"ada","password":password}))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);
        let cookie = r.headers()["set-cookie"]
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_string();
        let session: Value = r.json().await.unwrap();
        let mut headers = HeaderMap::new();
        headers.insert(COOKIE, cookie.parse().unwrap());
        headers.insert(
            "x-csrf-token",
            session["csrf_token"].as_str().unwrap().parse().unwrap(),
        );
        (self.as_user(headers), session)
    }

    async fn token(&self, owner: &Api, project: &Value) -> Api {
        let result = ok(owner.post(
            "/account/tokens",
            &json!({
                   "operation_id":Uuid::new_v4(),"label":"Publishing suite",
                   "project_ids":[project],"scopes":["browse","source","submit","activate"]
            }),
        ))
        .await;
        let mut headers = HeaderMap::new();
        let secret = result["secret"].as_str().unwrap();
        headers.insert(AUTHORIZATION, format!("Bearer {secret}").parse().unwrap());
        self.as_user(headers)
    }
}

struct Api {
    http: Client,
    root: String,
}

impl Api {
    fn get(&self, path: &str) -> RequestBuilder {
        self.http.get(format!("{}{path}", self.root))
    }
    fn post(&self, path: &str, input: &Value) -> RequestBuilder {
        self.http.post(format!("{}{path}", self.root)).json(input)
    }
    async fn count(&self, word: &str) -> usize {
        let json = ok(self.get(&format!("/search?q={word}&include_text=true"))).await;
        json["items"].as_array().unwrap().len()
    }
}

async fn ok(request: RequestBuilder) -> Value {
    let response = request.send().await.unwrap();
    let status = response.status();
    let v: Value = response.json().await.unwrap();
    assert!(
        status.is_success(),
        "HTTP {status} with code {}",
        v["error"]["code"]
    );
    v
}

async fn refused(request: RequestBuilder, expected: u16) {
    let response = request.send().await.unwrap();
    assert_eq!(response.status(), expected);
    let error: Value = response.json().await.unwrap();
    assert!(error["error"]["code"].is_string());
    assert!(!error.to_string().contains("unpublished"));
}

fn field(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap().to_string()
}

fn files(word: &str) -> Value {
    let mut set = json!([
       {"path":"index.html","text":format!("<h1>{word}</h1><script src='logic.js'></script>")},
       {"path":"logic.js","text":"document.body.dataset.loaded = 'yes';"},
       {"path":"sky.svg","text":include_str!("fixtures/field-guide/sky.svg")},
       {"path":"sample.woff","data_base64":"AAEC/w=="}
    ]);
    if word == "Cygnus" {
        set.as_array_mut()
            .unwrap()
            .push(json!({"path":"old.txt","text":"Old caption"}));
    } else {
        set.as_array_mut()
            .unwrap()
            .push(json!({"path":"notes.txt","text":"unpublished\n".repeat(880)}));
        set[2]["text"] = json!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="90"><title>Night</title></svg>"#
        );
    }
    set
}

async fn preview(anon: &Api, redeem: &Value, version_no: i64, expected: &str) {
    let grant = ok(anon.post("/links/redeem", redeem)).await;
    assert_eq!(grant["version_no"], version_no);
    let html = anon.http.get(field(&grant, "url")).send().await.unwrap();
    assert_eq!(html.status(), 200);
    assert!(html.text().await.unwrap().contains(expected));
}

async fn deny_editor_and_management(
    client: &Api,
    work: &Value,
    request: &Value,
    saved: &Value,
    expected: u16,
) {
    let id = field(work, "submission_id");
    let numbered = field(saved, "submission_id");
    let page = field(work, "page_id");
    let action = || json!({"operation_id":Uuid::new_v4()});
    for request in [
        client.get("/drafts?status=working"),
        client.get(&format!("/editor/drafts/{id}")),
        client.get(&format!("/editor/drafts/{id}/files")),
        client.get(&format!("/submissions/{numbered}/version")),
        client.get(&format!("/submissions/{numbered}/files")),
        client.get(&format!("/pages/{page}/activations")),
        client.get(&format!("/operations/{}", field(request, "operation_id"))),
        client.post("/editor/drafts", request),
        client.post(
            "/editor/drafts",
            &json!({"operation_id":Uuid::new_v4(),"replaces_submission_id":id,
            "page_id":page,"expected_active_version":1,"files":files("Bypass")}),
        ),
        client.post(
            &format!("/editor/drafts/{id}/version"),
            &json!({"operation_id":Uuid::new_v4(),
            "manifest_hash":work["manifest_hash"],"activate":true}),
        ),
        client.post(&format!("/editor/drafts/{id}/discard"), &action()),
        client.post(&format!("/submissions/{numbered}/discard"), &action()),
        client.post(
            &format!("/pages/{page}/versions/1/withdraw-preview"),
            &json!({}),
        ),
        client.post("/views", &json!({"submission_id":id})),
    ] {
        refused(request, expected).await;
    }
}

fn activation(version: i64, counter: i64) -> Value {
    json!({"operation_id":Uuid::new_v4(),"version_no":version,"expected_activation":counter})
}

async fn inspect_preview(human: &Api, anonymous: &Api, target: &Value, text: &str) -> String {
    let ticket = ok(human.post("/views", target)).await;
    let url = field(&ticket, "url");
    let html = anonymous.http.get(&url).send().await.unwrap();
    assert_eq!(html.status(), 200);
    assert!(html.text().await.unwrap().contains(text));
    url
}

async fn closed(anonymous: &Api, url: &str) {
    assert_eq!(anonymous.http.get(url).send().await.unwrap().status(), 404);
}

#[tokio::test]
async fn sessions_restart_compete_activate_roll_back_and_advance_the_version_sequence() {
    let password = secret();
    let server = Server::new(&password).await;
    let mut process = server.serve().await;
    let anonymous = server.as_user(HeaderMap::new());
    let (one, account) = server.session(&password).await;
    let (two, _) = server.session(&password).await;
    let project = &account["project_id"];
    let policy = ok(one.get("/admin/settings")).await;
    ok(one.http.put(format!("{}/admin/settings",one.root)).json(&json!({
        "operation_id":Uuid::new_v4(),"access_version":policy["access_version"],"index_text":true,
        "allow_empty_trash":false,"allow_api_tokens":true,"public_links":true
    }))).await;
    let agent = server.token(&one, project).await;
    let initial = ok(agent.post(
        "/pages",
        &json!({"operation_id":Uuid::new_v4(),"project_id":project,
        "title":"Aurora","files":files("Cygnus")}),
    ))
    .await;
    assert_eq!(initial["status"], "saved");
    assert_eq!(initial["version_no"], 1);
    assert_eq!(initial["activation_no"], 0);
    assert!(initial["viewer_url"].is_null());
    let id = field(&initial, "page_id");
    let root = format!("/pages/{id}");
    let activations = format!("{root}/activations");
    let versions = format!("{root}/versions");
    let view = |row: &Value| json!({"submission_id":row["submission_id"]});
    let saved_preview = inspect_preview(&one, &anonymous, &view(&initial), "Cygnus").await;
    assert_eq!(one.count("Cygnus").await, 0);
    refused(agent.post(&activations, &activation(1, 0)), 403).await;
    let first = ok(one.post(&activations, &activation(1, 0))).await;
    assert_eq!(first["activation_no"], 1);
    closed(&anonymous, &saved_preview).await;

    let existing = ok(one.get(&format!("{root}/links"))).await;
    let mut request = json!({"access_version":existing["access_version"],"restricted":false,
        "recipient_ids":[],"snapshot_no":null,"expires_at":null});
    let link_preview = ok(one.post(&format!("{root}/link-preview"), &request)).await;
    request["confirmation"] = link_preview["confirmation"].clone();
    request["operation_id"] = json!(Uuid::new_v4());
    let link = ok(one.post(&format!("{root}/links"), &request)).await;
    let redeem = json!({"secret":link["url"].as_str().unwrap().split_once('#').unwrap().1});

    let save = |word: &str| {
        json!({"operation_id":Uuid::new_v4(),"page_id":id,
        "expected_active_version":1,"expected_activation":1,"files":files(word)})
    };
    let a_request = save("Andromeda");
    let b_request = save("Perseus");
    let a = ok(one.post("/editor/drafts", &a_request)).await;
    let b = ok(two.post("/editor/drafts", &b_request)).await;
    let a_id = field(&a, "submission_id");
    let b_id = field(&b, "submission_id");
    assert_ne!(a_id, b_id);
    assert_eq!(a["status"], "working");
    assert!(a["version_no"].is_null());
    assert_eq!(a["base_activation"], 1);
    refused(one.get(&format!("/submissions/{a_id}/version")), 404).await;
    refused(agent.get(&format!("/submissions/{a_id}")), 404).await;
    let private = inspect_preview(&one, &anonymous, &view(&a), "Andromeda").await;
    preview(&anonymous, &redeem, 1, "Cygnus").await;
    assert_eq!(one.count("Cygnus").await, 1);
    assert_eq!(one.count("Andromeda").await, 0);

    // A process restart preserves both drafts, their receipt and the two sessions.
    process.kill().await.unwrap();
    process = server.serve().await;
    assert_eq!(ok(one.post("/editor/drafts", &a_request)).await, a);
    let resume = ok(two.get(&format!("/editor/drafts/{b_id}"))).await;
    assert_eq!(resume["manifest_hash"], b["manifest_hash"]);
    let binary = ok(two.get(&format!("/editor/drafts/{b_id}/files?path=sample.woff"))).await;
    assert_eq!(binary["data_base64"], "AAEC/w==");
    let promote = |work: &Value| json!({"operation_id":Uuid::new_v4(),"manifest_hash":work["manifest_hash"],"activate":false});
    let left = ok(one.post(&format!("/editor/drafts/{a_id}/version"), &promote(&a))).await;
    assert_eq!(left["version_no"], 2);
    closed(&anonymous, &private).await;
    deny_editor_and_management(&agent, &b, &b_request, &left, 403).await;
    deny_editor_and_management(&anonymous, &b, &b_request, &left, 401).await;
    for key in [
        "replaces_submission_id",
        "submitted_by",
        "version_no",
        "agent",
        "activate",
        "activation_no",
    ] {
        let mut extra = json!({"operation_id":Uuid::new_v4(),"expected_active_version":1,"files":files("Bypass")});
        extra[key] = json!(a_id);
        refused(agent.post(&versions, &extra), 400).await;
    }
    let right = ok(two.post(&format!("/editor/drafts/{b_id}/version"), &promote(&b))).await;
    assert_eq!(right["version_no"], 3);
    for (saved, word) in [(&left, "Andromeda"), (&right, "Perseus")] {
        let detail = ok(one.get(&format!(
            "/submissions/{}/version",
            field(saved, "submission_id")
        )))
        .await;
        assert_eq!(detail["status"], "saved");
        assert_eq!(detail["agent"], false);
        assert_eq!(detail["can_activate"], true);
        assert_eq!(detail["active_version"], 1);
        let rows = detail["files"].as_array().unwrap();
        let changed = |name: &str| rows.iter().find(|r| r["path"] == name).unwrap();
        assert_eq!(changed("old.txt")["change"], "removed");
        assert_eq!(changed("notes.txt")["change"], "added");
        assert_eq!(changed("notes.txt")["truncated"], true);
        assert_eq!(
            changed("notes.txt")["new_text"].as_str().unwrap().len(),
            8192
        );
        assert_eq!(changed("sample.woff")["change"], "unchanged");
        assert_eq!(changed("sky.svg")["change"], "changed");
        assert_eq!(detail["audience"]["live_links"], 1);
        inspect_preview(&two, &anonymous, &view(saved), word).await;
    }
    preview(&anonymous, &redeem, 1, "Cygnus").await;
    assert_eq!(two.count("Perseus").await, 0);

    let (x, y) = tokio::join!(
        one.post(&activations, &activation(2, 1)).send(),
        two.post(&activations, &activation(3, 1)).send(),
    );
    let status = [x.unwrap().status().as_u16(), y.unwrap().status().as_u16()];
    let (winning, other, word, losing) = match status {
        [200, 409] => (&left, &right, "Andromeda", "Perseus"),
        [409, 200] => (&right, &left, "Perseus", "Andromeda"),
        _ => panic!("expected exactly one activation, got {status:?}"),
    };
    let live = winning["version_no"].as_i64().unwrap();
    for (row, state) in [(winning, "active"), (other, "saved")] {
        let status = ok(one.get(&format!("/submissions/{}", field(row, "submission_id")))).await;
        assert_eq!(status["status"], state);
        assert_eq!(status["activation_no"], 2);
    }
    preview(&anonymous, &redeem, live, word).await;
    assert_eq!(one.count("Cygnus").await, 0);
    assert_eq!(two.count(word).await, 1);
    assert_eq!(one.count(losing).await, 0);

    process.kill().await.unwrap();
    process = server.serve().await;
    let rollback = ok(two.post(&activations, &activation(1, 2))).await;
    assert_eq!(rollback["submission_id"], initial["submission_id"]);
    assert_eq!(rollback["activation_no"], 3);
    assert_eq!(
        ok(agent.get(&versions)).await["items"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    preview(&anonymous, &redeem, 1, "Cygnus").await;
    assert_eq!(one.count("Cygnus").await, 1);
    assert_eq!(two.count(word).await, 0);
    inspect_preview(
        &one,
        &anonymous,
        &json!({"page_id":id,"version_no":live}),
        word,
    )
    .await;

    // Single-user libraries can opt in independently, including on a live link.
    let path = format!("/projects/{}/activation-policy", project.as_str().unwrap());
    let current = ok(one.get(&path)).await;
    ok(one
        .http
        .put(format!("{}{path}", one.root))
        .json(&json!({"operation_id":Uuid::new_v4(),
        "policy":"allow","access_version":current["access_version"]})))
    .await;
    let fourth = ok(agent.post(
        &versions,
        &json!({"operation_id":Uuid::new_v4(),
        "expected_active_version":1,"files":files("Draco")}),
    ))
    .await;
    assert_eq!(fourth["version_no"], 4);
    assert_eq!(fourth["status"], "saved");
    preview(&anonymous, &redeem, 1, "Cygnus").await;
    let active = ok(agent.post(&activations, &activation(4, 3))).await;
    assert_eq!(active["active_version"], 4);
    assert_eq!(active["activation_no"], 4);
    preview(&anonymous, &redeem, 4, "Draco").await;
    assert_eq!(one.count("Draco").await, 1);
    let events = ok(one.get(&activations)).await;
    assert_eq!(events["items"].as_array().unwrap().len(), 4);
    for (entry, v) in events["items"]
        .as_array()
        .unwrap()
        .iter()
        .zip([4, 1, live, 1])
    {
        assert_eq!(entry["version_no"], v);
    }
    let audit = ok(one.get("/admin/audit")).await;
    assert_eq!(
        audit["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item["event"] == "activate_version")
            .count(),
        4
    );
    process.kill().await.unwrap();
}
