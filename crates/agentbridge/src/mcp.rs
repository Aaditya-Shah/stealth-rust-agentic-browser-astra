//! MCP tool definitions and the single source of truth for the tool-name <-> [`BridgeCommand`]
//! mapping. Both `POST /mcp` and `aster-ctl tools` (and the docs) read from here so they stay in
//! sync.

use crate::BridgeCommand;
use serde_json::{json, Value};

/// Optional `id` argument (tab id; absent means "the active tab").
fn opt_id(args: &Value) -> Option<u64> {
    args.get("id").and_then(Value::as_u64)
}

/// Required `id` argument.
fn req_id(args: &Value) -> Result<u64, String> {
    opt_id(args).ok_or_else(|| "missing integer 'id'".to_string())
}

/// Required string argument `key`.
fn req_str(args: &Value, key: &str) -> Result<String, String> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| format!("missing string '{key}'"))
}

/// Map an MCP tool call (`name` + `arguments`) to a [`BridgeCommand`]. This is the ONE place the
/// mapping lives. `allow_eval` gates the `aster_eval` tool.
///
/// Returns `Err` for an unknown tool, a missing/ill-typed required argument, or `aster_eval` while
/// `allow_eval` is false.
pub fn tool_to_command(name: &str, args: &Value, allow_eval: bool) -> Result<BridgeCommand, String> {
    match name {
        "aster_state" => Ok(BridgeCommand::State),
        "aster_list_tabs" => Ok(BridgeCommand::ListTabs),
        "aster_new_tab" => Ok(BridgeCommand::NewTab {
            url: args.get("url").and_then(Value::as_str).map(str::to_string),
            background: args.get("background").and_then(Value::as_bool),
        }),
        "aster_close_tab" => Ok(BridgeCommand::CloseTab { id: req_id(args)? }),
        "aster_activate_tab" => Ok(BridgeCommand::ActivateTab { id: req_id(args)? }),
        "aster_navigate" => Ok(BridgeCommand::Navigate {
            input: req_str(args, "input")?,
            id: opt_id(args),
        }),
        "aster_back" => Ok(BridgeCommand::Back { id: opt_id(args) }),
        "aster_forward" => Ok(BridgeCommand::Forward { id: opt_id(args) }),
        "aster_reload" => Ok(BridgeCommand::Reload { id: opt_id(args) }),
        "aster_read_text" => Ok(BridgeCommand::ReadText { id: opt_id(args) }),
        "aster_read_html" => Ok(BridgeCommand::ReadHtml { id: opt_id(args) }),
        "aster_click" => Ok(BridgeCommand::Click {
            id: opt_id(args),
            selector: req_str(args, "selector")?,
        }),
        "aster_type" => Ok(BridgeCommand::Type {
            id: opt_id(args),
            selector: req_str(args, "selector")?,
            text: req_str(args, "text")?,
            submit: args.get("submit").and_then(Value::as_bool),
        }),
        "aster_screenshot" => Ok(BridgeCommand::Screenshot { id: opt_id(args) }),
        "aster_batch" => {
            let steps_val = args
                .get("steps")
                .cloned()
                .ok_or_else(|| "missing array 'steps'".to_string())?;
            let steps: Vec<BridgeCommand> =
                serde_json::from_value(steps_val).map_err(|e| format!("bad 'steps': {e}"))?;
            Ok(BridgeCommand::Batch { steps })
        }
        "aster_agent_task" => Ok(BridgeCommand::AgentTask {
            prompt: req_str(args, "prompt")?,
        }),
        "aster_eval" => {
            if !allow_eval {
                return Err("eval is disabled (allow_eval=false)".to_string());
            }
            Ok(BridgeCommand::Eval {
                id: opt_id(args),
                script: req_str(args, "script")?,
            })
        }
        other => Err(format!("unknown tool: {other}")),
    }
}

/// Build one tool definition.
fn tool(name: &str, description: &str, schema: Value) -> Value {
    json!({ "name": name, "description": description, "inputSchema": schema })
}

/// An object schema with the given properties and required keys.
fn obj(properties: Value, required: &[&str]) -> Value {
    json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false,
    })
}

/// Shared schema snippet for an optional `id` property.
fn id_prop() -> Value {
    json!({ "type": "integer", "description": "Tab id; omit to target the active tab." })
}

