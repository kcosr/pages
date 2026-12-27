use super::*;

#[test]
fn canonical_paths_manifest_and_encoding() {
    for bad in [
        "/index.html",
        "x//y.css",
        "../a.js",
        "d/./index.html",
        "C:/report.html",
        "bad\\x.js",
        "bad%252fscript.js",
        "bad%2fscript.js",
        "bad?story.html",
        "x#report.html",
        "a\tb.css",
        "hidden/.ignore.txt",
        "x/.env",
        "credentials.json",
        "client_secret_test.json",
        "secrets.json",
        "id_rsa",
    ] {
        assert!(publishing::validate_path(bad).is_err(), "accepted {bad:?}");
    }
    assert_eq!(
        publishing::validate_path("A/e\u{301}.html").unwrap(),
        "A/é.html"
    );
    assert!(publishing::media_type("server.exe").is_err());
    let entry = |path: &str| json!({"path":path,"size":5,"sha256":hex::encode(digest(b"Hello"))});
    let good = entry("index.html");
    assert_eq!(
        publishing::manifest_hash(&json!([good])).unwrap(),
        "0186f8ec29e88c9555e75369582250951ca28a2aef312d8c551242e581f9ea38"
    );
    for bad in [
        json!([entry("no-index.html")]),
        json!([good, good]),
        json!([good, entry("a.js")]),
        json!([good, entry("index.html/x.png")]),
        json!([good, entry("é.js"), entry("e\u{301}.js")]),
        json!([good,{"path":"x.css","size":1,"sha256":"zz"}]),
        json!([good,{"path":"xx.png","size":publishing::FILE_LIMIT+1,"sha256":good["sha256"]}]),
    ] {
        assert!(publishing::manifest_hash(&bad).is_err(), "accepted {bad:?}");
    }
}

