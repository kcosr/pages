//! Isolated Pages origin and synthetic credentials for protocol and CLI tests.
#![allow(dead_code)]
#[path = "../support/postgres.rs"]
pub mod postgres;
use pages::{App, Config, digest, secret};
use serde_json::{Value, json};
use sqlx::PgPool;
use std::net::SocketAddr;
use tokio::{net::TcpListener, task::JoinHandle};
use uuid::Uuid;

pub const PROJECT: Uuid = Uuid::from_u128(6);
pub struct Site {
    pub pg: postgres::Postgres,
    pub public: String,
    pub direct: String,
    pub reader: String,
    pub client: reqwest::Client,
    server: JoinHandle<()>,
}

pub async fn credential(pool: &PgPool, person: u128, scopes: &[&str]) -> String {
    let bearer = secret();
    let u = Uuid::from_u128(person);
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO credentials(user_id,kind,label,secret_hash,security_version,scopes,expires_at)
         VALUES ($1,'agent','Transport test',$2,1,$3,now()+interval '1 hour') RETURNING id",
    )
    .bind(u)
    .bind(digest(bearer.as_bytes()))
    .bind(scopes)
    .fetch_one(pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO credential_projects(credential_id,project_id) SELECT $1,id FROM projects WHERE owner_id=$2 AND NOT shared")
        .bind(id).bind(u).execute(pool).await.unwrap();
    bearer
}

impl Site {
    pub async fn new() -> Self {
        let pg = postgres::Postgres::new().await;
        sqlx::query("UPDATE site SET multi_user=true, allow_api_tokens=true")
            .execute(&pg.owner)
            .await
            .unwrap();
        sqlx::raw_sql(include_str!("../support/content.sql"))
            .execute(&pg.runtime)
            .await
            .unwrap();
        let full = ["browse", "source", "submit", "publish", "organize"];
        let direct = credential(&pg.runtime, 1, &full).await;
        let reader = credential(&pg.runtime, 1, &["browse"]).await;
        let public_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut cfg = Config::test();
        let public_addr: SocketAddr = public_listener.local_addr().unwrap();
        let public = format!("http://localhost:{}", public_addr.port());
        cfg.management_bind = public_addr;
        cfg.content_origin = "http://[::1]:3001".into();
        cfg.management_origin = public.clone();
        cfg.validate().unwrap();
        let app = App::test_config(pg.runtime.clone(), cfg);
        let server = tokio::spawn(async move {
            axum::serve(public_listener, pages::server::management(app))
                .await
                .unwrap()
        });
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(std::time::Duration::from_secs(15))
            .build()
            .unwrap();
        Self {
            pg,
            public,
            direct,
            reader,
            client,
            server,
        }
    }

    pub fn rpc(&self, bearer: &str, request: Value) -> reqwest::RequestBuilder {
        self.client
            .post(format!("{}/mcp", self.public))
            .bearer_auth(bearer)
            .header("Accept", "application/json, text/event-stream")
            .header("MCP-Protocol-Version", "2025-11-25")
            .json(&request)
    }

    // Exercise the session-only decision with the synthetic browser identity
    // from content.sql and an actual, freshly authorized review preview.
    pub async fn publish_as_owner(&self, submission: Uuid) {
        let url = format!("{}/api/v1/submissions/{submission}", self.public);
        let review: Value = self
            .client
            .get(format!("{url}/review"))
            .header("cookie", "__Host-pages=browser")
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(review["can_publish"], true);
        let decision =
            json!({"operation_id":Uuid::new_v4(),"preconditions":review["preconditions"]});
        let req = || {
            self.client
                .post(format!("{url}/publish"))
                .header("origin", &self.public)
                .json(&decision)
        };
        let response = req().bearer_auth(&self.direct).send().await.unwrap();
        assert!(matches!(response.status().as_u16(), 401 | 403));
        req()
            .header("cookie", "__Host-pages=browser")
            .header("x-csrf-token", "csrf")
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap();
    }

    pub async fn share_with_group(&self, token: &str, page: Uuid) {
        sqlx::query("INSERT INTO credential_projects(credential_id,project_id) SELECT id,$1 FROM credentials WHERE secret_hash=$2")
            .bind(PROJECT).bind(digest(token.as_bytes())).execute(&self.pg.runtime).await.unwrap();
        sqlx::query("INSERT INTO item_grants(item_id,principal_id,role) VALUES($1,$2,'viewer')")
            .bind(page)
            .bind(Uuid::from_u128(3))
            .execute(&self.pg.runtime)
            .await
            .unwrap();
    }

    pub async fn remove_group_membership(&self) {
        sqlx::query("DELETE FROM local_members WHERE group_id=$1 AND user_id=$2")
            .bind(Uuid::from_u128(3))
            .bind(Uuid::from_u128(2))
            .execute(&self.pg.runtime)
            .await
            .unwrap();
    }
    pub async fn mcp(&self, name: &str, input: Value) -> Value {
        let rpc = json!({"jsonrpc":"2.0","id":"call","method":"tools/call","params":{"name":name,"arguments":input}});
        let response = self.rpc(&self.direct, rpc).send().await.unwrap();
        assert!(
            response.status().is_success(),
            "MCP {name} transport failed"
        );
        let result: Value = response.json().await.unwrap();
        assert_eq!(result["id"], "call");
        assert_eq!(
            result["result"]["isError"], false,
            "{name} error {:?}",
            result["result"]["structuredContent"]["error"]
        );
        result["result"]["structuredContent"].clone()
    }
}
impl Drop for Site {
    fn drop(&mut self) {
        self.server.abort()
    }
}
