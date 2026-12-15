use crate::{
    Error, Result,
    contracts::{self, Tool},
};
use clap::{Args, ValueEnum};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::Read,
    path::{Path, PathBuf},
    time::Duration,
};
use uuid::Uuid;

#[derive(Clone, Copy, Deserialize, ValueEnum, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Via {
    #[default]
    Direct,
    Broker,
}

#[derive(Args)]
pub struct Connection {
    /// Management origin for direct access. Requires HTTPS outside loopback.
    #[arg(long, env = "PAGES_URL")]
    url: Option<String>,
    /// TOML client settings. Keep raw credentials in separate files.
    #[arg(long, env = "PAGES_PROFILE")]
    profile: Option<PathBuf>,
    /// Read a Pages bearer from a private file instead of PAGES_TOKEN.
    #[arg(long, env = "PAGES_TOKEN_FILE")]
    token_file: Option<PathBuf>,
    /// Broker mode uses agent-access credentials exclusively.
    #[arg(long, env = "PAGES_VIA", value_enum)]
    via: Option<Via>,
    /// agent-access configuration with Broker connection and identity settings.
    #[arg(long, env = "PAGES_BROKER_CONFIG")]
    broker_config: Option<PathBuf>,
    /// Print exactly one JSON value to standard output.
    #[arg(long)]
    pub json: bool,
}
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Profile {
    url: Option<String>,
    token_file: Option<PathBuf>,
    project: Option<Uuid>,
    via: Option<Via>,
    #[serde(default)]
    broker: Broker,
}
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Broker {
    pub config: Option<PathBuf>,
    pub service: Option<String>,
    #[serde(default)]
    pub actions: BTreeMap<String, String>,
}
struct Direct {
    url: String,
    client: reqwest::Client,
    token: String,
}
enum Transport {
    Direct(Direct),
    Broker(Broker),
}
pub(super) struct Client {
    pub project: Option<Uuid>,
    transport: Transport,
}