#[tokio::test]
async fn staged_uploads_are_checked_bound_and_consumed_once() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let (_pg, app, owner, agent) = setup().await;
    let mut data = b"<h1>Large report</h1>".to_vec();
    data.resize(publishing::CHUNK_SIZE + 37, b'z');
    let metadata =
        json!([{"path":"index.html","size":data.len(),"sha256":hex::encode(digest(&data))}]);
    let begin = || json!({"operation_id":Uuid::new_v4(),"project_id":id(6),"manifest":metadata});
    let upload = call(&app, &agent, "start_upload", begin()).await.unwrap();
    assert_eq!(upload["chunk_size"], publishing::CHUNK_SIZE);
    let get = json!({"upload_id":upload["upload_id"]});
    assert_eq!(
        call(&app, &owner, "get_upload", get.clone())
            .await
            .unwrap_err()
            .status,
        404
    );
    let parts: Vec<&[u8]> = data.chunks(publishing::CHUNK_SIZE).collect();
    let chunk = |index: usize, part: &[u8]| json!({"upload_id":upload["upload_id"],"index":index,"data_base64":STANDARD.encode(part)});
    let seal = || json!({"operation_id":Uuid::new_v4(),"upload_id":upload["upload_id"]});
    for _ in 0..2 {
        let sent = call(&app, &agent, "put_upload_chunk", chunk(1, parts[1]))
            .await
            .unwrap();
        assert_eq!(sent["received_chunks"], json!([1]));
    }
    assert_eq!(
        call(&app, &agent, "seal_upload", seal())
            .await
            .unwrap_err()
            .code,
        "upload_incomplete"
    );
    assert_eq!(
        call(&app, &agent, "put_upload_chunk", chunk(1, &[0; 37]))
            .await
            .unwrap_err()
            .code,
        "chunk_conflict"
    );
    assert!(
        call(&app, &agent, "put_upload_chunk", chunk(2, &[0; 37]))
            .await
            .is_err()
    );
    call(&app, &agent, "put_upload_chunk", chunk(0, parts[0]))
        .await
        .unwrap();
    let done = call(&app, &agent, "seal_upload", seal()).await.unwrap();
    assert_eq!(
        done["manifest_hash"],
        publishing::manifest_hash(&metadata).unwrap()
    );
    assert_eq!(done["sealed"], true);
    assert_eq!(
        call(&app, &agent, "put_upload_chunk", chunk(1, &[0; 37]))
            .await
            .unwrap_err()
            .code,
        "chunk_conflict"
    );
    let mut page = json!({"operation_id":Uuid::new_v4(),"project_id":id(6),"title":"Large","upload_id":upload["upload_id"]});
    let published = active_page(&app, &agent, &owner, page.clone()).await;
    assert_eq!(published["manifest_hash"], done["manifest_hash"]);
    page["operation_id"] = json!(Uuid::new_v4());
    assert_eq!(
        call(&app, &agent, "create_page", page)
            .await
            .unwrap_err()
            .code,
        "upload_consumed"
    );
    let mut update = begin();
    update["target_page_id"] = published["page_id"].clone();
    let second = call(&app, &agent, "start_upload", update).await.unwrap();
    let upload_id = parse(&second["upload_id"]).unwrap();
    for _ in 0..2 {
        let received = publishing::upload_stream(
            &app,
            &agent,
            upload_id,
            axum::body::Body::from(data.clone()),
        )
        .await
        .unwrap();
        assert_eq!(received["received_chunks"], json!([0, 1]));
    }
    call(
        &app,
        &agent,
        "seal_upload",
        json!({"operation_id":Uuid::new_v4(),"upload_id":upload_id}),
    )
    .await
    .unwrap();
    let replace = json!({"operation_id":Uuid::new_v4(),"page_id":id(9),"expected_active_version":1,"upload_id":upload_id});
    assert!(call(&app, &agent, "create_version", replace).await.is_err());
    let replace = json!({"operation_id":Uuid::new_v4(),"page_id":published["page_id"],"expected_active_version":1,"upload_id":upload_id});
    let uploaded = call(&app, &agent, "create_version", replace).await.unwrap();
    assert_eq!(uploaded["status"], "saved");
    assert_eq!(uploaded["version_no"], 2);
    assert_eq!(uploaded["active_version"], 1);
    assert_eq!(uploaded["manifest_hash"], published["manifest_hash"]);
    assert_eq!(history(&app, &owner, &published).await.len(), 2);
    // Wrong bytes cannot be sealed even with valid length and entry point.
    let invalid = call(&app, &agent, "start_upload", begin()).await.unwrap();
    let bad_id = parse(&invalid["upload_id"]).unwrap();
    data[0] = b'F';
    publishing::upload_stream(&app, &agent, bad_id, axum::body::Body::from(data.clone()))
        .await
        .unwrap();
    assert_eq!(
        call(
            &app,
            &agent,
            "seal_upload",
            json!({"operation_id":Uuid::new_v4(),"upload_id":bad_id})
        )
        .await
        .unwrap_err()
        .status,
        400
    );
    sqlx::query("UPDATE uploads SET expires_at=clock_timestamp()-interval '1 minute' WHERE id=$1")
        .bind(bad_id)
        .execute(&app.pool)
        .await
        .unwrap();
    assert_eq!(
        call(&app, &agent, "get_upload", json!({"upload_id":bad_id}))
            .await
            .unwrap_err()
            .code,
        "upload_expired"
    );
}

#[tokio::test]
async fn invalid_packages_never_create_pages_or_versions() {
    let (pg, app, _, agent) = setup().await;
    let package_count = || async {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM items")
            .fetch_one(&pg.runtime)
            .await
            .unwrap()
    };
    let before = package_count().await;
    for invalid in [
        json!([{"path":"index.html","text":"a","data_base64":"YQ=="}]),
        json!([{"path":"index.html","data_base64":"/w=="}]),
        json!([{"path":"index.html","text":"a"},{"path":"index.html","text":"b"}]),
        json!([{"path":"index.html","text":"x".repeat(49153)}]),
        json!([{"path":"index.html","text":"a"},{"path":"keystore.pfx","data_base64":"QQ=="}]),
        json!([{"path":"index.html","text":"a"},{"path":"./image.png","data_base64":"!"}]),
        json!([{"path":"file.html","text":"a"}]),
    ] {
        let mut bad = create("Invalid");
        bad["files"] = invalid;
        assert!(call(&app, &agent, "create_page", bad).await.is_err());
    }
    assert_eq!(before, package_count().await);
}

