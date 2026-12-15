//! Real HTTP client through the management listener, common operations and PostgreSQL.
mod cli_support;
use base64::{Engine, engine::general_purpose::STANDARD};
use cli_support::{PROJECT, Site};
use pages::contracts;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use uuid::Uuid;

fn rpc(method: &str, params: Value) -> Value {
    json!({"jsonrpc":"2.0","id":"test","method":method,"params":params})
}

#[tokio::test]
async fn authenticated_transport_and_scope_filtering() {
    let site = Site::new().await;
    let init = rpc(
        "initialize",
        json!({"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"pages-test","version":"1"}}),
    );
    let r = site
        .client
        .post(format!("{}/mcp", site.public))
        .header("Accept", "application/json, text/event-stream")
        .bearer_auth(&site.direct)
        .json(&init)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    assert!(r.headers().get("mcp-session-id").is_none());
    assert_eq!(
        r.json::<Value>().await.unwrap()["result"]["protocolVersion"],
        "2025-11-25"
    );
    let mut incompatible = init.clone();
    incompatible["params"]["protocolVersion"] = json!("not-a-version");
    let bad = site.rpc(&site.direct, incompatible).send().await.unwrap();
    assert_eq!(bad.status(), 200);
    let rejected: Value = bad.json().await.unwrap();
    assert_eq!(rejected["id"], "test");
    assert_eq!(rejected["error"]["code"], -32602);
    assert_eq!(
        rejected["error"]["data"]["supported"],
        json!(["2025-11-25"])
    );
    let notice = json!({"jsonrpc":"2.0","method":"notifications/initialized"});
    assert_eq!(
        site.rpc(&site.direct, notice)
            .send()
            .await
            .unwrap()
            .status(),
        202
    );
    let list = rpc("tools/list", json!({}));
    let ping = rpc("ping", json!({}));
    assert_eq!(
        site.rpc(&site.direct, ping)
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()["result"],
        json!({})
    );
    let response = site
        .rpc(&site.reader, list.clone())
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    let visible = response["result"]["tools"].as_array().unwrap();
    let listed: BTreeSet<_> = visible
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        listed,
        BTreeSet::from(["get_page", "list_items", "list_projects", "search_pages"])
    );
    assert!(
        visible
            .iter()
            .all(|t| t["annotations"]["readOnlyHint"] == true)
    );
    for invalid in [pages::secret(), "browser".to_owned()] {
        let failure = site.rpc(&invalid, list.clone()).send().await.unwrap();
        assert_eq!(failure.status(), 401);
    }
    let inspect = site
        .rpc(&site.direct, list.clone())
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    let definitions = inspect["result"]["tools"].as_array().unwrap();
    assert_eq!(definitions.len(), contracts::tools().len());
    for definition in definitions {
        let name = definition["name"].as_str().unwrap();
        let desc = contracts::tool(name).unwrap();
        assert_eq!(definition["inputSchema"], desc.input_schema);
        assert_eq!(definition["outputSchema"], desc.output_schema);
        assert_eq!(definition["annotations"]["readOnlyHint"], !desc.write);
        assert_eq!(
            definition["annotations"]["destructiveHint"],
            matches!(name, "update_page" | "restore_revision")
        );
        assert_eq!(definition["annotations"]["idempotentHint"], true);
        assert_eq!(definition["annotations"]["openWorldHint"], false);
    }
    for name in ["publish", "create_page", "delete_page", "move", "share"] {
        let guess = rpc("tools/call", json!({"name":name}));
        let response = site
            .rpc(&site.reader, guess)
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap();
        assert_eq!(response["error"]["code"], -32602);
    }
    let invalid = rpc(
        "tools/call",
        json!({"name":"list_projects","arguments":{"caller":"another-user"}}),
    );
    assert_eq!(
        site.rpc(&site.direct, invalid)
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()["result"]["isError"],
        true
    );
    assert_eq!(
        site.rpc(&site.direct, list.clone())
            .header("origin", "https://invalid.example")
            .send()
            .await
            .unwrap()
            .status(),
        403
    );
    assert_eq!(
        site.rpc(&site.direct, list.clone())
            .header("cookie", "x=y")
            .send()
            .await
            .unwrap()
            .status(),
        403
    );
    assert_eq!(
        site.client
            .get(format!("{}/mcp", site.public))
            .send()
            .await
            .unwrap()
            .status(),
        405
    );
    assert_eq!(
        site.client
            .post(format!("{}/mcp", site.public))
            .header("accept", "application/json, text/event-stream")
            .header("MCP-Protocol-Version", "2026-07-28")
            .bearer_auth(&site.direct)
            .json(&list)
            .send()
            .await
            .unwrap()
            .status(),
        400
    );
    sqlx::query("UPDATE site SET allow_api_tokens=false")
        .execute(&site.pg.owner)
        .await
        .unwrap();
    assert_eq!(
        site.rpc(&site.direct, list).send().await.unwrap().status(),
        401
    );
}

#[tokio::test]
async fn submit_only_token_cannot_browse_and_revocation_denies_both_protocols() {
    let site = Site::new().await;
    let token = cli_support::credential(&site.pg.runtime, 1, &["submit"]).await;
    let writes = || {
        sqlx::query_as::<_, (i64, i64)>(
            "SELECT (SELECT count(*) FROM receipts), (SELECT count(*) FROM audit_events)",
        )
        .fetch_one(&site.pg.runtime)
    };
    let before = writes().await.unwrap();
    let list = || site.rpc(&token, rpc("tools/list", json!({})));
    let projects = || {
        site.client
            .get(format!("{}/api/v1/projects", site.public))
            .bearer_auth(&token)
    };
    let catalog: Value = list()
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    let tools = catalog["result"]["tools"].as_array().unwrap();
    assert!(tools.iter().any(|t| t["name"] == "create_page"));
    assert!(!tools.iter().any(|t| t["name"] == "list_projects"));
    assert_eq!(projects().send().await.unwrap().status(), 403);
    let body = rpc("tools/call", json!({"name":"list_projects","arguments":{}}));
    let response: Value = site
        .rpc(&token, body)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(response["error"]["code"], -32602);
    assert!(!response.to_string().contains(&token));
    sqlx::query(
        "UPDATE credentials SET revoked_at=now(),revocation_reason='rotation' WHERE secret_hash=$1",
    )
    .bind(pages::digest(token.as_bytes()))
    .execute(&site.pg.runtime)
    .await
    .unwrap();
    for request in [list(), projects()] {
        assert_eq!(request.send().await.unwrap().status(), 401);
    }
    assert_eq!(writes().await.unwrap(), before);
}

struct Parity<'a> {
    site: &'a Site,
    exercised: BTreeSet<&'static str>,
}
impl Parity<'_> {
    async fn exercise(&mut self, name: &'static str, arg: Value) -> Value {
        let tool = contracts::tool(name).unwrap();
        let answer = self.site.mcp(name, arg.clone()).await;
        assert!(tool.valid_output(&answer), "Response drift in {name}");
        let mut body = arg.clone();
        let mut path = tool.path.to_owned();
        for key in [
            "page_id",
            "upload_id",
            "index",
            "submission_id",
            "operation_id",
        ] {
            let token = format!("{{{key}}}");
            if path.contains(&token) {
                let v = body.as_object_mut().unwrap().remove(key).unwrap();
                path = path.replace(&token, v.as_str().unwrap_or(&v.to_string()));
            }
        }
        let http = self
            .site
            .client
            .request(
                tool.method.parse().unwrap(),
                format!("{}/api/v1{}", self.site.public, path),
            )
            .bearer_auth(&self.site.direct);
        let http = if tool.write {
            http.json(&body)
        } else {
            http.query(&body)
        };
        let response = http.send().await.unwrap();
        assert!(
            response.status().is_success(),
            "HTTP {name} failed with {}",
            response.status()
        );
        let rest = response.json::<Value>().await.unwrap();
        assert_eq!(answer, rest, "MCP and HTTP disagree on {name}");
        if tool.idempotency == "operation_id" {
            let operation: Uuid = pages::parse(&arg["operation_id"]).unwrap();
            let (receipts, events): (i64, i64) = sqlx::query_as(
                "SELECT (SELECT count(*) FROM receipts WHERE operation_id=$1),
              (SELECT count(*) FROM audit_events WHERE operation_id=$1 AND actor_id=$2)",
            )
            .bind(operation)
            .bind(Uuid::from_u128(1))
            .fetch_one(&self.site.pg.runtime)
            .await
            .unwrap();
            assert_eq!(receipts, 1, "Receipt count after {name}");
            assert!(events > 0, "Missing audit event for {name}");
        }
        self.exercised.insert(name);
        answer
    }
}

