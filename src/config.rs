use crate::{Error, Result};
use serde::Deserialize;
use std::{fs, net::SocketAddr, path::Path};
use url::Url;

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub management_origin: String,
    pub content_origin: String,
    pub broker_origin: Option<String>,
    pub management_bind: SocketAddr,
    pub content_bind: SocketAddr,
    pub health_bind: SocketAddr,
    pub broker_bind: Option<SocketAddr>,
    #[serde(default = "pool_size")]
    pub pool_size: u32,
    #[serde(skip)]
    pub cursor_key: String,
}
fn pool_size() -> u32 {
    8
}

impl Config {
    pub fn load(path: &Path) -> Result<Self> {
        let text = fs::read_to_string(path)
            .map_err(|_| Error::bad("Cannot read the Pages configuration file."))?;
        let mut c: Self = toml::from_str(&text)
            .map_err(|_| Error::bad("Invalid or unknown configuration field. Check pages.toml."))?;
        c.cursor_key = protected_value("PAGES_CURSOR_KEY")?;
        c.validate()?;
        Ok(c)
    }

    pub fn test() -> Self {
        Self {
            management_origin: "http://localhost:3000".into(),
            content_origin: "http://127.0.0.1:3001".into(),
            broker_origin: None,
            broker_bind: None,
            management_bind: "127.0.0.1:3000".parse().unwrap(),
            content_bind: "127.0.0.1:3001".parse().unwrap(),
            health_bind: "127.0.0.1:3002".parse().unwrap(),
            pool_size: 8,
            cursor_key: crate::secret(),
        }
    }

    pub fn validate(&self) -> Result<()> {
        let mut hosts = Vec::new();
        for raw in [
            Some(&self.management_origin),
            Some(&self.content_origin),
            self.broker_origin.as_ref(),
        ]
        .into_iter()
        .flatten()
        {
            let url = Url::parse(raw).map_err(|_| Error::bad("Invalid external origin."))?;
            let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
            if (url.scheme() != "https" && !(url.scheme() == "http" && local))
                || url.origin().ascii_serialization() != *raw
                || url.host_str().is_none()
                || url.host_str().unwrap().ends_with('.')
            {
                return Err(Error::bad(
                    "Use a canonical HTTPS origin with no path or trailing slash. HTTP is limited to loopback.",
                ));
            }
            let host = url.host_str().unwrap().to_owned();
            if hosts.contains(&host) {
                return Err(Error::bad(
                    "Use separate host names for management, content and Broker.",
                ));
            }
            hosts.push(host);
        }
        let mut binds = Vec::new();
        for bind in [
            Some(self.management_bind),
            Some(self.content_bind),
            Some(self.health_bind),
            self.broker_bind,
        ]
        .into_iter()
        .flatten()
        {
            if !bind.ip().is_loopback() || bind.port() == 0 || binds.contains(&bind) {
                return Err(Error::bad(
                    "Listeners must use distinct, private loopback addresses with fixed ports.",
                ));
            }
            binds.push(bind);
        }
        if self.broker_bind.is_some() != self.broker_origin.is_some() {
            return Err(Error::bad("Configure both Broker origin and bind address."));
        }
        if !(2..=128).contains(&self.pool_size) || self.cursor_key.len() < 32 {
            return Err(Error::bad(
                "Choose a pool size from 2 to 128 and a random cursor key of at least 32 bytes.",
            ));
        }
        Ok(())
    }
}

pub fn protected_value(name: &str) -> Result<String> {
    let value = match (
        std::env::var(name).ok(),
        std::env::var_os(format!("{name}_FILE")),
    ) {
        (Some(value), None) => value,
        (None, Some(path)) => read_private(Path::new(&path))?,
        _ => {
            return Err(Error::bad(format!(
                "Supply exactly one of {name} or {name}_FILE."
            )));
        }
    };
    if value.trim().is_empty() {
        return Err(Error::bad(format!("{name} is empty.")));
    }
    Ok(value.trim_end_matches(['\n', '\r']).to_owned())
}

pub fn read_private(path: &Path) -> Result<String> {
    let mut file = fs::File::open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.len() > 65536 {
        return Err(Error::bad("Expected a small secret file."));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o077 != 0 {
            return Err(Error::bad("Restrict secret file permissions to the owner."));
        }
    }
    let mut s = String::new();
    std::io::Read::read_to_string(&mut file, &mut s)?;
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn separate_origins_and_private_binds() {
        let mut c = Config::test();
        c.validate().unwrap();
        for bad in [
            "http://localhost:9000",
            "https://localhost",
            "https://test.invalid/",
            "https://x@y.invalid",
            "http://x.invalid",
            "https://x.invalid?q=1",
        ] {
            c.content_origin = bad.into();
            assert!(c.validate().is_err(), "{bad}");
        }
        c.content_origin = "https://content.invalid".into();
        c.validate().unwrap();
        c.broker_bind = Some("0.0.0.0:3030".parse().unwrap());
        c.broker_origin = Some("https://private.invalid".into());
        assert!(c.validate().is_err());
    }
}
