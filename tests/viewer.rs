#[path = "support/postgres.rs"]
mod fixture;

use axum::{
    body::to_bytes,
    http::{HeaderMap, header},
};
use pages::{
    Actor, App, auth, digest, secret,
    viewer::{respond, view},
};
use serde_json::{Value, json};
use uuid::Uuid;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

async fn signed(app: &App, credential: &str) -> Actor {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::COOKIE,
        format!("__Host-pages={credential}").parse().unwrap(),
    );
    auth::authenticate(app, &headers, false, "/api/v1")
        .await
        .unwrap()
}

async fn setup() -> (fixture::Postgres, App, Actor, Actor) {
    let pg = fixture::Postgres::new().await;
    sqlx::query("UPDATE site SET multi_user=true,public_links=true")
        .execute(&pg.owner)
        .await
        .unwrap();
    sqlx::raw_sql(include_str!("support/content.sql"))
        .execute(&pg.runtime)
        .await
        .unwrap();
    sqlx::query("INSERT INTO credentials(user_id,kind,label,secret_hash,csrf_hash,security_version,expires_at)
        VALUES($1,'session','Second',sha256('second'::bytea),sha256('csrf2'::bytea),1,now()+interval '1 hour')")
        .bind(id(2)).execute(&pg.runtime).await.unwrap();
    let app = App::test(pg.runtime.clone());
    let owner = signed(&app, "browser").await;
    let reader = signed(&app, "second").await;
    (pg, app, owner, reader)
}

fn path(ticket: &Value, file: &str) -> String {
    format!("/v/{}/{file}", ticket["ticket"].as_str().unwrap())
}
async fn asset(app: &App, raw_path: &str) -> pages::Result<axum::response::Response> {
    let req = axum::http::Request::get(raw_path)
        .body(axum::body::Body::empty())
        .unwrap();
    respond(app, req).await
}
fn renew(ticket: &Value) -> Value {
    json!({"ticket":ticket["ticket"]})
}

async fn create_link(app: &App, restricted: bool, snapshot: Option<i64>) -> (Uuid, Value) {
    let raw = secret();
    let link:Uuid=sqlx::query_scalar("INSERT INTO share_links(page_id,secret_hash,restricted,snapshot_no,
        created_by,expires_at) VALUES($1,$2,$3,$4,$5,statement_timestamp()+interval '5 minutes') RETURNING id")
        .bind(id(9)).bind(digest(raw.as_bytes())).bind(restricted).bind(snapshot).bind(id(1)).fetch_one(&app.pool).await.unwrap();
    if restricted {
        sqlx::query("INSERT INTO link_recipients(link_id,principal_id) VALUES($1,$2)")
            .bind(link)
            .bind(id(3))
            .execute(&app.pool)
            .await
            .unwrap();
    }
    (link, json!({"secret":raw}))
}

#[tokio::test]
async fn library_view_never_outlives_its_authority() {
    let (pg, app, owner, reader) = setup().await;
    let target = json!({"page_id":id(9)});
    assert_eq!(
        view(&app, None, "views", &target).await.unwrap_err().status,
        401
    );
    assert_eq!(
        view(&app, Some(&reader), "views", &json!({"page_id":id(10)}))
            .await
            .unwrap_err()
            .status,
        404
    );
    let ticket = view(&app, Some(&reader), "views", &target).await.unwrap();
    assert_eq!(ticket["version_no"], 1);
    assert_eq!(ticket["title"], "Atlas");
    assert_eq!(
        ticket["url"],
        format!(
            "{}{}",
            app.config.content_origin,
            path(&ticket, "index.html")
        )
    );
    let file = path(&ticket, "extra.html");
    let response = asset(&app, &file).await.unwrap();
    let headers = response.headers();
    assert_eq!(headers[header::CONTENT_TYPE], "text/html; charset=utf-8");
    assert_eq!(headers[header::ACCESS_CONTROL_ALLOW_ORIGIN], "*");
    assert!(!headers.contains_key(header::ACCESS_CONTROL_ALLOW_CREDENTIALS));
    assert!(!headers.contains_key(header::SET_COOKIE));
    assert_eq!(headers[header::CACHE_CONTROL], "private, no-store");
    assert_eq!(headers[header::REFERRER_POLICY], "no-referrer");
    assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    let csp = headers[header::CONTENT_SECURITY_POLICY].to_str().unwrap();
    for rule in [
        "sandbox allow-scripts allow-forms",
        "default-src 'none'",
        "frame-src 'none'",
        "worker-src 'none'",
        "form-action 'none'",
        "base-uri 'none'",
    ] {
        assert!(csp.contains(rule));
    }
    assert!(!csp.contains("allow-same-origin") && !csp.contains("unsafe-eval"));
    assert!(csp.contains(&format!("frame-ancestors {}", app.config.management_origin)));
    assert!(csp.contains(&format!(
        "connect-src {}{}",
        app.config.content_origin,
        path(&ticket, "")
    )));
    assert_eq!(
        to_bytes(response.into_body(), 1024).await.unwrap(),
        "<title>Atlas</title>"
    );
    assert!(asset(&app, &path(&ticket, "missing.txt")).await.is_err());
    assert!(view(&app, None, "renew", &renew(&ticket)).await.is_err());
    assert!(
        view(&app, Some(&owner), "renew", &renew(&ticket))
            .await
            .is_err()
    );
    let renewed = view(&app, Some(&reader), "renew", &renew(&ticket))
        .await
        .unwrap();
    assert_eq!(renewed["url"], ticket["url"]);
    let history = view(
        &app,
        Some(&reader),
        "views",
        &json!({"page_id":id(9),"version_no":1}),
    )
    .await
    .unwrap();
    sqlx::query("UPDATE item_grants SET role='viewer' WHERE item_id=$1")
        .bind(id(8))
        .execute(&pg.runtime)
        .await
        .unwrap();
    assert!(asset(&app, &file).await.is_ok());
    assert!(asset(&app, &path(&history, "index.html")).await.is_err());
    sqlx::query("DELETE FROM local_members WHERE user_id=$1")
        .bind(reader.user_id)
        .execute(&pg.runtime)
        .await
        .unwrap();
    assert!(asset(&app, &file).await.is_err());
    assert!(
        view(&app, Some(&reader), "renew", &renew(&ticket))
            .await
            .is_err()
    );
    let mine = view(&app, Some(&owner), "views", &target).await.unwrap();
    auth::logout(&app.pool, &owner).await.unwrap();
    assert!(asset(&app, &path(&mine, "index.html")).await.is_err());
    assert!(view(&app, Some(&owner), "views", &target).await.is_err());
}

#[tokio::test]
async fn restricted_link_needs_membership_and_session_public_link_needs_enablement() {
    let (pg, app, owner, reader) = setup().await;
    sqlx::query("DELETE FROM item_grants")
        .execute(&pg.runtime)
        .await
        .unwrap();
    let (_id, restricted) = create_link(&app, true, Some(1)).await;
    assert_eq!(
        view(&app, None, "redeem", &restricted)
            .await
            .unwrap_err()
            .status,
        401
    );
    assert!(
        view(&app, Some(&owner), "redeem", &restricted)
            .await
            .is_err()
    );
    let granted = view(&app, Some(&reader), "redeem", &restricted)
        .await
        .unwrap();
    assert!(asset(&app, &path(&granted, "index.html")).await.is_ok());
    assert!(
        view(&app, Some(&reader), "views", &json!({"page_id":id(9)}))
            .await
            .is_err()
    );
    sqlx::query("DELETE FROM local_members WHERE user_id=$1")
        .bind(reader.user_id)
        .execute(&pg.runtime)
        .await
        .unwrap();
    assert!(asset(&app, &path(&granted, "extra.html")).await.is_err());
    assert!(
        view(&app, Some(&reader), "redeem", &restricted)
            .await
            .is_err()
    );
    let (link, public) = create_link(&app, false, None).await;
    let grant = view(&app, None, "redeem", &public).await.unwrap();
    let expires:bool=sqlx::query_scalar("SELECT v.expires_at=l.expires_at FROM view_tickets v JOIN share_links l ON l.id=v.link_id WHERE l.id=$1")
        .bind(link).fetch_one(&pg.runtime).await.unwrap();
    assert!(expires);
    assert!(view(&app, None, "renew", &renew(&grant)).await.is_ok());
    assert!(asset(&app, &path(&grant, "index.html")).await.is_ok());
    sqlx::query("UPDATE site SET public_links=false")
        .execute(&pg.runtime)
        .await
        .unwrap();
    assert!(asset(&app, &path(&grant, "index.html")).await.is_err());
    assert!(view(&app, None, "redeem", &public).await.is_err());
    sqlx::query("UPDATE site SET public_links=true")
        .execute(&pg.runtime)
        .await
        .unwrap();
    sqlx::query("UPDATE share_links SET revoked_at=now() WHERE id=$1")
        .bind(link)
        .execute(&pg.runtime)
        .await
        .unwrap();
    assert!(asset(&app, &path(&grant, "extra.html")).await.is_err());
    assert!(view(&app, None, "renew", &renew(&grant)).await.is_err());
}

#[tokio::test]
async fn previews_close_on_activation_live_views_pin_bytes_and_snapshots_renew() {
    use pages::execute;
    let (_pg, app, owner, reader) = setup().await;
    let page = json!({"page_id":id(9)});
    let old = view(&app, Some(&reader), "views", &page).await.unwrap();
    let (_, public) = create_link(&app, false, None).await;
    let live = view(&app, None, "redeem", &public).await.unwrap();
    let (_, fixed) = create_link(&app, false, Some(1)).await;
    let snapshot = view(&app, None, "redeem", &fixed).await.unwrap();
    let history = view(
        &app,
        Some(&reader),
        "views",
        &json!({"page_id":id(9),"version_no":1}),
    )
    .await
    .unwrap();
    let proposal = execute(&app,&owner,"editor_save",
        json!({"operation_id":Uuid::new_v4(),"page_id":id(9),"expected_active_version":1,
               "files":[{"path":"index.html","text":"Atlas 2"},{"path":"images/étoile.txt","text":"star"}]}))
        .await.unwrap();
    let submission = json!({"submission_id":proposal["submission_id"]});
    let working = view(&app, Some(&owner), "views", &submission)
        .await
        .unwrap();
    assert!(working["version_no"].is_null());
    // This second editor can preview saved versions but cannot open private work.
    assert!(
        view(&app, Some(&reader), "views", &submission)
            .await
            .is_err()
    );
    assert!(asset(&app, &path(&working, "index.html")).await.is_ok());
    let saved = execute(
        &app,
        &owner,
        "editor_version",
        json!({"operation_id":Uuid::new_v4(),
        "submission_id":proposal["submission_id"],"manifest_hash":proposal["manifest_hash"],"activate":false}),
    )
    .await
    .unwrap();
    assert!(asset(&app, &path(&working, "index.html")).await.is_err());
    assert_eq!(saved["status"], "saved");
    assert_eq!(saved["active_version"], 1);
    assert_eq!(saved["version_no"], 2);
    let preview = view(&app, Some(&reader), "views", &submission)
        .await
        .unwrap();
    assert!(asset(&app, &path(&preview, "index.html")).await.is_ok());
    assert!(
        view(
            &app,
            Some(&reader),
            "views",
            &json!({"page_id":id(9),"version_no":2})
        )
        .await
        .is_err()
    );
    let detail = execute(&app, &reader, "version_detail", submission.clone())
        .await
        .unwrap();
    assert_eq!(detail["can_activate"], true);
    let active = execute(
        &app,
        &reader,
        "activate_version",
        json!({"operation_id":Uuid::new_v4(),
        "page_id":id(9),"version_no":detail["version_no"],"expected_activation":detail["activation_no"]}),
    )
    .await
    .unwrap();
    assert_eq!(active["activation_no"], 2);
    assert!(asset(&app, &path(&preview, "index.html")).await.is_err());
    assert!(
        view(&app, Some(&reader), "views", &submission)
            .await
            .is_err()
    );
    for pinned in [&old, &live, &history, &snapshot] {
        let html = asset(&app, &path(pinned, "extra.html")).await.unwrap();
        assert_eq!(
            to_bytes(html.into_body(), 1024).await.unwrap(),
            "<title>Atlas</title>"
        );
    }
    assert_eq!(
        view(&app, Some(&reader), "renew", &renew(&old))
            .await
            .unwrap_err()
            .code,
        "active_version_changed"
    );
    assert_eq!(
        view(&app, None, "renew", &renew(&live))
            .await
            .unwrap_err()
            .code,
        "active_version_changed"
    );
    assert_eq!(
        view(&app, None, "renew", &renew(&snapshot)).await.unwrap()["version_no"],
        1
    );
    assert_eq!(
        view(&app, Some(&reader), "renew", &renew(&history))
            .await
            .unwrap()["version_no"],
        1
    );
    let current = view(&app, None, "redeem", &public).await.unwrap();
    assert_eq!(current["version_no"], 2);
    let text = asset(&app, &path(&current, "images/%C3%A9toile.txt"))
        .await
        .unwrap();
    assert_eq!(to_bytes(text.into_body(), 1024).await.unwrap(), "star");
    let preview = execute(
        &app,
        &owner,
        "withdraw_preview",
        json!({"page_id":id(9),"version_no":1}),
    )
    .await
    .unwrap();
    execute(
        &app,
        &owner,
        "withdraw",
        json!({"operation_id":Uuid::new_v4(),"page_id":id(9),"version_no":1,
        "reason":"Incorrect image","preconditions":preview["preconditions"]}),
    )
    .await
    .unwrap();
    for unavailable in [&old, &live, &history, &snapshot] {
        assert!(asset(&app, &path(unavailable, "index.html")).await.is_err());
    }
    assert!(view(&app, None, "redeem", &fixed).await.is_err());
    assert!(asset(&app, &path(&current, "index.html")).await.is_ok());
}

#[tokio::test]
async fn listeners_separate_credentials_and_deny_expired_content() {
    use axum::{
        body::Body,
        http::{Method, Request},
    };
    use pages::server;
    use tower::ServiceExt;

    let (pg, app, _owner, _reader) = setup().await;
    let management = server::management(app.clone());
    let content = server::content(app.clone());
    let management_host = app.config.management_origin.split_once("://").unwrap().1;
    let content_host = app.config.content_origin.split_once("://").unwrap().1;
    let open = || {
        Request::post("/api/v1/views")
            .header(header::HOST, management_host)
            .header(header::CONTENT_TYPE, "application/json")
    };
    let target = || Body::from(json!({"page_id":id(9)}).to_string());
    let session = || open().header(header::COOKIE, "__Host-pages=browser");
    for invalid in [
        session().header(header::ORIGIN, &app.config.management_origin),
        session()
            .header(header::ORIGIN, "null")
            .header("x-csrf-token", "csrf"),
        open()
            .header(header::ORIGIN, &app.config.management_origin)
            .header(header::AUTHORIZATION, "Bearer secret"),
    ] {
        let response = management
            .clone()
            .oneshot(invalid.body(target()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), 403);
        assert!(
            !response
                .headers()
                .contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN)
        );
    }
    let trusted = session()
        .header(header::ORIGIN, &app.config.management_origin)
        .header("x-csrf-token", "csrf")
        .body(target())
        .unwrap();
    let response = management.oneshot(trusted).await.unwrap();
    assert_eq!(response.status(), 200);
    assert!(
        !response
            .headers()
            .contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN)
    );
    let grant: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 4096).await.unwrap()).unwrap();
    let entry = path(&grant, "index.html");
    let request = |method: Method| {
        Request::builder()
            .method(method)
            .uri(&entry)
            .header(header::HOST, content_host)
    };
    for method in [Method::HEAD, Method::GET] {
        let req = request(method.clone())
            .header(header::ORIGIN, "null")
            .body(Body::empty())
            .unwrap();
        let got = content.clone().oneshot(req).await.unwrap();
        assert_eq!(got.status(), 200);
        let h = got.headers();
        assert_eq!(h[header::ACCESS_CONTROL_ALLOW_ORIGIN], "*");
        assert_eq!(h[header::CONTENT_TYPE], "text/html; charset=utf-8");
        assert_eq!(
            h[header::CONTENT_LENGTH],
            "<h1>Common content</h1>".len().to_string()
        );
        let policy = h[header::CONTENT_SECURITY_POLICY].to_str().unwrap();
        assert!(policy.contains("sandbox allow-scripts allow-forms"));
        assert!(policy.contains("form-action 'none'"));
        assert_eq!(
            to_bytes(got.into_body(), 4096).await.unwrap().is_empty(),
            method == Method::HEAD
        );
    }
    for denied in [
        request(Method::GET).header(header::COOKIE, "__Host-pages=browser"),
        request(Method::GET).header(header::AUTHORIZATION, "Bearer secret"),
        request(Method::POST),
        Request::get(&entry).header(header::HOST, management_host),
        Request::get("/api/v1/session").header(header::HOST, content_host),
    ] {
        let response = content
            .clone()
            .oneshot(denied.body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert!(response.status().is_client_error());
        assert!(
            !response
                .headers()
                .contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN)
        );
        assert_eq!(
            response.headers()[header::CACHE_CONTROL],
            "private, no-store"
        );
    }
    sqlx::query("UPDATE view_tickets SET issued_at=now()-interval '30 minutes', expires_at=now()-interval '1 second'
         WHERE secret_hash=$1")
        .bind(digest(grant["ticket"].as_str().unwrap().as_bytes())).execute(&pg.owner).await.unwrap();
    let expired = content
        .oneshot(request(Method::GET).body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(expired.status(), 404);
    assert_eq!(
        expired.headers()[header::CONTENT_SECURITY_POLICY],
        "sandbox; default-src 'none'; frame-ancestors 'none'"
    );
    assert!(
        !expired
            .headers()
            .contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN)
    );
    assert!(
        !String::from_utf8(to_bytes(expired.into_body(), 4096).await.unwrap().to_vec())
            .unwrap()
            .contains(grant["ticket"].as_str().unwrap())
    );
}