#[tokio::test]
async fn every_tool_and_its_http_route_agree() {
    let site = Site::new().await;
    let mut p = Parity {
        site: &site,
        exercised: BTreeSet::new(),
    };
    p.exercise("list_projects", json!({"limit":3})).await;
    let folder = p
        .exercise(
            "create_folder",
            json!({"operation_id":Uuid::new_v4(),"project_id":PROJECT,"title":"Reports"}),
        )
        .await;
    let bytes = b"<title>Atlas</title>";
    let first=p.exercise("start_upload",json!({"operation_id":Uuid::new_v4(),"project_id":PROJECT,"parent_id":folder["id"],
        "manifest":[{"path":"index.html","size":bytes.len(),"sha256":hex::encode(pages::digest(bytes))}]})).await;
    let upload = &first["upload_id"];
    p.exercise(
        "put_upload_chunk",
        json!({"index":0,"upload_id":upload,"data_base64":STANDARD.encode(bytes)}),
    )
    .await;
    p.exercise("get_upload", json!({"upload_id":upload})).await;
    p.exercise(
        "seal_upload",
        json!({"operation_id":Uuid::new_v4(),"upload_id":upload}),
    )
    .await;
    let created = p
        .exercise(
            "create_page",
            json!({"operation_id":Uuid::new_v4(),"project_id":PROJECT,
        "parent_id":folder["id"],"title":"Visible","upload_id":upload}),
        )
        .await;
    assert_eq!(created["status"], "published");
    let page = &created["page_id"];
    p.exercise("list_items", json!({"parent_id":folder["id"]}))
        .await;
    p.exercise("search_pages", json!({"q":"Vis","include_text":false}))
        .await;
    p.exercise("get_page", json!({"page_id":page})).await;
    p.exercise("list_revisions", json!({"page_id":page})).await;
    p.exercise("read_page_files", json!({"page_id":page,"revision":1}))
        .await;
    p.exercise(
        "read_page_files",
        json!({"page_id":page,"revision":1,"path":"index.html","offset":0,"limit":4}),
    )
    .await;
    let operation = Uuid::new_v4();
    let pending = p
        .exercise(
            "update_page",
            json!({"page_id":page,"operation_id":operation,"expected_revision":1,
        "files":[{"path":"index.html","text":"Unreviewed"}]}),
        )
        .await;
    assert_eq!(pending["status"], "pending");
    assert_eq!(pending["live_revision"], 1);
    assert_eq!(
        p.exercise("get_operation", json!({"operation_id":operation}))
            .await,
        pending
    );
    p.exercise(
        "get_submission",
        json!({"submission_id":pending["submission_id"]}),
    )
    .await;
    let restore = p
        .exercise(
            "restore_revision",
            json!({"operation_id":Uuid::new_v4(),"page_id":page,
        "expected_revision":1,"revision":1}),
        )
        .await;
    assert_eq!(restore["status"], "pending");
    assert_eq!(
        p.exercised,
        contracts::tools().iter().map(|t| t.name).collect()
    );
}

