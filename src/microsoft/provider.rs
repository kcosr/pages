//! Fixed public-cloud destinations with bounded response sizes and no redirects.
//! Keep Microsoft errors and token material out of diagnostics and audit records.
use super::{Observation, safe_name};
use crate::{Error, Result, digest};
use aes_gcm::{
    Aes256Gcm, KeyInit, Nonce,
    aead::{Aead, Payload},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use jiff::Timestamp;
use openidconnect::{
    ClientId, IssuerUrl, JsonWebKey, Nonce as IdNonce,
    core::{CoreIdToken, CoreIdTokenVerifier, CoreJsonWebKeySet, CoreJwsSigningAlgorithm},
};
use rand::RngCore;
use reqwest::{Client, RequestBuilder, redirect::Policy};
use ring::{
    rand::SystemRandom,
    signature::{RSA_PSS_SHA256, RsaKeyPair},
};
use serde::{
    Deserialize, Deserializer,
    de::{self, MapAccess, Visitor},
};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    env, fmt, fs,
    io::Read,
    time::{Duration, Instant, SystemTime},
};
use tokio::sync::Mutex;
use uuid::Uuid;

const LOGIN: &str = "https://login.microsoftonline.com";
const GRAPH: &str = "https://graph.microsoft.com/v1.0";
const ASSERTION_TYPE: &str = "urn:ietf:params:oauth:client-assertion-type:jwt-bearer";
const MAX_BODY: usize = 256 * 1024;

#[derive(Debug, Copy, Clone)]
pub(super) struct Failure {
    pub code: &'static str,
    pub after: Option<u64>,
}
type Remote<T> = std::result::Result<T, Failure>;
fn failed(code: &'static str) -> Failure {
    Failure { code, after: None }
}
const UNAVAILABLE: &str = "microsoft_unavailable";
const INVALID: &str = "microsoft_token_invalid";
const INCOMPLETE: &str = "directory_incomplete";

fn retry_after(value: &str, now: SystemTime) -> Option<u64> {
    if let Ok(seconds) = value.parse() {
        return Some(seconds);
    }
    let date = httpdate::parse_http_date(value).ok()?;
    let delay = date.duration_since(now).unwrap_or_default();
    Some(
        delay
            .as_secs()
            .saturating_add(u64::from(delay.subsec_nanos() != 0))
            .max(1),
    )
}

impl From<Failure> for Error {
    fn from(value: Failure) -> Self {
        match value.code {
            INVALID => Error::new(
                401,
                INVALID,
                "Microsoft sign-in could not be verified. Sign in again.",
            ),
            "directory_group_invalid" => Error::bad(
                "Use enabled security groups with visible membership in the configured tenant.",
            ),
            code => Error::new(
                503,
                code,
                "Microsoft did not complete the request. Verify configuration and consent or try again later.",
            ),
        }
    }
}

#[derive(Copy, Clone, PartialEq, Eq)]
pub(super) struct Registration {
    pub tenant: Uuid,
    pub client: Uuid,
}
impl Registration {
    pub fn issuer(self) -> String {
        format!("{LOGIN}/{}/v2.0", self.tenant)
    }
    fn token(self) -> String {
        format!("{LOGIN}/{}/oauth2/v2.0/token", self.tenant)
    }
    pub fn authorize(self) -> String {
        format!("{LOGIN}/{}/oauth2/v2.0/authorize", self.tenant)
    }
}

struct KeyCache {
    tenant: Uuid,
    fetched: Instant,
    last_miss: Option<Instant>,
    keys: CoreJsonWebKeySet,
}

pub(super) struct Provider {
    http: Client,
    signer: RsaKeyPair,
    pub fingerprint: Vec<u8>,
    keys: Vec<[u8; 32]>,
    signing_keys: Mutex<Option<KeyCache>>,
    application_token: Mutex<Option<(Registration, Instant, String)>>,
    // Test traffic is redirected only after all URL checks. No override is
    // compiled into release, CLI or integration builds.
    #[cfg(test)]
    pub fixture: Option<String>,
}

