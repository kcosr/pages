//! Private OIDC/Graph peer. Signatures, PKCE and both certificate assertions are
//! real. A new RSA key and certificate are generated for every test process.
use crate::microsoft::provider::{Provider, Registration};
use axum::{
    Json, Router,
    body::to_bytes,
    extract::{Request, State},
    response::{IntoResponse, Response},
    routing::any,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use jiff::Timestamp;
use ring::{
    rand::SystemRandom,
    signature::{
        KeyPair, RSA_PKCS1_SHA256, RSA_PSS_2048_8192_SHA256, RsaKeyPair, UnparsedPublicKey,
    },
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs,
    process::Command,
    sync::{Arc, LazyLock, Mutex},
};
use uuid::Uuid;

struct Key {
    cert: Vec<u8>,
    der: Vec<u8>,
    signer: RsaKeyPair,
    modulus: String,
}

static KEY: LazyLock<Key> = LazyLock::new(|| {
    let temp = tempfile::tempdir().unwrap();
    let openssl = |args: &[&str]| {
        let output = Command::new("openssl")
            .args(args)
            .current_dir(temp.path())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "failed to generate a local test certificate"
        );
        output.stdout
    };
    openssl(&[
        "req",
        "-x509",
        "-newkey",
        "rsa:2048",
        "-nodes",
        "-keyout",
        "key.pem",
        "-subj",
        "/CN=fixture.invalid",
        "-days",
        "1",
        "-outform",
        "DER",
        "-out",
        "cert.der",
    ]);
    let der = openssl(&[
        "pkcs8", "-topk8", "-nocrypt", "-in", "key.pem", "-outform", "DER",
    ]);
    let cert = fs::read(temp.path().join("cert.der")).unwrap();
    let modulus =
        String::from_utf8(openssl(&["rsa", "-in", "key.pem", "-modulus", "-noout"])).unwrap();
    let modulus =
        B64.encode(hex::decode(modulus.trim().strip_prefix("Modulus=").unwrap()).unwrap());
    let signer = RsaKeyPair::from_pkcs8(&der).unwrap();
    Key {
        cert,
        der,
        signer,
        modulus,
    }
});

pub fn configured_provider(keys: Vec<[u8; 32]>) -> Provider {
    Provider::new(&KEY.cert, &KEY.der, keys).unwrap()
}

pub struct Scenario {
    pub object: Uuid,
    pub nonce: String,
    pub challenge: String,
    pub claims: Value,
    pub graph_groups: Vec<Uuid>,
    pub graph_name: &'static str,
    pub memberships: HashMap<Uuid, Vec<Uuid>>,
    pub parents: HashMap<Uuid, Uuid>,
    pub disabled: Option<Uuid>,
    pub missing: Option<Uuid>,
    pub hold_read: Option<(
        Uuid,
        tokio::sync::oneshot::Sender<()>,
        tokio::sync::oneshot::Receiver<()>,
    )>,
    pub graph_calls: usize,
    pub token_grants: Vec<String>,
    pub exchanges: usize,
    pub key_reads: usize,
    pub active: bool,
    pub fail_batch: usize,
    pub fail_user: u16,
    pub graph_batches: usize,
    pub kid: String,
    pub bad_signature: bool,
    pub hidden: bool,
    pub jobs: Vec<usize>,
}
pub type Mock = Arc<Mutex<Scenario>>;

#[derive(Clone)]
struct Peer {
    reg: Registration,
    control: Mock,
}

fn decode(raw: &str) -> Value {
    serde_json::from_slice(&B64.decode(raw).unwrap()).unwrap()
}