fn private_token(path: &Path) -> Result<String> {
    let mut opts = std::fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = opts.read(true).open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.len() > 4096 {
        return Err(Error::bad(
            "Use a regular token file of at most 4096 bytes.",
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o077 != 0 {
            return Err(Error::bad(
                "Restrict the token file to the owner (chmod 600).",
            ));
        }
    }
    let mut token = String::new();
    file.take(4097).read_to_string(&mut token)?;
    Ok(token.trim().to_owned())
}

impl Connection {
    pub(super) fn connect(self) -> Result<Client> {
        let mut profile = if let Some(path) = self.profile {
            let s = std::fs::read_to_string(path)?;
            toml::from_str::<Profile>(&s)
                .map_err(|_| Error::bad("Invalid client profile. Check field names and values."))?
        } else {
            Profile::default()
        };
        let transport = match self.via.or(profile.via).unwrap_or_default() {
            Via::Direct => {
                if self.broker_config.is_some() {
                    return Err(Error::bad("Use --via broker with --broker-config."));
                }
                let url = self.url.or(profile.url).ok_or_else(|| {
                    Error::bad("Set PAGES_URL or --url to the Pages management origin.")
                })?;
                let parsed =
                    url::Url::parse(&url).map_err(|_| Error::bad("Invalid management origin."))?;
                let local = match parsed.host() {
                    Some(url::Host::Domain("localhost")) => true,
                    Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
                    Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
                    _ => false,
                };
                if !(parsed.scheme() == "https" || (parsed.scheme() == "http" && local))
                    || parsed.host_str().is_none()
                    || parsed.path() != "/"
                    || parsed.query().is_some()
                    || parsed.fragment().is_some()
                    || !parsed.username().is_empty()
                    || parsed.password().is_some()
                {
                    return Err(Error::bad(
                        "Use an HTTPS management origin without credentials, paths or query parameters. HTTP is available on loopback only.",
                    ));
                }
                let token = if let Some(path) = self.token_file.or(profile.token_file) {
                    private_token(&path)?
                } else {
                    std::env::var("PAGES_TOKEN").map_err(|_| {
                        Error::bad("Set PAGES_TOKEN or --token-file to a scoped Pages credential.")
                    })?
                };
                if token.is_empty()
                    || token.len() > 4096
                    || !token.bytes().all(|c| c.is_ascii_graphic())
                {
                    return Err(Error::bad("Check the Pages credential."));
                }
                let client = reqwest::Client::builder()
                    .timeout(Duration::from_secs(90))
                    .connect_timeout(Duration::from_secs(10))
                    .redirect(reqwest::redirect::Policy::none())
                    .retry(reqwest::retry::never())
                    .build()
                    .map_err(|_| Error::internal())?;
                Transport::Direct(Direct {
                    client,
                    url: parsed.origin().ascii_serialization(),
                    token,
                })
            }
            Via::Broker => {
                if self.url.is_some() || self.token_file.is_some() {
                    return Err(Error::bad(
                        "Use only Broker connection settings with --via broker.",
                    ));
                }
                profile.broker.config = self.broker_config.or(profile.broker.config);
                profile.broker.validate()?;
                Transport::Broker(profile.broker)
            }
        };
        Ok(Client {
            transport,
            project: profile.project,
        })
    }
}

pub(super) fn unavailable(write: bool) -> Error {
    if write {
        Error::new(
            503,
            "uncertain_outcome",
            "The write outcome is unknown. Check the original operation ID before retrying.",
        )
    } else {
        Error::new(
            503,
            "unavailable",
            "The service did not return a valid response. Check the connection and permissions.",
        )
    }
}

pub(super) fn domain_error(value: &Value, status: u16) -> Error {
    let error = &value["error"];
    let code = error["code"]
        .as_str()
        .filter(|c| c.len() <= 80 && c.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
        .unwrap_or("request_failed");
    let message = error["message"]
        .as_str()
        .unwrap_or("Request rejected.")
        .chars()
        .filter(|c| !c.is_control())
        .take(512)
        .collect::<String>();
    Error::new(status, code, message)
}

impl Direct {
    async fn send(&self, request: reqwest::RequestBuilder, write: bool) -> Result<Value> {
        let mut response = request
            .bearer_auth(&self.token)
            .send()
            .await
            .map_err(|_| unavailable(write))?;
        let status = response.status();
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| unavailable(write))? {
            if bytes.len() + chunk.len() > super::MAX_RESPONSE {
                return Err(unavailable(write));
            }
            bytes.extend_from_slice(&chunk)
        }
        if status.is_redirection() {
            return Err(Error::bad("Refusing a redirect from the Pages API."));
        }
        if status.is_server_error() {
            return Err(unavailable(write));
        }
        if !status.is_success() {
            let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
            return Err(domain_error(&value, status.as_u16()));
        }
        serde_json::from_slice(&bytes).map_err(|_| unavailable(write))
    }
    async fn call(&self, tool: &Tool, mut input: Value) -> Result<Value> {
        let (path, payload) = split(tool, &mut input)?;
        let url = format!("{}/api/v1{}", self.url, path);
        let request = match tool.method {
            "GET" => self.client.get(url).query(payload),
            "POST" => self.client.post(url).json(payload),
            "PUT" => self.client.put(url).json(payload),
            _ => return Err(Error::internal()),
        };
        self.send(request, tool.write).await
    }
}

/// Build paths only from schema-checked UUIDs and chunk numbers.
fn split<'a>(tool: &Tool, input: &'a mut Value) -> Result<(String, &'a mut Value)> {
    let mut path = tool.path.to_owned();
    for param in tool
        .path
        .split('/')
        .filter_map(|s| s.strip_prefix('{')?.strip_suffix('}'))
    {
        let v = input
            .as_object_mut()
            .and_then(|o| o.remove(param))
            .ok_or_else(Error::internal)?;
        let component = if param == "index" {
            v.as_u64().ok_or_else(Error::internal)?.to_string()
        } else {
            crate::parse::<Uuid>(&v)?.to_string()
        };
        path = path.replace(&format!("{{{param}}}"), &component);
    }
    if tool.method == "GET" {
        input
            .as_object_mut()
            .ok_or_else(Error::internal)?
            .retain(|_, v| !v.is_null())
    }
    Ok((path, input))
}

impl Client {
    pub fn brokered(&self) -> bool {
        matches!(self.transport, Transport::Broker(_))
    }
    pub async fn call(&self, name: &str, input: Value) -> Result<Value> {
        self.request(name, input, true).await
    }

    pub async fn request(&self, name: &str, input: Value, can_recover: bool) -> Result<Value> {
        let tool = contracts::tool(name).ok_or_else(Error::internal)?;
        tool.validate(&input)?;
        let result = match &self.transport {
            Transport::Direct(http) => http.call(tool, input.clone()).await,
            Transport::Broker(broker) => broker.call(tool, &input).await,
        };
        let result = match result {
            Err(e)
                if can_recover
                    && e.code == "uncertain_outcome"
                    && tool.idempotency == "operation_id" =>
            {
                // A lost response may hide a committed write. Only query the
                // actor's original receipt, never repeat the mutation here.
                let id = input.get("operation_id").ok_or_else(Error::internal)?;
                let data = json!({"operation_id":id});
                let query = contracts::tool("get_operation").unwrap();
                let lookup = match &self.transport {
                    Transport::Direct(http) => http.call(query, data).await,
                    Transport::Broker(broker) => broker.call(query, &data).await,
                };
                match lookup {
                    Ok(data)
                        if tool.valid_output(&data)
                            && data
                                .get("operation_id")
                                .is_none_or(|returned| returned == id) =>
                    {
                        data
                    }
                    _ => return Err(e),
                }
            }
            other => other?,
        };
        if !tool.valid_output(&result) {
            return Err(unavailable(tool.write));
        }
        Ok(result)
    }
    pub async fn upload(&self, upload: Uuid, data: Vec<u8>) -> Result<Value> {
        let Transport::Direct(http) = &self.transport else {
            return Err(Error::internal());
        };
        let path = format!("{}/api/v1/uploads/{upload}/bytes", http.url);
        let size = data.len();
        // The manifest and these immutable bytes come from the same bounded
        // read. A file changing during the request cannot swap package bytes.
        let body = axum::body::Bytes::from(data);
        let parts = (0..size)
            .step_by(64 * 1024)
            .map(move |i| Ok::<_, std::io::Error>(body.slice(i..size.min(i + 64 * 1024))));
        let request = http
            .client
            .put(path)
            .header("content-type", "application/octet-stream")
            .header("content-length", size)
            .body(reqwest::Body::wrap_stream(futures_util::stream::iter(
                parts,
            )));
        http.send(request, true).await
    }
}
