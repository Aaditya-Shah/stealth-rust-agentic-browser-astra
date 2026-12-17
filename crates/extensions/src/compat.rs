//! Honest compatibility analysis of a manifest against what WebView2 (Edge's embedded engine)
//! supports for browser extensions.
//!
//! WebView2 loads unpacked MV2/MV3 extensions and runs content scripts, background pages /
//! service workers, chrome.storage, chrome.runtime messaging, declarativeNetRequest and many
//! other non-UI APIs. It has no extension toolbar, popup, context menu, side panel or
//! DevTools integration, and several browser-level APIs are missing.

use crate::Compatibility;
use serde_json::Value;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Sev {
    Info,
    Limited,
    Blocking,
}

const LIMITED_PERMS: &[(&str, &str)] = &[
    ("tabs", "chrome.tabs only partly works: WebView2 doesn't know Aster's tabs, so creating, moving or listing tabs may fail"),
    ("activeTab", "activeTab is normally granted by clicking the toolbar button, which doesn't exist here"),
    ("webRequestBlocking", "Blocking webRequest is legacy (MV2) and may be unavailable; declarativeNetRequest is the supported way to block"),
    ("history", "chrome.history won't see Aster's history (Aster keeps its own)"),
    ("bookmarks", "chrome.bookmarks won't see Aster's bookmarks (Aster keeps its own)"),
    ("topSites", "chrome.topSites won't see Aster's data"),
    ("sessions", "chrome.sessions won't see Aster's tabs or sessions"),
    ("readingList", "chrome.readingList isn't backed by Aster"),
    ("tabGroups", "chrome.tabGroups can't see Aster's tab groups"),
    ("search", "chrome.search can't use Aster's search engine setting"),
    ("browsingData", "chrome.browsingData may be unavailable"),
    ("management", "chrome.management is limited"),
    ("privacy", "chrome.privacy may be unavailable"),
    ("proxy", "chrome.proxy may be unavailable"),
    ("contentSettings", "chrome.contentSettings may be unavailable"),
    ("fontSettings", "chrome.fontSettings may be unavailable"),
    ("favicon", "The favicon API may be unavailable"),
    ("pageCapture", "chrome.pageCapture may be unavailable"),
    ("background", "Running in the background after Aster closes isn't supported"),
];

const BLOCKING_PERMS: &[(&str, &str)] = &[
    ("contextMenus", "Right-click menu items can't be added (no extension context menu in WebView2)"),
    ("menus", "Right-click menu items can't be added (no extension context menu in WebView2)"),
    ("notifications", "chrome.notifications isn't available"),
    ("identity", "chrome.identity (account sign-in) isn't available"),
    ("identity.email", "chrome.identity (account sign-in) isn't available"),
    ("downloads", "chrome.downloads isn't available (Aster manages downloads itself)"),
    ("downloads.open", "chrome.downloads isn't available (Aster manages downloads itself)"),
    ("downloads.shelf", "chrome.downloads isn't available (Aster manages downloads itself)"),
    ("downloads.ui", "chrome.downloads isn't available (Aster manages downloads itself)"),
    ("nativeMessaging", "Native messaging to desktop apps isn't available"),
    ("debugger", "chrome.debugger isn't available"),
    ("tts", "Text-to-speech (chrome.tts) isn't available"),
    ("ttsEngine", "Text-to-speech engines aren't available"),
    ("sidePanel", "Side panels can't be shown"),
    ("tabCapture", "Tab capture isn't available"),
    ("desktopCapture", "Screen capture isn't available"),
    ("gcm", "Push messaging (gcm) isn't available"),
    ("printerProvider", "Printer providers aren't available"),
    ("printing", "chrome.printing isn't available"),
    ("printingMetrics", "chrome.printingMetrics isn't available"),
    ("certificateProvider", "Certificate providers aren't available"),
    ("fileSystemProvider", "File system providers aren't available"),
    ("documentScan", "Document scanning isn't available"),
    ("platformKeys", "Platform keys aren't available"),
    ("vpnProvider", "VPN providers aren't available"),
    ("wallpaper", "chrome.wallpaper isn't available"),
    ("userScripts", "The userScripts API isn't available"),
];

fn has_nonempty_array(v: Option<&Value>) -> bool {
    v.and_then(Value::as_array).is_some_and(|a| !a.is_empty())
}

