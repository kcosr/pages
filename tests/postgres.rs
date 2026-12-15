#[path = "support/postgres.rs"]
mod fixture;

use fixture::Postgres;
use pages::postgres;

#[tokio::test]
async fn migration_and_constraints() {
    let pg = Postgres::new().await;
    postgres::verify_owner(&pg.owner).await.unwrap();
    postgres::migrate(&pg.owner).await.unwrap();
    assert!(postgres::ready(&pg.runtime).await);
    assert!(postgres::verify(&pg.owner).await.is_err());
    assert!(postgres::migrate(&pg.runtime).await.is_err());
    sqlx::raw_sql(include_str!("../design/checks.sql"))
        .execute(&pg.owner)
        .await
        .unwrap();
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

async fn denied(pool: &PgPool, statement: &str) {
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
    for denied_sql in [
        "SET ROLE pages_owner",
        "SET ROLE pages_maintenance",
        "CREATE TABLE pages.bad(id int)",
        "SELECT * FROM schema_migrations",
        "UPDATE site SET multi_user=false",
        "UPDATE package_files SET path='different.html'",
        "DELETE FROM package_files",
        "UPDATE blobs SET bytes='changed'::bytea",
        "DELETE FROM blobs",
        "UPDATE packages SET manifest_hash=sha256('different'::bytea)",
        "UPDATE submissions SET package_id=gen_random_uuid()",
        "UPDATE submissions SET base_no=NULL",
        "UPDATE submissions SET review_reason=NULL",
        "UPDATE publications SET revision_no=42",
        "DELETE FROM publications",
        "DELETE FROM submissions",
        "DELETE FROM items",
        "UPDATE items SET project_id=gen_random_uuid()",
        "UPDATE share_links SET snapshot_no=NULL",
        "DELETE FROM receipts",
        "UPDATE view_tickets SET page_id=gen_random_uuid()",
        "DELETE FROM audit_events",
        "UPDATE recovery_requests SET state='applied'",
        "SELECT active_session(gen_random_uuid(),false)",
        "INSERT INTO purge_confirmations DEFAULT VALUES",
    ] {
        denied(db, denied_sql).await;
    }
    sqlx::query("ALTER TABLE submissions DISABLE TRIGGER terminal_decision")
        .execute(&pg.owner)
        .await
        .unwrap();
    assert!(postgres::verify(db).await.is_err());
    sqlx::query("ALTER TABLE submissions ENABLE TRIGGER terminal_decision")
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

async fn count(pool: &PgPool, sql: &str) -> i64 {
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

#[tokio::test]
async fn editor_transfer_and_confirmed_purge() {
    let pg = Postgres::new().await;
    seed(&pg).await;
    let db = &pg.runtime;
    assert_eq!(role(db, 1, 6, None).await, 4);
    assert_eq!(role(db, 2, 6, None).await, 0);
    assert_eq!(role(db, 2, 6, Some(9)).await, 3);
    assert_eq!(role(db, 2, 6, Some(10)).await, 0);
    let working = "INSERT INTO submissions(page_id,package_id,base_no,submitted_by,policy_version,
         review_reason,state,replaces_submission_id)
         VALUES ($1,$2,1,$3,1,'editor','working',$4) RETURNING id";
    let mut last = None::<Uuid>;
    for _ in 0..3 {
        let draft: Uuid = sqlx::query_scalar(working)
            .bind(id(9))
            .bind(id(11))
            .bind(id(4))
            .bind(last)
            .fetch_one(db)
            .await
            .unwrap();
        assert!(transfer(db).await.is_err());
        if let Some(replaced) = last {
            let duplicate = sqlx::query(working)
                .bind(id(9))
                .bind(id(11))
                .bind(id(4))
                .bind(replaced)
                .execute(db)
                .await
                .unwrap_err();
            assert_eq!(
                duplicate.as_database_error().unwrap().code().as_deref(),
                Some("23505")
            );
        }
        if last.is_none()
            || count(
                db,
                "SELECT count(*) FROM submissions WHERE state='superseded'",
            )
            .await
                < 2
        {
            sqlx::query("UPDATE submissions SET state='superseded',decided_at=now(),decided_by=$1 WHERE id=$2")
                .bind(id(4)).bind(draft).execute(db).await.unwrap();
        }
        last = Some(draft);
    }
    let draft = last.unwrap();
    let reject =
        "UPDATE submissions SET state='rejected',decided_at=now(),decided_by=$1 WHERE id=$2";
    assert!(
        sqlx::query(reject)
            .bind(id(4))
            .bind(draft)
            .execute(db)
            .await
            .is_err()
    );
    sqlx::query("UPDATE submissions SET state='pending' WHERE id=$1")
        .bind(draft)
        .execute(db)
        .await
        .unwrap();
    assert!(transfer(db).await.is_err());
    sqlx::query(reject)
        .bind(id(4))
        .bind(draft)
        .execute(db)
        .await
        .unwrap();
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
        let current: Uuid = sqlx::query_scalar(&format!("SELECT project_id FROM {table}"))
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
    assert_eq!(count(db, "SELECT count(*) FROM publications").await, 1);
    assert_eq!(count(db, "SELECT count(*) FROM items").await, 2);
    assert_eq!(count(db, "SELECT count(*) FROM audit_events").await, 1);
    assert_eq!(
        count(
            db,
            "SELECT count(*) FROM receipts WHERE item_id IS NULL
        AND submission_id IS NULL AND result='{\"status\":\"removed\"}'::jsonb"
        )
        .await,
        1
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
