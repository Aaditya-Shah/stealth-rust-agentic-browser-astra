//! Worker-thread helpers for the v0.2 features that must not block the UI thread:
//!
//! * [`drive`] — send one [`BridgeCommand`] to the app (which runs it on the UI thread) and wait
//!   for the reply. Used by the agent chain and by batch execution.
//! * [`run_agent`] — the natural-language agent chain: it asks the active AI provider for one
//!   browser action at a time, performs it through the bridge, feeds back the result, and streams
//!   `agent` progress messages to the UI.
//! * [`run_scan`] / [`run_provider_test`] — one-shot network workers that post their result to the
//!   UI when done.
//!
//! None of these touch [`crate::app::App`] state directly; they own plain data and channels.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use tao::event_loop::EventLoopProxy;

use aster_agentbridge::{BridgeCommand, BridgeReply, BridgeRequest};
use aster_devtools::{save_last_target, scan, ScanRequest};
use aster_providers::{ChatMessage, Providers};

use crate::events::UserEvent;
use crate::ipc::Outgoing;

pub type Proxy = EventLoopProxy<UserEvent>;

const CMD_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_AGENT_STEPS: usize = 8;
const OBS_LIMIT: usize = 1500;

/// Sends one command to the app and blocks (on this worker thread) until the reply comes back.
/// The app processes it on the UI thread after a [`UserEvent::BridgeWake`].
pub fn drive(bridge_tx: &Sender<BridgeRequest>, proxy: &Proxy, cmd: BridgeCommand) -> BridgeReply {
    let (tx, rx) = channel();
    if bridge_tx.send(BridgeRequest { cmd, reply: tx }).is_err() {
        return BridgeReply::err("browser is shutting down");
    }
    let _ = proxy.send_event(UserEvent::BridgeWake);
    rx.recv_timeout(CMD_TIMEOUT)
        .unwrap_or_else(|_| BridgeReply::err("timed out waiting for the browser"))
}

fn emit(proxy: &Proxy, phase: &str, text: impl Into<String>, step: Option<usize>) {
    let mut msg = json!({ "type": "agent", "phase": phase, "text": text.into() });
    if let Some(s) = step {
        msg["step"] = json!(s);
    }
    let _ = proxy.send_event(UserEvent::EmitUi(msg));
}

/// Configuration for one agent run.
pub struct AgentCfg {
    pub prompt: String,
    pub provider_id: String,
    pub providers_dir: PathBuf,
    pub bridge_tx: Sender<BridgeRequest>,
    pub proxy: Proxy,
    pub cancel: Arc<AtomicBool>,
}

/// Runs the agent chain to completion (or cancellation / error), streaming `agent` messages.
pub fn run_agent(cfg: AgentCfg) {
    let AgentCfg { prompt, provider_id, providers_dir, bridge_tx, proxy, cancel } = cfg;
    emit(&proxy, "started", format!("Working on: {prompt}"), Some(0));

    if provider_id.trim().is_empty() {
        emit(&proxy, "error", "No AI provider is selected. Choose one in Settings → AI Providers.", None);
        return;
    }
    let providers = Providers::open(&providers_dir);

    // Orient: give the model the current browser state.
    let state = drive(&bridge_tx, &proxy, BridgeCommand::State);
    let state_text = state.data.to_string();

    let mut convo = vec![
        ChatMessage { role: "system".into(), content: system_prompt() },
        ChatMessage {
            role: "user".into(),
            content: format!(
                "Task: {prompt}\n\nCurrent browser state: {state_text}\n\nReply with the first action as JSON."
            ),
        },
    ];

    for step in 1..=MAX_AGENT_STEPS {
        if cancel.load(Ordering::Relaxed) {
            emit(&proxy, "error", "Stopped.", Some(step));
            return;
        }
        emit(&proxy, "thinking", "Deciding the next step…", Some(step));

        let answer = match providers.chat(&provider_id, &convo) {
            Ok(a) => a,
            Err(e) => {
                emit(&proxy, "error", format!("The AI provider failed: {e}"), Some(step));
                return;
            }
        };
        convo.push(ChatMessage { role: "assistant".into(), content: answer.clone() });

        let action = match extract_json(&answer) {
            Some(v) => v,
            None => {
                // No JSON: treat the whole reply as the final answer.
                emit(&proxy, "result", answer.trim(), Some(step));
                return;
            }
        };
        let kind = action.get("action").and_then(Value::as_str).unwrap_or("").to_lowercase();

        if kind == "finish" || kind == "answer" || kind == "done" {
            let ans = action
                .get("answer")
                .or_else(|| action.get("text"))
                .and_then(Value::as_str)
                .unwrap_or("Done.");
            emit(&proxy, "result", ans, Some(step));
            return;
        }

        let (summary, cmd) = match to_command(&kind, &action) {
            Ok(pair) => pair,
            Err(e) => {
                // Tell the model its action was malformed and let it retry.
                emit(&proxy, "observation", format!("Could not run that action: {e}"), Some(step));
                convo.push(ChatMessage {
                    role: "user".into(),
                    content: format!("Observation: error: {e}. Reply with a corrected action as JSON."),
                });
                continue;
            }
        };

        emit(&proxy, "action", summary, Some(step));
        let reply = drive(&bridge_tx, &proxy, cmd);
        let obs = observation_text(&reply);
        emit(&proxy, "observation", truncate(&obs, 400), Some(step));
        convo.push(ChatMessage {
            role: "user".into(),
            content: format!("Observation: {}", truncate(&obs, OBS_LIMIT)),
        });

        // Keep the conversation bounded: system + task + last few exchanges.
        if convo.len() > 16 {
            convo.drain(2..4);
        }
    }

    emit(&proxy, "result", "I reached the step limit before finishing. Try a more specific task.", None);
}

