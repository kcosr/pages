//! A single-use loopback redirect for the installed client. Nothing in the
//! callback URL is copied to the browser response or the CLI's log.
use crate::{Error, Result};
use axum::{
    Router,
    extract::{RawQuery, State},
    http::{HeaderMap, Method, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use serde::Deserialize;
use std::{net::Ipv4Addr, process::Stdio, time::Duration};
use tokio::{
    net::TcpListener,
    process::Command,
    sync::{mpsc, oneshot},
    time::timeout,
};

#[derive(Clone)]
struct Pending {
    host: String,
    issuer: String,
    state: String,
    result: mpsc::Sender<Result<String>>,
}

#[derive(Deserialize)]
struct Redirect {
    state: String,
    iss: String,
    code: Option<String>,
    error: Option<String>,
}

fn reply(status: StatusCode, message: &'static str) -> Response {
    (
        status,
        [
            (header::CACHE_CONTROL, "no-store"),
            (header::REFERRER_POLICY, "no-referrer"),
            (header::CONNECTION, "close"),
        ],
        message,
    )
        .into_response()
}

async fn redirect(
    State(pending): State<Pending>,
    method: Method,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> Response {
    let invalid = || reply(StatusCode::BAD_REQUEST, "Invalid Pages sign-in response.");
    if method != Method::GET
        || !headers
            .get(header::HOST)
            .is_some_and(|h| h == pending.host.as_str())
    {
        return invalid();
    }
    let Some(reply_data) = query
        .filter(|q| q.len() <= 8192)
        .and_then(|q| serde_urlencoded::from_str::<Redirect>(&q).ok())
        .filter(|q| q.state == pending.state)
    else {
        // An unrelated local request must not consume the pending login.
        return invalid();
    };
    let result = match (reply_data.code, reply_data.error) {
        _ if reply_data.iss != pending.issuer => Err(Error::bad(
            "Pages returned an unexpected authorization issuer.",
        )),
        (Some(code), None) if super::client::valid_token(&code) => Ok(code),
        (None, Some(_)) => Err(Error::new(
            403,
            "forbidden",
            "Authorization was denied or canceled.",
        )),
        _ => Err(Error::bad("Invalid Pages authorization response.")),
    };
    let status = if result.is_ok() {
        StatusCode::OK
    } else {
        StatusCode::BAD_REQUEST
    };
    if pending.result.try_send(result).is_err() {
        return invalid();
    }
    reply(
        status,
        "Return to the Pages CLI to check sign-in. You can close this tab.",
    )
}

fn open_browser(url: &str) {
    #[cfg(target_os = "macos")]
    let mut browser = Command::new("open");
    #[cfg(windows)]
    let mut browser = {
        let mut command = Command::new("rundll32.exe");
        command.arg("url.dll,FileProtocolHandler");
        command
    };
    #[cfg(not(any(target_os = "macos", windows)))]
    let mut browser = Command::new("xdg-open");
    browser.arg(url);
    tokio::spawn(async move {
        let status = browser
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await;
        if !status.is_ok_and(|s| s.success()) {
            eprintln!("Could not open a browser. Open the URL above on this computer.");
        }
    });
}

pub(super) struct Callback {
    listener: TcpListener,
    host: String,
}

impl Callback {
    pub async fn bind() -> Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let host = listener.local_addr()?.to_string();
        Ok(Self { listener, host })
    }

    pub fn uri(&self) -> String {
        format!("http://{}/oauth/callback", self.host)
    }

    pub async fn code(
        self,
        issuer: &str,
        state: String,
        url: &str,
        no_browser: bool,
    ) -> Result<String> {
        let (result, mut incoming) = mpsc::channel(1);
        let (stop, stopped) = oneshot::channel();
        let app = Router::new()
            .route("/oauth/callback", get(redirect))
            .with_state(Pending {
                host: self.host,
                issuer: issuer.to_owned(),
                state,
                result,
            });
        let mut server = tokio::spawn(async move {
            axum::serve(self.listener, app)
                .with_graceful_shutdown(async {
                    let _ = stopped.await;
                })
                .await
        });
        eprintln!("Authorize Pages CLI in a browser on this computer within five minutes.\n{url}");
        if !no_browser {
            open_browser(url)
        }
        let result = timeout(Duration::from_secs(300), incoming.recv()).await;
        let _ = stop.send(());
        // Flush the callback page without waiting indefinitely for speculative connections.
        if timeout(Duration::from_secs(2), &mut server).await.is_err() {
            server.abort();
        }
        result
            .map_err(|_| {
                Error::new(
                    401,
                    "unauthorized",
                    "Sign-in timed out. Run pages login again.",
                )
            })?
            .ok_or_else(Error::unavailable)?
    }
}
