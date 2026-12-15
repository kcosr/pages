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
    pub async fn token_id(&self, bearer: &str) -> Uuid {
        sqlx::query_scalar("SELECT id FROM credentials WHERE secret_hash=$1")
            .bind(digest(bearer.as_bytes()))
            .fetch_one(&self.pg.runtime)
            .await
            .unwrap()
    }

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
        for token in [&self.first, &self.direct] {
            let response = req().bearer_auth(token).send().await.unwrap();
            assert!(matches!(response.status().as_u16(), 401 | 403));
        }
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