fn verify_assertion(form: &HashMap<String, String>, reg: Registration) {
    assert_eq!(form["client_id"], reg.client.to_string());
    assert_eq!(
        form["client_assertion_type"],
        "urn:ietf:params:oauth:client-assertion-type:jwt-bearer"
    );
    let parts: Vec<_> = form["client_assertion"].split('.').collect();
    assert_eq!(parts.len(), 3);
    let header = decode(parts[0]);
    assert_eq!(header["alg"], "PS256");
    assert_eq!(header["x5t#S256"], B64.encode(crate::digest(&KEY.cert)));
    let body = decode(parts[1]);
    assert_eq!(
        body["aud"],
        format!(
            "https://login.microsoftonline.com/{}/oauth2/v2.0/token",
            reg.tenant
        )
    );
    assert_eq!(body["iss"], reg.client.to_string());
    assert_eq!(body["sub"], reg.client.to_string());
    assert_eq!(
        body["exp"].as_i64().unwrap() - body["iat"].as_i64().unwrap(),
        300
    );
    UnparsedPublicKey::new(&RSA_PSS_2048_8192_SHA256, KEY.signer.public_key().as_ref())
        .verify(
            parts[..2].join(".").as_bytes(),
            &B64.decode(parts[2]).unwrap(),
        )
        .unwrap();
}

pub fn signed(
    reg: Registration,
    object: Uuid,
    nonce: &str,
    claims: &Value,
    kid: &str,
    now: i64,
) -> String {
    let head = B64.encode(json!({"alg":"RS256","kid":kid,"typ":"JWT"}).to_string());
    let mut body = json!({"tid":reg.tenant,"oid":object,"iss":reg.issuer(),"sub":"test","aud":reg.client,
        "iat":now,"nbf":now,"exp":now+3600,"name":"Fixture user","nonce":nonce});
    for (k, v) in claims.as_object().unwrap() {
        body[k] = v.clone();
    }
    let data = format!("{head}.{}", B64.encode(body.to_string()));
    let mut signature = vec![0; KEY.signer.public().modulus_len()];
    KEY.signer
        .sign(
            &RSA_PKCS1_SHA256,
            &SystemRandom::new(),
            data.as_bytes(),
            &mut signature,
        )
        .unwrap();
    format!("{data}.{}", B64.encode(signature))
}

