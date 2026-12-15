//! The Broker executable owns its identity and TLS configuration. Only action
//! names and a private file path are arguments. Never route a failed request
//! through the direct client.
use super::client::{Broker, domain_error, unavailable};
use crate::{
    Error, Result,
    contracts::{self, Tool},
};
use serde_json::Value;
use std::{io::Write, process::Stdio, time::Duration};
use tokio::{
    io::AsyncReadExt,
    process::Command,
    time::{sleep, timeout},
};

fn identifier(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.as_bytes()[0].is_ascii_alphanumeric()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

impl Broker {
    pub fn validate(&self) -> Result<()> {
        if self
            .service
            .as_deref()
            .is_some_and(|s| !identifier(s) || s.contains('.'))
            || self
                .actions
                .iter()
                .any(|(name, id)| contracts::tool(name).is_none() || !identifier(id))
        {
            return Err(Error::bad("Invalid Broker service or action mapping."));
        }
        let mut names = std::collections::BTreeSet::new();
        for tool in contracts::tools() {
            if !names.insert(self.action(tool)) {
                return Err(Error::bad("Two tools map to the same Broker action."));
            }
        }
        Ok(())
    }
    fn action<'a>(&'a self, t: &Tool) -> &'a str {
        self.actions
            .get(t.name)
            .map(String::as_str)
            .unwrap_or(t.name)
    }
    pub async fn call(&self, t: &Tool, input: &Value) -> Result<Value> {
        let mut file = tempfile::NamedTempFile::new()?;
        serde_json::to_writer(&mut file, input)?;
        file.flush()?;
        let service = self.service.as_deref().unwrap_or("pages");
        let action = self.action(t);
        let mut attempts = 0;
        loop {
            let mut cmd = Command::new("agent-access");
            cmd.kill_on_drop(true)
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .stdout(Stdio::piped());
            // Leave agent-access's own connection and identity variables intact.
            for key in [
                "PAGES_TOKEN",
                "PAGES_TOKEN_FILE",
                "DATABASE_URL",
                "PAGES_CONFIG",
                "PAGES_PROFILE",
            ] {
                cmd.env_remove(key);
            }
            if let Some(path) = &self.config {
                cmd.arg("--config").arg(path);
            }
            cmd.arg("invoke")
                .arg(format!("{service}.{action}"))
                .arg("--input-file")
                .arg(file.path());
            let mut child = cmd.spawn().map_err(|_| {
                Error::new(
                    503,
                    "broker_unavailable",
                    "Could not start agent-access. Check PATH and the Broker profile.",
                )
            })?;
            let (code, reply) = timeout(Duration::from_secs(90), async {
                let mut bytes = Vec::new();
                let mut stdout = child
                    .stdout
                    .take()
                    .unwrap()
                    .take((super::MAX_RESPONSE + 1) as u64);
                stdout
                    .read_to_end(&mut bytes)
                    .await
                    .map_err(|_| unavailable(t.write))?;
                if bytes.len() > super::MAX_RESPONSE {
                    return Err(unavailable(t.write));
                }
                let code = child.wait().await.map_err(|_| unavailable(t.write))?.code();
                let reply =
                    serde_json::from_slice::<Value>(&bytes).map_err(|_| unavailable(t.write))?;
                Ok((code, reply))
            })
            .await
            .map_err(|_| unavailable(t.write))??;
            if let Some(id) = reply["brokerRequestId"]
                .as_str()
                .filter(|id| identifier(id))
            {
                eprintln!("Broker request {id}");
            }
            // Only the Broker's admission throttle is safe for automatic retry.
            // Never replay an upstream write or an uncertain dispatch.
            let unknown = reply["result"]["mutationStatus"] == "unknown";
            if !unknown && reply["reasonCode"] == "rate_limited" && attempts < 2 {
                let delay = reply["result"]["retryAfterSeconds"]
                    .as_u64()
                    .unwrap_or(1 << attempts)
                    .max(1);
                if delay > 15 {
                    return Err(Error::new(
                        429,
                        "rate_limited",
                        "Broker rate limit reached. Try again later.",
                    ));
                }
                attempts += 1;
                eprintln!("Broker rate limit reached. Waiting {delay}s.");
                sleep(Duration::from_secs(delay)).await;
                continue;
            }
            return response(t, service, action, code, reply);
        }
    }
}

fn response(
    t: &Tool,
    service: &str,
    action: &str,
    code: Option<i32>,
    mut envelope: Value,
) -> Result<Value> {
    let upstream = &envelope["result"]["upstreamMcp"];
    if envelope["decision"] == "allow"
        && code == Some(0)
        && upstream["isError"] == false
        && envelope["service"] == service
        && envelope["action"] == action
    {
        if t.write && envelope["result"]["mutationStatus"] != "applied_unverified" {
            return Err(unavailable(true));
        }
        let value = envelope["result"]["upstreamMcp"]["structuredContent"].take();
        if !t.valid_output(&value) {
            return Err(unavailable(t.write));
        }
        return Ok(value);
    }
    // Imported write failures carry mutationStatus=unknown even when the
    // upstream sent an authoritative rejection. Preserve explicit Pages
    // errors such as operation_mismatch instead of returning an old receipt.
    if upstream["isError"] == true && upstream["structuredContent"]["error"]["code"].is_string() {
        let body = &upstream["structuredContent"];
        let status = match body["error"]["code"].as_str() {
            Some("unauthorized") => 401,
            Some("forbidden" | "microsoft_sign_in_required") => 403,
            Some("not_found") => 404,
            Some(
                "revision_conflict" | "title_unavailable" | "operation_mismatch" | "review_stale"
                | "upload_consumed" | "upload_expired" | "chunk_conflict",
            ) => 409,
            Some("rate_limited") => 429,
            Some("commit_unknown" | "unavailable" | "internal") => {
                return Err(unavailable(t.write));
            }
            _ if body["error"]["retryable"] == true => 503,
            _ => 400,
        };
        return Err(domain_error(body, status));
    }
    if t.write && envelope["result"]["mutationStatus"] == "unknown" {
        return Err(unavailable(true));
    }
    if code == Some(7) {
        return Err(Error::new(
            429,
            "rate_limited",
            "Broker rate limit reached. Try again later.",
        ));
    }
    if envelope["decision"] == "deny" || matches!(code, Some(2 | 6)) {
        return Err(Error::new(
            403,
            "broker_denied",
            "Broker denied access. Check action grants and your personal Pages credential.",
        ));
    }
    Err(unavailable(
        t.write && envelope["result"]["toolDispatched"] != false,
    ))
}