/// Maps a model action object to a browser command + a short human summary.
fn to_command(kind: &str, action: &Value) -> Result<(String, BridgeCommand), String> {
    let tab = action.get("id").or_else(|| action.get("tab")).and_then(Value::as_u64);
    let s = |k: &str| action.get(k).and_then(Value::as_str).map(str::to_string);
    match kind {
        "navigate" | "open" | "goto" => {
            let input = s("input").or_else(|| s("url")).ok_or("navigate needs an \"input\" url")?;
            Ok((format!("Going to {input}"), BridgeCommand::Navigate { input, id: tab }))
        }
        "newtab" | "new_tab" => {
            let url = s("url").or_else(|| s("input"));
            let label = url.clone().unwrap_or_else(|| "a new tab".into());
            Ok((format!("Opening {label}"), BridgeCommand::NewTab { url, background: Some(false) }))
        }
        "readtext" | "read" | "read_text" => {
            Ok(("Reading the page".into(), BridgeCommand::ReadText { id: tab }))
        }
        "readhtml" | "read_html" => {
            Ok(("Reading the page HTML".into(), BridgeCommand::ReadHtml { id: tab }))
        }
        "click" => {
            let selector = s("selector").ok_or("click needs a \"selector\"")?;
            Ok((format!("Clicking {selector}"), BridgeCommand::Click { id: tab, selector }))
        }
        "type" | "fill" => {
            let selector = s("selector").ok_or("type needs a \"selector\"")?;
            let text = s("text").unwrap_or_default();
            let submit = action.get("submit").and_then(Value::as_bool);
            Ok((
                format!("Typing into {selector}"),
                BridgeCommand::Type { id: tab, selector, text, submit },
            ))
        }
        "back" => Ok(("Going back".into(), BridgeCommand::Back { id: tab })),
        "forward" => Ok(("Going forward".into(), BridgeCommand::Forward { id: tab })),
        "reload" => Ok(("Reloading".into(), BridgeCommand::Reload { id: tab })),
        other => Err(format!("unknown action \"{other}\"")),
    }
}

fn observation_text(reply: &BridgeReply) -> String {
    if !reply.ok {
        return format!("error: {}", reply.error.as_deref().unwrap_or("failed"));
    }
    // Prefer a text field, else the whole data blob.
    if let Some(t) = reply.data.get("text").and_then(Value::as_str) {
        return t.to_string();
    }
    reply.data.to_string()
}

fn system_prompt() -> String {
    "You control a web browser to accomplish the user's task. \
Reply with EXACTLY ONE JSON object and nothing else. \
Available actions: \
{\"action\":\"navigate\",\"input\":\"<url or search>\"}, \
{\"action\":\"newTab\",\"url\":\"<url>\"}, \
{\"action\":\"readText\"} (get the page's visible text), \
{\"action\":\"click\",\"selector\":\"<css>\"}, \
{\"action\":\"type\",\"selector\":\"<css>\",\"text\":\"<text>\",\"submit\":true}, \
{\"action\":\"back\"}, {\"action\":\"forward\"}, {\"action\":\"reload\"}, \
{\"action\":\"finish\",\"answer\":\"<what you found / did>\"}. \
Add an optional \"id\":<tabId> to target a specific tab. \
Work step by step: navigate, read, act, then finish with a concise answer. \
Do not include explanations outside the JSON."
        .into()
}

