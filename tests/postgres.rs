#[path = "support/postgres.rs"]
mod fixture;

use fixture::Postgres;
use pages::{App, auth, execute, postgres};
use serde_json::json;

#[tokio::test]
async fn migration_and_constraints() {
    let pg = Postgres::new().await;
    postgres::verify_owner(&pg.owner).await.unwrap();
    postgres::migrate(&pg.owner).await.unwrap();
    assert!(postgres::ready(&pg.runtime).await);
    assert!(
        !sqlx::query_scalar::<_, bool>("SELECT allow_api_tokens FROM site")
            .fetch_one(&pg.runtime)
            .await
            .unwrap()
    );
    assert!(postgres::verify(&pg.owner).await.is_err());
    assert!(postgres::migrate(&pg.runtime).await.is_err());
    // Bootstrap assertions include the deliberately owner-only mode change.
    // Repeat the remaining checks with the actual service grants.
    let all = include_str!("../design/checks.sql");
    check_negatives(&pg.owner, all, 41).await;
    sqlx::query("UPDATE site SET multi_user=true")
        .execute(&pg.owner)
        .await
        .unwrap();
    let checks = &all[all.find("DO $microsoft$").unwrap()..];
    check_negatives(
        &pg.runtime,
        &format!("BEGIN; SET LOCAL search_path=pages,pg_temp; {checks}"),
        39,
    )
    .await;
}

async fn check_negatives(pool: &PgPool, script: &str, expected: i32) {
    // Count actual handler executions including both bounds of every timer loop.
    let mut connection = pool.acquire().await.unwrap();
    let counted = script
        .trim_end()
        .strip_suffix("ROLLBACK;")
        .unwrap()
        .replacen("BEGIN;", "BEGIN; SET LOCAL pages.negative_count='0';", 1)
        .replace(
            "THEN NULL;",
            "THEN PERFORM set_config('pages.negative_count',
            (current_setting('pages.negative_count')::int+1)::text,true);",
        );
    sqlx::raw_sql(sqlx::AssertSqlSafe(counted))
        .execute(&mut *connection)
        .await
        .unwrap();
    let actual: i32 = sqlx::query_scalar("SELECT current_setting('pages.negative_count')::int")
        .fetch_one(&mut *connection)
        .await
        .unwrap();
    sqlx::query("ROLLBACK")
        .execute(&mut *connection)
        .await
        .unwrap();
    assert_eq!(actual, expected);
}

use sqlx::PgPool;
use uuid::Uuid;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

async fn seed(pg: &Postgres) {
    sqlx::query("UPDATE site SET multi_user = true")
        .execute(&pg.owner)
        .await
        .unwrap();
    sqlx::raw_sql(include_str!("support/content.sql"))
        .execute(&pg.runtime)
        .await
        .unwrap();
    postgres::verify(&pg.runtime).await.unwrap();
}

async fn denied(pool: &PgPool, statement: &'static str) {
    let err = sqlx::query(statement).execute(pool).await.unwrap_err();
    assert_eq!(
        err.as_database_error().unwrap().code().as_deref(),
        Some("42501"),
        "{statement}: {err}"
    );
}

#[tokio::test]
async fn runtime_privileges_and_schema_drift() {
    let pg = Postgres::new().await;
    seed(&pg).await;
    let db = &pg.runtime;
    let encrypted: bool =
        sqlx::query_scalar("SELECT ssl FROM pg_stat_ssl WHERE pid=pg_backend_pid()")
            .fetch_one(db)
            .await
            .unwrap();
    assert!(encrypted);
    let insecure = pg.runtime_url.replace("verify-full", "require");
    assert!(postgres::connect(&insecure).await.is_err());
    // The HTTP workers share these counters across separate sessions.
    sqlx::query("INSERT INTO rate_windows VALUES (sha256('login'), now(), 1)")
        .execute(db)
        .await
        .unwrap();
    let mut first = db.acquire().await.unwrap();
    sqlx::query("UPDATE rate_windows SET attempts=attempts+1 WHERE bucket=sha256('login')")
        .execute(&mut *first)
        .await
        .unwrap();
    let attempts: i32 = sqlx::query_scalar(
        "DELETE FROM rate_windows WHERE bucket=sha256('login') RETURNING attempts",
    )
    .fetch_one(db)
    .await
    .unwrap();
    assert_eq!(attempts, 2);
    drop(first);
    for denied_sql in [
        "SET ROLE pages_owner",
        "SET ROLE pages_maintenance",
        "CREATE TABLE pages.bad(id int)",
        "SELECT * FROM schema_migrations",
        "DELETE FROM installed_schema",
        "SELECT * FROM recovery_operators",
        "DELETE FROM recovery_operators",
        "UPDATE recovery_operators SET disabled_at=NULL",
        "INSERT INTO recovery_operators DEFAULT VALUES",
        "UPDATE site SET multi_user=false",
        "UPDATE users SET ever_administrator=false",
        "UPDATE package_files SET path='different.html'",
        "DELETE FROM package_files",
        "UPDATE blobs SET bytes='changed'::bytea",
        "DELETE FROM blobs",
        "UPDATE packages SET manifest_hash=sha256('different'::bytea)",
        "UPDATE submissions SET package_id=gen_random_uuid()",
        "UPDATE submissions SET submitted_at=now()",
        "UPDATE submissions SET base_version=NULL",
        "UPDATE submissions SET base_activation=2",
        "UPDATE activations SET version_no=2",
        "DELETE FROM activations",
        "UPDATE publications SET version_no=42",
        "DELETE FROM publications",
        "DELETE FROM submissions",
        "DELETE FROM items",
        "UPDATE items SET project_id=gen_random_uuid()",
        "UPDATE share_links SET snapshot_no=NULL",
        "DELETE FROM receipts",
        "UPDATE view_tickets SET page_id=gen_random_uuid()",
        "DELETE FROM audit_events",
        "UPDATE audit_events SET details='{}'",
        "DELETE FROM audit_project_impact",
        "UPDATE audit_project_impact SET project_id=gen_random_uuid()",
        "UPDATE recovery_requests SET state='applied'",
        "SELECT active_session(gen_random_uuid(),false)",
        "INSERT INTO purge_confirmations DEFAULT VALUES",
        "DELETE FROM purge_confirmations",
        "SELECT reason FROM recovery_requests",
    ] {
        denied(db, denied_sql).await;
    }
    sqlx::query("ALTER TABLE submissions DISABLE TRIGGER version_transition")
        .execute(&pg.owner)
        .await
        .unwrap();
    assert!(postgres::verify(db).await.is_err());
    sqlx::query("ALTER TABLE submissions ENABLE TRIGGER version_transition")
        .execute(&pg.owner)
        .await
        .unwrap();
    postgres::verify(db).await.unwrap();
    sqlx::query(
        "UPDATE schema_migrations SET checksum = sha256('tampered'::bytea) WHERE version=3",
    )
    .execute(&pg.owner)
    .await
    .unwrap();
    assert!(postgres::verify(db).await.is_err());
    assert!(postgres::migrate(&pg.owner).await.is_err());
}