fn read(key: &str, private: bool) -> Result<Vec<u8>> {
    let path = env::var_os(key).ok_or_else(|| Error::bad(format!("Missing {key}.")))?;
    let file = fs::File::open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() > 64 * 1024 {
        return Err(Error::bad(format!("Invalid file for {key}.")));
    }
    #[cfg(unix)]
    if private {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o077 != 0 {
            return Err(Error::bad(format!(
                "{key} must be readable only by its owner."
            )));
        }
    }
    let mut bytes = Vec::new();
    file.take(65537).read_to_end(&mut bytes)?;
    if bytes.is_empty() || bytes.len() > 65536 {
        return Err(Error::bad(format!("Invalid file for {key}.")));
    }
    Ok(bytes)
}

impl Provider {
    pub fn from_env() -> Result<Option<Self>> {
        const CERT: &str = "PAGES_MICROSOFT_CERT_FILE";
        const KEY: &str = "PAGES_MICROSOFT_KEY_FILE";
        const FLOW: &str = "PAGES_MICROSOFT_FLOW_KEY_FILE";
        const OLD: &str = "PAGES_MICROSOFT_PREVIOUS_FLOW_KEY_FILE";
        if [CERT, KEY, FLOW, OLD]
            .iter()
            .all(|key| env::var_os(key).is_none())
        {
            return Ok(None);
        }
        let flow = |name: &str| -> Result<[u8; 32]> {
            read(name, true)?
                .try_into()
                .map_err(|_| Error::bad(format!("{name} must hold exactly 32 bytes.")))
        };
        let mut keys = vec![flow(FLOW)?];
        if env::var_os(OLD).is_some() {
            keys.push(flow(OLD)?);
        }
        Self::new(&read(CERT, false)?, &read(KEY, true)?, keys).map(Some)
    }

    pub(super) fn new(certificate: &[u8], private_key: &[u8], keys: Vec<[u8; 32]>) -> Result<Self> {
        use ring::signature::KeyPair;
        let signer = RsaKeyPair::from_pkcs8(private_key)
            .map_err(|_| Error::bad("Expected a PKCS#8 DER RSA private key."))?;
        let public = signer.public_key().as_ref();
        if certificate.first() != Some(&0x30)
            || !certificate.windows(public.len()).any(|w| w == public)
        {
            return Err(Error::bad(
                "The DER Microsoft certificate must match the configured RSA key.",
            ));
        }
        let http = Client::builder()
            .timeout(Duration::from_secs(10))
            .connect_timeout(Duration::from_secs(4))
            .redirect(Policy::none())
            .build()
            .map_err(|_| Error::internal())?;
        Ok(Self {
            http,
            signer,
            fingerprint: digest(certificate),
            keys,
            signing_keys: Mutex::default(),
            application_token: Mutex::default(),
            #[cfg(test)]
            fixture: None,
        })
    }

    // AEAD context binds an unfinished sign-in to its server-selected path,
    // browser, state, tenant, client and current generation. The eight-byte
    // key identifier lets a deployment rotate keys without replaying flows.
    pub fn seal(&self, context: &[u8], plain: &[u8]) -> Result<Vec<u8>> {
        let key = &self.keys[0];
        let mut sealed = digest(key)[..8].to_vec();
        let mut nonce = [0u8; 12];
        rand::rngs::OsRng.fill_bytes(&mut nonce);
        sealed.extend_from_slice(&nonce);
        let cipher = Aes256Gcm::new(key.into());
        sealed.extend(
            cipher
                .encrypt(
                    Nonce::from_slice(&nonce),
                    Payload {
                        msg: plain,
                        aad: context,
                    },
                )
                .map_err(|_| Error::internal())?,
        );
        Ok(sealed)
    }

    pub fn open(&self, context: &[u8], sealed: &[u8]) -> Result<Vec<u8>> {
        if sealed.len() < 36 {
            return Err(Error::unauthorized());
        }
        let key = self
            .keys
            .iter()
            .find(|k| digest(&k[..])[..8] == sealed[..8])
            .ok_or_else(Error::unauthorized)?;
        Aes256Gcm::new(key.into())
            .decrypt(
                Nonce::from_slice(&sealed[8..20]),
                Payload {
                    msg: &sealed[20..],
                    aad: context,
                },
            )
            .map_err(|_| Error::unauthorized())
    }