#[tokio::test]
async fn media_seeks_are_partial_only_for_authorized_assets() {
    use axum::{
        body::Body,
        http::{Method, Request},
    };
    use pages::server;
    use tower::ServiceExt;
    let (_pg, app, owner, _reader) = setup().await;
    let page=pages::execute(&app,&owner,"editor_save",json!({"operation_id":Uuid::new_v4(),
        "project_id":id(6),"title":"Clip","files":[{"path":"index.html","text":"<audio src='tone.ogg'></audio>"},
        {"path":"tone.ogg","data_base64":"AAECAwQFBgcICQ=="},{"path":"silent.ogg","data_base64":""}]})).await.unwrap();
    let ticket = view(
        &app,
        Some(&owner),
        "views",
        &json!({"submission_id":page["submission_id"]}),
    )
    .await
    .unwrap();
    let content = server::content(app.clone());
    let host = app.config.content_origin.split_once("://").unwrap().1;
    let request = |method: Method, file: &str| {
        Request::builder()
            .method(method)
            .uri(path(&ticket, file))
            .header(header::HOST, host)
    };
    for (range, start, end) in [
        ("bytes=0-1", 0, 2),
        ("bytes=3-", 3, 10),
        ("bytes=-3", 7, 10),
        ("bytes=1-99999999999999999999999999", 1, 10),
        ("Bytes=-200", 0, 10),
    ] {
        for method in [Method::GET, Method::HEAD] {
            let req = request(method.clone(), "tone.ogg")
                .header(header::RANGE, range)
                .body(Body::empty())
                .unwrap();
            let got = content.clone().oneshot(req).await.unwrap();
            assert_eq!(got.status(), 206, "{range}");
            let h = got.headers();
            assert_eq!(h[header::CONTENT_TYPE], "audio/ogg");
            assert_eq!(
                h[header::CONTENT_RANGE],
                format!("bytes {start}-{}/10", end - 1)
            );
            assert_eq!(h[header::ACCEPT_RANGES], "bytes");
            assert_eq!(h[header::CACHE_CONTROL], "private, no-store");
            assert_eq!(h[header::CONTENT_LENGTH], (end - start).to_string());
            let body = to_bytes(got.into_body(), 10).await.unwrap();
            if method == Method::HEAD {
                assert!(body.is_empty())
            } else {
                assert_eq!(body.as_ref(), (start..end).collect::<Vec<u8>>());
            }
        }
    }
    for (file, range, size) in [
        ("tone.ogg", "bytes=10-", 10),
        ("tone.ogg", "bytes=-0", 10),
        ("tone.ogg", "bytes=6-4", 10),
        ("tone.ogg", "bytes=0-1,3-5", 10),
        ("tone.ogg", "bytes=xx", 10),
        ("silent.ogg", "bytes=0-", 0),
    ] {
        let req = request(Method::GET, file)
            .header(header::RANGE, range)
            .body(Body::empty())
            .unwrap();
        let got = content.clone().oneshot(req).await.unwrap();
        assert_eq!(got.status(), 416);
        assert_eq!(
            got.headers()[header::CONTENT_RANGE],
            format!("bytes */{size}")
        );
        assert_eq!(got.headers()[header::CONTENT_LENGTH], "0");
        assert!(to_bytes(got.into_body(), 10).await.unwrap().is_empty());
    }
    let conditional = request(Method::GET, "tone.ogg")
        .header(header::RANGE, "bytes=0-1")
        .header(header::IF_RANGE, "\"unknown\"");
    let full = content
        .clone()
        .oneshot(conditional.body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(full.status(), 200);
    assert_eq!(full.headers()[header::CONTENT_LENGTH], "10");
    assert!(!full.headers().contains_key(header::CONTENT_RANGE));
    auth::logout(&app.pool, &owner).await.unwrap();
    let denied = request(Method::GET, "tone.ogg")
        .header(header::RANGE, "bytes=10-")
        .body(Body::empty())
        .unwrap();
    let denied = content.oneshot(denied).await.unwrap();
    assert_eq!(denied.status(), 404);
    assert!(!denied.headers().contains_key(header::CONTENT_RANGE));
}

#[tokio::test]
async fn blob_cache_serves_warm_ranges_and_still_enforces_live_withdrawal_and_db_outage() {
    use axum::{
        body::Body,
        http::{Method, Request},
    };
    use pages::server;
    use tower::ServiceExt;
    let (pg, app, _owner, reader) = setup().await;
    let ticket = view(&app, Some(&reader), "views", &json!({"page_id":id(9)}))
        .await
        .unwrap();
    let content = server::content(app.clone());
    let req = |method: Method, file: &str, range: Option<&str>| {
        let mut b = Request::builder()
            .method(method)
            .uri(path(&ticket, file))
            .header("host", "127.0.0.1:3001");
        if let Some(r) = range {
            b = b.header(header::RANGE, r);
        }
        b.body(Body::empty()).unwrap()
    };
    // Cold GET populates the digest cache.
    let first = content
        .clone()
        .oneshot(req(Method::GET, "extra.html", None))
        .await
        .unwrap();
    assert_eq!(first.status(), 200);
    assert_eq!(
        to_bytes(first.into_body(), 1024).await.unwrap(),
        "<title>Atlas</title>"
    );
    let (hits, misses, bytes, entries) = app.blobs.stats();
    assert_eq!((hits, misses, bytes, entries), (0, 1, 20, 1));
    // Warm GET, 206 range, 416 range, and HEAD all hit the digest cache after live auth.
    let second = content
        .clone()
        .oneshot(req(Method::GET, "extra.html", None))
        .await
        .unwrap();
    assert_eq!(second.status(), 200);
    assert_eq!(
        to_bytes(second.into_body(), 1024).await.unwrap(),
        "<title>Atlas</title>"
    );
    let partial = content
        .clone()
        .oneshot(req(Method::GET, "extra.html", Some("bytes=7-11")))
        .await
        .unwrap();
    assert_eq!(partial.status(), 206);
    assert_eq!(partial.headers()[header::CONTENT_RANGE], "bytes 7-11/20");
    assert_eq!(to_bytes(partial.into_body(), 1024).await.unwrap(), "Atlas");
    let invalid = content
        .clone()
        .oneshot(req(Method::GET, "extra.html", Some("bytes=99-100")))
        .await
        .unwrap();
    assert_eq!(invalid.status(), 416);
    assert_eq!(invalid.headers()[header::CONTENT_RANGE], "bytes */20");
    let head = content
        .clone()
        .oneshot(req(Method::HEAD, "extra.html", None))
        .await
        .unwrap();
    assert_eq!(head.status(), 200);
    assert_eq!(head.headers()[header::CONTENT_LENGTH], "20");
    assert!(to_bytes(head.into_body(), 1024).await.unwrap().is_empty());
    assert_eq!(app.blobs.stats(), (4, 1, 20, 1));
    // Withdrawing the package immediately denies reads even while bytes remain cached.
    sqlx::query("INSERT INTO withdrawals(package_id,withdrawn_by,reason) VALUES($1,$2,'cache')")
        .bind(id(11))
        .bind(id(1))
        .execute(&pg.runtime)
        .await
        .unwrap();
    let blocked = content
        .clone()
        .oneshot(req(Method::GET, "extra.html", None))
        .await
        .unwrap();
    assert_eq!(blocked.status(), 404);
    assert_eq!(app.blobs.stats().0, 4);
    // Database outage fails closed even for cached blobs (use index.html on unaffected page).
    let other_ticket = view(&app, Some(&reader), "views", &json!({"page_id":id(9)}))
        .await
        .err();
    assert!(other_ticket.is_some());
    sqlx::query("DELETE FROM withdrawals WHERE package_id=$1")
        .bind(id(11))
        .execute(&pg.owner)
        .await
        .unwrap();
    assert_eq!(
        content
            .clone()
            .oneshot(req(Method::GET, "extra.html", None))
            .await
            .unwrap()
            .status(),
        200
    );
    pg.cluster.stop();
    let outage = content
        .oneshot(req(Method::GET, "extra.html", None))
        .await
        .unwrap();
    assert_eq!(outage.status(), 503);
}