#[tokio::test]
async fn malformed_protocol_and_spoofed_headers_are_rejected_before_tool_use() {
    let site = Site::new().await;
    let ping = rpc("ping", json!({}));
    let authorized = || site.rpc(&site.direct, ping.clone());
    let raw = || {
        site.client
            .post(format!("{}/mcp", site.public))
            .bearer_auth(&site.direct)
            .header("MCP-Protocol-Version", "2025-11-25")
    };
    for (request, status) in [
        (
            authorized().header("MCP-Protocol-Version", "2025-11-25"),
            400,
        ),
        (authorized().header("MCP-Session-Id", "session"), 400),
        (authorized().header("authorization", "Bearer another"), 401),
        (authorized().header("content-encoding", "gzip"), 415),
        (authorized().header("x-pages-user", "ada"), 403),
        (authorized().header("x-forwarded-user", "ada"), 403),
        (authorized().header("x-pages-proxy-key", "test"), 403),
        (authorized().header("host", "pages.example.org"), 400),
        (authorized().header("cookie", "__Host-pages=browser"), 403),
        (raw().header("Accept", "application/json").json(&ping), 406),
        (
            raw()
                .header("Accept", "application/json, text/event-stream;q=0")
                .json(&ping),
            406,
        ),
        (
            raw()
                .header("Accept", "application/json, text/event-stream")
                .header("Content-Type", "text/plain")
                .body("{}"),
            415,
        ),
        (
            raw()
                .header("Accept", "application/json, text/event-stream")
                .header("Content-Type", "application/json")
                .body(vec![b' '; pages::mcp::MAX_REQUEST_BYTES + 1]),
            413,
        ),
        (
            site.client
                .post(format!("{}/mcp", site.public))
                .bearer_auth(&site.direct)
                .header("Accept", "application/json, text/event-stream")
                .json(&ping),
            400,
        ),
        (
            site.client
                .post(format!("{}/api/v1/folders", site.public))
                .bearer_auth(&site.direct)
                .header("Content-Type", "application/json")
                .body(format!(
                    r#"{{"operation_id":"{}","project_id":"{PROJECT}","title":"A","title":"B"}}"#,
                    Uuid::new_v4()
                )),
            400,
        ),
    ] {
        assert_eq!(request.send().await.unwrap().status(), status);
    }
    for (message, code) in [
        ("{".to_string(), -32700),
        (
            r#"{"jsonrpc":"2.0","method":"ping","id":1,"id":2}"#.to_string(),
            -32700,
        ),
        (json!([ping]).to_string(), -32600),
        (
            json!({"jsonrpc":"2.0","method":"ping","id":null}).to_string(),
            -32600,
        ),
        (rpc("nothing", json!({})).to_string(), -32601),
        (
            rpc("tools/list", json!({"caller":"ada"})).to_string(),
            -32602,
        ),
        (
            rpc("tools/call", json!({"name":"list_projects","arguments":[]})).to_string(),
            -32602,
        ),
    ] {
        let res = raw()
            .header("Accept", "application/json, text/event-stream")
            .header("Content-Type", "application/json")
            .body(message)
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), 200);
        assert_eq!(res.json::<Value>().await.unwrap()["error"]["code"], code);
    }
}