/// The MCP tool list. `allow_eval` adds the `aster_eval` tool. This drives `tools/list`; the public
/// [`crate::mcp_tools`] exposes the base set (no eval) for docs/tests.
pub fn tool_defs(allow_eval: bool) -> Value {
    let mut tools = vec![
        tool(
            "aster_state",
            "Structured snapshot of the browser: tabs, the active tab, and the current mode. Cheap; call it first to orient.",
            obj(json!({}), &[]),
        ),
        tool(
            "aster_list_tabs",
            "List the open tabs (id, title, url, active).",
            obj(json!({}), &[]),
        ),
        tool(
            "aster_new_tab",
            "Open a new tab, optionally at a URL and/or in the background.",
            obj(
                json!({
                    "url": { "type": "string", "description": "URL to open; omit for a blank tab." },
                    "background": { "type": "boolean", "description": "Open without activating it." }
                }),
                &[],
            ),
        ),
        tool(
            "aster_close_tab",
            "Close the tab with the given id.",
            obj(json!({ "id": { "type": "integer", "description": "Tab id to close." } }), &["id"]),
        ),
        tool(
            "aster_activate_tab",
            "Make the tab with the given id the active tab.",
            obj(json!({ "id": { "type": "integer", "description": "Tab id to activate." } }), &["id"]),
        ),
        tool(
            "aster_navigate",
            "Address-bar style navigation: a URL or a search query, on a tab (active tab if id omitted).",
            obj(
                json!({
                    "input": { "type": "string", "description": "A URL or a search query." },
                    "id": id_prop()
                }),
                &["input"],
            ),
        ),
        tool("aster_back", "Go back in history.", obj(json!({ "id": id_prop() }), &[])),
        tool("aster_forward", "Go forward in history.", obj(json!({ "id": id_prop() }), &[])),
        tool("aster_reload", "Reload the page.", obj(json!({ "id": id_prop() }), &[])),
        tool(
            "aster_read_text",
            "Readable text of the page, for an agent to 'see' the page cheaply (active tab if id omitted).",
            obj(json!({ "id": id_prop() }), &[]),
        ),
        tool(
            "aster_read_html",
            "Serialized outer HTML of the page (bounded).",
            obj(json!({ "id": id_prop() }), &[]),
        ),
        tool(
            "aster_click",
            "Click the first element matching a CSS selector.",
            obj(
                json!({
                    "selector": { "type": "string", "description": "A CSS selector." },
                    "id": id_prop()
                }),
                &["selector"],
            ),
        ),
        tool(
            "aster_type",
            "Type text into the element matching a CSS selector, optionally submitting afterward.",
            obj(
                json!({
                    "selector": { "type": "string", "description": "A CSS selector for an input/textarea/editable." },
                    "text": { "type": "string", "description": "The text to type." },
                    "submit": { "type": "boolean", "description": "Press Enter / submit after typing." },
                    "id": id_prop()
                }),
                &["selector", "text"],
            ),
        ),
        tool(
            "aster_screenshot",
            "PNG screenshot of the tab, returned as an image content block.",
            obj(json!({ "id": id_prop() }), &[]),
        ),
        tool(
            "aster_batch",
            "Run several bridge commands in order and return all replies in one round-trip. 'steps' is an array of {command, ...} objects (the same shape /rpc accepts).",
            obj(
                json!({
                    "steps": {
                        "type": "array",
                        "description": "Commands to run in order, each a {\"command\":\"...\", ...} object.",
                        "items": { "type": "object" }
                    }
                }),
                &["steps"],
            ),
        ),
        tool(
            "aster_agent_task",
            "Hand a natural-language task to the browser's agent chain (uses the active AI provider).",
            obj(
                json!({ "prompt": { "type": "string", "description": "What to do, in plain language." } }),
                &["prompt"],
            ),
        ),
    ];

    if allow_eval {
        tools.push(tool(
            "aster_eval",
            "Evaluate JavaScript in the page and return its JSON result. Powerful; only available when the bridge was started with allow_eval.",
            obj(
                json!({
                    "script": { "type": "string", "description": "JavaScript to evaluate." },
                    "id": id_prop()
                }),
                &["script"],
            ),
        ));
    }

    Value::Array(tools)
}