/// Extracts the first balanced top-level JSON object from a model reply (which may wrap it in
/// prose or a ```json fence).
fn extract_json(text: &str) -> Option<Value> {
    let bytes = text.as_bytes();
    let start = text.find('{')?;
    let mut depth = 0usize;
    let mut in_str = false;
    let mut escaped = false;
    for i in start..bytes.len() {
        let c = bytes[i] as char;
        if in_str {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_str = false;
            }
            continue;
        }
        match c {
            '"' => in_str = true,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return serde_json::from_str(&text[start..=i]).ok();
                }
            }
            _ => {}
        }
    }
    None
}

fn truncate(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut cut = max;
    while !s.is_char_boundary(cut) {
        cut -= 1;
    }
    format!("{}…", &s[..cut])
}

/// Runs an authorized, non-destructive scan on a worker thread and posts the `response` to the UI.
pub fn run_scan(req_id: Value, request: ScanRequest, data_dir: PathBuf, proxy: Proxy) {
    let msg = match scan(&request) {
        Ok(findings) => {
            let _ = save_last_target(&data_dir, &request.target);
            match serde_json::to_value(findings) {
                Ok(data) => Outgoing::response_ok(req_id, data),
                Err(e) => Outgoing::response_err(req_id, &e.to_string()),
            }
        }
        Err(e) => Outgoing::response_err(req_id, &e),
    };
    let _ = proxy.send_event(UserEvent::EmitUi(msg));
}

/// Sends a tiny chat to a provider to confirm the key/endpoint work, then toasts the result.
pub fn run_provider_test(provider_id: String, providers_dir: PathBuf, proxy: Proxy) {
    let providers = Providers::open(&providers_dir);
    let probe = [ChatMessage { role: "user".into(), content: "Reply with the single word: ok".into() }];
    let msg = match providers.chat(&provider_id, &probe) {
        Ok(_) => Outgoing::toast(&format!("{provider_id} is reachable"), "success"),
        Err(e) => Outgoing::toast(&format!("{provider_id}: {e}"), "error"),
    };
    let _ = proxy.send_event(UserEvent::EmitUi(msg));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_plain_object() {
        let v = extract_json(r#"{"action":"navigate","input":"a.com"}"#).unwrap();
        assert_eq!(v["action"], "navigate");
    }

    #[test]
    fn extract_from_fenced_prose() {
        let v = extract_json("Sure!\n```json\n{\"action\":\"finish\",\"answer\":\"hi\"}\n```").unwrap();
        assert_eq!(v["action"], "finish");
    }

    #[test]
    fn extract_handles_braces_in_strings() {
        let v = extract_json(r#"{"action":"type","text":"a {b} c"}"#).unwrap();
        assert_eq!(v["text"], "a {b} c");
    }

    #[test]
    fn extract_none_without_json() {
        assert!(extract_json("no json here").is_none());
    }

    #[test]
    fn to_command_navigate_and_errors() {
        let (summary, cmd) =
            to_command("navigate", &json!({"action":"navigate","input":"x.com"})).unwrap();
        assert!(summary.contains("x.com"));
        assert_eq!(cmd, BridgeCommand::Navigate { input: "x.com".into(), id: None });
        assert!(to_command("click", &json!({"action":"click"})).is_err());
        assert!(to_command("bogus", &json!({"action":"bogus"})).is_err());
    }

    #[test]
    fn to_command_type_with_tab_and_submit() {
        let (_s, cmd) = to_command(
            "type",
            &json!({"action":"type","selector":"#q","text":"hi","submit":true,"id":4}),
        )
        .unwrap();
        assert_eq!(
            cmd,
            BridgeCommand::Type { id: Some(4), selector: "#q".into(), text: "hi".into(), submit: Some(true) }
        );
    }

    #[test]
    fn observation_prefers_text() {
        let r = BridgeReply::ok(json!({ "text": "hello" }));
        assert_eq!(observation_text(&r), "hello");
        let e = BridgeReply::err("nope");
        assert!(observation_text(&e).contains("nope"));
    }
}