#[tokio::test]
async fn streaming_transfer_handles_interruptions_retries_and_bounded_length() {
    use axum::body::Body;
    use futures_util::stream;
    let (_pg, app, _, agent) = setup().await;
    let batch = 16 * publishing::CHUNK_SIZE;
    let data = vec![b'a'; 2 * batch];
    let metadata =
        json!([{"path":"index.html","size":data.len(),"sha256":hex::encode(digest(&data))}]);
    let request = json!({"operation_id":Uuid::new_v4(),"project_id":id(6),"manifest":metadata});
    let start = call(&app, &agent, "start_upload", request).await.unwrap();
    let id: Uuid = parse(&start["upload_id"]).unwrap();
    let send = |body| publishing::upload_stream(&app, &agent, id, body);
    let seal = || json!({"operation_id":Uuid::new_v4(),"upload_id":id});
    let short = vec![b'a'; batch + 100];
    assert_eq!(send(Body::from(short)).await.unwrap_err().status, 400);
    let remaining = call(&app, &agent, "get_upload", json!({"upload_id":id}))
        .await
        .unwrap();
    assert_eq!(
        remaining["received_chunks"],
        json!((0..16).collect::<Vec<i32>>())
    );
    let interrupted = Body::from_stream(stream::iter(vec![
        Ok(data.clone()),
        Err(std::io::Error::other("interrupted")),
    ]));
    assert!(send(interrupted).await.is_err());
    let long = Body::from_stream(stream::iter(vec![
        Ok::<_, std::io::Error>(data.clone()),
        Ok(vec![b'a']),
    ]));
    assert_eq!(send(long).await.unwrap_err().status, 400);
    assert_eq!(
        call(&app, &agent, "seal_upload", seal())
            .await
            .unwrap_err()
            .code,
        "upload_incomplete"
    );
    let split = data
        .chunks(25001)
        .map(|chunk| Ok::<_, std::io::Error>(chunk.to_vec()))
        .collect::<Vec<_>>();
    let sent = send(Body::from_stream(stream::iter(split))).await.unwrap();
    assert_eq!(
        sent["received_chunks"],
        json!((0..32).collect::<Vec<i32>>())
    );
    let sealed = call(&app, &agent, "seal_upload", seal()).await.unwrap();
    assert_eq!(send(Body::from(data.clone())).await.unwrap(), sealed);
    let conflicting = Body::from(vec![b'b'; data.len()]);
    assert_eq!(send(conflicting).await.unwrap_err().code, "chunk_conflict");
}

#[tokio::test]
async fn per_user_staging_quota_is_reserved_before_transfer_across_credentials() {
    let (_pg, app, owner, agent) = setup().await;
    let bytes = 1024 * 1024;
    let large = json!([
        {"path":"a.png","size":10*bytes,"sha256":"a".repeat(64)},
        {"path":"b.png","size":10*bytes,"sha256":"b".repeat(64)},
        {"path":"index.html","size":5*bytes,"sha256":"c".repeat(64)}
    ]);
    let small = json!([{"path":"index.html","size":1,"sha256":"d".repeat(64)}]);
    let reserve = |manifest: &Value| json!({"operation_id":Uuid::new_v4(),"project_id":id(6),"manifest":manifest});
    for _ in 0..10 {
        call(&app, &agent, "start_upload", reserve(&large))
            .await
            .unwrap();
    }
    assert_eq!(
        call(&app, &owner, "start_upload", reserve(&large))
            .await
            .unwrap_err()
            .code,
        "upload_quota"
    );
    for _ in 0..5 {
        call(&app, &owner, "start_upload", reserve(&small))
            .await
            .unwrap();
    }
    let (left, right) = tokio::join!(
        call(&app, &owner, "start_upload", reserve(&small)),
        call(&app, &agent, "start_upload", reserve(&small))
    );
    assert_ne!(left.is_ok(), right.is_ok());
    assert_eq!(left.err().or(right.err()).unwrap().code, "upload_quota");
}

