//! Events sent from wry/worker-thread callbacks to the event loop. Handlers never touch app
//! state directly: they only post one of these through the `EventLoopProxy`.

use std::path::PathBuf;

use crate::tabs::TabId;

/// Identifies the webview instance an event came from. A tab gets a new generation every time
/// its webview is (re)created, so late events from a destroyed webview are ignored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Source {
    pub tab: TabId,
    pub generation: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickKind {
    ExtensionFolder,
    ExtensionCrx,
}

#[derive(Debug)]
pub enum UserEvent {
    /// IPC message from the chrome (UI) webview.
    UiIpc(String),
    /// IPC message from a content webview.
    ContentIpc { src: Source, body: String },
    /// Main-frame page load started (url committed) / finished.
    PageLoad { src: Source, url: String, finished: bool },
    TitleChanged { src: Source, title: String },
    /// The navigation handler refused an http:// navigation because of HTTPS-only mode.
    UpgradeToHttps { src: Source, url: String },
    /// A navigation to a tracker host was refused.
    NavigationBlocked { src: Source, url: String },
    /// A navigation to a scheme we don't open (mailto:, aster:// from a page, ...).
    NavigationRefused { src: Source, url: String },
    /// A subresource request was answered with 403 by the tracker blocker (WebView2 only).
    #[cfg_attr(not(windows), allow(dead_code))]
    SubresourceBlocked { src: Source },
    /// `window.open` / target=_blank: open in a new tab.
    NewWindow { src: Source, url: String },
    DownloadStarted { url: String, path: PathBuf },
    DownloadFinished { url: String, path: Option<PathBuf>, success: bool },
    /// A native file/folder picker closed.
    Picked { kind: PickKind, path: Option<PathBuf> },
    /// A Chrome Web Store CRX download finished.
    WebStoreFetched { id: String, result: Result<Vec<u8>, String> },
    /// The agent bridge (or the agent runner) has one or more queued commands for the app to run
    /// on the UI thread. The app drains its bridge-request channel.
    BridgeWake,
    /// A worker thread (agent runner, scanner, provider test) wants to push a message to the UI.
    EmitUi(serde_json::Value),
}