    fn assertion(&self, reg: Registration) -> Remote<String> {
        let now = Timestamp::now().as_second();
        let head = json!({"alg":"PS256","typ":"JWT","x5t#S256":B64.encode(&self.fingerprint)});
        let body = json!({"aud":reg.token(),"iat":now,"nbf":now,"exp":now+300,"jti":Uuid::new_v4(),
            "iss":reg.client,"sub":reg.client});
        let signed = format!(
            "{}.{}",
            B64.encode(head.to_string()),
            B64.encode(body.to_string())
        );
        let mut sig = vec![0; self.signer.public().modulus_len()];
        self.signer
            .sign(
                &RSA_PSS_SHA256,
                &SystemRandom::new(),
                signed.as_bytes(),
                &mut sig,
            )
            .map_err(|_| failed("microsoft_client_authentication"))?;
        Ok(format!("{signed}.{}", B64.encode(sig)))
    }

    async fn send(&self, request: RequestBuilder) -> Remote<Value> {
        let request = request.build().map_err(|_| failed(UNAVAILABLE))?;
        #[cfg(test)]
        let request = {
            let mut request = request;
            if let Some(host) = &self.fixture {
                let url = request
                    .url()
                    .as_str()
                    .replace(LOGIN, host)
                    .replace("https://graph.microsoft.com", host);
                *request.url_mut() = url.parse().unwrap();
            }
            request
        };
        let mut response = self
            .http
            .execute(request)
            .await
            .map_err(|_| failed(UNAVAILABLE))?;
        let status = response.status().as_u16();
        if status == 429 || status == 503 {
            let after = response
                .headers()
                .get("retry-after")
                .and_then(|s| s.to_str().ok())
                .and_then(|s| retry_after(s, SystemTime::now()));
            return Err(Failure {
                code: "directory_throttled",
                after,
            });
        }
        if status == 401 || status == 403 {
            return Err(failed("microsoft_access_denied"));
        }
        if status != 200 && status != 404 {
            return Err(failed(UNAVAILABLE));
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| failed(UNAVAILABLE))? {
            if bytes.len() + chunk.len() > MAX_BODY {
                return Err(failed(INCOMPLETE));
            }
            bytes.extend_from_slice(&chunk);
        }
        let value: Value = serde_json::from_slice(&bytes).map_err(|_| failed(INCOMPLETE))?;
        if status == 404 {
            return Err(failed(
                if value.pointer("/error/code").and_then(Value::as_str)
                    == Some("Request_ResourceNotFound")
                {
                    "directory_object_missing"
                } else {
                    UNAVAILABLE
                },
            ));
        }
        Ok(value)
    }

    async fn metadata(&self, reg: Registration, mode: Fetch<'_>) -> Remote<CoreJsonWebKeySet> {
        let mut cache = self.signing_keys.lock().await;
        let mut last_miss = None;
        if let Some(current) = cache.as_mut()
            && current.tenant == reg.tenant
            && current.fetched.elapsed() < Duration::from_secs(3600)
        {
            match mode {
                Fetch::Known(kid)
                    if !has_key(&current.keys, kid)
                        && current
                            .last_miss
                            .is_none_or(|t| t.elapsed() >= Duration::from_secs(30)) =>
                {
                    last_miss = Some(Instant::now());
                    current.last_miss = last_miss;
                }
                Fetch::Refresh => {}
                _ => return Ok(current.keys.clone()),
            }
        }
        let metadata = self
            .send(
                self.http
                    .get(format!("{}/.well-known/openid-configuration", reg.issuer())),
            )
            .await?;
        let jwks = metadata["jwks_uri"]
            .as_str()
            .ok_or_else(|| failed(UNAVAILABLE))?;
        if metadata["issuer"] != reg.issuer()
            || metadata["token_endpoint"] != reg.token()
            || metadata["authorization_endpoint"] != reg.authorize()
            || !(jwks == format!("{LOGIN}/{}/discovery/v2.0/keys", reg.tenant)
                || jwks == format!("{LOGIN}/common/discovery/v2.0/keys"))
        {
            return Err(failed("microsoft_discovery_invalid"));
        }
        let raw = self.send(self.http.get(jwks)).await?;
        let keys: CoreJsonWebKeySet =
            serde_json::from_value(raw).map_err(|_| failed(UNAVAILABLE))?;
        if keys.keys().is_empty() || keys.keys().len() > 128 {
            return Err(failed(UNAVAILABLE));
        }
        *cache = Some(KeyCache {
            tenant: reg.tenant,
            fetched: Instant::now(),
            last_miss,
            keys: keys.clone(),
        });
        Ok(keys)
    }