#[tokio::test]
async fn tool_replay_revocation_and_manual_token_policy_cover_writes() {
    let site = Site::new().await;
    let key = Uuid::new_v4();
    let arg = json!({"operation_id":key,"title":"MCP notes","project_id":PROJECT,
        "draft_only":true, "files":[{"path":"index.html","text":"<p>Read</p>"},
            {"path":"image.png","data_base64":STANDARD.encode([0x89,0x50,0x4e,0x47])}]});
    let created = site.mcp("create_page", arg.clone()).await;
    assert_eq!(created["status"], "pending");
    assert_eq!(created, site.mcp("create_page", arg.clone()).await);
    let dispatch = |token: &str, input: Value| {
        site.rpc(
            token,
            rpc(
                "tools/call",
                json!({"name":"create_page","arguments":input}),
            ),
        )
    };
    let mut changed = arg.clone();
    changed["title"] = json!("Changed title");
    let mismatch = dispatch(&site.direct, changed)
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    assert_eq!(
        mismatch["result"]["structuredContent"]["error"]["code"],
        "operation_mismatch"
    );
    assert_eq!(
        mismatch["result"]["structuredContent"]["error"]["status"],
        409
    );
    let submission = pages::parse(&created["submission_id"]).unwrap();
    site.publish_as_owner(submission).await;
    let status = site
        .mcp("get_submission", json!({"submission_id":submission}))
        .await;
    assert_eq!(status["status"], "published");
    assert_eq!(status["published_revision"], 1);
    assert_eq!(
        site.mcp("get_operation", json!({"operation_id":key})).await,
        created
    );
    let http = |token: &str| {
        site.client
            .post(format!("{}/api/v1/pages", site.public))
            .bearer_auth(token)
            .json(&arg)
    };
    assert_eq!(http(&site.reader).send().await.unwrap().status(), 403);
    assert_eq!(http(&pages::secret()).send().await.unwrap().status(), 401);
    sqlx::query(
        "UPDATE credentials SET revoked_at=now(),revocation_reason='rotation' WHERE secret_hash=$1",
    )
    .bind(pages::digest(site.direct.as_bytes()))
    .execute(&site.pg.runtime)
    .await
    .unwrap();
    assert_eq!(
        dispatch(&site.direct, arg.clone())
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    assert_eq!(http(&site.direct).send().await.unwrap().status(), 401);
    let replacement = cli_support::credential(&site.pg.runtime, 1, &["submit"]).await;
    assert_eq!(http(&replacement).send().await.unwrap().status(), 200);
    sqlx::query("UPDATE site SET allow_api_tokens=false")
        .execute(&site.pg.owner)
        .await
        .unwrap();
    for token in [&replacement, &site.direct, &site.reader] {
        assert_eq!(http(token).send().await.unwrap().status(), 401);
        assert_eq!(
            dispatch(token, arg.clone()).send().await.unwrap().status(),
            401
        );
    }
    sqlx::query("UPDATE site SET allow_api_tokens=true")
        .execute(&site.pg.owner)
        .await
        .unwrap();
    assert_eq!(http(&site.direct).send().await.unwrap().status(), 401);
    assert_eq!(http(&replacement).send().await.unwrap().status(), 200);
    let reply: Value = dispatch(&replacement, arg.clone())
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(reply["result"]["structuredContent"], created);
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM receipts WHERE operation_id=$1")
        .bind(key)
        .fetch_one(&site.pg.runtime)
        .await
        .unwrap();
    assert_eq!(rows, 1);
}

#[tokio::test]
async fn official_remote_sdk_observes_browser_publication() {
    use std::process::Stdio;
    use tokio::{
        io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
        process::Command,
    };
    let site = Site::new().await;
    sqlx::query("UPDATE site SET index_text=true")
        .execute(&site.pg.owner)
        .await
        .unwrap();
    let mut child = Command::new("node")
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/mcp_sdk.mjs"))
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut input = child.stdin.take().unwrap();
    let config = json!({"origin":site.public,"token":site.direct,"project":PROJECT});
    input
        .write_all(format!("{config}\n").as_bytes())
        .await
        .unwrap();
    let submission: Uuid = output
        .next_line()
        .await
        .unwrap()
        .expect("SDK submission")
        .parse()
        .unwrap();
    site.publish_as_owner(submission).await;
    input.write_all(b"decided\n").await.unwrap();
    drop(input);
    assert!(child.wait().await.unwrap().success());
}
