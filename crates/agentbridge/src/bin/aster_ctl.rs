//! aster-ctl — command-line control for a running Aster browser.
//!
//! It talks to the agent bridge (see `aster_agentbridge`) over loopback HTTP: the plain `/rpc`
//! control API for single commands and batches, and `/mcp` for the MCP tool list. The point of the
//! bridge is few, batched round-trips, so `aster-ctl batch` sends many actions at once.
//!
//! Connection: `--port <n>` / `ASTER_BRIDGE_PORT`, and `--token <t>` / `ASTER_BRIDGE_TOKEN`
//! (only needed when the bridge was started with a token). The port is shown in Aster under
//! Settings → Agent & Voice.
//!
//! Examples:
//!   aster-ctl --port 7000 state
//!   aster-ctl nav "example.com" --tab 3
//!   aster-ctl read
//!   aster-ctl type "#search" "rust browser" --submit
//!   echo '[{"command":"navigate","input":"example.com"},{"command":"readText"}]' | aster-ctl batch
//!   aster-ctl agent "open youtube and find what is trending"

use serde_json::{json, Value};
use std::io::Read;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("aster-ctl: {e}");
            ExitCode::FAILURE
        }
    }
}

struct Conn {
    port: u16,
    token: Option<String>,
}

fn run(args: &[String]) -> Result<(), String> {
    // Split global flags (--port, --token) from the subcommand and its args.
    let mut port: Option<u16> = None;
    let mut token: Option<String> = None;
    let mut rest: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--port" | "-p" => {
                i += 1;
                let v = args.get(i).ok_or("--port needs a value")?;
                port = Some(v.parse().map_err(|_| format!("bad port: {v}"))?);
            }
            "--token" | "-t" => {
                i += 1;
                token = Some(args.get(i).ok_or("--token needs a value")?.clone());
            }
            "--help" | "-h" => {
                print_help();
                return Ok(());
            }
            _ => rest.push(args[i].clone()),
        }
        i += 1;
    }

    let port = port
        .or_else(|| std::env::var("ASTER_BRIDGE_PORT").ok().and_then(|v| v.parse().ok()))
        .ok_or("no bridge port: pass --port <n> or set ASTER_BRIDGE_PORT (see Aster → Settings → Agent & Voice)")?;
    let token = token.or_else(|| std::env::var("ASTER_BRIDGE_TOKEN").ok().filter(|t| !t.is_empty()));
    let conn = Conn { port, token };

    let (sub, sargs) = rest.split_first().ok_or_else(|| {
        print_help();
        "no command".to_string()
    })?;

    match sub.as_str() {
        "health" => {
            let v = conn.get("/health")?;
            println!("{}", pretty(&v));
            Ok(())
        }
        "tools" => {
            // MCP tools/list — shows what an external agent can call.
            let v = conn.mcp("tools/list", json!({}))?;
            let tools = v.pointer("/result/tools").cloned().unwrap_or(Value::Null);
            println!("{}", pretty(&tools));
            Ok(())
        }
        "batch" => {
            let steps = read_stdin_json()?;
            let steps = match steps {
                Value::Array(a) => a,
                other => vec![other],
            };
            let reply = conn.rpc(&json!({ "command": "batch", "steps": steps }))?;
            emit_reply(reply)
        }
        "raw" => {
            let cmd = read_stdin_json()?;
            let reply = conn.rpc(&cmd)?;
            emit_reply(reply)
        }
        _ => {
            let cmd = build_command(sub, sargs)?;
            let reply = conn.rpc(&cmd)?;
            emit_reply(reply)
        }
    }
}