/// Analyses a parsed manifest.json.
pub fn analyze(m: &Value) -> Compatibility {
    let mut findings: Vec<(Sev, String)> = Vec::new();
    let mut push = |sev: Sev, note: &str| {
        if !findings.iter().any(|(_, n)| n == note) {
            findings.push((sev, note.to_string()));
        }
    };

    let mv = crate::manifest::manifest_version(m);
    match mv {
        3 => {}
        2 => push(
            Sev::Limited,
            "Manifest V2 is being phased out in Chromium; it may stop loading in newer WebView2 runtimes",
        ),
        _ => push(Sev::Blocking, "Unknown or missing manifest_version"),
    }

    if m.get("theme").is_some() {
        push(Sev::Blocking, "Themes aren't supported");
    }
    if m.get("app").is_some() {
        push(Sev::Blocking, "Chrome Apps aren't supported");
    }

    // What actually runs inside WebView2.
    let content_scripts = has_nonempty_array(m.get("content_scripts"));
    let background = m.get("background").is_some_and(|b| {
        b.get("service_worker").and_then(Value::as_str).is_some()
            || has_nonempty_array(b.get("scripts"))
            || b.get("page").and_then(Value::as_str).is_some()
    });
    let dnr = has_nonempty_array(
        m.get("declarative_net_request").and_then(|d| d.get("rule_resources")),
    );

    // UI surfaces WebView2 can't show.
    for key in ["action", "browser_action", "page_action"] {
        if let Some(a) = m.get(key) {
            if a.get("default_popup").and_then(Value::as_str).is_some_and(|s| !s.is_empty()) {
                push(Sev::Limited, "Its toolbar popup can't be opened: WebView2 has no extension toolbar");
            } else {
                push(Sev::Limited, "Clicking its toolbar button isn't possible: WebView2 has no extension toolbar");
            }
        }
    }
    if m.get("options_page").is_some() || m.get("options_ui").is_some() {
        push(Sev::Info, "Its options page has no menu entry in WebView2");
    }
    if m.get("devtools_page").is_some() {
        push(Sev::Blocking, "DevTools panels aren't supported");
    }
    if m.get("chrome_url_overrides").is_some() {
        push(Sev::Blocking, "Replacing the new tab / history / bookmarks page isn't supported");
    }
    if m.get("chrome_settings_overrides").is_some() {
        push(Sev::Blocking, "Changing the search engine or home page isn't supported");
    }
    if m.get("omnibox").is_some() {
        push(Sev::Blocking, "Address-bar keywords (omnibox) aren't supported");
    }
    if m.get("side_panel").is_some() {
        push(Sev::Blocking, "Side panels can't be shown");
    }
    if m.get("commands").is_some() {
        push(Sev::Limited, "Its keyboard shortcuts (commands) aren't registered");
    }
    for key in ["file_browser_handlers", "input_components", "tts_engine", "file_system_provider_capabilities"] {
        if m.get(key).is_some() {
            push(Sev::Blocking, "Uses ChromeOS-only features");
        }
    }

    for p in crate::manifest::permissions(m) {
        if let Some((_, note)) = BLOCKING_PERMS.iter().find(|(name, _)| *name == p) {
            push(Sev::Blocking, note);
        } else if let Some((_, note)) = LIMITED_PERMS.iter().find(|(name, _)| *name == p) {
            push(Sev::Limited, note);
        } else if p.starts_with("enterprise.") {
            push(Sev::Blocking, "Enterprise-only APIs aren't available");
        }
    }

    let runs_something = content_scripts || background || dnr;
    let worst = findings.iter().map(|(s, _)| *s).max();
    let level = if !runs_something {
        findings.insert(
            0,
            (
                Sev::Blocking,
                "Nothing for WebView2 to run: it has no content scripts, background script or blocking rules (it works only through UI WebView2 can't show)".into(),
            ),
        );
        "unsupported"
    } else if mv != 2 && mv != 3 || m.get("theme").is_some() || m.get("app").is_some() {
        "unsupported"
    } else if matches!(worst, Some(Sev::Limited) | Some(Sev::Blocking)) {
        "partial"
    } else {
        "full"
    };

    let mut notes: Vec<String> = Vec::new();
    if level != "unsupported" {
        let mut works: Vec<&str> = Vec::new();
        if content_scripts {
            works.push("page scripts");
        }
        if background {
            works.push("background worker");
        }
        if dnr {
            works.push("request-blocking rules");
        }
        notes.push(format!("Should work: {}", works.join(", ")));
    }
    // Most severe first, keep original order otherwise.
    findings.sort_by_key(|f| std::cmp::Reverse(f.0));
    notes.extend(findings.into_iter().map(|(_, n)| n));
    Compatibility { level: level.to_string(), notes }
}
