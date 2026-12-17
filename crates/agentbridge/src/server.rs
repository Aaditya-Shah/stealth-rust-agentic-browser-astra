//! The loopback HTTP server internals: the accept loop, request routing (`/rpc`, `/mcp`,
//! `/health`, `/`), token auth, and the command-to-app round-trip. The server owns no browser
//! state; it converts each request into a [`BridgeCommand`], sends a [`BridgeRequest`] on the
//! channel the app gave it, and blocks (with a timeout) on the reply channel.

use crate::{mcp, BridgeCommand, BridgeConfig, BridgeReply, BridgeRequest};
use serde_json::{json, Value};
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::time::Duration;
use tiny_http::{Header, Method, Request, Response, Server};

/// How long to wait for the app to answer a single command before giving up.
const REPLY_TIMEOUT: Duration = Duration::from_secs(30);
/// Upper bound on a request body we will read.
const MAX_BODY: u64 = 32 * 1024 * 1024;

/// Accept loop. Runs on the server thread until `shutdown` is set (stop() also calls
/// `server.unblock()` so a blocked `recv_timeout` returns promptly).
pub(crate) fn serve_loop(
    server: &Server,
    shutdown: &AtomicBool,
    config: &BridgeConfig,
    to_app: &Sender<BridgeRequest>,
) {
    loop {
        if shutdown.load(Ordering::SeqCst) {
            break;
        }
        match server.recv_timeout(Duration::from_millis(200)) {
            Ok(Some(req)) => handle(req, config, to_app),
            Ok(None) => {}
            Err(_) => break,
        }
    }
}

/// Does this command (recursively, through batches) contain an `Eval`?
fn contains_eval(cmd: &BridgeCommand) -> bool {
    match cmd {
        BridgeCommand::Eval { .. } => true,
        BridgeCommand::Batch { steps } => steps.iter().any(contains_eval),
        _ => false,
    }
}

/// Send one command to the app and block for its reply. Gates `Eval` on `allow_eval`.
pub(crate) fn run_command(
    cmd: BridgeCommand,
    to_app: &Sender<BridgeRequest>,
    allow_eval: bool,
) -> BridgeReply {
    if !allow_eval && contains_eval(&cmd) {
        return BridgeReply::err("eval is disabled (allow_eval=false)");
    }
    let (tx, rx) = mpsc::channel();
    if to_app.send(BridgeRequest { cmd, reply: tx }).is_err() {
        return BridgeReply::err("app is not accepting commands");
    }
    match rx.recv_timeout(REPLY_TIMEOUT) {
        Ok(reply) => reply,
        Err(mpsc::RecvTimeoutError::Timeout) => BridgeReply::err("timed out waiting for the app"),
        Err(mpsc::RecvTimeoutError::Disconnected) => BridgeReply::err("app dropped the reply channel"),
    }
}

fn json_header() -> Header {
    Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..])
        .expect("static header is valid")
}

fn text_header() -> Header {
    Header::from_bytes(&b"Content-Type"[..], &b"text/plain; charset=utf-8"[..])
        .expect("static header is valid")
}

fn respond_json(req: Request, status: u16, body: String) {
    let resp = Response::from_string(body)
        .with_status_code(status)
        .with_header(json_header());
    let _ = req.respond(resp);
}

fn respond_text(req: Request, status: u16, body: &str) {
    let resp = Response::from_string(body)
        .with_status_code(status)
        .with_header(text_header());
    let _ = req.respond(resp);
}

/// Bearer-token check. No configured token => always authorized.
fn authorized(req: &Request, token: &Option<String>) -> bool {
    match token {
        None => true,
        Some(t) => {
            let want = format!("Bearer {t}");
            req.headers()
                .iter()
                .any(|h| h.field.equiv("Authorization") && h.value.as_str() == want)
        }
    }
}

fn read_body(req: &mut Request) -> std::io::Result<String> {
    let mut buf = String::new();
    req.as_reader().take(MAX_BODY).read_to_string(&mut buf)?;
    Ok(buf)
}

/// Route one request and respond.
fn handle(req: Request, config: &BridgeConfig, to_app: &Sender<BridgeRequest>) {
    let is_get = matches!(req.method(), Method::Get);
    let is_post = matches!(req.method(), Method::Post);
    let path = req.url().split('?').next().unwrap_or("").to_string();

    if !authorized(&req, &config.token) {
        return respond_json(
            req,
            401,
            json!({ "ok": false, "error": "unauthorized" }).to_string(),
        );
    }

    match (is_get, is_post, path.as_str()) {
        (true, _, "/health") => respond_json(
            req,
            200,
            json!({ "ok": true, "port": config.port }).to_string(),
        ),
        (true, _, "/") => respond_text(req, 200, &help_page(config)),
        (_, true, "/rpc") => handle_rpc(req, config, to_app),
        (_, true, "/mcp") => handle_mcp(req, config, to_app),
        _ => respond_json(
            req,
            404,
            json!({ "ok": false, "error": "not found" }).to_string(),
        ),
    }
}

