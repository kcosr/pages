//! Supply a synthetic future manifest only to the unit-test build. This exercises
//! the same runner and admission checks as an actual upgrade.
use super::fixture::Postgres;
use crate::postgres::{self, migrate_to, migration_manifest, verify_as};
use sqlx::PgPool;
use uuid::Uuid;

async fn count(pool: &PgPool, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(pool).await.unwrap()
}

#[tokio::test]
async fn upgrade_moves_only_abandoned_private_pages_to_trash_once() {
    let pg = Postgres::empty().await;
    migrate_to(&pg.owner, postgres::BASELINE).await.unwrap();
    sqlx::query("UPDATE site SET multi_user=true")
        .execute(&pg.owner)
        .await
        .unwrap();
    sqlx::raw_sql(include_str!("../../tests/support/content.sql"))
        .execute(&pg.runtime)
        .await
        .unwrap();
    // A replaced draft on each page, followed by a final discard, work in
    // progress, a numbered discard and a saved version, respectively.
    sqlx::raw_sql("DO $$
        DECLARE
            project uuid := '00000000-0000-0000-0000-000000000006';
            author uuid := '00000000-0000-0000-0000-000000000001';
            browser uuid := '00000000-0000-0000-0000-000000000004';
            page uuid;
            package uuid;
        BEGIN
            FOR n IN 1..4 LOOP
                INSERT INTO items(project_id,kind,title,title_key,created_by,listed)
                  VALUES(project,'page','Draft '||n,'draft '||n,author,false) RETURNING id INTO page;
                INSERT INTO page_heads(page_id) VALUES(page);
                INSERT INTO packages(page_id,manifest_hash)
                  VALUES(page,sha256('fixture'::bytea)) RETURNING id INTO package;
                INSERT INTO package_files(package_id,path,media_type,digest)
                  SELECT package,'index.html','text/html',digest FROM blobs LIMIT 1;
                UPDATE packages SET sealed=true WHERE id=package;
                INSERT INTO submissions(page_id,package_id,submitted_by,state,version_no) VALUES
                  (page,package,browser,'discarded',NULL),
                  (page,package,browser,
                   CASE n WHEN 2 THEN 'working' WHEN 4 THEN 'saved' ELSE 'discarded' END::version_state,
                   CASE WHEN n >= 3 THEN 1 END);
            END LOOP;
        END; $$;")
        .execute(&pg.runtime).await.unwrap();
    assert!(!postgres::ready(&pg.runtime).await);
    postgres::migrate(&pg.owner).await.unwrap();
    postgres::migrate(&pg.owner).await.unwrap();
    postgres::verify(&pg.runtime).await.unwrap();
    assert_eq!(
        count(&pg.runtime, "SELECT count(*) FROM trash_batches").await,
        1
    );
    assert_eq!(
        count(
            &pg.runtime,
            "SELECT count(*) FROM items i
        JOIN trash_batches b ON i.trash_id=b.id AND b.root_id=i.id
        WHERE b.private_discard AND i.title='Draft 1'"
        )
        .await,
        1
    );
    assert_eq!(
        count(
            &pg.runtime,
            "SELECT count(*) FROM items WHERE NOT listed AND trash_id IS NULL"
        )
        .await,
        3
    );
    assert_eq!(count(&pg.runtime, "SELECT count(*) FROM packages").await, 6);
}

#[tokio::test]
async fn stopped_backup_and_rollback_restore_matching_state() {
    fn copy_tree(from: &std::path::Path, to: &std::path::Path) {
        std::fs::create_dir(to).unwrap();
        std::fs::set_permissions(to, std::fs::metadata(from).unwrap().permissions()).unwrap();
        for entry in std::fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let destination = to.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                copy_tree(&entry.path(), &destination);
            } else {
                assert!(entry.file_type().unwrap().is_file());
                std::fs::copy(entry.path(), destination).unwrap();
            }
        }
    }
    let mut pg = Postgres::new().await;
    sqlx::query("UPDATE site SET multi_user=true")
        .execute(&pg.owner)
        .await
        .unwrap();
    sqlx::raw_sql(include_str!("../../tests/support/content.sql"))
        .execute(&pg.runtime)
        .await
        .unwrap();
    pg.owner.close().await;
    pg.runtime.close().await;
    pg.cluster.stop();
    let data = pg.cluster.root().join("data");
    let backup = pg.cluster.root().join("backup");
    copy_tree(&data, &backup);
    pg.cluster.start();
    let owner = postgres::connect(&pg.owner_url).await.unwrap();
    let run = postgres::connect(&pg.runtime_url).await.unwrap();
    postgres::verify(&run).await.unwrap();
    // A synthetic future schema exercises refusal by the installed binary.
    let mut future = migration_manifest();
    assert_eq!(future.len() as i64, postgres::VERSION);
    future.push("CREATE TABLE pages.future_table AS SELECT id, owner_id FROM pages.projects");
    migrate_to(&owner, &future).await.unwrap();
    verify_as(&owner, true, &future).await.unwrap();
    verify_as(&run, false, &future).await.unwrap();
    assert_eq!(
        count(&owner, "SELECT count(*) FROM pages.future_table").await,
        3
    );
    assert_eq!(
        count(&owner, "SELECT count(*) FROM pages.schema_migrations").await,
        future.len() as i64
    );
    let mut broken = future.clone();
    broken.push("CREATE TABLE pages.must_rollback(id uuid); SELECT 1/0");
    assert!(migrate_to(&owner, &broken).await.is_err());
    verify_as(&owner, true, &future).await.unwrap();
    assert_eq!(
        count(
            &owner,
            "SELECT count(*) FROM pg_class WHERE relname='must_rollback'"
        )
        .await,
        0
    );
    assert!(!postgres::ready(&run).await);
    assert!(postgres::verify(&run).await.is_err());
    assert!(postgres::migrate(&owner).await.is_err());
    run.close().await;
    owner.close().await;
    pg.cluster.stop();
    std::fs::rename(&data, pg.cluster.root().join("future")).unwrap();
    std::fs::rename(backup, data).unwrap();
    pg.cluster.start();
    let owner = postgres::connect(&pg.owner_url).await.unwrap();
    let runtime = postgres::connect(&pg.runtime_url).await.unwrap();
    postgres::verify_owner(&owner).await.unwrap();
    sqlx::raw_sql(include_str!("../../docs/operators/revoke-restored.sql"))
        .execute(&owner)
        .await
        .unwrap();
    postgres::verify(&runtime).await.unwrap();
    assert_eq!(
        count(&runtime, "SELECT count(*) FROM view_tickets").await,
        0
    );
    assert_eq!(
        count(
            &runtime,
            "SELECT count(*) FROM credentials WHERE revoked_at IS NULL"
        )
        .await,
        0
    );
    assert_eq!(
        count(
            &runtime,
            "SELECT count(*) FROM share_links WHERE revoked_at IS NULL"
        )
        .await,
        0
    );
    assert_eq!(
        count(
            &runtime,
            "SELECT count(*) FROM blobs WHERE digest=sha256(bytes)"
        )
        .await,
        2
    );
    assert_eq!(
        count(
            &runtime,
            "SELECT count(*) FROM publications p
        JOIN page_heads h ON p.page_id=h.page_id AND h.active_version=p.version_no
        JOIN submissions s ON p.submission_id=s.id JOIN packages k ON s.package_id=k.id
        WHERE k.sealed AND k.manifest_hash=sha256('fixture manifest'::bytea)"
        )
        .await,
        2
    );
    let reader_role: i32 = sqlx::query_scalar("SELECT item_role($1,$2,$3)")
        .bind(Uuid::from_u128(2))
        .bind(Uuid::from_u128(6))
        .bind(Uuid::from_u128(9))
        .fetch_one(&runtime)
        .await
        .unwrap();
    assert_eq!(reader_role, 3);
    assert!(postgres::ready(&runtime).await);
}
