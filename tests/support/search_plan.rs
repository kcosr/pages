//! The same custom plan the production search runs, with no project or
//! credential scope restriction. Use a new EXPLAIN for each synthetic term.
use serde_json::Value;
use sqlx::PgPool;
use uuid::Uuid;

pub async fn search_plan(pool: &PgPool, user: Uuid, prefix: &str) -> Value {
    let source = include_str!("../../src/library/search.sql");
    let plan_sql = format!(
        "EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON) {}",
        include_str!("../../src/library/items.sql").replace("/* source */", source)
    );
    let body = prefix == "zirconium";
    sqlx::query_scalar(sqlx::AssertSqlSafe(plan_sql))
        .bind(user)
        .bind(Option::<Vec<Uuid>>::None)
        .bind(prefix)
        .bind(Option::<Uuid>::None)
        .bind(51_i64)
        .bind(Option::<i32>::None)
        .bind(Option::<i32>::None)
        .bind(Option::<String>::None)
        .bind(Option::<Uuid>::None)
        .bind(Option::<jiff_sqlx::Timestamp>::None)
        .bind(Option::<Uuid>::None)
        .bind(format!("{prefix}%"))
        .bind(false)
        .bind(body.then_some("%zirconium%"))
        .bind(body)
        .bind(body)
        .bind(Option::<String>::None)
        .fetch_one(pool)
        .await
        .unwrap()
}