    pub async fn discover(&self, reg: Registration, force: bool) -> Remote<()> {
        self.metadata(reg, if force { Fetch::Refresh } else { Fetch::Cached })
            .await?;
        Ok(())
    }

    fn token_request(&self, reg: Registration, params: &[(&str, &str)]) -> Remote<RequestBuilder> {
        let assertion = self.assertion(reg)?;
        let client = reg.client.to_string();
        let mut fields = vec![
            ("client_id", client.as_str()),
            ("client_assertion_type", ASSERTION_TYPE),
            ("client_assertion", assertion.as_str()),
        ];
        fields.extend_from_slice(params);
        Ok(self.http.post(reg.token()).form(&fields))
    }

    pub async fn exchange(
        &self,
        reg: Registration,
        flow: &SessionContext,
        redirect: &str,
        code: &str,
        graph: bool,
    ) -> Remote<Identity> {
        let result = self
            .send(self.token_request(
                reg,
                &[
                    ("grant_type", "authorization_code"),
                    ("code", code),
                    ("redirect_uri", redirect),
                    ("code_verifier", &flow.verifier),
                    ("scope", "openid profile"),
                ],
            )?)
            .await?;
        let jwt = result["id_token"]
            .as_str()
            .filter(|s| s.len() <= 32768)
            .ok_or_else(|| failed(INVALID))?;
        let head = part(jwt, 0)?;
        let kid = head["kid"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 256)
            .ok_or_else(|| failed(INVALID))?;
        if head["alg"] != "RS256" {
            return Err(failed(INVALID));
        }
        let keys = self.metadata(reg, Fetch::Known(kid)).await?;
        if !has_key(&keys, kid) {
            return Err(failed(INVALID));
        }
        verify(
            reg,
            keys,
            jwt,
            &flow.nonce,
            result["access_token"].as_str(),
            graph,
            Timestamp::now(),
        )
    }
}

enum Fetch<'a> {
    Cached,
    Refresh,
    Known(&'a str),
}
fn has_key(keys: &CoreJsonWebKeySet, kid: &str) -> bool {
    keys.keys()
        .iter()
        .any(|k| k.key_id().is_some_and(|id| id.as_str() == kid))
}

#[derive(serde::Serialize, Deserialize)]
pub(super) struct SessionContext {
    pub nonce: String,
    pub verifier: String,
}

pub(super) struct Identity {
    pub object: Uuid,
    pub name: String,
    pub claims: Option<Observation>,
}