async fn role(pool: &PgPool, person: u128, project: u128, item: Option<u128>) -> i32 {
    sqlx::query_scalar("SELECT item_role($1,$2,$3)")
        .bind(id(person))
        .bind(id(project))
        .bind(item.map(id))
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn transfer(pool: &PgPool) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT transfer_subtree($1,$2,$3,$4,NULL,1,1,1,1,1)")
        .bind(id(4))
        .bind(id(8))
        .bind(id(6))
        .bind(id(7))
        .fetch_one(pool)
        .await
}

async fn prep(pool: &PgPool, tree: i64, handle: &str) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT prepare_purge($1,$2,$3,sha256($4))")
        .bind(id(4))
        .bind(id(7))
        .bind(tree)
        .bind(handle.as_bytes())
        .fetch_one(pool)
        .await
}

async fn purge(pool: &PgPool, handle: &str) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT purge_trash($1,$2,sha256($3))")
        .bind(id(4))
        .bind(id(7))
        .bind(handle.as_bytes())
        .fetch_one(pool)
        .await
}

async fn count(pool: &PgPool, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(pool).await.unwrap()
}

async fn trash(pool: &PgPool, project: u128, root: u128, members: &[u128]) -> Uuid {
    let mut tx = pool.begin().await.unwrap();
    let batch: Uuid = sqlx::query_scalar(
        "INSERT INTO trash_batches(project_id,root_id,trashed_by)
        VALUES ($1,$2,$3) RETURNING id",
    )
    .bind(id(project))
    .bind(id(root))
    .bind(id(1))
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    let ids: Vec<_> = members.iter().copied().map(id).collect();
    sqlx::query("UPDATE items SET trash_id=$1 WHERE id=ANY($2)")
        .bind(batch)
        .bind(ids)
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    batch
}

async fn browser(db: &PgPool) -> (App, pages::Actor) {
    let app = App::test(db.clone());
    let mut headers = axum::http::HeaderMap::new();
    headers.insert("cookie", "__Host-pages=browser".parse().unwrap());
    let actor = auth::authenticate(&app, &headers, false, "/api/v1")
        .await
        .unwrap();
    (app, actor)
}

