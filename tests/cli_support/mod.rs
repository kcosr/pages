//! Two listener roots and independent site credentials for the protocol,
//! managed Broker and command-line suites. All accounts live only during a test.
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
    pub managed: String,
    pub direct: String,
    pub discovery: String,
    pub first: String,
    pub second: String,
    pub reader: String,
    pub second_project: Uuid,
    pub client: reqwest::Client,
    handles: Vec<JoinHandle<()>>,
}

pub async fn credential(pool: &PgPool, person: u128, ingress: &str, scopes: &[&str]) -> String {
    let bearer = secret();
    let kind = if scopes.is_empty() {
        "discovery"
    } else {
        "agent"
    };
    let u = Uuid::from_u128(person);
    let id:Uuid=sqlx::query_scalar("INSERT INTO credentials(user_id,kind,ingress,label,secret_hash,security_version,scopes,expires_at)
         VALUES ($1,$2::text::credential_kind,$3,'Transport test',$4,1,$5,now()+interval '1 hour') RETURNING id")
        .bind(u).bind(kind).bind(ingress).bind(digest(bearer.as_bytes())).bind(scopes).fetch_one(pool).await.unwrap();
    if kind == "agent" {
        sqlx::query("INSERT INTO credential_projects(credential_id,project_id) SELECT $1,id FROM projects WHERE owner_id=$2 AND NOT shared")
            .bind(id).bind(u).execute(pool).await.unwrap();
    }
    bearer
}
fn router(listener: TcpListener, app: axum::Router) -> JoinHandle<()> {
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() })
}

impl Site {
    pub async fn new() -> Self {
        Self::with_broker(|router| router).await
    }

    pub async fn with_broker(layer: impl FnOnce(axum::Router) -> axum::Router) -> Self {
        let pg = postgres::Postgres::new().await;
        sqlx::query("UPDATE site SET multi_user=true")
            .execute(&pg.owner)
            .await
            .unwrap();
        sqlx::raw_sql(include_str!("../support/content.sql"))
            .execute(&pg.runtime)
            .await
            .unwrap();
        let second_project: Uuid =
            sqlx::query_scalar("SELECT id FROM projects WHERE owner_id=$1 AND NOT shared")
                .bind(Uuid::from_u128(2))
                .fetch_one(&pg.runtime)
                .await
                .unwrap();
        let full = ["browse", "source", "submit", "publish", "organize"];
        let direct = credential(&pg.runtime, 1, "direct", &full).await;
        let reader = credential(&pg.runtime, 1, "direct", &["browse"]).await;
        let discovery = credential(&pg.runtime, 1, "broker", &[]).await;
        let first = credential(&pg.runtime, 1, "broker", &full).await;
        let second = credential(&pg.runtime, 2, "broker", &full).await;
        let public_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let managed_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut cfg = Config::test();
        let public_addr: SocketAddr = public_listener.local_addr().unwrap();
        let managed_addr = managed_listener.local_addr().unwrap();
        let public = format!("http://localhost:{}", public_addr.port());
        let managed = format!("http://{managed_addr}");
        cfg.management_bind = public_addr;
        cfg.content_origin = "http://[::1]:3001".into();
        cfg.management_origin = public.clone();
        cfg.broker_bind = Some(managed_addr);
        cfg.broker_origin = Some(managed.clone());
        cfg.validate().unwrap();
        let app = App::test_config(pg.runtime.clone(), cfg);
        let handles = vec![
            router(public_listener, pages::server::management(app.clone())),
            router(managed_listener, layer(pages::server::broker(app))),
        ];
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(std::time::Duration::from_secs(15))
            .build()
            .unwrap();
        Self {
            pg,
            public,
            managed,
            direct,
            reader,
            discovery,
            first,
            second,
            second_project,
            client,
            handles,
        }
    }

    pub fn rpc(&self, origin: &str, bearer: &str, request: Value) -> reqwest::RequestBuilder {
        self.client
            .post(format!("{origin}/mcp"))
            .bearer_auth(bearer)
            .header("Accept", "application/json, text/event-stream")
            .header("MCP-Protocol-Version", "2025-11-25")
            .json(&request)
    }
    pub async fn mcp(&self, name: &str, input: Value) -> Value {
        let rpc = json!({"jsonrpc":"2.0","id":"call","method":"tools/call","params":{"name":name,"arguments":input}});
        let response = self
            .rpc(&self.public, &self.direct, rpc)
            .send()
            .await
            .unwrap();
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
        for handle in &self.handles {
            handle.abort()
        }
    }
}