// Refuse duplicate JWT claims before interpreting any identity or group field.
struct Unique;
impl<'de> Visitor<'de> for Unique {
    type Value = Value;
    fn expecting(&self, fmt: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt.write_str("a unique claim set")
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> std::result::Result<Value, A::Error> {
        let mut result = serde_json::Map::new();
        while let Some((k, v)) = map.next_entry::<String, Value>()? {
            if result.len() >= 128 || result.insert(k, v).is_some() {
                return Err(de::Error::custom("invalid claims"));
            }
        }
        Ok(Value::Object(result))
    }
}
fn part(jwt: &str, n: usize) -> Remote<Value> {
    let bytes = B64
        .decode(jwt.split('.').nth(n).ok_or_else(|| failed(INVALID))?)
        .map_err(|_| failed(INVALID))?;
    let mut decoder = serde_json::Deserializer::from_slice(&bytes);
    let v = (&mut decoder)
        .deserialize_map(Unique)
        .map_err(|_| failed(INVALID))?;
    decoder.end().map_err(|_| failed(INVALID))?;
    Ok(v)
}

fn verify(
    reg: Registration,
    keys: CoreJsonWebKeySet,
    jwt: &str,
    nonce: &str,
    access: Option<&str>,
    graph: bool,
    now: Timestamp,
) -> Remote<Identity> {
    let parsed: CoreIdToken = jwt.parse().map_err(|_| failed(INVALID))?;
    let clock = SystemTime::try_from(now).map_err(|_| failed(INVALID))?;
    let verifier = CoreIdTokenVerifier::new_public_client(
        ClientId::new(reg.client.to_string()),
        IssuerUrl::new(reg.issuer()).map_err(|_| failed(INVALID))?,
        keys,
    )
    .set_allowed_algs([CoreJwsSigningAlgorithm::RsaSsaPkcs1V15Sha256])
    .set_time_fn(move || clock.into());
    let claims = parsed
        .claims(&verifier, &IdNonce::new(nonce.to_string()))
        .map_err(|_| failed(INVALID))?;
    let body = part(jwt, 1)?;
    let object = identifier(&body["oid"]).ok_or_else(|| failed(INVALID))?;
    let issued = claims.issue_time();
    let observed = Timestamp::new(issued.timestamp(), issued.timestamp_subsec_nanos() as i32)
        .map_err(|_| failed(INVALID))?;
    if identifier(&body["tid"]) != Some(reg.tenant)
        || claims.subject().as_str().is_empty()
        || claims.subject().as_str().len() > 1024
        || claims
            .authorized_party()
            .is_some_and(|p| p.as_str() != reg.client.to_string())
        || claims.audiences().len() != 1
        || observed.as_second() > now.as_second() + 120
        || issued >= claims.expiration()
        || body
            .get("nbf")
            .is_some_and(|n| n.as_i64().is_none_or(|t| t > now.as_second() + 120))
    {
        return Err(failed(INVALID));
    }
    if let Some(expected) = body.get("at_hash") {
        let actual = digest(access.ok_or_else(|| failed(INVALID))?.as_bytes());
        if expected != &B64.encode(&actual[..16]) {
            return Err(failed(INVALID));
        }
    }
    let name = body["name"]
        .as_str()
        .map(str::trim)
        .filter(|v| safe_name(v))
        .unwrap_or("Microsoft user")
        .to_owned();
    Ok(Identity {
        object,
        name,
        claims: (!graph).then(|| groups(&body, observed.min(now))),
    })
}

fn identifier(value: &Value) -> Option<Uuid> {
    let id = value.as_str()?;
    let parsed = id.parse::<Uuid>().ok()?;
    (id.len() == 36 && !parsed.is_nil()).then_some(parsed)
}

fn groups(body: &Value, at: Timestamp) -> Observation {
    let unavailable = |code| Observation {
        at,
        memberships: vec![],
        error: Some(code),
    };
    let malformed = || unavailable("groups_invalid");
    let mut overage = match body.get("hasgroups") {
        None => false,
        Some(Value::Bool(true)) => true,
        _ => return malformed(),
    };
    if let Some(names) = body.get("_claim_names") {
        if !names.is_object() {
            return malformed();
        }
        if let Some(value) = names.get("groups") {
            if value.as_str().is_none_or(str::is_empty) {
                return malformed();
            }
            overage = true;
        }
    }
    match body.get("groups") {
        None if overage => unavailable("groups_overage"),
        None => unavailable("groups_absent"),
        Some(Value::Array(values)) if !overage && values.len() <= 200 => {
            let Some(memberships) = values
                .iter()
                .map(identifier)
                .collect::<Option<HashSet<Uuid>>>()
            else {
                return malformed();
            };
            Observation {
                at,
                memberships: memberships.into_iter().collect(),
                error: None,
            }
        }
        _ => malformed(),
    }
}

pub(super) enum Person {
    Blocked,
    Active {
        name: String,
        observation: Observation,
    },
}

impl Provider {
    // Application access is short lived, in memory and tied to one client
    // and tenant. The only grant types are authorization_code and client_credentials.
    async fn application_token(&self, reg: Registration) -> Remote<String> {
        let mut cache = self.application_token.lock().await;
        if let Some((registration, until, token)) = cache.as_ref()
            && *registration == reg
            && Instant::now() < *until
        {
            return Ok(token.clone());
        }
        let start = Instant::now();
        let response = self
            .send(self.token_request(
                reg,
                &[
                    ("grant_type", "client_credentials"),
                    ("scope", "https://graph.microsoft.com/.default"),
                ],
            )?)
            .await?;
        let token = response["access_token"]
            .as_str()
            .filter(|s| {
                !s.is_empty() && s.len() <= 65536 && s.bytes().all(|b| b.is_ascii_graphic())
            })
            .ok_or_else(|| failed(UNAVAILABLE))?;
        let seconds = response["expires_in"]
            .as_u64()
            .filter(|s| *s > 0)
            .ok_or_else(|| failed(UNAVAILABLE))?
            .min(86400);
        if response["token_type"]
            .as_str()
            .is_none_or(|t| !t.eq_ignore_ascii_case("bearer"))
        {
            return Err(failed(UNAVAILABLE));
        }
        *cache = Some((
            reg,
            start + Duration::from_secs(seconds.saturating_sub(120)),
            token.to_owned(),
        ));
        Ok(token.to_owned())
    }