async fn serve(State(peer): State<Peer>, request: Request) -> Response {
    let path = request.uri().path().to_string();
    let authorized = request
        .headers()
        .get("authorization")
        .is_some_and(|v| v == "Bearer fixture");
    let body = to_bytes(request.into_body(), 32768).await.unwrap();
    let reg = peer.reg;
    let hold = {
        let mut scenario = peer.control.lock().unwrap();
        if scenario
            .hold_read
            .as_ref()
            .is_some_and(|(id, _, _)| path == format!("/v1.0/users/{id}"))
        {
            scenario.hold_read.take()
        } else {
            None
        }
    };
    if let Some((_, started, finish)) = hold {
        started.send(()).unwrap();
        finish.await.unwrap();
    }
    let mut mock = peer.control.lock().unwrap();
    if path.ends_with("/.well-known/openid-configuration") {
        return Json(json!({"issuer":reg.issuer(),"authorization_endpoint":reg.authorize(),
            "token_endpoint":format!("https://login.microsoftonline.com/{}/oauth2/v2.0/token",reg.tenant),
            "jwks_uri":"https://login.microsoftonline.com/common/discovery/v2.0/keys"})).into_response();
    }
    if path.ends_with("/keys") {
        mock.key_reads += 1;
        return Json(json!({"keys":[{"kid":mock.kid,"kty":"RSA","use":"sig","alg":"RS256","e":"AQAB","n":KEY.modulus}]})).into_response();
    }
    if path.ends_with("/token") {
        let form: HashMap<String, String> = serde_urlencoded::from_bytes(&body).unwrap();
        verify_assertion(&form, reg);
        mock.token_grants.push(form["grant_type"].clone());
        assert!(!form.contains_key("refresh_token"));
        match form["grant_type"].as_str() {
            "client_credentials" => {
                assert_eq!(form["scope"], "https://graph.microsoft.com/.default");
                return Json(
                    json!({"token_type":"Bearer","access_token":"fixture","expires_in":3600}),
                )
                .into_response();
            }
            "authorization_code" => {
                assert_eq!(form["scope"], "openid profile");
                assert_eq!(
                    form["redirect_uri"],
                    "https://pages.example.test/auth/microsoft/callback"
                );
                assert_eq!(
                    B64.encode(crate::digest(form["code_verifier"].as_bytes())),
                    mock.challenge
                );
                mock.exchanges += 1;
                let mut jwt = signed(
                    reg,
                    mock.object,
                    &mock.nonce,
                    &mock.claims,
                    &mock.kid,
                    Timestamp::now().as_second(),
                );
                if mock.bad_signature {
                    let i = jwt.rfind('.').unwrap() + 1;
                    jwt.replace_range(i..i + 2, if &jwt[i..i + 2] == "AA" { "BB" } else { "AA" });
                }
                return Json(json!({"id_token":jwt,"refresh_token":"must-be-discarded","access_token":"sign-in"})).into_response();
            }
            _ => panic!("unapproved OAuth grant"),
        }
    }
    assert!(authorized);
    mock.graph_calls += 1;
    let item = path.split('/').next_back().unwrap();
    if item == "groups" || item == "users" {
        return Json(json!({"value":[]})).into_response();
    }
    if path.starts_with("/v1.0/groups/") {
        let visibility = if mock.hidden {
            json!("HiddenMembership")
        } else {
            Value::Null
        };
        return Json(json!({"id":item,"securityEnabled":true,"visibility":visibility}))
            .into_response();
    }
    if path.ends_with("/checkMemberGroups") {
        mock.graph_batches += 1;
        let request: Value = serde_json::from_slice(&body).unwrap();
        let groups = request["groupIds"].as_array().unwrap();
        assert!(!groups.is_empty() && groups.len() <= 20);
        mock.jobs.push(groups.len());
        if mock.fail_batch == mock.graph_batches {
            return Json(json!({"value":[Uuid::new_v4()]})).into_response();
        }
        let oid: Uuid = path.split('/').nth(3).unwrap().parse().unwrap();
        let direct = mock.memberships.get(&oid).unwrap_or(&mock.graph_groups);
        let all = direct
            .iter()
            .copied()
            .chain(direct.iter().filter_map(|id| mock.parents.get(id).copied()));
        return Json(
            json!({"value":all.filter(|v|groups.contains(&json!(v))).collect::<Vec<_>>() }),
        )
        .into_response();
    }
    if mock.fail_user > 0 {
        let code = axum::http::StatusCode::from_u16(mock.fail_user).unwrap();
        return (
            code,
            [("retry-after", "42")],
            Json(json!({"error":{"code":"private upstream error"}})),
        )
            .into_response();
    }
    let oid: Uuid = item.parse().unwrap();
    if mock.missing == Some(oid) {
        return (
            axum::http::StatusCode::NOT_FOUND,
            Json(json!({"error":{"code":"Request_ResourceNotFound"}})),
        )
            .into_response();
    }
    Json(json!({"id":item,"accountEnabled":mock.active && mock.disabled!=Some(oid),"displayName":mock.graph_name})).into_response()
}

pub async fn fixture() -> (Registration, Provider, Mock) {
    let reg = Registration {
        tenant: Uuid::new_v4(),
        client: Uuid::new_v4(),
    };
    fixture_for(reg).await
}

pub async fn fixture_for(reg: Registration) -> (Registration, Provider, Mock) {
    let mut provider = configured_provider(vec![rand::random()]);
    let control = Arc::new(Mutex::new(Scenario {
        object: Uuid::new_v4(),
        nonce: "nonce".into(),
        challenge: B64.encode(crate::digest(b"verifier")),
        claims: json!({}),
        graph_groups: vec![],
        graph_name: "From Graph",
        memberships: HashMap::new(),
        parents: HashMap::new(),
        disabled: None,
        missing: None,
        hold_read: None,
        graph_calls: 0,
        token_grants: vec![],
        exchanges: 0,
        key_reads: 0,
        active: true,
        fail_batch: 0,
        fail_user: 0,
        graph_batches: 0,
        kid: "first".into(),
        bad_signature: false,
        hidden: false,
        jobs: vec![],
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    provider.fixture = Some(format!("http://{}", listener.local_addr().unwrap()));
    let router = Router::new().fallback(any(serve)).with_state(Peer {
        reg,
        control: control.clone(),
    });
    tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    (reg, provider, control)
}
