//! Stateless Streamable HTTP. The surrounding listener checks host, origin,
//! body limits and bearer authentication for every request including discovery.
//! rmcp provides the versioned protocol models. No transport session carries
//! authority from one request to the next.
use crate::{Actor, App, Error, Result, contracts};
use axum::{
    Json,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use rmcp::model::{
    CallToolRequestParams, CallToolResult, ContentBlock, Implementation, InitializeRequestParams,
    InitializeResult, ProtocolVersion, RequestId, ServerCapabilities, Tool, ToolAnnotations,
};
use serde_json::{Value, json};
use uuid::Uuid;

pub const PROTOCOL: &str = "2025-11-25";
pub const MAX_REQUEST_BYTES: usize = 1024 * 1024;

fn one_header<'a>(h: &'a HeaderMap, name: &str) -> Result<Option<&'a str>> {
    let mut values = h.get_all(name).iter();
    let value = values
        .next()
        .map(|v| v.to_str())
        .transpose()
        .map_err(|_| Error::bad("Malformed MCP header"))?;
    if values.next().is_some() {
        return Err(Error::bad("Duplicate MCP header"));
    }
    Ok(value)
}

fn transport(h: &HeaderMap, bytes: usize) -> Result<Option<&str>> {
    if bytes > MAX_REQUEST_BYTES {
        return Err(Error::new(413, "too_large", "MCP request exceeds 1 MiB"));
    }
    let kind = one_header(h, "content-type")?.unwrap_or_default();
    let mut parts = kind.split(';').map(str::trim);
    if !parts
        .next()
        .unwrap_or_default()
        .eq_ignore_ascii_case("application/json")
        || !parts.all(|p| {
            p.eq_ignore_ascii_case("charset=utf-8") || p.eq_ignore_ascii_case("charset=\"utf-8\"")
        })
        || h.contains_key(header::CONTENT_ENCODING)
    {
        return Err(Error::new(
            415,
            "unsupported_media_type",
            "Send UTF-8 application/json",
        ));
    }
    let accepts = |mime: &str| {
        h.get_all(header::ACCEPT)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(','))
            .any(|v| {
                let mut parts = v.split(';').map(str::trim);
                parts.next().is_some_and(|t| t.eq_ignore_ascii_case(mime))
                    && parts.all(|p| {
                        p.strip_prefix("q=")
                            .is_none_or(|q| q.parse::<f32>().is_ok_and(|n| n > 0.0 && n <= 1.0))
                    })
            })
    };
    if !(accepts("application/json") && accepts("text/event-stream")) {
        return Err(Error::new(
            406,
            "not_acceptable",
            "Accept application/json and text/event-stream",
        ));
    }
    if h.contains_key("mcp-session-id") {
        return Err(Error::bad("Pages does not allocate MCP sessions"));
    }
    let version = one_header(h, "mcp-protocol-version")?;
    if version.is_some_and(|v| v != PROTOCOL) {
        return Err(Error::bad("Unsupported MCP protocol version"));
    }
    Ok(version)
}

fn rpc(id: &Value, result: Value) -> Response {
    Json(json!({"jsonrpc":"2.0","id":id,"result":result})).into_response()
}
fn fault(id: &Value, code: i32, message: &str) -> Response {
    Json(json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})).into_response()
}

fn definition(t: &contracts::Tool) -> Tool {
    let mut hints = ToolAnnotations::new();
    hints.read_only_hint = Some(!t.write);
    hints.destructive_hint = Some(t.destructive);
    hints.idempotent_hint = Some(matches!(
        t.idempotency,
        "read" | "operation_id" | "upload_id+index"
    ));
    hints.open_world_hint = Some(false);
    Tool::new(
        t.name,
        t.description,
        t.input_schema.as_object().unwrap().clone(),
    )
    .with_raw_output_schema(t.output_schema.as_object().unwrap().clone().into())
    .with_annotations(hints)
}

fn tool_result(result: Result<Value>) -> CallToolResult {
    let (mut reply, value) = match result {
        Ok(value) => {
            let mut message = contracts::summary(&value);
            let link = if value["status"] == "active" {
                "viewer_url"
            } else {
                "version_url"
            };
            if let Some(url) = value[link].as_str() {
                message.push(' ');
                message.push_str(url);
            }
            (
                CallToolResult::success(vec![ContentBlock::text(message)]),
                value,
            )
        }
        Err(e) => {
            // JSON-RPC succeeds at the HTTP layer even for a rejected tool.
            // Include a machine-readable error for clients that validate the tool schema.
            let error = json!({"error":{
                "code":e.code, "message":e.message, "status":e.status.as_u16(),
                "retryable":e.retryable, "request_id":Uuid::new_v4()
            }});
            (
                CallToolResult::error(vec![ContentBlock::text(e.message)]),
                error,
            )
        }
    };
    reply.result_type = None;
    reply.structured_content = Some(value);
    reply
}

