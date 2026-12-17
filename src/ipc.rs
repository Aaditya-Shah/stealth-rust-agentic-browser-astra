//! Wire format of the UI <-> core protocol (see docs/PROTOCOL.md).
//!
//! * [`UiCommand`]: everything the chrome webview (the browser UI) may send.
//! * [`ContentMessage`]: the only four messages a web page's init script may send.
//! * [`Outgoing`]: helpers that build the `window.Aster.receive(...)` payloads.

use aster_extensions::ExtensionConfig;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::tabs::TabId;

/// UI -> Rust commands. Unknown commands fail to deserialize and are logged + ignored.
#[derive(Debug, Deserialize)]
#[serde(tag = "cmd", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum UiCommand {
    // ---- window ----
    Ready,
    WindowMinimize,
    WindowToggleMaximize,
    WindowClose,
    WindowDrag,
    WindowResize {
        edge: String,
    },
    SetContentRect {
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    },
    SetContentVisible {
        visible: bool,
    },

    // ---- tabs ----
    NewTab {
        url: Option<String>,
        background: Option<bool>,
    },
    CloseTab {
        id: TabId,
    },
    ReopenClosedTab,
    ActivateTab {
        id: TabId,
    },
    Navigate {
        input: String,
        id: Option<TabId>,
    },
    Back,
    Forward,
    Reload,
    Stop,
    Home,
    MoveTab {
        id: TabId,
        index: usize,
    },
    PinTab {
        id: TabId,
        pinned: bool,
    },
    MuteTab {
        id: TabId,
        muted: bool,
    },
    DuplicateTab {
        id: TabId,
    },
    SleepTab {
        id: TabId,
    },
    CloseOtherTabs {
        id: TabId,
    },
    CreateGroup {
        name: String,
        color: String,
        #[serde(default)]
        tab_ids: Vec<TabId>,
    },
    UpdateGroup {
        id: u64,
        name: Option<String>,
        color: Option<String>,
        collapsed: Option<bool>,
    },
    RemoveGroup {
        id: u64,
    },
    SetTabGroup {
        id: TabId,
        group: Option<u64>,
    },
    Zoom {
        delta: f64,
    },
    ZoomReset,
    FindInPage {
        text: String,
        #[serde(default = "default_true")]
        forward: bool,
    },
    StopFind,
    Devtools,
    Print,
    ReaderMode,
    ToggleFocusMode,

    // ---- data ----
    Request {
        req_id: Value,
        kind: String,
        query: Option<String>,
        limit: Option<usize>,
        // Fields used by the "scan" request kind (developer tools). Ignored otherwise.
        target: Option<String>,
        authorized: Option<bool>,
        #[serde(default)]
        paths: Vec<String>,
    },
    ToggleBookmark {
        url: Option<String>,
        title: Option<String>,
    },
    RemoveBookmark {
        id: u64,
    },
    RemoveHistory {
        url: String,
    },
    ClearHistory,
    ClearDownloads,
    OpenDownload {
        id: u64,
    },
    ShowDownloadInFolder {
        id: u64,
    },
    SetSetting {
        key: String,
        value: Value,
    },
    ResetSettings,
    ClearBrowsingData,

    // ---- extensions ----
    InstallExtensionFolder {
        path: Option<String>,
    },
    InstallExtensionCrx {
        path: Option<String>,
    },
    InstallFromWebStore {
        input: String,
    },
    ToggleExtension {
        id: String,
        enabled: bool,
    },
    RemoveExtension {
        id: String,
    },
    SetExtensionConfig {
        config: ExtensionConfig,
    },
    RestartBrowser,

    // ---- v0.2: AI providers ----
    SetProviderConfig {
        id: String,
        enabled: Option<bool>,
        api_key: Option<String>,
        endpoint: Option<String>,
        model: Option<String>,
    },
    AddProvider {
        def: Value,
        config: Value,
    },
    RemoveProvider {
        id: String,
    },
    TestProvider {
        id: String,
    },

    // ---- v0.2: voice / agent chain ----
    AgentTask {
        prompt: String,
    },
    AgentCancel,

    // ---- v0.2: developer / cybersecurity tools ----
    /// Toggle local-only "edit as HTML" in the active content tab.
    LiveEdit {
        on: bool,
    },
    ClearFlows,
    ReplayFlow {
        id: u64,
    },

    // ---- v0.3: page tools ----
    /// Export the active page's data tables as CSV (feature #189).
    ExportTables,
    /// Read the active page aloud / stop reading (feature #955).
    ReadAloud,

    // ---- wave 1b: local features (#989, #590, #50, #952, #52) ----
    /// Restore the most recently closed tab (feature #989: 30-second undo).
    UndoCloseTab,
    /// Money saved report from blocked trackers (feature #590).
    MoneySavedReport,
    /// Weekly time & data saved rollup (feature #50).
    WeeklySavedReport,
    /// Full-text search over today's browsing history + page content (feature #952).
    RewindSearch {
        query: String,
    },
    /// Create a named workspace tab group (feature #52).
    WorkspaceCreate {
        name: String,
    },
    /// Switch to an existing workspace by id (feature #52).
    WorkspaceSwitch {
        id: String,
    },
    /// List all workspaces (feature #52).
    WorkspaceList,
}