/// Turns a subcommand + its args into a `{"command":...}` object the bridge understands.
fn build_command(sub: &str, args: &[String]) -> Result<Value, String> {
    // Pull out common flags: --tab <id>, --bg, --submit.
    let mut tab: Option<u64> = None;
    let mut bg = false;
    let mut submit = false;
    let mut pos: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--tab" => {
                i += 1;
                let v = args.get(i).ok_or("--tab needs an id")?;
                tab = Some(v.parse().map_err(|_| format!("bad tab id: {v}"))?);
            }
            "--bg" | "--background" => bg = true,
            "--submit" => submit = true,
            _ => pos.push(args[i].clone()),
        }
        i += 1;
    }

    let cmd = match sub {
        "state" => json!({ "command": "state" }),
        "tabs" | "list" => json!({ "command": "listTabs" }),
        "new" => {
            let url = pos.first().cloned();
            json!({ "command": "newTab", "url": url, "background": bg })
        }
        "close" => json!({ "command": "closeTab", "id": need_id(&pos)? }),
        "activate" | "select" => json!({ "command": "activateTab", "id": need_id(&pos)? }),
        "nav" | "navigate" | "go" => {
            let input = pos.first().ok_or("nav needs a url or search")?;
            json!({ "command": "navigate", "input": input, "id": tab })
        }
        "back" => json!({ "command": "back", "id": tab }),
        "forward" => json!({ "command": "forward", "id": tab }),
        "reload" => json!({ "command": "reload", "id": tab }),
        "read" | "text" => json!({ "command": "readText", "id": tab }),
        "html" => json!({ "command": "readHtml", "id": tab }),
        "eval" => {
            let script = pos.first().ok_or("eval needs a script")?;
            json!({ "command": "eval", "script": script, "id": tab })
        }
        "click" => {
            let sel = pos.first().ok_or("click needs a selector")?;
            json!({ "command": "click", "selector": sel, "id": tab })
        }
        "type" => {
            let sel = pos.first().ok_or("type needs a selector")?;
            let text = pos.get(1).cloned().unwrap_or_default();
            json!({ "command": "type", "selector": sel, "text": text, "submit": submit, "id": tab })
        }
        "screenshot" | "shot" => json!({ "command": "screenshot", "id": tab }),
        "agent" => {
            let prompt = pos.join(" ");
            if prompt.trim().is_empty() {
                return Err("agent needs a task, e.g. aster-ctl agent \"open youtube\"".into());
            }
            json!({ "command": "agentTask", "prompt": prompt })
        }
        other => return Err(format!("unknown command: {other} (try --help)")),
    };
    Ok(cmd)
}

fn need_id(pos: &[String]) -> Result<u64, String> {
    let v = pos.first().ok_or("this command needs a tab id")?;
    v.parse().map_err(|_| format!("bad tab id: {v}"))
}

/// Prints a reply's data (or error) and sets the process exit via the returned Result.
fn emit_reply(reply: Value) -> Result<(), String> {
    let ok = reply.get("ok").and_then(Value::as_bool).unwrap_or(false);
    if ok {
        let data = reply.get("data").cloned().unwrap_or(Value::Null);
        println!("{}", pretty(&data));
        Ok(())
    } else {
        let err = reply.get("error").and_then(Value::as_str).unwrap_or("request failed");
        Err(err.to_string())
    }
}

fn read_stdin_json() -> Result<Value, String> {
    let mut buf = String::new();
    std::io::stdin().read_to_string(&mut buf).map_err(|e| format!("reading stdin: {e}"))?;
    serde_json::from_str(&buf).map_err(|e| format!("stdin is not valid JSON: {e}"))
}

fn pretty(v: &Value) -> String {
    serde_json::to_string_pretty(v).unwrap_or_else(|_| v.to_string())
}

impl Conn {
    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    fn get(&self, path: &str) -> Result<Value, String> {
        let mut req = ureq::get(self.url(path));
        if let Some(t) = &self.token {
            req = req.header("Authorization", &format!("Bearer {t}"));
        }
        let mut resp = req.call().map_err(|e| self.conn_err(e))?;
        let body = resp.body_mut().read_to_string().map_err(|e| e.to_string())?;
        serde_json::from_str(&body).map_err(|e| format!("bad response: {e}"))
    }

    fn rpc(&self, cmd: &Value) -> Result<Value, String> {
        self.post("/rpc", cmd)
    }

