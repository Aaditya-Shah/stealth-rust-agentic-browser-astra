//! aster-agentbridge: lets an external agent (or the `aster-ctl` CLI) drive the browser with few,
//! batched calls. It runs a local HTTP server exposing two things on the same port:
//!   * `POST /mcp`  — JSON-RPC 2.0, the Model Context Protocol (tools/list, tools/call, initialize).
//!   * `POST /rpc`  — a plain `{command, ...}` / batch `[...]` control API the CLI uses.
//! The server never touches the engine itself; it turns each request into a [`BridgeCommand`] and
//! hands it to the app over a channel, then waits for the [`BridgeReply`] the app sends back. This
//! keeps all webview work on the UI thread.
//!
//! Binding is loopback-only (127.0.0.1). An optional token guards every request.
//!
//! PUBLIC API CONTRACT — the app crate codes against these signatures. Add items freely; do not
//! change the signatures below.

use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::thread::JoinHandle;

mod mcp;
mod server;

pub use mcp::tool_to_command;

/// One instruction for the browser. Serialized as `{ "command": "...", ...fields }`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "command", rename_all = "camelCase")]
pub enum BridgeCommand {
    /// Structured snapshot: tabs, active tab, mode. Cheap; call it to orient.
    State,
    ListTabs,
    NewTab { url: Option<String>, background: Option<bool> },
    CloseTab { id: u64 },
    ActivateTab { id: u64 },
    /// Address-bar style input (URL or search) on a tab (active tab if id is None).
    Navigate { input: String, id: Option<u64> },
    Back { id: Option<u64> },
    Forward { id: Option<u64> },
    Reload { id: Option<u64> },
    /// Readable text of the page (active tab if None). For an agent to "see" the page cheaply.
    ReadText { id: Option<u64> },
    /// Serialized DOM / outer HTML (bounded).
    ReadHtml { id: Option<u64> },
    /// Evaluate JS in the page and return its JSON result. Gated by `allow_eval` (off by default).
    Eval { id: Option<u64>, script: String },
    /// Click the first element matching a CSS selector.
    Click { id: Option<u64>, selector: String },
    /// Type text into the element matching a CSS selector (optionally submit).
    Type { id: Option<u64>, selector: String, text: String, submit: Option<bool> },
    /// PNG screenshot of the active tab, returned base64 in `BridgeReply.data`.
    Screenshot { id: Option<u64> },
    /// Run several commands in order and return all their replies. The whole point of the bridge:
    /// one round-trip, many actions.
    Batch { steps: Vec<BridgeCommand> },
    /// Natural-language task handed to the agent chain (see aster app's agent runner).
    AgentTask { prompt: String },
}

