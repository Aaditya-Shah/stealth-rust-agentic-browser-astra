//! Request/response shaping for each [`ApiStyle`], plus the blocking HTTP call.
//!
//! The body builders and response parsers are pure (no network) so they can be
//! unit-tested without hitting a provider. [`execute`] performs the real,
//! synchronous, non-streaming request with `ureq`.
//!
//! Streaming (SSE / chunked token deltas) is intentionally not implemented yet;
//! that is future work and would add a streaming variant alongside `execute`.

use crate::{ApiStyle, ChatMessage};
use serde_json::{json, Value};

/// Default cap for Anthropic's required `max_tokens` field.
const ANTHROPIC_MAX_TOKENS: u32 = 4096;

// ---------------------------------------------------------------------------
// Body builders (pure)
// ---------------------------------------------------------------------------

/// OpenAI `chat/completions` body. Also used by the many OpenAI-compatible
/// gateways and by local OpenAI-style servers (LM Studio, vLLM, ...).
pub(crate) fn build_openai_body(model: &str, messages: &[ChatMessage]) -> Value {
    let msgs: Vec<Value> = messages
        .iter()
        .map(|m| json!({ "role": m.role, "content": m.content }))
        .collect();
    json!({ "model": model, "messages": msgs, "stream": false })
}

/// Anthropic `/messages` body. System turns are hoisted into the top-level
/// `system` field; everything else maps to `user` / `assistant`.
pub(crate) fn build_anthropic_body(model: &str, messages: &[ChatMessage]) -> Value {
    let mut system = String::new();
    let mut msgs: Vec<Value> = Vec::new();
    for m in messages {
        if m.role == "system" {
            if !system.is_empty() {
                system.push('\n');
            }
            system.push_str(&m.content);
        } else {
            let role = if m.role == "assistant" { "assistant" } else { "user" };
            msgs.push(json!({ "role": role, "content": m.content }));
        }
    }
    let mut body = json!({
        "model": model,
        "max_tokens": ANTHROPIC_MAX_TOKENS,
        "messages": msgs,
        "stream": false,
    });
    if !system.is_empty() {
        body["system"] = Value::String(system);
    }
    body
}

/// Google Generative Language `generateContent` body. The assistant role is
/// named `model`; system turns go to `systemInstruction`.
pub(crate) fn build_google_body(messages: &[ChatMessage]) -> Value {
    let mut system = String::new();
    let mut contents: Vec<Value> = Vec::new();
    for m in messages {
        if m.role == "system" {
            if !system.is_empty() {
                system.push('\n');
            }
            system.push_str(&m.content);
            continue;
        }
        let role = if m.role == "assistant" { "model" } else { "user" };
        contents.push(json!({ "role": role, "parts": [ { "text": m.content } ] }));
    }
    let mut body = json!({ "contents": contents });
    if !system.is_empty() {
        body["systemInstruction"] = json!({ "parts": [ { "text": system } ] });
    }
    body
}

/// Ollama `/api/chat` body. Shape matches OpenAI's messages array.
pub(crate) fn build_ollama_body(model: &str, messages: &[ChatMessage]) -> Value {
    let msgs: Vec<Value> = messages
        .iter()
        .map(|m| json!({ "role": m.role, "content": m.content }))
        .collect();
    json!({ "model": model, "messages": msgs, "stream": false })
}

// ---------------------------------------------------------------------------
// Response parsers (pure)
// ---------------------------------------------------------------------------

pub(crate) fn parse_openai(v: &Value) -> Option<String> {
    v.get("choices")?
        .get(0)?
        .get("message")?
        .get("content")?
        .as_str()
        .map(str::to_string)
}

pub(crate) fn parse_anthropic(v: &Value) -> Option<String> {
    let blocks = v.get("content")?.as_array()?;
    let mut out = String::new();
    for block in blocks {
        let is_text = block.get("type").and_then(Value::as_str) != Some("thinking");
        if is_text {
            if let Some(t) = block.get("text").and_then(Value::as_str) {
                out.push_str(t);
            }
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

pub(crate) fn parse_google(v: &Value) -> Option<String> {
    let parts = v
        .get("candidates")?
        .get(0)?
        .get("content")?
        .get("parts")?
        .as_array()?;
    let mut out = String::new();
    for p in parts {
        if let Some(t) = p.get("text").and_then(Value::as_str) {
            out.push_str(t);
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

pub(crate) fn parse_ollama(v: &Value) -> Option<String> {
    v.get("message")?
        .get("content")?
        .as_str()
        .map(str::to_string)
}

// ---------------------------------------------------------------------------
// Network (blocking, non-streaming)
// ---------------------------------------------------------------------------

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let head: String = s.chars().take(max).collect();
        format!("{head}…")
    }
}

fn read_text(
    mut resp: ureq::http::Response<ureq::Body>,
    parse: fn(&Value) -> Option<String>,
) -> Result<String, String> {
    let status = resp.status();
    let text = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("failed to read response body: {e}"))?;
    if !status.is_success() {
        return Err(format!("HTTP {}: {}", status.as_u16(), truncate(&text, 600)));
    }
    let v: Value =
        serde_json::from_str(&text).map_err(|e| format!("response was not valid JSON: {e}"))?;
    parse(&v).ok_or_else(|| "no assistant text found in provider response".to_string())
}

/// Perform a blocking chat request against `endpoint` using `style`'s wire
/// format. `key` may be empty for keyless (local) providers. Returns the
/// assistant's text, or a human-readable error (never panics on bad input or a
/// network/HTTP failure). API keys are never logged.
pub(crate) fn execute(
    style: ApiStyle,
    endpoint: &str,
    key: &str,
    model: &str,
    messages: &[ChatMessage],
) -> Result<String, String> {
    let base = endpoint.trim_end_matches('/');
    // Treat >= 400 as a normal response so we can surface the provider's error
    // body instead of an opaque status error.
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .into();

    match style {
        ApiStyle::OpenAI => {
            let url = format!("{base}/chat/completions");
            let body = build_openai_body(model, messages);
            let resp = agent
                .post(&url)
                .header("Authorization", &format!("Bearer {key}"))
                .header("Content-Type", "application/json")
                .send_json(&body)
                .map_err(|e| format!("request to {url} failed: {e}"))?;
            read_text(resp, parse_openai)
        }
        ApiStyle::Anthropic => {
            let url = format!("{base}/messages");
            let body = build_anthropic_body(model, messages);
            let resp = agent
                .post(&url)
                .header("x-api-key", key)
                .header("anthropic-version", "2023-06-01")
                .header("Content-Type", "application/json")
                .send_json(&body)
                .map_err(|e| format!("request to {url} failed: {e}"))?;
            read_text(resp, parse_anthropic)
        }
        ApiStyle::Google => {
            // Key travels as a query param per the Generative Language API.
            let url = format!("{base}/models/{model}:generateContent?key={key}");
            let body = build_google_body(messages);
            let resp = agent
                .post(&url)
                .header("Content-Type", "application/json")
                .send_json(&body)
                .map_err(|e| format!("request to {base}/models/{model}:generateContent failed: {e}"))?;
            read_text(resp, parse_google)
        }
        ApiStyle::Ollama => {
            let url = format!("{base}/api/chat");
            let body = build_ollama_body(model, messages);
            let resp = agent
                .post(&url)
                .header("Content-Type", "application/json")
                .send_json(&body)
                .map_err(|e| format!("request to {url} failed: {e}"))?;
            read_text(resp, parse_ollama)
        }
    }
}