    fn mcp(&self, method: &str, params: Value) -> Result<Value, String> {
        self.post("/mcp", &json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }))
    }

    fn post(&self, path: &str, body: &Value) -> Result<Value, String> {
        let mut req = ureq::post(self.url(path));
        if let Some(t) = &self.token {
            req = req.header("Authorization", &format!("Bearer {t}"));
        }
        let mut resp = req.send_json(body).map_err(|e| self.conn_err(e))?;
        let text = resp.body_mut().read_to_string().map_err(|e| e.to_string())?;
        serde_json::from_str(&text).map_err(|e| format!("bad response: {e}"))
    }

    fn conn_err(&self, e: ureq::Error) -> String {
        match e {
            ureq::Error::StatusCode(401) => {
                "unauthorized: the bridge needs a token (pass --token or set ASTER_BRIDGE_TOKEN)".into()
            }
            ureq::Error::StatusCode(code) => format!("bridge returned HTTP {code}"),
            other => format!(
                "could not reach Aster's bridge on 127.0.0.1:{} ({other}). Is Aster running with the agent bridge enabled?",
                self.port
            ),
        }
    }
}

fn print_help() {
    eprintln!(
        "aster-ctl — drive a running Aster browser

USAGE:
  aster-ctl [--port N] [--token T] <command> [args]

CONNECTION:
  --port N / ASTER_BRIDGE_PORT     the bridge port (Aster -> Settings -> Agent & Voice)
  --token T / ASTER_BRIDGE_TOKEN   only if the bridge was started with a token

COMMANDS:
  state                      snapshot: tabs, active tab, mode
  tabs                       list tabs
  new [url] [--bg]           open a tab
  close <id>                 close a tab
  activate <id>              focus a tab
  nav <url|search> [--tab N] navigate (active tab by default)
  back | forward | reload    history, optional --tab N
  read [--tab N]             readable text of the page
  html [--tab N]             outer HTML of the page
  click <selector> [--tab N] click the first match
  type <selector> <text> [--submit] [--tab N]
  eval <script> [--tab N]    (only if the bridge allows eval)
  screenshot [--tab N]       PNG (base64) of the page
  agent <task...>            run the natural-language agent chain
  batch                      read a JSON array of commands from stdin, run in order
  raw                        read one JSON command from stdin
  health | tools             bridge health / MCP tool list

The bridge is loopback-only. 'batch' is the cheap path: many actions, one round-trip."
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn builds_navigate_with_tab() {
        let cmd = build_command("nav", &["example.com".into(), "--tab".into(), "3".into()]).unwrap();
        assert_eq!(cmd, json!({ "command": "navigate", "input": "example.com", "id": 3 }));
    }

    #[test]
    fn builds_type_with_submit() {
        let cmd =
            build_command("type", &["#q".into(), "hello".into(), "--submit".into()]).unwrap();
        assert_eq!(
            cmd,
            json!({ "command": "type", "selector": "#q", "text": "hello", "submit": true, "id": null })
        );
    }

    #[test]
    fn builds_new_background() {
        let cmd = build_command("new", &["a.com".into(), "--bg".into()]).unwrap();
        assert_eq!(cmd, json!({ "command": "newTab", "url": "a.com", "background": true }));
    }

    #[test]
    fn state_and_tabs_need_no_args() {
        assert_eq!(build_command("state", &[]).unwrap(), json!({ "command": "state" }));
        assert_eq!(build_command("tabs", &[]).unwrap(), json!({ "command": "listTabs" }));
    }

    #[test]
    fn agent_joins_prompt() {
        let cmd = build_command("agent", &["open".into(), "youtube".into()]).unwrap();
        assert_eq!(cmd, json!({ "command": "agentTask", "prompt": "open youtube" }));
    }

    #[test]
    fn close_needs_id() {
        assert!(build_command("close", &[]).is_err());
        assert_eq!(
            build_command("close", &["5".into()]).unwrap(),
            json!({ "command": "closeTab", "id": 5 })
        );
    }

    #[test]
    fn unknown_command_errors() {
        assert!(build_command("frobnicate", &[]).is_err());
    }

    #[test]
    fn emit_reply_ok_and_err() {
        assert!(emit_reply(json!({ "ok": true, "data": { "a": 1 } })).is_ok());
        assert!(emit_reply(json!({ "ok": false, "error": "boom" })).is_err());
    }
}