/// The app's answer to a [`BridgeCommand`].
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BridgeReply {
    pub ok: bool,
    /// Result payload (shape depends on the command).
    pub data: serde_json::Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl BridgeReply {
    pub fn ok(data: serde_json::Value) -> Self {
        BridgeReply { ok: true, data, error: None }
    }
    pub fn err(msg: impl Into<String>) -> Self {
        BridgeReply { ok: false, data: serde_json::Value::Null, error: Some(msg.into()) }
    }
}

/// A command plus a one-shot channel the app uses to return the reply.
pub struct BridgeRequest {
    pub cmd: BridgeCommand,
    pub reply: std::sync::mpsc::Sender<BridgeReply>,
}

#[derive(Debug, Clone)]
pub struct BridgeConfig {
    /// Loopback port; 0 picks a free one.
    pub port: u16,
    /// If Some, every request must present `Authorization: Bearer <token>`.
    pub token: Option<String>,
    /// Allow the `Eval` command (arbitrary JS). Off by default.
    pub allow_eval: bool,
}

impl Default for BridgeConfig {
    fn default() -> Self {
        BridgeConfig { port: 0, token: None, allow_eval: false }
    }
}

pub struct BridgeServer {
    port: u16,
    server: Arc<tiny_http::Server>,
    shutdown: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl BridgeServer {
    /// Binds the loopback server and spawns its thread. Each incoming request becomes a
    /// [`BridgeRequest`] sent on `to_app`; the server blocks on the reply channel for the answer.
    /// Returns the bound port (useful when config.port was 0).
    pub fn start(config: BridgeConfig, to_app: Sender<BridgeRequest>) -> Result<BridgeServer, String> {
        // Loopback only — never bind a routable interface.
        let server = tiny_http::Server::http(("127.0.0.1", config.port))
            .map_err(|e| format!("could not bind 127.0.0.1:{}: {e}", config.port))?;
        let bound_port = server
            .server_addr()
            .to_ip()
            .map(|addr| addr.port())
            .ok_or_else(|| "could not determine the bound port".to_string())?;

        let server = Arc::new(server);
        let shutdown = Arc::new(AtomicBool::new(false));

        // The accept loop reports the real bound port on /health, so overwrite 0.
        let mut cfg = config;
        cfg.port = bound_port;

        let thread_server = Arc::clone(&server);
        let thread_shutdown = Arc::clone(&shutdown);
        let handle = std::thread::Builder::new()
            .name("aster-bridge".to_string())
            .spawn(move || {
                server::serve_loop(&thread_server, &thread_shutdown, &cfg, &to_app);
            })
            .map_err(|e| format!("could not spawn bridge thread: {e}"))?;

        Ok(BridgeServer {
            port: bound_port,
            server,
            shutdown,
            handle: Some(handle),
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Stops the server thread and waits for it to exit.
    pub fn stop(mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        self.server.unblock();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// The MCP tool list this bridge advertises (for `tools/list` and for docs). This is the base set;
/// the `aster_eval` tool is added only when the server is started with `allow_eval` true.
pub fn mcp_tools() -> serde_json::Value {
    mcp::tool_defs(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    use std::sync::mpsc;

    fn roundtrip(cmd: &BridgeCommand) {
        let s = serde_json::to_string(cmd).expect("serialize");
        let back: BridgeCommand = serde_json::from_str(&s).expect("deserialize");
        assert_eq!(cmd, &back, "round-trip mismatch for {s}");
    }

    #[test]
    fn command_serde_roundtrip_all_variants() {
        let all = vec![
            BridgeCommand::State,
            BridgeCommand::ListTabs,
            BridgeCommand::NewTab { url: Some("https://a.com".into()), background: Some(true) },
            BridgeCommand::NewTab { url: None, background: None },
            BridgeCommand::CloseTab { id: 3 },
            BridgeCommand::ActivateTab { id: 4 },
            BridgeCommand::Navigate { input: "x".into(), id: Some(1) },
            BridgeCommand::Navigate { input: "y".into(), id: None },
            BridgeCommand::Back { id: None },
            BridgeCommand::Forward { id: Some(2) },
            BridgeCommand::Reload { id: None },
            BridgeCommand::ReadText { id: None },
            BridgeCommand::ReadHtml { id: Some(9) },
            BridgeCommand::Eval { id: None, script: "1+1".into() },
            BridgeCommand::Click { id: Some(1), selector: "a".into() },
            BridgeCommand::Type { id: None, selector: "#q".into(), text: "hi".into(), submit: Some(true) },
            BridgeCommand::Screenshot { id: None },
            BridgeCommand::Batch {
                steps: vec![
                    BridgeCommand::State,
                    BridgeCommand::Navigate { input: "z".into(), id: None },
                ],
            },
            BridgeCommand::AgentTask { prompt: "do a thing".into() },
        ];
        for cmd in &all {
            roundtrip(cmd);
        }
    }

    #[test]
    fn command_tag_format() {
        // The externally-visible tag format: {"command":"navigate","input":"x"}.
        let v: Value = serde_json::from_str(r#"{"command":"navigate","input":"x"}"#).unwrap();
        let cmd: BridgeCommand = serde_json::from_value(v).unwrap();
        assert_eq!(cmd, BridgeCommand::Navigate { input: "x".into(), id: None });

        let s = serde_json::to_value(&BridgeCommand::ListTabs).unwrap();
        assert_eq!(s, json!({ "command": "listTabs" }));

        // Batch carries nested tagged commands.
        let b: BridgeCommand =
            serde_json::from_str(r#"{"command":"batch","steps":[{"command":"state"},{"command":"back"}]}"#)
                .unwrap();
        assert_eq!(
            b,
            BridgeCommand::Batch { steps: vec![BridgeCommand::State, BridgeCommand::Back { id: None }] }
        );
    }

    #[test]
    fn reply_helpers() {
        let ok = BridgeReply::ok(json!({ "a": 1 }));
        assert!(ok.ok);
        assert!(ok.error.is_none());
        assert_eq!(ok.data, json!({ "a": 1 }));
        // ok replies skip the error field entirely.
        assert_eq!(serde_json::to_value(&ok).unwrap(), json!({ "ok": true, "data": { "a": 1 } }));

        let err = BridgeReply::err("boom");
        assert!(!err.ok);
        assert_eq!(err.error.as_deref(), Some("boom"));
        assert_eq!(err.data, Value::Null);
    }

    #[test]
    fn tool_mapping_covers_every_tool() {
        let cases: Vec<(&str, Value, BridgeCommand)> = vec![
            ("aster_state", json!({}), BridgeCommand::State),
            ("aster_list_tabs", json!({}), BridgeCommand::ListTabs),
            (
                "aster_new_tab",
                json!({ "url": "https://a.com", "background": true }),
                BridgeCommand::NewTab { url: Some("https://a.com".into()), background: Some(true) },
            ),
            ("aster_new_tab", json!({}), BridgeCommand::NewTab { url: None, background: None }),
            ("aster_close_tab", json!({ "id": 7 }), BridgeCommand::CloseTab { id: 7 }),
            ("aster_activate_tab", json!({ "id": 2 }), BridgeCommand::ActivateTab { id: 2 }),
            (
                "aster_navigate",
                json!({ "input": "hello", "id": 1 }),
                BridgeCommand::Navigate { input: "hello".into(), id: Some(1) },
            ),
            ("aster_back", json!({}), BridgeCommand::Back { id: None }),
            ("aster_forward", json!({ "id": 5 }), BridgeCommand::Forward { id: Some(5) }),
            ("aster_reload", json!({}), BridgeCommand::Reload { id: None }),
            ("aster_read_text", json!({}), BridgeCommand::ReadText { id: None }),
            ("aster_read_html", json!({ "id": 3 }), BridgeCommand::ReadHtml { id: Some(3) }),
            (
                "aster_click",
                json!({ "selector": "a.link" }),
                BridgeCommand::Click { id: None, selector: "a.link".into() },
            ),
            (
                "aster_type",
                json!({ "selector": "#q", "text": "hi", "submit": true }),
                BridgeCommand::Type { id: None, selector: "#q".into(), text: "hi".into(), submit: Some(true) },
            ),
            ("aster_screenshot", json!({}), BridgeCommand::Screenshot { id: None }),
            (
                "aster_batch",
                json!({ "steps": [{ "command": "state" }] }),
                BridgeCommand::Batch { steps: vec![BridgeCommand::State] },
            ),
            (
                "aster_agent_task",
                json!({ "prompt": "go" }),
                BridgeCommand::AgentTask { prompt: "go".into() },
            ),
        ];
        for (name, args, expected) in cases {
            let got = tool_to_command(name, &args, false)
                .unwrap_or_else(|e| panic!("{name} should map: {e}"));
            assert_eq!(got, expected, "mapping for {name}");
        }
    }

    #[test]
    fn tool_mapping_errors() {
        assert!(tool_to_command("nope", &json!({}), true).is_err());
        assert!(tool_to_command("aster_close_tab", &json!({}), false).is_err()); // missing id
        assert!(tool_to_command("aster_navigate", &json!({}), false).is_err()); // missing input
        // eval gated off
        let off = tool_to_command("aster_eval", &json!({ "script": "1" }), false);
        assert!(off.is_err(), "eval must be rejected when allow_eval=false");
        // eval allowed
        let on = tool_to_command("aster_eval", &json!({ "script": "1" }), true).unwrap();
        assert_eq!(on, BridgeCommand::Eval { id: None, script: "1".into() });
    }

    #[test]
    fn mcp_tools_shape() {
        let tools = mcp_tools();
        let arr = tools.as_array().expect("array");
        assert!(!arr.is_empty());
        // base set excludes eval
        let mut names = std::collections::HashSet::new();
        for t in arr {
            let name = t.get("name").and_then(Value::as_str).expect("name");
            assert!(names.insert(name.to_string()), "duplicate tool name {name}");
            assert!(t.get("description").and_then(Value::as_str).is_some(), "{name} needs a description");
            let schema = t.get("inputSchema").expect("inputSchema");
            assert_eq!(schema.get("type").and_then(Value::as_str), Some("object"), "{name} schema type");
            assert!(schema.get("properties").is_some(), "{name} schema properties");
        }
        assert!(names.contains("aster_state"));
        assert!(names.contains("aster_screenshot"));
        assert!(names.contains("aster_batch"));
        assert!(!names.contains("aster_eval"), "base set must not expose eval");
        // the eval-enabled set does expose it
        let with_eval = mcp::tool_defs(true);
        let has_eval = with_eval
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t.get("name").and_then(Value::as_str) == Some("aster_eval"));
        assert!(has_eval);
    }

    // A fake app: answers every request ok, echoing the command tag.
    fn fake_app() -> Sender<BridgeRequest> {
        let (tx, rx) = mpsc::channel::<BridgeRequest>();
        std::thread::spawn(move || {
            while let Ok(req) = rx.recv() {
                let tag = serde_json::to_value(&req.cmd)
                    .ok()
                    .and_then(|v| v.get("command").and_then(Value::as_str).map(str::to_string))
                    .unwrap_or_default();
                let _ = req.reply.send(BridgeReply::ok(json!({ "echo": tag })));
            }
        });
        tx
    }

    #[test]
    fn server_health_and_rpc_roundtrip_loopback() {
        let server = BridgeServer::start(BridgeConfig::default(), fake_app()).expect("start");
        let port = server.port();
        assert_ne!(port, 0);

        // GET /health
        let health_url = format!("http://127.0.0.1:{port}/health");
        let mut resp = ureq::get(&health_url).call().expect("health call");
        let body = resp.body_mut().read_to_string().expect("health body");
        let v: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v.get("ok").and_then(Value::as_bool), Some(true));
        assert_eq!(v.get("port").and_then(Value::as_u64), Some(port as u64));

        // POST /rpc single
        let rpc_url = format!("http://127.0.0.1:{port}/rpc");
        let mut resp = ureq::post(&rpc_url)
            .send_json(json!({ "command": "navigate", "input": "example.com" }))
            .expect("rpc call");
        let body = resp.body_mut().read_to_string().expect("rpc body");
        let reply: BridgeReply = serde_json::from_str(&body).unwrap();
        assert!(reply.ok);
        assert_eq!(reply.data, json!({ "echo": "navigate" }));

        // POST /rpc batch
        let mut resp = ureq::post(&rpc_url)
            .send_json(json!([{ "command": "state" }, { "command": "listTabs" }]))
            .expect("rpc batch");
        let body = resp.body_mut().read_to_string().expect("batch body");
        let replies: Vec<BridgeReply> = serde_json::from_str(&body).unwrap();
        assert_eq!(replies.len(), 2);
        assert_eq!(replies[0].data, json!({ "echo": "state" }));
        assert_eq!(replies[1].data, json!({ "echo": "listTabs" }));

        server.stop(); // joins the thread; the test hangs here if it doesn't exit
    }

    #[test]
    fn server_mcp_initialize_and_tools_list() {
        let server = BridgeServer::start(BridgeConfig::default(), fake_app()).expect("start");
        let port = server.port();
        let mcp_url = format!("http://127.0.0.1:{port}/mcp");

        let mut resp = ureq::post(&mcp_url)
            .send_json(json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize" }))
            .expect("initialize");
        let body = resp.body_mut().read_to_string().unwrap();
        let v: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v.get("id").and_then(Value::as_u64), Some(1));
        assert_eq!(
            v.pointer("/result/serverInfo/name").and_then(Value::as_str),
            Some("aster")
        );

        let mut resp = ureq::post(&mcp_url)
            .send_json(json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }))
            .expect("tools/list");
        let body = resp.body_mut().read_to_string().unwrap();
        let v: Value = serde_json::from_str(&body).unwrap();
        assert!(v.pointer("/result/tools").and_then(Value::as_array).unwrap().len() >= 10);

        // tools/call -> text content
        let mut resp = ureq::post(&mcp_url)
            .send_json(json!({
                "jsonrpc": "2.0", "id": 3, "method": "tools/call",
                "params": { "name": "aster_state", "arguments": {} }
            }))
            .expect("tools/call");
        let body = resp.body_mut().read_to_string().unwrap();
        let v: Value = serde_json::from_str(&body).unwrap();
        let text = v.pointer("/result/content/0/text").and_then(Value::as_str).unwrap();
        assert!(text.contains("echo"));

        // unknown method -> -32601
        let mut resp = ureq::post(&mcp_url)
            .send_json(json!({ "jsonrpc": "2.0", "id": 4, "method": "frobnicate" }))
            .expect("unknown");
        let body = resp.body_mut().read_to_string().unwrap();
        let v: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v.pointer("/error/code").and_then(Value::as_i64), Some(-32601));

        server.stop();
    }

    #[test]
    fn server_token_auth() {
        let cfg = BridgeConfig { port: 0, token: Some("secret".into()), allow_eval: false };
        let server = BridgeServer::start(cfg, fake_app()).expect("start");
        let port = server.port();
        let url = format!("http://127.0.0.1:{port}/health");

        // no token -> 401
        let err = ureq::get(&url).call();
        match err {
            Err(ureq::Error::StatusCode(code)) => assert_eq!(code, 401),
            other => panic!("expected 401, got {other:?}"),
        }

        // right token -> 200
        let mut resp = ureq::get(&url)
            .header("Authorization", "Bearer secret")
            .call()
            .expect("authed health");
        let body = resp.body_mut().read_to_string().unwrap();
        assert!(serde_json::from_str::<Value>(&body).unwrap().get("ok").is_some());

        server.stop();
    }
}