    async fn graph(&self, reg: Registration, request: RequestBuilder) -> Remote<Value> {
        let token = self.application_token(reg).await?;
        let result = self.send(request.bearer_auth(&token)).await;
        if matches!(&result,Err(f) if f.code=="microsoft_access_denied") {
            let mut cache = self.application_token.lock().await;
            if cache
                .as_ref()
                .is_some_and(|(_, _, current)| current == &token)
            {
                *cache = None;
            }
        }
        result
    }

    pub async fn check_directory(&self, reg: Registration, groups: &[Uuid]) -> Remote<()> {
        tokio::time::timeout(Duration::from_secs(45), async {
            // Verify both Graph read permissions even during initial setup.
            for query in [
                "users?$top=1&$select=id,accountEnabled",
                "groups?$top=1&$select=id,securityEnabled",
            ] {
                let result = self
                    .graph(reg, self.http.get(format!("{GRAPH}/{query}")))
                    .await?;
                if !result["value"].is_array() {
                    return Err(failed(INCOMPLETE));
                }
            }
            for id in groups {
                let raw = self
                    .graph(
                        reg,
                        self.http.get(format!(
                            "{GRAPH}/groups/{id}?$select=id,securityEnabled,visibility"
                        )),
                    )
                    .await?;
                if identifier(&raw["id"]) != Some(*id)
                    || raw["securityEnabled"] != true
                    || !matches!(
                        raw.get("visibility"),
                        Some(Value::Null) | Some(Value::String(_))
                    )
                    || raw["visibility"]
                        .as_str()
                        .is_some_and(|s| s.eq_ignore_ascii_case("HiddenMembership"))
                {
                    return Err(failed("directory_group_invalid"));
                }
            }
            Ok(())
        })
        .await
        .unwrap_or(Err(failed(UNAVAILABLE)))
    }