#[tokio::test]
async fn editor_transfer_and_confirmed_purge() {
    let pg = Postgres::new().await;
    seed(&pg).await;
    let db = &pg.runtime;
    assert_eq!(role(db, 1, 6, None).await, 4);
    assert_eq!(role(db, 2, 6, None).await, 0);
    assert_eq!(role(db, 2, 6, Some(9)).await, 3);
    assert_eq!(role(db, 2, 6, Some(10)).await, 0);
    let (app, owner) = browser(db).await;
    let mut last = None::<Uuid>;
    let mut manifest = serde_json::Value::Null;
    for _ in 0..3 {
        let mut input = json!({"operation_id":Uuid::new_v4(),"page_id":id(9),"expected_active_version":1,
            "files":[{"path":"index.html","text":"<h1>Common content</h1>"}]});
        if let Some(prior) = last {
            input["replaces_submission_id"] = json!(prior);
        }
        let draft = execute(&app, &owner, "editor_save", input).await.unwrap();
        assert_eq!(draft["status"], "working");
        assert!(transfer(db).await.is_err());
        if let Some(replaced) = last {
            // The database also rejects a competing successor to this draft.
            let duplicate = sqlx::query("INSERT INTO submissions
                (page_id,package_id,base_version,base_activation,submitted_by,state,replaces_submission_id)
                VALUES ($1,$2,1,1,$3,'working',$4)")
                .bind(id(9)).bind(id(11)).bind(id(4)).bind(replaced)
                .execute(db).await.unwrap_err();
            assert_eq!(
                duplicate.as_database_error().unwrap().code().as_deref(),
                Some("23505")
            );
        }
        last = Some(serde_json::from_value(draft["submission_id"].clone()).unwrap());
        manifest = draft["manifest_hash"].clone();
    }
    let draft = last.unwrap();
    let illegal = sqlx::query("UPDATE submissions SET state='activated',version_no=2 WHERE id=$1")
        .bind(draft)
        .execute(db)
        .await
        .unwrap_err();
    assert_eq!(
        illegal.as_database_error().unwrap().code().as_deref(),
        Some("23514")
    );
    let saved=execute(&app,&owner,"editor_version",json!({
        "operation_id":Uuid::new_v4(),"submission_id":draft,"manifest_hash":manifest,"activate":false
    })).await.unwrap();
    assert_eq!(saved["version_no"], 2);
    assert!(transfer(db).await.is_err());
    let discarded = execute(
        &app,
        &owner,
        "discard_version",
        json!({
            "operation_id":Uuid::new_v4(),"submission_id":draft
        }),
    )
    .await
    .unwrap();
    assert_eq!(discarded["status"], "discarded");
    assert_eq!(
        count(
            db,
            "SELECT count(*) FROM submissions WHERE version_no IS NOT NULL AND state='discarded'"
        )
        .await,
        1
    );
    assert_eq!(
        count(
            db,
            "SELECT count(*) FROM submissions WHERE version_no IS NULL AND state='discarded'"
        )
        .await,
        2
    );
    let receipts = count(
        db,
        "SELECT count(*) FROM receipts WHERE item_id='00000000-0000-0000-0000-000000000009'",
    )
    .await;
    let events = count(db, "SELECT count(*) FROM audit_events").await;
    assert_eq!(receipts, 6);
    assert_eq!(events, 6);
    let prior = trash(db, 6, 9, &[9]).await;
    assert!(transfer(db).await.is_err());
    sqlx::query("UPDATE items SET trash_id=NULL WHERE trash_id=$1")
        .bind(prior)
        .execute(db)
        .await
        .unwrap();
    sqlx::query("UPDATE trash_batches SET restored_at=now() WHERE id=$1")
        .bind(prior)
        .execute(db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO uploads(credential_id,user_id,project_id,target_page_id,parent_id,manifest,manifest_hash,
         total_bytes,expires_at,sealed_at,consumed_by)
         VALUES ($1,$2,$3,NULL,$4,'[]',sha256('new'::bytea),1,now()+interval '10 minutes',NULL,NULL),
         ($1,$2,$3,$5,NULL,'[]',sha256('old'::bytea),1,now()-interval '1 minute',NULL,NULL),
         ($1,$2,$3,NULL,NULL,'[]',sha256('used'::bytea),1,now()+interval '10 minutes',now(),$6)")
        .bind(id(5)).bind(id(1)).bind(id(6)).bind(id(8)).bind(id(9)).bind(id(12))
        .execute(db).await.unwrap();
    assert!(transfer(db).await.is_err());
    sqlx::query(
        "UPDATE uploads SET expires_at=now()-interval '1 minute' WHERE parent_id IS NOT NULL",
    )
    .execute(db)
    .await
    .unwrap();
    // A name collision occurs after all deletion steps inside the function.
    let conflict: Uuid = sqlx::query_scalar(
        "INSERT INTO items(project_id,created_by,title,title_key,listed,kind)
        VALUES ($1,$2,'Guides','guides',true,'folder') RETURNING id",
    )
    .bind(id(7))
    .bind(id(1))
    .fetch_one(db)
    .await
    .unwrap();
    let err = transfer(db).await.unwrap_err();
    assert_eq!(
        err.as_database_error().unwrap().code().as_deref(),
        Some("23505"),
        "{err:?}"
    );
    assert_eq!(count(db, "SELECT count(*) FROM uploads").await, 3);
    assert_eq!(
        count(
            db,
            "SELECT count(*) FROM share_links WHERE revoked_at IS NULL"
        )
        .await,
        1
    );
    sqlx::query("UPDATE items SET title='Other', title_key='other' WHERE id=$1")
        .bind(conflict)
        .execute(db)
        .await
        .unwrap();
    assert_eq!(transfer(db).await.unwrap(), 2);
    assert_eq!(role(db, 2, 7, Some(9)).await, 1);
    assert_eq!(count(db, "SELECT count(*) FROM uploads").await, 0);
    assert_eq!(count(db, "SELECT count(*) FROM view_tickets").await, 0);
    assert_eq!(
        count(
            db,
            "SELECT count(*) FROM share_links WHERE revoked_at IS NULL"
        )
        .await,
        0
    );
    for table in ["receipts", "trash_batches"] {
        let current: Uuid = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT project_id FROM {table}"
        )))
        .fetch_one(db)
        .await
        .unwrap();
        assert_eq!(current, id(7));
    }
    let old: Uuid = sqlx::query_scalar("SELECT project_id FROM audit_events")
        .fetch_one(db)
        .await
        .unwrap();
    assert_eq!(old, id(6));
    sqlx::query("INSERT INTO withdrawals(package_id,withdrawn_by,reason) VALUES($1,$2,'Retired')")
        .bind(id(11))
        .bind(id(1))
        .execute(db)
        .await
        .unwrap();
    trash(db, 7, 8, &[8, 9]).await;
    assert_eq!(role(db, 1, 7, Some(9)).await, 0);
    assert!(prep(db, 2, "disabled").await.is_err());
    sqlx::query("UPDATE site SET allow_empty_trash=true")
        .execute(db)
        .await
        .unwrap();
    assert_eq!(prep(db, 2, "stale").await.unwrap(), 1);
    sqlx::query("UPDATE projects SET tree_version=tree_version+1 WHERE id=$1")
        .bind(id(7))
        .execute(db)
        .await
        .unwrap();
    assert!(purge(db, "stale").await.is_err());
    assert_eq!(prep(db, 3, "confirm").await.unwrap(), 1);
    let mut interrupted = db.begin().await.unwrap();
    let removed: i64 = sqlx::query_scalar("SELECT purge_trash($1,$2,sha256($3))")
        .bind(id(4))
        .bind(id(7))
        .bind(b"confirm".as_slice())
        .fetch_one(&mut *interrupted)
        .await
        .unwrap();
    assert_eq!(removed, 2);
    interrupted.rollback().await.unwrap();
    assert_eq!(count(db, "SELECT count(*) FROM items").await, 4);
    assert_eq!(purge(db, "confirm").await.unwrap(), 2);
    assert!(purge(db, "confirm").await.is_err());
    assert_eq!(count(db, "SELECT expire_purge_confirmations(100)").await, 0);
    sqlx::query("UPDATE purge_confirmations SET expires_at=now()-interval '1 minute'")
        .execute(&pg.owner)
        .await
        .unwrap();
    assert_eq!(count(db, "SELECT expire_purge_confirmations(1)").await, 1);
    assert_eq!(count(db, "SELECT expire_purge_confirmations(100)").await, 1);
    assert_eq!(count(db, "SELECT expire_purge_confirmations(100)").await, 0);
    assert_eq!(count(db, "SELECT count(*) FROM publications").await, 1);
    assert_eq!(count(db, "SELECT count(*) FROM items").await, 2);
    assert_eq!(count(db, "SELECT count(*) FROM audit_events").await, events);
    assert_eq!(count(db, "SELECT count(*) FROM activations").await, 1);
    assert_eq!(count(db, "SELECT count(*) FROM submissions").await, 1);
    assert_eq!(
        count(
            db,
            "SELECT count(*) FROM receipts WHERE item_id IS NULL
        AND submission_id IS NULL AND result='{\"status\":\"removed\"}'::jsonb"
        )
        .await,
        receipts
    );
    // Only the unrelated project still references the common digest.
    assert_eq!(count(db, "SELECT collect_blobs(10)").await, 0);
    sqlx::query("UPDATE blobs SET created_at=now()-interval '2 hours'")
        .execute(&pg.owner)
        .await
        .unwrap();
    assert_eq!(count(db, "SELECT collect_blobs(10)").await, 1);
    assert_eq!(count(db, "SELECT count(*) FROM blobs").await, 1);
    assert_eq!(count(db, "SELECT collect_blobs(10)").await, 0);
    postgres::verify(db).await.unwrap();
}

