//! Aster — a fast, light browser written in Rust.
//!
//! Module map:
//! * `app`            – the App: window, chrome webview, tabs, event loop, command handling
//! * `tabs`           – tab/group model and the protocol's Tab/Group/State shapes
//! * `content`        – content webviews (one per awake web tab) and their handlers
//! * `content_script` – JavaScript injected into web pages (shortcuts, metadata, find, reader)
//! * `ipc`            – UI <-> core protocol types (docs/PROTOCOL.md)
//! * `events`         – events posted from wry handlers / worker threads to the event loop
//! * `shortcuts`      – keyboard shortcut table shared with the content script
//! * `ui_assets`      – the embedded UI served over the `asterui` custom protocol
//! * `platform`       – OS specific glue (profile dir, icon, WebView2 features, files)
//! * `session_meta`   – favicons/theme colours of the saved session's tabs

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod agent;
mod app;
mod content;
mod content_script;
mod events;
mod ipc;
mod platform;
mod session_meta;
mod shortcuts;
mod tabs;
mod ui_assets;

use std::sync::atomic::{AtomicBool, Ordering};

static DEBUG: AtomicBool = AtomicBool::new(false);

/// True when ASTER_DEBUG=1: IPC traffic and lifecycle events are logged to stderr.
pub fn debug_enabled() -> bool {
    DEBUG.load(Ordering::Relaxed)
}

pub fn debug_log(msg: &str) {
    if debug_enabled() {
        eprintln!("[aster] {msg}");
    }
}

fn main() {
    let debug = std::env::var("ASTER_DEBUG").map(|v| v == "1" || v == "true").unwrap_or(false);
    DEBUG.store(debug, Ordering::Relaxed);
    app::run();
}
