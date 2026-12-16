//! Keyboard shortcuts captured inside web pages (docs/PROTOCOL.md "Shortcuts").
//!
//! This table is the single source of truth for the content init script: it is serialized to
//! JSON and embedded in the script, and also used to validate `{cmd:"shortcut"}` messages.

/// One binding. `key` is compared case-insensitively against `KeyboardEvent.key`
/// (or `KeyboardEvent.code` when it starts with "Digit"/"F" etc., see the JS matcher).
pub struct Binding {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub key: &'static str,
    pub action: &'static str,
}

const fn b(ctrl: bool, shift: bool, alt: bool, key: &'static str, action: &'static str) -> Binding {
    Binding { ctrl, shift, alt, key, action }
}

/// Ctrl means Ctrl on Windows/Linux (Meta on macOS, handled in JS).
pub const BINDINGS: &[Binding] = &[
    b(true, false, false, "t", "newTab"),
    b(true, false, false, "w", "closeTab"),
    b(true, true, false, "t", "reopenClosedTab"),
    b(true, false, false, "l", "focusAddressBar"),
    b(false, false, true, "d", "focusAddressBar"),
    b(false, false, false, "F6", "focusAddressBar"),
    b(true, false, false, "k", "commandPalette"),
    b(true, false, false, "r", "reload"),
    b(false, false, false, "F5", "reload"),
    b(false, false, true, "ArrowLeft", "back"),
    b(false, false, true, "ArrowRight", "forward"),
    b(true, false, false, "Tab", "nextTab"),
    b(true, true, false, "Tab", "prevTab"),
    b(true, false, false, "1", "tab1"),
    b(true, false, false, "2", "tab2"),
    b(true, false, false, "3", "tab3"),
    b(true, false, false, "4", "tab4"),
    b(true, false, false, "5", "tab5"),
    b(true, false, false, "6", "tab6"),
    b(true, false, false, "7", "tab7"),
    b(true, false, false, "8", "tab8"),
    b(true, false, false, "9", "lastTab"),
    b(true, false, false, "d", "toggleBookmark"),
    b(true, false, false, "h", "history"),
    b(true, false, false, "j", "downloads"),
    b(true, true, false, "b", "bookmarks"),
    b(true, false, false, ",", "settings"),
    b(true, false, false, "f", "find"),
    b(true, true, false, "s", "toggleSidebar"),
    b(true, true, false, "f", "toggleFocusMode"),
    b(true, false, false, "=", "zoomIn"),
    b(true, true, false, "+", "zoomIn"),
    b(true, false, false, "+", "zoomIn"),
    b(true, false, false, "-", "zoomOut"),
    b(true, false, false, "0", "zoomReset"),
    b(true, true, false, "r", "readerMode"),
    b(false, false, false, "F12", "devtools"),
    b(true, true, false, "i", "devtools"),
    b(true, false, false, "p", "print"),
    b(false, false, false, "Escape", "escape"),
];

/// True if `action` is one of the known shortcut action ids.
pub fn is_known_action(action: &str) -> bool {
    BINDINGS.iter().any(|b| b.action == action)
}

/// True if the UI's handler for `action` moves keyboard focus into the browser UI (so the
/// chrome webview must take focus away from the page that caught the shortcut).
pub fn needs_ui_focus(action: &str) -> bool {
    matches!(action, "focusAddressBar" | "find" | "commandPalette")
}

/// The table as a JS array literal: `[[ctrl,shift,alt,"key","action"],...]`.
pub fn bindings_js() -> String {
    let items: Vec<serde_json::Value> = BINDINGS
        .iter()
        .map(|b| serde_json::json!([b.ctrl, b.shift, b.alt, b.key, b.action]))
        .collect();
    serde_json::Value::Array(items).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_consistent() {
        assert!(is_known_action("focusAddressBar"));
        assert!(!is_known_action("windowClose"));
        let js = bindings_js();
        assert!(js.starts_with("[[") && js.contains("\"reopenClosedTab\""));
        // No exact duplicate key combos.
        for (i, a) in BINDINGS.iter().enumerate() {
            for b in &BINDINGS[i + 1..] {
                let same = a.ctrl == b.ctrl
                    && a.shift == b.shift
                    && a.alt == b.alt
                    && a.key.eq_ignore_ascii_case(b.key);
                assert!(!same, "duplicate binding {} / {}", a.action, b.action);
            }
        }
    }
}