/// `POST /rpc`: one `{command,...}` or an array of them. Returns a single reply or an array of
/// replies. Unparseable JSON => 400.
fn handle_rpc(mut req: Request, config: &BridgeConfig, to_app: &Sender<BridgeRequest>) {
    let body = match read_body(&mut req) {
        Ok(b) => b,
        Err(e) => {
            return respond_json(
                req,
                400,
                json!({ "ok": false, "error": format!("could not read body: {e}") }).to_string(),
            )
        }
    };

    let value: Value = match serde_json::from_str(&body) {
        Ok(v) => v,
        Err(e) => {
            return respond_json(
                req,
                400,
                json!({ "ok": false, "error": format!("malformed JSON: {e}") }).to_string(),
            )
        }
    };

    if let Value::Array(items) = value {
        let replies: Vec<BridgeReply> = items
            .into_iter()
            .map(|item| match serde_json::from_value::<BridgeCommand>(item) {
                Ok(cmd) => run_command(cmd, to_app, config.allow_eval),
                Err(e) => BridgeReply::err(format!("bad command: {e}")),
            })
            .collect();
        respond_json(req, 200, serde_json::to_string(&replies).unwrap_or_else(|_| "[]".into()));
    } else {
        match serde_json::from_value::<BridgeCommand>(value) {
            Ok(cmd) => {
                let reply = run_command(cmd, to_app, config.allow_eval);
                respond_json(
                    req,
                    200,
                    serde_json::to_string(&reply).unwrap_or_else(|_| "{}".into()),
                );
            }
            Err(e) => respond_json(
                req,
                400,
                json!({ "ok": false, "error": format!("bad command: {e}") }).to_string(),
            ),
        }
    }
}

/// `POST /mcp`: JSON-RPC 2.0 for MCP.
fn handle_mcp(mut req: Request, config: &BridgeConfig, to_app: &Sender<BridgeRequest>) {
    let body = match read_body(&mut req) {
        Ok(b) => b,
        Err(e) => return respond_json(req, 200, jsonrpc_err(Value::Null, -32700, &format!("parse error: {e}"))),
    };
    let value: Value = match serde_json::from_str(&body) {
        Ok(v) => v,
        Err(e) => return respond_json(req, 200, jsonrpc_err(Value::Null, -32700, &format!("parse error: {e}"))),
    };

    let id = value.get("id").cloned().unwrap_or(Value::Null);
    let method = value.get("method").and_then(Value::as_str).unwrap_or("");
    let params = value.get("params").cloned().unwrap_or(Value::Null);

    let result: Result<Value, (i64, String)> = match method {
        "initialize" => Ok(json!({
            "protocolVersion": "2024-11-05",
            "serverInfo": { "name": "aster", "version": env!("CARGO_PKG_VERSION") },
            "capabilities": { "tools": {} }
        })),
        "tools/list" => Ok(json!({ "tools": mcp::tool_defs(config.allow_eval) })),
        "tools/call" => mcp_call(&params, config, to_app),
        "ping" => Ok(json!({})),
        // MCP notifications (e.g. notifications/initialized) expect no real result.
        m if m.starts_with("notifications/") => Ok(json!({})),
        other => Err((-32601, format!("method not found: {other}"))),
    };

    let envelope = match result {
        Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
        Err((code, msg)) => {
            json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": msg } })
        }
    };
    respond_json(req, 200, envelope.to_string());
}

fn jsonrpc_err(id: Value, code: i64, msg: &str) -> String {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": msg } }).to_string()
}

/// Handle `tools/call`: map to a command, run it, and wrap the reply as MCP content.
fn mcp_call(
    params: &Value,
    config: &BridgeConfig,
    to_app: &Sender<BridgeRequest>,
) -> Result<Value, (i64, String)> {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .ok_or((-32602, "missing tool name".to_string()))?;
    let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));

    let cmd = mcp::tool_to_command(name, &args, config.allow_eval).map_err(|e| (-32602, e))?;
    let is_screenshot = name == "aster_screenshot";
    let reply = run_command(cmd, to_app, config.allow_eval);

    if !reply.ok {
        let text = reply.error.unwrap_or_else(|| "error".to_string());
        return Ok(json!({ "content": [{ "type": "text", "text": text }], "isError": true }));
    }

    if is_screenshot {
        if let Some(b64) = screenshot_base64(&reply.data) {
            return Ok(json!({ "content": [{ "type": "image", "data": b64, "mimeType": "image/png" }] }));
        }
    }

    let text = match &reply.data {
        Value::String(s) => s.clone(),
        other => serde_json::to_string(other).unwrap_or_default(),
    };
    Ok(json!({ "content": [{ "type": "text", "text": text }] }))
}

/// Pull the base64 PNG out of a screenshot reply: either the data is the base64 string directly,
/// or an object with a `data`/`base64` field.
fn screenshot_base64(data: &Value) -> Option<String> {
    match data {
        Value::String(s) => Some(s.clone()),
        Value::Object(_) => data
            .get("data")
            .or_else(|| data.get("base64"))
            .and_then(Value::as_str)
            .map(str::to_string),
        _ => None,
    }
}

fn help_page(config: &BridgeConfig) -> String {
    format!(
        "Aster agent bridge (v{version}) on 127.0.0.1:{port}\n\
         \n\
         POST /rpc   one {{\"command\":\"...\"}} or an array of them -> BridgeReply(s)\n\
         POST /mcp   JSON-RPC 2.0 Model Context Protocol (initialize, tools/list, tools/call, ping)\n\
         GET  /health -> {{ok, port}}\n\
         GET  /        this help\n\
         \n\
         Auth: {auth}\n\
         Eval: {eval}\n\
         \n\
         CLI: aster-ctl --port {port} <command> [args]   (try: aster-ctl tools)\n",
        version = env!("CARGO_PKG_VERSION"),
        port = config.port,
        auth = if config.token.is_some() { "Authorization: Bearer <token> required" } else { "none" },
        eval = if config.allow_eval { "enabled" } else { "disabled" },
    )
}
