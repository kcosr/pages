use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde_json::json;
use uuid::Uuid;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone)]
pub struct Error {
    pub status: StatusCode,
    pub code: String,
    pub message: String,
    pub retryable: bool,
}
impl Error {
    pub fn new(status: u16, code: &str, message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::from_u16(status).expect("valid status"),
            code: code.into(),
            message: message.into(),
            retryable: matches!(status, 429 | 503 | 504),
        }
    }
    pub fn bad(message: impl Into<String>) -> Self {
        Self::new(400, "invalid_request", message)
    }
    pub fn conflict(code: &str, message: impl Into<String>) -> Self {
        Self::new(409, code, message)
    }
    pub fn missing() -> Self {
        Self::new(404, "not_found", "The requested resource is unavailable.")
    }
    pub fn forbidden() -> Self {
        Self::new(
            403,
            "forbidden",
            "You do not have permission to perform this action.",
        )
    }
    pub fn unauthorized() -> Self {
        Self::new(401, "unauthorized", "Sign in or supply a valid credential.")
    }
    pub fn internal() -> Self {
        Self::new(500, "internal", "The operation could not be completed.")
    }
    pub fn unavailable() -> Self {
        Self::new(
            503,
            "unavailable",
            "The service is temporarily unavailable.",
        )
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} — {}", self.code, self.message)
    }
}
impl std::error::Error for Error {}
impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let request_id = crate::server::REQUEST_ID
            .try_with(|id| *id)
            .unwrap_or_else(|_| Uuid::new_v4());
        tracing::info!(%request_id, code=%self.code, status=self.status.as_u16(), "request declined");
        (self.status,Json(json!({"error":{"code":self.code,"message":self.message,"request_id":request_id,"retryable":self.retryable}}))).into_response()
    }
}
impl From<sqlx::Error> for Error {
    fn from(e: sqlx::Error) -> Self {
        if let Some(d) = e.as_database_error() {
            let state = d.code().unwrap_or_default();
            tracing::warn!(sqlstate=?state,constraint=d.constraint(),"database rejected operation");
            return match state.as_ref() {
                "23505" if d.constraint() == Some("active_sibling_name") => Self::conflict(
                    "title_unavailable",
                    "Choose a different name in this folder.",
                ),
                "23505" => Self::conflict("already_exists", "This entry already exists."),
                "23503" | "23P01" => Self::conflict(
                    "reference_changed",
                    "A related record changed. Refresh and retry.",
                ),
                "23502" | "23514" | "22P02" | "22001" | "22003" => {
                    Self::bad("Check the supplied values.")
                }
                "40P01" | "40001" | "55P03" | "57014" => Self::new(
                    503,
                    "retry_transaction",
                    "Retry with the same operation ID.",
                ),
                "57P01" | "57P02" | "57P03" | "08006" => Self::unavailable(),
                _ => Self::internal(),
            };
        }
        if matches!(e, sqlx::Error::RowNotFound) {
            return Self::missing();
        }
        if matches!(
            e,
            sqlx::Error::ColumnDecode { .. }
                | sqlx::Error::ColumnNotFound(_)
                | sqlx::Error::Decode(_)
        ) {
            tracing::error!("database result did not match the expected type");
            return Self::internal();
        }
        Self::unavailable()
    }
}
impl From<serde_json::Error> for Error {
    fn from(_: serde_json::Error) -> Self {
        Self::bad("Input does not match the operation schema.")
    }
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::new(
            500,
            "io_error",
            format!("Local I/O failed ({:?}).", e.kind()),
        )
    }
}