async fn wait_for_blocked(db: &PgPool, waiter: i32) {
    tokio::time::timeout(std::time::Duration::from_secs(3), async {
        loop {
            let blocked: bool = sqlx::query_scalar("SELECT cardinality(pg_blocking_pids($1))>0")
                .bind(waiter)
                .fetch_one(db)
                .await
                .unwrap();
            if blocked {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn concurrent_activations_serialize_at_head_and_keep_the_projection_consistent() {
    let pg = Postgres::new().await;
    seed(&pg).await;
    let db = &pg.runtime;
    sqlx::query("UPDATE site SET index_text=true")
        .execute(&pg.owner)
        .await
        .unwrap();
    let (app, actor) = browser(db).await;
    let version = execute(
        &app,
        &actor,
        "create_version",
        json!({
            "operation_id":Uuid::new_v4(),"page_id":id(9),"expected_active_version":1,
            "files":[{"path":"index.html","text":"<h1>Updated atlas</h1>"}]
        }),
    )
    .await
    .unwrap();
    assert_eq!(version["status"], "saved");
    assert_eq!(version["version_no"], 2);
    // Force overlapping real requests. The page row remains locked until
    // both independent database sessions have reached a lock in the write.
    let mut gate = pg.owner.begin().await.unwrap();
    sqlx::query("SELECT active_version FROM page_heads WHERE page_id=$1 FOR UPDATE")
        .bind(id(9))
        .execute(&mut *gate)
        .await
        .unwrap();
    let mut requests = Vec::new();
    for _ in 0..2 {
        let actor = actor.clone();
        let app = App::test(
            postgres::connect_with_limit(&pg.runtime_url, 1)
                .await
                .unwrap(),
        );
        let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&app.pool)
            .await
            .unwrap();
        let attempt = tokio::spawn(async move {
            execute(&app,&actor,"activate_version",json!({
                "operation_id":Uuid::new_v4(),"page_id":id(9),"version_no":2,"expected_activation":1
            })).await
        });
        wait_for_blocked(db, pid).await;
        requests.push(attempt);
    }
    gate.commit().await.unwrap();
    let mut winner = 0;
    let mut conflict = 0;
    for request in requests {
        match request.await.unwrap() {
            Ok(receipt) => {
                assert_eq!(receipt["activation_no"], 2);
                assert_eq!(receipt["active_version"], 2);
                winner += 1;
            }
            Err(error) => {
                assert_eq!(error.status.as_u16(), 409);
                assert_eq!(error.code, "activation_conflict");
                conflict += 1;
            }
        }
    }
    assert_eq!((winner, conflict), (1, 1));
    assert_eq!(
        count(db, "SELECT count(*) FROM publications WHERE version_no=2").await,
        1
    );
    assert_eq!(
        count(db, "SELECT count(*) FROM activations WHERE activation_no=2").await,
        1
    );
    assert_eq!(
        count(
            db,
            "SELECT count(*) FROM receipts WHERE action='activate_version'"
        )
        .await,
        1
    );
    assert_eq!(
        count(
            db,
            "SELECT count(*) FROM audit_events WHERE event='activate_version'"
        )
        .await,
        1
    );
    // A stale body projection cannot survive even a deferred transaction.
    let mut tx = db.begin().await.unwrap();
    sqlx::query("UPDATE page_text SET version_no=1")
        .execute(&mut *tx)
        .await
        .unwrap();
    assert!(tx.commit().await.is_err());
    assert_eq!(count(db, "SELECT version_no FROM page_text").await, 2);
}

#[tokio::test]
async fn orphan_collection_respects_claims_and_reinsertion() {
    let pg = Postgres::new().await;
    seed(&pg).await;
    let db = &pg.runtime;
    let bytes = b"new submission".as_slice();
    let sha = pages::digest(bytes);
    sqlx::query(
        "INSERT INTO blobs(digest,bytes,created_at) VALUES($1,$2,now()-interval '2 hours')",
    )
    .bind(&sha)
    .bind(bytes)
    .execute(&pg.owner)
    .await
    .unwrap();
    sqlx::query("INSERT INTO uploads(credential_id,user_id,project_id,manifest,manifest_hash,total_bytes,expires_at)
        VALUES ($1,$2,$3,$4,$5,14,now()+interval '10 minutes')")
        .bind(id(5)).bind(id(1)).bind(id(6))
        .bind(serde_json::json!([{"path":"index.html","size":14,"sha256":hex::encode(&sha)}]))
        .bind(&sha).execute(db).await.unwrap();
    assert_eq!(count(db, "SELECT collect_blobs(20)").await, 0);
    sqlx::query("DELETE FROM uploads")
        .execute(db)
        .await
        .unwrap();
    let mut submitting = db.begin().await.unwrap();
    assert!(
        sqlx::query_scalar::<_, bool>("SELECT pin_blob($1)")
            .bind(&sha)
            .fetch_one(&mut *submitting)
            .await
            .unwrap()
    );
    assert_eq!(count(db, "SELECT collect_blobs(20)").await, 0);
    submitting.rollback().await.unwrap();
    // Opposite ordering. GC takes its lock first. A competing Submit waits
    // on the digest, then observes the removal and relinks verified bytes.
    let mut collector = db.begin().await.unwrap();
    let removed: i64 = sqlx::query_scalar("SELECT collect_blobs(20)")
        .fetch_one(&mut *collector)
        .await
        .unwrap();
    assert_eq!(removed, 1);
    let mut writer = db.begin().await.unwrap();
    let waiter: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *writer)
        .await
        .unwrap();
    let claimed = sha.clone();
    let pin = tokio::spawn(async move {
        let found: bool = sqlx::query_scalar("SELECT pin_blob($1)")
            .bind(claimed)
            .fetch_one(&mut *writer)
            .await
            .unwrap();
        assert!(!found);
        writer
    });
    wait_for_blocked(db, waiter).await;
    collector.commit().await.unwrap();
    let mut writer = pin.await.unwrap();
    sqlx::query("INSERT INTO blobs(digest,bytes) VALUES($1,$2)")
        .bind(&sha)
        .bind(bytes)
        .execute(&mut *writer)
        .await
        .unwrap();
    let package: Uuid = sqlx::query_scalar(
        "INSERT INTO packages(page_id,manifest_hash)
        VALUES ($1,$2) RETURNING id",
    )
    .bind(id(9))
    .bind(&sha)
    .fetch_one(&mut *writer)
    .await
    .unwrap();
    sqlx::query("INSERT INTO package_files(package_id,path,digest,media_type) VALUES($1,'index.html',$2,'text/html')")
        .bind(package).bind(&sha).execute(&mut *writer).await.unwrap();
    sqlx::query("UPDATE packages SET sealed=true WHERE id=$1")
        .bind(package)
        .execute(&mut *writer)
        .await
        .unwrap();
    writer.commit().await.unwrap();
    sqlx::query("UPDATE blobs SET created_at=now()-interval '2 hours'")
        .execute(&pg.owner)
        .await
        .unwrap();
    assert_eq!(count(db, "SELECT collect_blobs(20)").await, 0);
}

#[tokio::test]
async fn committed_receipt_survives_missing_reply() {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};

    let pg = Postgres::new().await;
    seed(&pg).await;
    let (app, actor) = browser(&pg.runtime).await;
    let operation = Uuid::new_v4();
    let input = json!({"operation_id":operation,"title":"Observed once","project_id":id(6)});
    let version = || {
        sqlx::query_scalar::<_, i64>("SELECT tree_version FROM projects WHERE id=$1")
            .bind(id(6))
            .fetch_one(&pg.runtime)
    };
    let before = version().await.unwrap();

    // Only this disposable database has the deferred trigger. It runs after
    // execute has written the folder, receipt and audit, inside COMMIT itself.
    // The second connection controls exactly when the commit can finish.
    sqlx::raw_sql(
        "CREATE FUNCTION pages.hold_commit() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN
            PERFORM pg_advisory_xact_lock(52738,1);
            RETURN NULL;
        END $$;
        CREATE CONSTRAINT TRIGGER hold_commit AFTER INSERT ON audit_events
        DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION pages.hold_commit()",
    )
    .execute(&pg.owner)
    .await
    .unwrap();
    let mut gate = pg.owner.begin().await.unwrap();
    sqlx::query("SELECT pg_advisory_xact_lock(52738,1)")
        .execute(&mut *gate)
        .await
        .unwrap();
    // A private TCP relay forwards opaque TLS records. Drop the first reply to
    // COMMIT after PostgreSQL sends it, without disturbing transport setup.
    let relay = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut target = url::Url::parse(&pg.runtime_url).unwrap();
    let port = target.port().unwrap();
    target
        .set_port(Some(relay.local_addr().unwrap().port()))
        .unwrap();
    let drop_reply = Arc::new(AtomicBool::new(false));
    let ready = drop_reply.clone();
    let relay_task = tokio::spawn(async move {
        let (mut client, _) = relay.accept().await.unwrap();
        let mut server = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let (mut cr, mut cw) = client.split();
        let (mut sr, mut sw) = server.split();
        let mut buf = [0; 8192];
        loop {
            tokio::select! {
                n=cr.read(&mut buf)=> {
                    let n=n.unwrap();
                    assert!(n>0);
                    sw.write_all(&buf[..n]).await.unwrap();
                }
                response=async {
                    let mut data=[0;8192];
                    let n=sr.read(&mut data).await.unwrap();
                    assert!(n>0);
                    data[..n].to_vec()
                } => {
                    if ready.load(Ordering::Acquire) { break; }
                    cw.write_all(&response).await.unwrap();
                }
            }
        }
    });
    let mut unreliable = app.clone();
    unreliable.pool = postgres::connect_with_limit(target.as_str(), 1)
        .await
        .unwrap();
    let waiter: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&unreliable.pool)
        .await
        .unwrap();
    let interrupt = async {
        wait_for_blocked(&pg.runtime, waiter).await;
        let statement: String =
            sqlx::query_scalar("SELECT query FROM pg_stat_activity WHERE pid=$1")
                .bind(waiter)
                .fetch_one(&pg.runtime)
                .await
                .unwrap();
        assert_eq!(statement.trim_end_matches(';'), "COMMIT");
        drop_reply.store(true, Ordering::Release);
        gate.commit().await.unwrap();
    };
    let (first, ()) = tokio::join!(
        execute(&unreliable, &actor, "create_folder", input.clone()),
        interrupt
    );
    relay_task.await.unwrap();
    let error = first.unwrap_err();
    assert_eq!(error.code, "commit_unknown");
    assert_eq!(error.status.as_u16(), 503);
    assert!(error.retryable);
    sqlx::raw_sql("DROP TRIGGER hold_commit ON audit_events; DROP FUNCTION pages.hold_commit()")
        .execute(&pg.owner)
        .await
        .unwrap();
    postgres::verify(&pg.runtime).await.unwrap();

    // Observe the durable result through a separate connection before retrying.
    // Otherwise a first successful write during retry could mask a rollback.
    let stored = execute(
        &app,
        &actor,
        "get_operation",
        json!({"operation_id":operation}),
    )
    .await
    .unwrap();
    assert_eq!(stored["title"], input["title"]);
    let replay = execute(&app, &actor, "create_folder", input.clone())
        .await
        .unwrap();
    assert_eq!(replay, stored);
    let mut changed = input;
    changed["title"] = json!("Different request");
    let mismatch = execute(&app, &actor, "create_folder", changed)
        .await
        .unwrap_err();
    assert_eq!(mismatch.code, "operation_mismatch");
    assert_eq!(version().await.unwrap(), before + 1);
    let folder: Uuid = serde_json::from_value(stored["item_id"].clone()).unwrap();
    let counts: (i64, i64, i64) = sqlx::query_as(
        "SELECT
        (SELECT count(*) FROM items WHERE project_id=$1 AND kind='folder' AND title='Observed once'),
        (SELECT count(*) FROM receipts WHERE operation_id=$2),
        (SELECT count(*) FROM audit_events WHERE operation_id=$2)
        FROM receipts r JOIN audit_events a USING(operation_id,item_id)
        JOIN items i ON i.id=r.item_id AND i.project_id=r.project_id
        WHERE r.project_id=$1 AND r.operation_id=$2 AND r.item_id=$3
            AND a.actor_id=$4 AND r.user_id=a.actor_id AND a.event=r.action
            AND a.event='create_folder' AND i.title='Observed once'",
    )
    .bind(id(6))
    .bind(operation)
    .bind(folder)
    .bind(actor.user_id)
    .fetch_one(&pg.runtime)
    .await
    .unwrap();
    assert_eq!(counts, (1, 1, 1));
}

#[tokio::test]
async fn db_commands_install_verify_and_require_separate_roles() {
    let pg = Postgres::empty().await;
    let command = |action: &str, url: &str, success: bool| {
        let name = if action == "migrate" {
            "PAGES_OWNER_DATABASE_URL"
        } else {
            "DATABASE_URL"
        };
        let result = std::process::Command::new(env!("CARGO_BIN_EXE_pages"))
            .env_clear()
            .env(name, url)
            .args(["db", action])
            .output()
            .unwrap();
        let output = String::from_utf8_lossy(&result.stdout);
        let errors = String::from_utf8_lossy(&result.stderr);
        let address = url::Url::parse(url).unwrap();
        let password = address.password().unwrap();
        assert!(!errors.contains(password) && !output.contains(password));
        assert_eq!(result.status.success(), success, "{output} {errors}");
        if success {
            assert!(output.contains(&format!("schema {} verified", postgres::VERSION)));
        }
    };
    command("verify", &pg.runtime_url, false);
    command("migrate", &pg.runtime_url, false);
    command("migrate", &pg.owner_url, true);
    command("verify", &pg.runtime_url, true);
    command("verify", &pg.owner_url, false);
    command("migrate", &pg.owner_url, true);
    assert_eq!(
        count(&pg.owner, "SELECT count(*) FROM schema_migrations").await,
        postgres::VERSION
    );

    let mut unix = url::Url::parse(&pg.runtime_url).unwrap();
    unix.set_host(Some("localhost")).unwrap();
    unix.set_query(None);
    unix.query_pairs_mut()
        .append_pair("host", pg.cluster.root().to_str().unwrap())
        .append_pair("sslmode", "disable");
    command("verify", unix.as_str(), true);
    let local = postgres::connect(unix.as_str()).await.unwrap();
    let socket: bool = sqlx::query_scalar("SELECT inet_client_addr() IS NULL")
        .fetch_one(&local)
        .await
        .unwrap();
    assert!(socket);
    assert!(
        postgres::options(
            "postgresql://pages_runtime@localhost/pages?host=/run/postgresql&sslmode=disable"
        )
        .is_ok()
    );
    assert!(postgres::options("postgresql://pages_runtime@/pages?host=/run/postgresql").is_err());
    for unsafe_url in [
        "postgresql://pages_runtime@localhost/pages?sslmode=disable",
        "postgresql://pages_runtime@localhost/pages?sslmode=verify-ca",
        "postgresql://pages_runtime@localhost/pages?host=example.org&sslmode=disable",
        "postgresql://pages_runtime@localhost/pages?sslmode=verify-full&options=-c%20role%3Dpages_owner",
    ] {
        assert!(postgres::options(unsafe_url).is_err());
    }
}

#[tokio::test]
async fn consolidated_guard_locks_all_rows_and_fences_concurrent_revocation() {
    let pg = Postgres::new().await;
    seed(&pg).await;
    let login_at: jiff_sqlx::Timestamp =
        sqlx::query_scalar("SELECT authenticated_at FROM credentials WHERE id=$1")
            .bind(id(4))
            .fetch_one(&pg.runtime)
            .await
            .unwrap();
    let actor = pages::Actor {
        user_id: id(1),
        credential_id: id(4),
        session: true,
        oauth: None,
        admin: true,
        multi_user: true,
        scopes: Vec::new(),
        projects: Vec::new(),
        login_at,
    };
    let spec = pages::registry::lookup("create_folder").unwrap();
    let op_id = Uuid::new_v4();
    let adv_key = format!("{}/{}", actor.user_id, op_id);

    // 1. Verify guard holds advisory, site, users, and credentials locks simultaneously.
    let mut held = pg.runtime.begin().await.unwrap();
    pages::operations::guard(
        &mut held,
        &actor,
        spec,
        &serde_json::json!({"operation_id": op_id}),
    )
    .await
    .unwrap();
    let mut probe = pg.runtime.begin().await.unwrap();
    let adv_free: bool =
        sqlx::query_scalar("SELECT pg_try_advisory_xact_lock(hashtextextended($1, 30))")
            .bind(&adv_key)
            .fetch_one(&mut *probe)
            .await
            .unwrap();
    assert!(!adv_free, "guard must hold the operation advisory lock");
    for lock_check in [
        "SELECT singleton FROM site FOR UPDATE NOWAIT",
        "SELECT id FROM users WHERE id='00000000-0000-0000-0000-000000000001' FOR UPDATE NOWAIT",
        "SELECT id FROM credentials WHERE id='00000000-0000-0000-0000-000000000004' FOR UPDATE NOWAIT",
    ] {
        let err = sqlx::query(lock_check)
            .fetch_one(&mut *probe)
            .await
            .unwrap_err();
        assert_eq!(
            err.as_database_error().unwrap().code().as_deref(),
            Some("55P03"),
            "expected NOWAIT lock contention for {lock_check}"
        );
        probe.rollback().await.unwrap();
        probe = pg.runtime.begin().await.unwrap();
    }
    probe.rollback().await.unwrap();
    held.rollback().await.unwrap();

    // 2. Prove lock acquisition sequence: advisory -> site -> users -> credentials.
    // 2a. Holding the advisory key blocks guard() before it locks `site`.
    let op_seq = Uuid::new_v4();
    let adv_seq = format!("{}/{}", actor.user_id, op_seq);
    let mut adv_holder = pg.runtime.begin().await.unwrap();
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 30))")
        .bind(&adv_seq)
        .execute(&mut *adv_holder)
        .await
        .unwrap();
    let mut w1_tx = pg.runtime.begin().await.unwrap();
    let w1_pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *w1_tx)
        .await
        .unwrap();
    let actor1 = actor.clone();
    let w1 = tokio::spawn(async move {
        let res = pages::operations::guard(
            &mut w1_tx,
            &actor1,
            spec,
            &serde_json::json!({"operation_id": op_seq}),
        )
        .await;
        let _ = w1_tx.rollback().await;
        res
    });
    wait_for_blocked(&pg.owner, w1_pid).await;
    let mut site_probe = pg.runtime.begin().await.unwrap();
    sqlx::query("SELECT singleton FROM site FOR UPDATE NOWAIT")
        .fetch_one(&mut *site_probe)
        .await
        .expect("site must not be locked while guard waits on advisory key");
    site_probe.rollback().await.unwrap();
    adv_holder.rollback().await.unwrap();
    w1.await.unwrap().unwrap();

    // 2b. Holding `site FOR UPDATE` blocks guard() before it locks `users`.
    let mut site_holder = pg.runtime.begin().await.unwrap();
    sqlx::query("SELECT singleton FROM site FOR UPDATE")
        .fetch_one(&mut *site_holder)
        .await
        .unwrap();
    let mut w2_tx = pg.runtime.begin().await.unwrap();
    let w2_pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *w2_tx)
        .await
        .unwrap();
    let actor2 = actor.clone();
    let w2 = tokio::spawn(async move {
        let res = pages::operations::guard(
            &mut w2_tx,
            &actor2,
            spec,
            &serde_json::json!({"operation_id": Uuid::new_v4()}),
        )
        .await;
        let _ = w2_tx.rollback().await;
        res
    });
    wait_for_blocked(&pg.owner, w2_pid).await;
    let mut user_probe = pg.runtime.begin().await.unwrap();
    sqlx::query("SELECT id FROM users WHERE id=$1 FOR UPDATE NOWAIT")
        .bind(id(1))
        .fetch_one(&mut *user_probe)
        .await
        .expect("users must not be locked while guard waits on site");
    user_probe.rollback().await.unwrap();
    site_holder.rollback().await.unwrap();
    w2.await.unwrap().unwrap();

    // 3. Holding `users FOR UPDATE` blocks guard() before `credentials`, and a
    // concurrent invalidation + commit causes the fresh READ COMMITTED recheck
    // to reject the credential with 401.
    let mut revoker = pg.runtime.begin().await.unwrap();
    sqlx::query("SELECT id FROM users WHERE id=$1 FOR UPDATE")
        .bind(id(1))
        .fetch_one(&mut *revoker)
        .await
        .unwrap();
    let mut w3_tx = pg.runtime.begin().await.unwrap();
    let w3_pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *w3_tx)
        .await
        .unwrap();
    let w3 = tokio::spawn(async move {
        let res = pages::operations::guard(
            &mut w3_tx,
            &actor,
            spec,
            &serde_json::json!({"operation_id": Uuid::new_v4()}),
        )
        .await;
        let _ = w3_tx.rollback().await;
        res
    });
    wait_for_blocked(&pg.owner, w3_pid).await;
    let mut cred_probe = pg.runtime.begin().await.unwrap();
    sqlx::query("SELECT id FROM credentials WHERE id=$1 FOR UPDATE NOWAIT")
        .bind(id(4))
        .fetch_one(&mut *cred_probe)
        .await
        .expect("credentials must not be locked while guard waits on users");
    cred_probe.rollback().await.unwrap();
    pages::auth::invalidate(&mut revoker, id(1), "test_revoke")
        .await
        .unwrap();
    revoker.commit().await.unwrap();
    let err = w3.await.unwrap().unwrap_err();
    assert_eq!(err.status.as_u16(), 401);
}