#[tokio::test]
async fn concurrent_uploads_with_overlapping_reordered_digests_pin_cleanly() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use std::sync::Arc;
    use tokio::sync::Barrier;

    let (pg, app, owner, _agent) = setup().await;
    // Create four distinct users, credentials, and projects so concurrent
    // version writes never serialize on a shared user rate lock or project lock
    // before reaching Prepared::pin().
    let mut actors = Vec::with_capacity(4);
    let mut projects = Vec::with_capacity(4);
    for i in 0..4usize {
        let user_id = Uuid::new_v4();
        let cred_id = Uuid::new_v4();
        let project_id = Uuid::new_v4();
        sqlx::query("INSERT INTO principals(id,kind,display_name) VALUES($1,'user',$2)")
            .bind(user_id)
            .bind(format!("Publisher {i}"))
            .execute(&pg.runtime)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO users(id,administrator,local_login,password_hash)
             VALUES($1,false,$2,'test-only')",
        )
        .bind(user_id)
        .bind(format!("pub{i}"))
        .execute(&pg.runtime)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO credentials(id,user_id,kind,label,secret_hash,security_version,csrf_hash,expires_at)
             VALUES($1,$2,'session',$3,sha256($4::bytea),1,sha256($5::bytea),now()+interval '1 hour')",
        )
        .bind(cred_id)
        .bind(user_id)
        .bind(format!("Browser {i}"))
        .bind(format!("pub-secret-{i}").into_bytes())
        .bind(format!("pub-csrf-{i}").into_bytes())
        .execute(&pg.runtime)
        .await
        .unwrap();
        sqlx::query("INSERT INTO projects(id,name,owner_id,shared) VALUES($1,$2,$3,false)")
            .bind(project_id)
            .bind(format!("Concurrent {i}"))
            .bind(user_id)
            .execute(&pg.runtime)
            .await
            .unwrap();
        actors.push(Actor {
            user_id,
            credential_id: cred_id,
            session: true,
            oauth: None,
            multi_user: true,
            admin: false,
            scopes: Vec::new(),
            projects: Vec::new(),
            login_at: jiff::Timestamp::now().into(),
        });
        projects.push(project_id);
    }

    // Pre-seed two shared blobs so concurrent batches mix existing and new digests.
    let shared_a = b"<h1>Shared pre-existing index</h1>".to_vec();
    let shared_b = b"body { color: #222; }".to_vec();
    let seed = json!({
        "operation_id": Uuid::new_v4(),
        "project_id": id(6),
        "title": "Seeded blobs",
        "files": [
            {"path": "index.html", "data_base64": STANDARD.encode(&shared_a)},
            {"path": "style.css", "data_base64": STANDARD.encode(&shared_b)}
        ]
    });
    call(&app, &owner, "create_page", seed).await.unwrap();

    // Run three synchronized rounds directly against publishing::run in independent
    // transactions with NO operations::run deadlock retry loop.
    let orders = [
        vec![0, 1, 2, 3, 4, 5, 6, 7],
        vec![7, 6, 5, 4, 3, 2, 1, 0],
        vec![3, 7, 1, 5, 0, 6, 2, 4],
        vec![4, 2, 6, 0, 5, 1, 7, 3],
    ];
    let mut expected_digests = vec![digest(&shared_a), digest(&shared_b)];
    for round in 0..3usize {
        let overlap: Vec<Vec<u8>> = (0..8)
            .map(|i| {
                format!(
                    "round-{round}-overlapping-blob-{i}-{}",
                    "x".repeat(4096 + i * 137)
                )
                .into_bytes()
            })
            .collect();
        for blob in &overlap {
            expected_digests.push(digest(blob));
        }
        let barrier = Arc::new(Barrier::new(4));
        let mut tasks = Vec::with_capacity(4);
        for slot in 0..4usize {
            let unique = format!("round-{round}-unique-{slot}").into_bytes();
            expected_digests.push(digest(&unique));
            let mut files = vec![
                json!({"path": "index.html", "data_base64": STANDARD.encode(&shared_a)}),
                json!({"path": "style.css", "data_base64": STANDARD.encode(&shared_b)}),
                json!({"path": "unique.txt", "data_base64": STANDARD.encode(&unique)}),
            ];
            for (pos, &idx) in orders[slot].iter().enumerate() {
                files.push(json!({
                    "path": format!("asset-{pos}.txt"),
                    "data_base64": STANDARD.encode(&overlap[idx]),
                }));
            }
            let input = json!({
                "operation_id": Uuid::new_v4(),
                "project_id": projects[slot],
                "title": format!("Round {round} Order {slot}"),
                "files": files,
            });
            let app = app.clone();
            let pool = pg.runtime.clone();
            let who = actors[slot].clone();
            let barrier = barrier.clone();
            tasks.push(tokio::spawn(async move {
                let prepared = publishing::prepare(&app, &who, "create_page", &input)
                    .await
                    .expect("prepare");
                let mut tx = pool.begin().await.expect("begin tx");
                barrier.wait().await;
                let res = publishing::run(&app, &mut tx, &who, "create_page", &input, prepared)
                    .await
                    .expect("concurrent overlapping pin must succeed without deadlock or retry");
                tx.commit().await.expect("commit tx");
                res
            }));
        }
        for task in tasks {
            let page = task.await.expect("join task");
            assert_eq!(page["status"], "saved");
            assert_eq!(page["version_no"], 1);
            assert_eq!(page["activation_no"], 0);
            assert!(page["submission_id"].is_string());
            assert!(page["manifest_hash"].is_string());
        }
    }
    let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM blobs WHERE digest = ANY($1)")
        .bind(&expected_digests)
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(stored as usize, expected_digests.len());
}