    pub async fn person(&self, reg: Registration, object: Uuid, groups: &[Uuid]) -> Remote<Person> {
        tokio::time::timeout(Duration::from_secs(30), async {
            let at = Timestamp::now();
            let user = match self
                .graph(
                    reg,
                    self.http.get(format!(
                        "{GRAPH}/users/{object}?$select=id,accountEnabled,displayName"
                    )),
                )
                .await
            {
                Err(f) if f.code == "directory_object_missing" => return Ok(Person::Blocked),
                result => result?,
            };
            if identifier(&user["id"]) != Some(object) {
                return Err(failed(INCOMPLETE));
            }
            if !user["accountEnabled"]
                .as_bool()
                .ok_or_else(|| failed(INCOMPLETE))?
            {
                return Ok(Person::Blocked);
            }
            let name = user["displayName"]
                .as_str()
                .map(str::trim)
                .filter(|s| safe_name(s))
                .ok_or_else(|| failed(INCOMPLETE))?
                .to_owned();
            let mut memberships = Vec::new();
            for chunk in groups.chunks(20) {
                let raw = self
                    .graph(
                        reg,
                        self.http
                            .post(format!("{GRAPH}/users/{object}/checkMemberGroups"))
                            .json(&json!({"groupIds":chunk})),
                    )
                    .await?;
                let ids = raw["value"]
                    .as_array()
                    .filter(|ids| ids.len() <= chunk.len())
                    .ok_or_else(|| failed(INCOMPLETE))?;
                if raw.get("@odata.nextLink").is_some() {
                    return Err(failed(INCOMPLETE));
                }
                for value in ids {
                    let id = identifier(value)
                        .filter(|id| chunk.contains(id) && !memberships.contains(id))
                        .ok_or_else(|| failed(INCOMPLETE))?;
                    memberships.push(id);
                }
            }
            Ok(Person::Active {
                name,
                observation: Observation {
                    at,
                    memberships,
                    error: None,
                },
            })
        })
        .await
        .unwrap_or(Err(failed(UNAVAILABLE)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::microsoft::tests::peer;

    #[test]
    fn retry_after_rounds_http_dates_up_to_whole_seconds() {
        let date = "Thu, 01 Jan 1970 00:00:10 GMT";
        let start = SystemTime::UNIX_EPOCH;
        let delay = |millis| retry_after(date, start + Duration::from_millis(millis));
        assert_eq!(delay(7500), Some(3));
        assert_eq!(delay(8000), Some(2));
        assert_eq!(delay(11000), Some(1));
        assert_eq!(retry_after("42", start), Some(42));
        assert_eq!(retry_after("invalid", start), None);
    }

    #[tokio::test]
    async fn checks_claims_issuer_nonce_timing_and_group_forms() {
        let (reg, provider, _) = peer::fixture().await;
        let keys = provider.metadata(reg, Fetch::Cached).await.unwrap();
        let now = Timestamp::from_second(1700000000).unwrap();
        let object = Uuid::new_v4();
        let token = |fields| peer::signed(reg, object, "nonce", &fields, "first", now.as_second());
        let validate =
            |fields| verify(reg, keys.clone(), &token(fields), "nonce", None, false, now);
        for fields in [
            json!({"tid":Uuid::new_v4()}),
            json!({"iss":"https://invalid.example"}),
            json!({"oid":"not-a-uuid"}),
            json!({"sub":""}),
            json!({"exp":now.as_second()}),
            json!({"iat":now.as_second()+121}),
            json!({"nbf":now.as_second()+121}),
            json!({"nonce":"other"}),
            json!({"aud":Uuid::new_v4()}),
            json!({"azp":"different client"}),
            json!({"at_hash":"unverified"}),
        ] {
            assert!(validate(fields.clone()).is_err(), "accepted {fields}");
        }
        let groups = |fields| validate(fields).unwrap().claims.unwrap();
        let id = Uuid::new_v4();
        let skewed = groups(json!({"groups":[id,id],"iat":now.as_second()+120}));
        assert_eq!(skewed.memberships, vec![id]);
        assert_eq!(skewed.at, now);
        let earlier = groups(json!({"groups":[],"iat":now.as_second()-60}));
        assert_eq!(earlier.at.as_second(), now.as_second() - 60);
        assert_eq!(groups(json!({"groups":[]})).error, None);
        assert_eq!(groups(json!({})).error, Some("groups_absent"));
        for fields in [
            json!({"hasgroups":true}),
            json!({"_claim_names":{"groups":"src1"}}),
        ] {
            assert_eq!(groups(fields).error, Some("groups_overage"));
        }
        for fields in [
            json!({"groups":[1]}),
            json!({"groups":[],"hasgroups":true}),
            json!({"groups":vec![id;201]}),
            json!({"groups":null}),
        ] {
            assert_eq!(groups(fields).error, Some("groups_invalid"));
        }
        assert!(
            verify(
                reg,
                keys,
                &token(json!({"groups":"ignored"})),
                "nonce",
                None,
                true,
                now
            )
            .unwrap()
            .claims
            .is_none()
        );
    }
}