fn default_true() -> bool {
    true
}

/// Messages a content webview (any web page) may send. Nothing else is accepted from pages.
#[derive(Debug, Deserialize)]
#[serde(tag = "cmd", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ContentMessage {
    PageMeta {
        favicon: Option<String>,
        theme_color: Option<String>,
        title: Option<String>,
        /// Current `location.href` (SPA navigations). Only same-origin updates are honoured.
        url: Option<String>,
        /// Whether some media element is currently playing with sound.
        audible: Option<bool>,
    },
    Shortcut {
        action: String,
    },
    BlockedCount {
        #[allow(dead_code)]
        count: u64,
    },
    FindResult {
        matches: u64,
    },
}

/// Builders for Rust -> UI messages.
pub struct Outgoing;

impl Outgoing {
    pub fn toast(text: &str, kind: &str) -> Value {
        json!({ "type": "toast", "text": text, "kind": kind })
    }
    /// A toast with an action button (feature #989: undo). `cmd` is a bare UiCommand wire name
    /// the UI fires when the button is pressed, e.g. "reopenClosedTab".
    pub fn toast_action(text: &str, kind: &str, label: &str, cmd: &str) -> Value {
        json!({ "type": "toast", "text": text, "kind": kind, "action": { "label": label, "cmd": cmd } })
    }
    pub fn response_ok(req_id: Value, data: Value) -> Value {
        json!({ "type": "response", "reqId": req_id, "ok": true, "data": data })
    }
    pub fn response_err(req_id: Value, error: &str) -> Value {
        json!({ "type": "response", "reqId": req_id, "ok": false, "data": Value::Null, "error": error })
    }
    pub fn bookmarked(url: &str, bookmarked: bool) -> Value {
        json!({ "type": "bookmarked", "url": url, "bookmarked": bookmarked })
    }
    pub fn command(action: &str) -> Value {
        json!({ "type": "command", "action": action })
    }
    pub fn find(matches: Option<u64>) -> Value {
        match matches {
            Some(m) => json!({ "type": "find", "matches": m }),
            None => json!({ "type": "find" }),
        }
    }
}

/// Wraps a message into the JS expression evaluated in the chrome webview.
/// serde_json output is a valid JS expression (JSON is a subset of ES2019).
pub fn receive_script(msg: &Value) -> String {
    format!("window.Aster&&window.Aster.receive({msg})")
}

/// Parses a content-webview IPC body. Returns `None` for anything that is not one of the four
/// allowed messages (pages can post arbitrary strings via `window.ipc`).
pub fn parse_content_message(body: &str) -> Option<ContentMessage> {
    if body.len() > 256 * 1024 {
        return None;
    }
    serde_json::from_str(body).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ui_commands() {
        let c: UiCommand = serde_json::from_str(r#"{"cmd":"newTab","background":true}"#).unwrap();
        assert!(matches!(c, UiCommand::NewTab { url: None, background: Some(true) }));
        let c: UiCommand =
            serde_json::from_str(r#"{"cmd":"createGroup","name":"a","color":"red","tabIds":[1,2]}"#)
                .unwrap();
        assert!(matches!(c, UiCommand::CreateGroup { ref tab_ids, .. } if tab_ids == &[1, 2]));
        let c: UiCommand =
            serde_json::from_str(r#"{"cmd":"request","reqId":7,"kind":"history","query":"x"}"#)
                .unwrap();
        assert!(matches!(c, UiCommand::Request { ref kind, .. } if kind == "history"));
        let c: UiCommand = serde_json::from_str(
            r#"{"cmd":"setContentRect","x":0,"y":40.5,"width":800,"height":600}"#,
        )
        .unwrap();
        assert!(matches!(c, UiCommand::SetContentRect { .. }));
        assert!(serde_json::from_str::<UiCommand>(r#"{"cmd":"bogus"}"#).is_err());
    }

    #[test]
    fn content_messages_are_restricted() {
        assert!(parse_content_message(r#"{"cmd":"shortcut","action":"newTab"}"#).is_some());
        assert!(parse_content_message(r##"{"cmd":"pageMeta","themeColor":"#fff"}"##).is_some());
        assert!(parse_content_message(r#"{"cmd":"newTab"}"#).is_none());
        assert!(parse_content_message(r#"{"cmd":"windowClose"}"#).is_none());
        assert!(parse_content_message("garbage").is_none());
    }
}