pub async fn handle(
    app: &App,
    actor: &Actor,
    headers: &HeaderMap,
    body: &[u8],
) -> Result<Response> {
    if actor.session || headers.contains_key(header::COOKIE) {
        return Err(Error::forbidden());
    }
    let version = transport(headers, body.len())?;
    let Ok(request) = contracts::parse_json(body) else {
        return Ok(fault(&Value::Null, -32700, "Parse error"));
    };
    let valid_id = request.get("id").is_some_and(|v| {
        serde_json::from_value::<RequestId>(v.clone()).is_ok()
            && v.as_str()
                .is_none_or(|s| s.len() <= 256 && !s.chars().any(char::is_control))
    });
    let id = if valid_id {
        &request["id"]
    } else {
        &Value::Null
    };
    let invalid = || fault(id, -32600, "Invalid request");
    let bad_params = || fault(id, -32602, "Invalid params");
    let Some(method) = request["method"].as_str() else {
        return Ok(invalid());
    };
    if request["jsonrpc"] != "2.0"
        || (request.get("id").is_some() && !valid_id)
        || !request
            .as_object()
            .unwrap()
            .keys()
            .all(|key| matches!(key.as_str(), "method" | "jsonrpc" | "id" | "params"))
    {
        return Ok(invalid());
    }
    if method != "initialize" && version.is_none() {
        return Err(Error::bad("MCP-Protocol-Version is required"));
    }
    let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
    let fields = |allowed: &[&str]| {
        params.as_object().is_some_and(|o| {
            o.keys()
                .all(|k| allowed.contains(&k.as_str()) || (k == "_meta" && o[k].is_object()))
        })
    };
    if !valid_id {
        if method == "notifications/initialized" && fields(&[]) {
            return Ok(StatusCode::ACCEPTED.into_response());
        }
        return Err(Error::bad("Unsupported MCP notification"));
    }
    let result = match method {
        "initialize" => {
            if !fields(&["protocolVersion", "capabilities", "clientInfo"]) {
                return Ok(bad_params());
            }
            let Ok(init) = serde_json::from_value::<InitializeRequestParams>(params) else {
                return Ok(bad_params());
            };
            if init.protocol_version != ProtocolVersion::V_2025_11_25 {
                // A bad protocol header fails at the HTTP boundary. Here we
                // already have an identified JSON-RPC initialization request.
                return Ok(Json(json!({"jsonrpc":"2.0","id":id,"error":{
                    "code":-32602, "message":"Unsupported protocol version",
                    "data":{"supported":[PROTOCOL]}
                }}))
                .into_response());
            }
            json!(InitializeResult::new(ServerCapabilities::builder().enable_tools().build())
                .with_protocol_version(ProtocolVersion::V_2025_11_25)
                .with_server_info(Implementation::new("pages",env!("CARGO_PKG_VERSION")))
                .with_instructions("Use a fresh operation_id for each mutation and query get_operation before retrying. create_page and create_version save inactive versions. Use activate_version separately to change what readers see."))
        }
        "ping" if fields(&[]) => json!({}),
        "tools/list" if fields(&[]) => {
            let tools: Vec<_> = contracts::tools()
                .iter()
                .filter(|t| t.visible_to(actor))
                .map(definition)
                .collect();
            json!({"tools":tools})
        }
        "tools/call" if fields(&["name", "arguments"]) => {
            if params.get("arguments").is_some_and(|v| !v.is_object()) {
                return Ok(bad_params());
            }
            let Ok(call) = serde_json::from_value::<CallToolRequestParams>(params) else {
                return Ok(bad_params());
            };
            let Some(tool) = contracts::tool(&call.name).filter(|t| t.visible_to(actor)) else {
                return Ok(fault(id, -32602, "Unknown tool"));
            };
            let args = Value::Object(call.arguments.unwrap_or_default());
            let result = if let Err(err) = tool.validate(&args) {
                Err(err)
            } else {
                crate::execute(app, actor, tool.name, args).await
            };
            json!(tool_result(result))
        }
        "tools/list" | "tools/call" | "ping" | "notifications/initialized" => {
            return Ok(bad_params());
        }
        _ => return Ok(fault(id, -32601, "Method not found")),
    };
    Ok(rpc(id, result))
}
