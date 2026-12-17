//! aster-storage: settings, history, bookmarks, downloads, session, omnibox, tracker blocker.
//! PUBLIC API CONTRACT — the app crate codes against these signatures. You may add items,
//! but do not rename/remove anything listed here or change these signatures.

pub mod blocker;
pub mod omnibox;
pub mod suggest;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// "system" | "light" | "dark"
    pub theme: String,
    /// CSS color, e.g. "#0A84FF"
    pub accent: String,
    /// "google" | "duckduckgo" | "bing" | "brave" | "startpage" | "ecosia"
    pub search_engine: String,
    pub tracker_blocking: bool,
    /// Background tabs sleep (webview freed) after this many minutes. 0 = never.
    pub sleep_tabs_after_mins: u32,
    pub restore_session: bool,
    pub sidebar_visible: bool,
    /// "left" | "right"
    pub sidebar_side: String,
    pub compact: bool,
    /// Absolute folder; None = system Downloads folder.
    pub downloads_dir: Option<String>,
    pub ask_where_to_save: bool,
    pub https_only: bool,
    pub default_zoom: f64,
    pub show_newtab_shortcuts: bool,
    pub newtab_wallpaper: String,
    pub reduce_motion: bool,
    // ---- v0.2 ----
    /// Browsing mode: "lite" | "standard" | "stealth" | "custom".
    pub mode: String,
    /// Master switch for loading Chrome extensions. Lite forces this off.
    pub extensions_enabled: bool,
    /// Parallel chunks per download (1 = plain single-stream). 1..=16.
    pub download_concurrency: u32,
    /// Hold-to-talk voice command is available.
    pub voice_enabled: bool,
    /// Provider id used for AI/agent/voice model calls (see aster-providers).
    pub active_provider: String,
    /// Unlocks the developer / cybersecurity tools (inspector, proxy, live edit, scanner).
    /// Stealth mode turns this on; Lite forces it off.
    pub dev_tools_enabled: bool,
    /// The local intercepting proxy for the user's own traffic is running.
    pub proxy_enabled: bool,
    /// Expose the browser as an MCP server / control socket so an external agent can drive it.
    pub agent_bridge_enabled: bool,
    /// TCP port for the agent bridge (MCP over HTTP + control). 0 = pick a free port.
    pub agent_bridge_port: u32,
    // ---- v0.3 ----
    /// Keep at most this many tabs loaded (awake) at once; the least-recently-used background
    /// tabs sleep to stay under it. 0 = no limit. (Feature #1.)
    pub max_awake_tabs: u32,
}
impl Default for Settings {
    fn default() -> Self {
        Settings {
            theme: "system".into(),
            accent: "#0A84FF".into(),
            search_engine: "google".into(),
            tracker_blocking: true,
            sleep_tabs_after_mins: 20,
            restore_session: true,
            sidebar_visible: true,
            sidebar_side: "left".into(),
            compact: false,
            downloads_dir: None,
            ask_where_to_save: false,
            https_only: false,
            default_zoom: 1.0,
            show_newtab_shortcuts: true,
            newtab_wallpaper: "aurora".into(),
            reduce_motion: false,
            mode: "standard".into(),
            extensions_enabled: true,
            download_concurrency: 4,
            voice_enabled: true,
            active_provider: "openai".into(),
            dev_tools_enabled: false,
            proxy_enabled: false,
            agent_bridge_enabled: false,
            agent_bridge_port: 0,
            max_awake_tabs: 0,
        }
    }
}

/// The four browsing modes, in order. See `Settings::mode`.
pub const MODES: &[&str] = &["lite", "standard", "stealth", "custom"];

impl Settings {
    /// Applies the on/off defaults that a mode implies. Switching modes calls this; the user can
    /// then still flip individual toggles (which moves them to "custom" via [`Settings::note_custom`]).
    pub fn apply_mode_defaults(&mut self) {
        match self.mode.as_str() {
            "lite" => {
                self.extensions_enabled = false;
                self.dev_tools_enabled = false;
                self.proxy_enabled = false;
                self.agent_bridge_enabled = false;
            }
            "standard" => {
                self.extensions_enabled = true;
                self.dev_tools_enabled = false;
                self.proxy_enabled = false;
            }
            "stealth" => {
                self.extensions_enabled = true;
                self.dev_tools_enabled = true;
            }
            _ => {} // custom: leave every toggle as the user set it
        }
    }

    /// If a per-feature toggle is changed in a preset mode (lite/standard/stealth), the mode is no
    /// longer that preset, so it becomes "custom". Returns true if the mode changed.
    pub fn note_custom(&mut self) -> bool {
        if self.mode != "custom" {
            self.mode = "custom".into();
            true
        } else {
            false
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub url: String,
    pub title: String,
    /// unix millis of the last visit
    pub last_visit: u64,
    pub visit_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Bookmark {
    pub id: u64,
    pub url: String,
    pub title: String,
    pub folder: Option<String>,
    pub created: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DownloadEntry {
    pub id: u64,
    pub url: String,
    pub path: String,
    pub file_name: String,
    /// "in_progress" | "completed" | "failed"
    pub state: String,
    pub started: u64,
    pub finished: Option<u64>,
    pub size_bytes: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct SessionTab {
    pub url: String,
    pub title: String,
    pub pinned: bool,
    pub group: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct SessionGroup {
    pub id: u64,
    pub name: String,
    pub color: String,
    pub collapsed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct SessionData {
    pub tabs: Vec<SessionTab>,
    pub groups: Vec<SessionGroup>,
    pub active_index: Option<usize>,
}

/// A named workspace: a saved set of tabs + groups that can be switched to.
/// Workspace switch never loses the previous workspace's tabs — each workspace
/// is persisted independently and restored on demand.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceSession {
    pub id: String,
    pub name: String,
    pub tabs: Vec<SessionTab>,
    pub groups: Vec<SessionGroup>,
    pub active_index: Option<usize>,
}

/// One site's money-saved estimate: blocked tracker count and derived USD value (feature #590).
/// `usd` is `count * USD_PER_TRACKER`; stored as blocked counts and recomputed on read.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MoneySavedEntry {
    pub site: String,
    pub count: u64,
    pub usd: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Suggestion {
    /// "history" | "bookmark" | "search" | "url"
    pub kind: String,
    pub title: String,
    pub url: String,
    pub score: f64,
}

// ---------------------------------------------------------------------------------------------
// Undo stack: recently closed tabs with a 30-second TTL (feature #989).
// ---------------------------------------------------------------------------------------------

/// A tab that was recently closed and can be restored within the undo TTL.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UndoEntry {
    pub url: String,
    pub title: String,
    pub pinned: bool,
    pub group: Option<u64>,
    /// Insertion index the tab had before it was closed.
    pub index: usize,
    /// Unix millis when the tab was closed.
    pub closed_at: u64,
}

/// A stack of recently closed tabs. Entries expire after [`UNDO_TTL_MILLIS`].
/// `pop` returns the most recent non-expired entry.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UndoStack {
    entries: Vec<UndoEntry>,
}

impl UndoStack {
    pub fn new() -> Self {
        Self { entries: Vec::new() }
    }

    /// Push a closed tab onto the stack, dropping expired entries first.
    pub fn push(&mut self, entry: UndoEntry) {
        self.expire_older_than(UNDO_TTL_MILLIS);
        self.entries.push(entry);
    }

    /// Remove entries older than `ttl_millis` from the stack. Entries are time-ordered
    /// (oldest first), so they are dropped from the front.
    pub fn expire_older_than(&mut self, ttl_millis: u64) {
        let now = now_millis();
        let cutoff = now.saturating_sub(ttl_millis);
        while let Some(first) = self.entries.first() {
            if first.closed_at < cutoff {
                self.entries.remove(0);
            } else {
                break;
            }
        }
    }

    /// Pop the most recent non-expired entry, or `None` if the stack is empty or every
    /// entry has expired.
    pub fn pop(&mut self) -> Option<UndoEntry> {
        self.expire_older_than(UNDO_TTL_MILLIS);
        self.entries.pop()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

// ---------------------------------------------------------------------------------------------
// Weekly saved rollup: time & data saved per ISO week (feature #50).
// ---------------------------------------------------------------------------------------------

/// One week of the weekly time & data saved rollup.
/// `week` is an ISO 8601 week like "2026-W50". Weeks run Monday-Sunday and a day belongs
/// to exactly one week, so rollups keyed here never double-count across a week boundary.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct WeeklySavedEntry {
    pub week: String,
    /// Seconds of tracking time saved this week (tracker-blocking estimate).
    pub seconds_saved: u64,
    /// Bytes of tracker traffic saved this week (tracker-blocking estimate).
    pub bytes_saved: u64,
}

/// ISO 8601 week of `millis` since the Unix epoch (UTC) as `"YYYY-Www"`.
/// Week 1 of a year is the week containing its first Thursday; weeks start on Monday.
pub fn iso_week(millis: i64) -> String {
    let days = millis.div_euclid(86_400_000);
    let weekday = ((days + 3).rem_euclid(7)) + 1; // Monday=1 .. Sunday=7 (1970-01-01 is Thursday)
    let thursday = days + (4 - weekday); // the Thursday of this ISO week
    let (iso_year, _, _) = civil_from_days(thursday);
    let jan4 = days_from_civil(iso_year, 1, 4);
    let jan4_weekday = ((jan4 + 3).rem_euclid(7)) + 1;
    let week1_monday = jan4 - (jan4_weekday - 1);
    let week = (thursday - week1_monday) / 7 + 1;
    format!("{iso_year}-W{week:02}")
}

/// Days from 1970-01-01 to the proleptic-Gregorian civil date (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = y - (m <= 2) as i64;
    let era = y.div_euclid(400);
    let yoe = y - era * 400; // [0, 399]
    let mpc = if m > 2 { m as i64 - 3 } else { m as i64 + 9 };
    let doy = (153 * mpc + 2) / 5 + (d as i64 - 1);
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// Civil date (year, month, day) for days since 1970-01-01.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = y + (m <= 2) as i64;
    (y, m as u32, d as u32)
}

// ---------------------------------------------------------------------------------------------
// Limits & helpers
// ---------------------------------------------------------------------------------------------

/// History is capped at this many entries (oldest visits are dropped first).
pub const MAX_HISTORY: usize = 20_000;
/// Download list is capped at this many entries (oldest finished ones are dropped first).
pub const MAX_DOWNLOADS: usize = 1_000;
/// Titles are truncated to this many characters.
pub const MAX_TITLE_CHARS: usize = 512;
/// URLs longer than this are not recorded in history.
pub const MAX_HISTORY_URL_LEN: usize = 8 * 1024;
/// Milliseconds in a UTC calendar day, used to bucket rewind index entries by "today".
pub const MILLIS_PER_DAY: u64 = 24 * 60 * 60 * 1000;
/// How long a closed tab stays on the undo stack before it can no longer be restored.
pub const UNDO_TTL_MILLIS: u64 = 30_000;

/// Estimated USD value of one blocked tracker (feature #590).
pub const USD_PER_TRACKER: f64 = 55_000.0 / (1024.0 * 1024.0 * 1024.0) * 8.0;

/// Valid values of `Settings::theme`.
pub const THEMES: &[&str] = &["system", "light", "dark"];
/// Valid values of `Settings::sidebar_side`.
pub const SIDEBAR_SIDES: &[&str] = &["left", "right"];
/// Range of `Settings::sleep_tabs_after_mins`.
pub const SLEEP_TABS_RANGE: std::ops::RangeInclusive<u64> = 0..=1440;
/// Range of `Settings::default_zoom`.
pub const ZOOM_RANGE: std::ops::RangeInclusive<f64> = 0.25..=5.0;

const SETTINGS_FILE: &str = "settings.json";
const HISTORY_FILE: &str = "history.json";
const BOOKMARKS_FILE: &str = "bookmarks.json";
const DOWNLOADS_FILE: &str = "downloads.json";
const SESSION_FILE: &str = "session.json";
/// Seconds and bytes saved per ISO week (feature #50).
const WEEKLY_SAVED_FILE: &str = "weekly_saved.json";
/// Named workspaces persisted to `workspaces.json` (feature #52).
const WORKSPACES_FILE: &str = "workspaces.json";
/// Per-site blocked tracker counts for the money-saved estimate (feature #590).
const MONEY_SAVED_FILE: &str = "money_saved.json";
const ALL_FILES: &[&str] = &[
    SETTINGS_FILE,
    HISTORY_FILE,
    BOOKMARKS_FILE,
    DOWNLOADS_FILE,
    SESSION_FILE,
    WEEKLY_SAVED_FILE,
    WORKSPACES_FILE,
    MONEY_SAVED_FILE,
];

/// Current time as unix milliseconds.
pub fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// True if `url` belongs in history: http(s) with a host, or file://. Internal pages
/// (`aster:`, `about:`), `data:`, `blob:`, `javascript:` etc. are never recorded.
pub fn is_recordable_url(url: &str) -> bool {
    let url = url.trim();
    if url.is_empty() || url.len() > MAX_HISTORY_URL_LEN {
        return false;
    }
    let scheme = url.split_once("://").map(|(s, _)| s);
    match scheme {
        Some(s) if s.eq_ignore_ascii_case("http") || s.eq_ignore_ascii_case("https") => {
            blocker::url_host(url).is_some()
        }
        Some(s) if s.eq_ignore_ascii_case("file") => url.len() > "file://".len(),
        _ => false,
    }
}

/// True for `#rgb`, `#rgba`, `#rrggbb` and `#rrggbbaa`.
pub fn is_css_hex_color(s: &str) -> bool {
    match s.strip_prefix('#') {
        Some(hex) => {
            matches!(hex.len(), 3 | 4 | 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit())
        }
        None => false,
    }
}

fn clean_title(title: &str) -> String {
    let t = title.trim();
    match t.char_indices().nth(MAX_TITLE_CHARS) {
        Some((i, _)) => t[..i].to_string(),
        None => t.to_string(),
    }
}

// ---------------------------------------------------------------------------------------------
// Settings validation
// ---------------------------------------------------------------------------------------------

fn want_str<'a>(key: &str, v: &'a Value) -> Result<&'a str, String> {
    v.as_str()
        .ok_or_else(|| format!("setting '{key}' expects a string, got {}", type_name(v)))
}

fn want_bool(key: &str, v: &Value) -> Result<bool, String> {
    v.as_bool().ok_or_else(|| {
        format!(
            "setting '{key}' expects true or false, got {}",
            type_name(v)
        )
    })
}

fn want_f64(key: &str, v: &Value) -> Result<f64, String> {
    v.as_f64()
        .filter(|f| f.is_finite())
        .ok_or_else(|| format!("setting '{key}' expects a number, got {}", type_name(v)))
}

fn want_int(key: &str, v: &Value) -> Result<u64, String> {
    if let Some(n) = v.as_u64() {
        return Ok(n);
    }
    match v.as_f64() {
        Some(f) if f.is_finite() && f >= 0.0 && f.fract() == 0.0 && f <= u32::MAX as f64 => {
            Ok(f as u64)
        }
        Some(_) => Err(format!("setting '{key}' expects a whole number >= 0")),
        None => Err(format!(
            "setting '{key}' expects a number, got {}",
            type_name(v)
        )),
    }
}

fn one_of(key: &str, s: &str, allowed: &[&str]) -> Result<(), String> {
    if allowed.contains(&s) {
        Ok(())
    } else {
        Err(format!(
            "invalid value '{s}' for '{key}': expected one of {}",
            allowed.join(", ")
        ))
    }
}

fn type_name(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
    }
}

fn assign<T: PartialEq>(slot: &mut T, value: T) -> bool {
    if *slot == value {
        false
    } else {
        *slot = value;
        true
    }
}

impl Settings {
    /// camelCase keys accepted by [`Settings::apply`] / [`Storage::set_setting`].
    pub const KEYS: &'static [&'static str] = &[
        "theme",
        "accent",
        "searchEngine",
        "trackerBlocking",
        "sleepTabsAfterMins",
        "restoreSession",
        "sidebarVisible",
        "sidebarSide",
        "compact",
        "downloadsDir",
        "askWhereToSave",
        "httpsOnly",
        "defaultZoom",
        "showNewtabShortcuts",
        "newtabWallpaper",
        "reduceMotion",
        "mode",
        "extensionsEnabled",
        "downloadConcurrency",
        "voiceEnabled",
        "activeProvider",
        "devToolsEnabled",
        "proxyEnabled",
        "agentBridgeEnabled",
        "agentBridgePort",
        "maxAwakeTabs",
    ];

    /// Validates and applies one setting by camelCase key. Returns `Ok(true)` if the value
    /// changed, `Ok(false)` if it was already set, `Err(message)` if the key is unknown or the
    /// value has the wrong type / is out of range (the setting is then left untouched).
    pub fn apply(&mut self, key: &str, value: &Value) -> Result<bool, String> {
        Ok(match key {
            "theme" => {
                let s = want_str(key, value)?;
                one_of(key, s, THEMES)?;
                assign(&mut self.theme, s.to_string())
            }
            "accent" => {
                let s = want_str(key, value)?.trim();
                if !is_css_hex_color(s) {
                    return Err(format!(
                        "invalid value '{s}' for 'accent': expected a CSS hex color like #0A84FF"
                    ));
                }
                assign(&mut self.accent, s.to_string())
            }
            "searchEngine" => {
                let s = want_str(key, value)?;
                let ids: Vec<&str> = omnibox::SEARCH_ENGINES.iter().map(|(id, _)| *id).collect();
                one_of(key, s, &ids)?;
                assign(&mut self.search_engine, s.to_string())
            }
            "sidebarSide" => {
                let s = want_str(key, value)?;
                one_of(key, s, SIDEBAR_SIDES)?;
                assign(&mut self.sidebar_side, s.to_string())
            }
            "trackerBlocking" => assign(&mut self.tracker_blocking, want_bool(key, value)?),
            "restoreSession" => assign(&mut self.restore_session, want_bool(key, value)?),
            "sidebarVisible" => assign(&mut self.sidebar_visible, want_bool(key, value)?),
            "compact" => assign(&mut self.compact, want_bool(key, value)?),
            "askWhereToSave" => assign(&mut self.ask_where_to_save, want_bool(key, value)?),
            "httpsOnly" => assign(&mut self.https_only, want_bool(key, value)?),
            "showNewtabShortcuts" => {
                assign(&mut self.show_newtab_shortcuts, want_bool(key, value)?)
            }
            "reduceMotion" => assign(&mut self.reduce_motion, want_bool(key, value)?),
            "sleepTabsAfterMins" => {
                let n = want_int(key, value)?;
                if !SLEEP_TABS_RANGE.contains(&n) {
                    return Err(format!(
                        "'sleepTabsAfterMins' must be between {} and {} (0 = never), got {n}",
                        SLEEP_TABS_RANGE.start(),
                        SLEEP_TABS_RANGE.end()
                    ));
                }
                assign(&mut self.sleep_tabs_after_mins, n as u32)
            }
            "defaultZoom" => {
                let z = want_f64(key, value)?;
                if !ZOOM_RANGE.contains(&z) {
                    return Err(format!(
                        "'defaultZoom' must be between {} and {}, got {z}",
                        ZOOM_RANGE.start(),
                        ZOOM_RANGE.end()
                    ));
                }
                assign(&mut self.default_zoom, z)
            }
            "downloadsDir" => {
                let dir = match value {
                    Value::Null => None,
                    Value::String(s) if s.trim().is_empty() => None,
                    Value::String(s) => {
                        let s = s.trim();
                        if s.contains('\0') || s.len() > 4096 || !Path::new(s).is_absolute() {
                            return Err(format!(
                                "'downloadsDir' must be an absolute folder path (or null for the system Downloads folder), got '{s}'"
                            ));
                        }
                        Some(s.to_string())
                    }
                    other => {
                        return Err(format!(
                            "setting 'downloadsDir' expects a string or null, got {}",
                            type_name(other)
                        ))
                    }
                };
                assign(&mut self.downloads_dir, dir)
            }
            "newtabWallpaper" => {
                let s = want_str(key, value)?.trim();
                if s.is_empty() || s.len() > 2048 || s.chars().any(char::is_control) {
                    return Err(
                        "'newtabWallpaper' must be a non-empty name or URL (max 2048 chars)"
                            .to_string(),
                    );
                }
                assign(&mut self.newtab_wallpaper, s.to_string())
            }
            "mode" => {
                let s = want_str(key, value)?;
                one_of(key, s, MODES)?;
                let changed = assign(&mut self.mode, s.to_string());
                if changed {
                    self.apply_mode_defaults();
                }
                changed
            }
            "extensionsEnabled" => assign(&mut self.extensions_enabled, want_bool(key, value)?),
            "voiceEnabled" => assign(&mut self.voice_enabled, want_bool(key, value)?),
            "devToolsEnabled" => assign(&mut self.dev_tools_enabled, want_bool(key, value)?),
            "proxyEnabled" => assign(&mut self.proxy_enabled, want_bool(key, value)?),
            "agentBridgeEnabled" => assign(&mut self.agent_bridge_enabled, want_bool(key, value)?),
            "activeProvider" => {
                let s = want_str(key, value)?.trim();
                if s.is_empty() || s.len() > 128 || s.chars().any(char::is_control) {
                    return Err("'activeProvider' must be a non-empty provider id".to_string());
                }
                assign(&mut self.active_provider, s.to_string())
            }
            "downloadConcurrency" => {
                let n = want_int(key, value)?;
                if !(1..=16).contains(&n) {
                    return Err(format!("'downloadConcurrency' must be between 1 and 16, got {n}"));
                }
                assign(&mut self.download_concurrency, n as u32)
            }
            "agentBridgePort" => {
                let n = want_int(key, value)?;
                if !(0..=65535).contains(&n) {
                    return Err(format!("'agentBridgePort' must be between 0 and 65535, got {n}"));
                }
                assign(&mut self.agent_bridge_port, n as u32)
            }
            "maxAwakeTabs" => {
                let n = want_int(key, value)?;
                if !(0..=512).contains(&n) {
                    return Err(format!(
                        "'maxAwakeTabs' must be between 0 and 512 (0 = no limit), got {n}"
                    ));
                }
                assign(&mut self.max_awake_tabs, n as u32)
            }
            _ => {
                return Err(format!(
                    "unknown setting '{key}' (known: {})",
                    Self::KEYS.join(", ")
                ))
            }
        })
    }

    /// Builds settings from (possibly hand-edited / outdated) JSON: unknown keys are ignored and
    /// any invalid or wrongly-typed value falls back to its default.
    pub fn from_json_lenient(value: &Value) -> Settings {
        let mut s = Settings::default();
        if let Value::Object(map) = value {
            for (k, v) in map {
                let _ = s.apply(k, v);
            }
        }
        s
    }
}

// ---------------------------------------------------------------------------------------------
// Files
// ---------------------------------------------------------------------------------------------

enum Loaded {
    Missing,
    Json(Value),
    Corrupt,
}

fn read_json(path: &Path) -> Loaded {
    match fs::read(path) {
        Ok(bytes) => match serde_json::from_slice::<Value>(&bytes) {
            Ok(v) => Loaded::Json(v),
            Err(_) => Loaded::Corrupt,
        },
        // Missing or unreadable (permissions): start fresh, nothing to back up.
        Err(_) => Loaded::Missing,
    }
}

/// Moves a corrupt file aside to `<name>.bak` (replacing an older .bak) so it is never lost.
fn quarantine(path: &Path) {
    let bak = bak_path(path);
    let _ = fs::remove_file(&bak);
    if fs::rename(path, &bak).is_err() {
        let _ = fs::copy(path, &bak);
        let _ = fs::remove_file(path);
    }
}

fn bak_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".bak");
    path.with_file_name(name)
}

fn tmp_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".tmp");
    path.with_file_name(name)
}

/// Writes `bytes` to `path` atomically: temp file in the same folder, fsync, rename.
fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = tmp_path(path);
    let result = (|| {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Deserializes each array element on its own, skipping bad ones. Returns the items and
/// whether any were skipped.
fn parse_items<T: DeserializeOwned>(v: Value) -> (Vec<T>, bool) {
    match v {
        Value::Array(items) => {
            let total = items.len();
            let parsed: Vec<T> = items
                .into_iter()
                .filter_map(|x| serde_json::from_value(x).ok())
                .collect();
            let skipped = parsed.len() != total;
            (parsed, skipped)
        }
        _ => (Vec::new(), true),
    }
}

/// `{"nextId": n, "<key>": [...]}` (current format) or a bare array.
fn parse_id_list<T: DeserializeOwned>(v: Value, key: &str) -> Option<(Vec<T>, u64, bool)> {
    match v {
        Value::Array(_) => {
            let (items, skipped) = parse_items(v);
            Some((items, 0, skipped))
        }
        Value::Object(mut map) => {
            let next = map.get("nextId").and_then(Value::as_u64).unwrap_or(0);
            let list = map.remove(key)?;
            if !list.is_array() {
                return None;
            }
            let (items, skipped) = parse_items(list);
            Some((items, next, skipped))
        }
        _ => None,
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BookmarksFile<'a> {
    next_id: u64,
    bookmarks: &'a [Bookmark],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DownloadsFile<'a> {
    next_id: u64,
    downloads: &'a [DownloadEntry],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WeeklySavedFile<'a> {
    weeks: &'a [WeeklySavedEntry],
}

#[derive(Default, Clone, Copy)]
struct Dirty {
    settings: bool,
    history: bool,
    bookmarks: bool,
    downloads: bool,
    session: bool,
    weekly: bool,
    workspaces: bool,
    money: bool,
}

impl Dirty {
    fn any(&self) -> bool {
        self.settings
            || self.history
            || self.bookmarks
            || self.downloads
            || self.session
            || self.weekly
            || self.workspaces
            || self.money
    }
}

/// Makes `name` safe as a single file name on every OS.
pub fn sanitize_file_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let mut out: String = base
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    out = out.trim().trim_matches('.').trim().to_string();
    if out.is_empty() {
        out = "download".to_string();
    }
    let stem = out.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.len() == 4
            && stem.as_bytes()[3].is_ascii_digit());
    if reserved {
        out.insert(0, '_');
    }
    // Keep names reasonably short (most file systems allow 255 bytes), preserving the extension.
    const MAX: usize = 200;
    if out.len() > MAX {
        let (stem, ext) = match out.rfind('.') {
            Some(i) if out.len() - i <= 16 && i > 0 => (out[..i].to_string(), out[i..].to_string()),
            _ => (out.clone(), String::new()),
        };
        let mut cut = MAX - ext.len();
        while !stem.is_char_boundary(cut) {
            cut -= 1;
        }
        out = format!("{}{}", &stem[..cut], ext);
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Storage
// ---------------------------------------------------------------------------------------------

pub struct Storage {
    dir: PathBuf,
    settings: Settings,
    /// Unordered; deduplicated by URL; at most MAX_HISTORY entries.
    history: Vec<HistoryEntry>,
    /// Ordered by creation (ids ascending).
    bookmarks: Vec<Bookmark>,
    next_bookmark_id: u64,
    /// Ordered by start (oldest first).
    downloads: Vec<DownloadEntry>,
    next_download_id: u64,
    session: Option<SessionData>,
    dirty: Dirty,
    /// Recently closed tabs awaiting undo (30-second TTL). Ephemeral runtime state, not persisted.
    undo_stack: UndoStack,
    /// Seconds and bytes saved per ISO week (feature #50). Persisted to weekly_saved.json.
    weekly_saved: HashMap<String, WeeklySavedEntry>,
    /// Full-text index over today's browsing history + page content (feature #952).
    /// Rebuilt each session; not persisted to disk.
    rewind_index: RewindIndex,
    /// Named workspaces persisted to workspaces.json (feature #52).
    workspaces: Vec<WorkspaceSession>,
    /// Per-site blocked tracker counts for the money-saved estimate (feature #590).
    money_saved: HashMap<String, u64>,
}

impl Storage {
    /// Opens (creating if needed) the profile folder and loads everything. Never panics on
    /// corrupt/missing files: falls back to defaults.
    ///
    /// A file that cannot be parsed is renamed to `<name>.bak` and defaults are used. Entries
    /// that fail to parse inside an otherwise valid list are skipped. Downloads that were still
    /// in progress when the browser last exited are marked "failed".
    pub fn open(dir: PathBuf) -> Storage {
        let _ = fs::create_dir_all(&dir);
        // Leftovers of an interrupted flush.
        for name in ALL_FILES {
            let _ = fs::remove_file(tmp_path(&dir.join(name)));
        }
        let mut st = Storage {
            dir,
            settings: Settings::default(),
            history: Vec::new(),
            bookmarks: Vec::new(),
            next_bookmark_id: 1,
            downloads: Vec::new(),
            next_download_id: 1,
            session: None,
            dirty: Dirty::default(),
            undo_stack: UndoStack::new(),
            weekly_saved: HashMap::new(),
            rewind_index: RewindIndex::default(),
            workspaces: Vec::new(),
            money_saved: HashMap::new(),
        };
        st.load_settings();
        st.load_history();
        st.load_bookmarks();
        st.load_downloads();
        st.read_session_file();
        st.load_weekly_saved();
        st.read_workspaces_file();
        st.load_money_saved();
        st
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    fn load_settings(&mut self) {
        let path = self.path(SETTINGS_FILE);
        match read_json(&path) {
            Loaded::Missing => {}
            Loaded::Json(v @ Value::Object(_)) => {
                self.settings = Settings::from_json_lenient(&v);
                // Rewrite if anything was dropped or defaulted.
                if serde_json::to_value(&self.settings).ok().as_ref() != Some(&v) {
                    self.dirty.settings = true;
                }
            }
            Loaded::Json(_) | Loaded::Corrupt => quarantine(&path),
        }
    }

    fn load_history(&mut self) {
        let path = self.path(HISTORY_FILE);
        let v = match read_json(&path) {
            Loaded::Missing => return,
            Loaded::Json(v @ Value::Array(_)) => v,
            Loaded::Json(_) | Loaded::Corrupt => return quarantine(&path),
        };
        let (items, skipped) = parse_items::<HistoryEntry>(v);
        let loaded = items.len();
        let mut map: HashMap<String, HistoryEntry> = HashMap::with_capacity(items.len());
        for mut e in items {
            if !is_recordable_url(&e.url) {
                continue;
            }
            e.title = clean_title(&e.title);
            match map.get_mut(&e.url) {
                Some(existing) => {
                    existing.visit_count = existing.visit_count.saturating_add(e.visit_count);
                    if e.last_visit > existing.last_visit {
                        existing.last_visit = e.last_visit;
                        if !e.title.is_empty() {
                            existing.title = e.title;
                        }
                    }
                }
                None => {
                    map.insert(e.url.clone(), e);
                }
            }
        }
        let mut history: Vec<HistoryEntry> = map.into_values().collect();
        if history.len() > MAX_HISTORY {
            history.sort_unstable_by_key(|e| std::cmp::Reverse(e.last_visit));
            history.truncate(MAX_HISTORY);
        }
        self.dirty.history = skipped || history.len() != loaded;
        self.history = history;
    }

    fn load_bookmarks(&mut self) {
        let path = self.path(BOOKMARKS_FILE);
        let v = match read_json(&path) {
            Loaded::Missing => return,
            Loaded::Json(v) => v,
            Loaded::Corrupt => return quarantine(&path),
        };
        let Some((mut items, next, skipped)) = parse_id_list::<Bookmark>(v, "bookmarks") else {
            return quarantine(&path);
        };
        let max_id = items.iter().map(|b| b.id).max().unwrap_or(0);
        self.next_bookmark_id = next.max(max_id.saturating_add(1)).max(1);
        // Ids must be unique and non-zero; repair hand-edited files.
        let mut seen = std::collections::HashSet::new();
        let mut repaired = false;
        for b in &mut items {
            if b.id == 0 || !seen.insert(b.id) {
                b.id = self.next_bookmark_id;
                self.next_bookmark_id += 1;
                seen.insert(b.id);
                repaired = true;
            }
        }
        items.sort_by_key(|b| b.id);
        self.bookmarks = items;
        self.dirty.bookmarks = skipped || repaired;
    }

    fn load_downloads(&mut self) {
        let path = self.path(DOWNLOADS_FILE);
        let v = match read_json(&path) {
            Loaded::Missing => return,
            Loaded::Json(v) => v,
            Loaded::Corrupt => return quarantine(&path),
        };
        let Some((mut items, next, skipped)) = parse_id_list::<DownloadEntry>(v, "downloads")
        else {
            return quarantine(&path);
        };
        let max_id = items.iter().map(|d| d.id).max().unwrap_or(0);
        self.next_download_id = next.max(max_id.saturating_add(1)).max(1);
        let mut changed = skipped;
        for d in &mut items {
            if d.state == "in_progress" {
                // The browser exited mid-download; the transfer is gone.
                d.state = "failed".to_string();
                changed = true;
            }
        }
        items.sort_by_key(|d| (d.started, d.id));
        if items.len() > MAX_DOWNLOADS {
            let excess = items.len() - MAX_DOWNLOADS;
            items.drain(..excess);
            changed = true;
        }
        self.downloads = items;
        self.dirty.downloads = changed;
    }

    fn read_session_file(&mut self) {
        let path = self.path(SESSION_FILE);
        match read_json(&path) {
            Loaded::Missing => {}
            Loaded::Json(v) => match serde_json::from_value::<SessionData>(v) {
                Ok(s) => self.session = Some(s),
                Err(_) => quarantine(&path),
            },
            Loaded::Corrupt => quarantine(&path),
        }
    }

    /// Loads the named workspaces from `workspaces.json` (a JSON array). Malformed entries are
    /// skipped and the file is rewritten on the next flush.
    fn read_workspaces_file(&mut self) {
        let path = self.path(WORKSPACES_FILE);
        match read_json(&path) {
            Loaded::Missing => {}
            Loaded::Json(v) => match serde_json::from_value::<Vec<WorkspaceSession>>(v) {
                Ok(ws) => self.workspaces = ws,
                Err(_) => quarantine(&path),
            },
            Loaded::Corrupt => quarantine(&path),
        }
    }

    /// Loads per-site blocked tracker counts from `money_saved.json` (a JSON object of
    /// `{"site": count, ...}`). Non-numeric values are skipped.
    fn load_money_saved(&mut self) {
        let path = self.path(MONEY_SAVED_FILE);
        match read_json(&path) {
            Loaded::Missing => {}
            Loaded::Json(v @ Value::Object(_)) => {
                if let Some(obj) = v.as_object() {
                    for (site, v) in obj {
                        if let Some(count) = v.as_u64() {
                            self.money_saved.insert(site.clone(), count);
                        }
                    }
                }
            }
            Loaded::Json(_) | Loaded::Corrupt => quarantine(&path),
        }
    }

    /// Loads the weekly rollup from `weekly_saved.json`. Accepts a bare array of entries or
    /// `{"weeks": [...]}`; malformed entries are skipped and the file is rewritten on next flush.
    fn load_weekly_saved(&mut self) {
        let path = self.path(WEEKLY_SAVED_FILE);
        let v = match read_json(&path) {
            Loaded::Missing => return,
            Loaded::Json(v) => v,
            Loaded::Corrupt => return quarantine(&path),
        };
        let list = match v {
            Value::Array(items) => items,
            Value::Object(map) => match map.get("weeks") {
                Some(Value::Array(items)) => items.clone(),
                _ => return,
            },
            _ => return,
        };
        let (items, skipped) = parse_items::<WeeklySavedEntry>(Value::Array(list));
        for e in items {
            self.weekly_saved.insert(e.week.clone(), e);
        }
        if skipped {
            self.dirty.weekly = true;
        }
    }

    pub fn data_dir(&self) -> &Path {
        &self.dir
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// key is a camelCase field name of Settings. Validates type/range.
    /// On error the setting is unchanged and the message is suitable for a toast.
    pub fn set_setting(&mut self, key: &str, value: serde_json::Value) -> Result<(), String> {
        if self.settings.apply(key, &value)? {
            self.dirty.settings = true;
        }
        Ok(())
    }

    pub fn reset_settings(&mut self) {
        if self.settings != Settings::default() {
            self.settings = Settings::default();
            self.dirty.settings = true;
        }
    }

    // ----- history -----

    /// Records a visit (deduplicated by exact URL). Internal/non-web URLs are ignored.
    /// An empty `title` keeps the previously known title.
    pub fn record_visit(&mut self, url: &str, title: &str) {
        let url = url.trim();
        if !is_recordable_url(url) {
            return;
        }
        let now = now_millis();
        let title = clean_title(title);
        if let Some(e) = self.history.iter_mut().find(|e| e.url == url) {
            e.visit_count = e.visit_count.saturating_add(1);
            e.last_visit = e.last_visit.max(now);
            if !title.is_empty() {
                e.title = title;
            }
        } else {
            if self.history.len() >= MAX_HISTORY {
                self.evict_oldest_history(self.history.len() + 1 - MAX_HISTORY);
            }
            self.history.push(HistoryEntry {
                url: url.to_string(),
                title,
                last_visit: now,
                visit_count: 1,
            });
        }
        self.dirty.history = true;
    }

    fn evict_oldest_history(&mut self, n: usize) {
        for _ in 0..n {
            let oldest = self
                .history
                .iter()
                .enumerate()
                .min_by_key(|(_, e)| e.last_visit)
                .map(|(i, _)| i);
            match oldest {
                Some(i) => {
                    self.history.swap_remove(i);
                }
                None => break,
            }
        }
    }

    /// Updates the title of an existing history entry (no-op for unknown URLs / empty titles).
    pub fn update_title(&mut self, url: &str, title: &str) {
        let url = url.trim();
        let title = clean_title(title);
        if title.is_empty() {
            return;
        }
        if let Some(e) = self.history.iter_mut().find(|e| e.url == url) {
            if e.title != title {
                e.title = title;
                self.dirty.history = true;
            }
        }
    }

    /// History, most recent first. `query` filters case-insensitively: every whitespace-separated
    /// term must appear in the URL or title. `limit == 0` means no limit.
    pub fn history(&self, query: Option<&str>, limit: usize) -> Vec<HistoryEntry> {
        let lowered = query.map(|q| q.trim().to_lowercase()).unwrap_or_default();
        let terms: Vec<&str> = lowered.split_whitespace().collect();
        let mut hits: Vec<&HistoryEntry> = self
            .history
            .iter()
            .filter(|e| {
                terms
                    .iter()
                    .all(|t| suggest::contains_ci(&e.url, t) || suggest::contains_ci(&e.title, t))
            })
            .collect();
        let cmp = |a: &&HistoryEntry, b: &&HistoryEntry| {
            b.last_visit
                .cmp(&a.last_visit)
                .then_with(|| b.visit_count.cmp(&a.visit_count))
        };
        if limit > 0 && hits.len() > limit {
            hits.select_nth_unstable_by(limit - 1, cmp);
            hits.truncate(limit);
        }
        hits.sort_by(cmp);
        hits.into_iter().cloned().collect()
    }

    pub fn remove_history(&mut self, url: &str) {
        let url = url.trim();
        let before = self.history.len();
        self.history.retain(|e| e.url != url);
        if self.history.len() != before {
            self.dirty.history = true;
        }
    }

    pub fn clear_history(&mut self) {
        if !self.history.is_empty() {
            self.history = Vec::new(); // also frees the capacity
            self.dirty.history = true;
        }
    }

    /// Number of history entries.
    pub fn history_len(&self) -> usize {
        self.history.len()
    }

    // ----- bookmarks -----

    /// All bookmarks, oldest first (ascending id).
    pub fn bookmarks(&self) -> Vec<Bookmark> {
        self.bookmarks.clone()
    }

    /// Adds a bookmark and returns its id (ids are monotonic and never reused). If the same URL
    /// is already bookmarked in the same folder, that bookmark's id is returned (and its title
    /// updated when a non-empty one is given). An empty `title` defaults to the host. Returns 0
    /// (and adds nothing) for an empty URL.
    pub fn add_bookmark(&mut self, url: &str, title: &str, folder: Option<String>) -> u64 {
        let url = url.trim();
        if url.is_empty() {
            return 0;
        }
        let folder = folder
            .map(|f| f.trim().to_string())
            .filter(|f| !f.is_empty());
        let title = clean_title(title);
        if let Some(b) = self
            .bookmarks
            .iter_mut()
            .find(|b| b.url == url && b.folder == folder)
        {
            if !title.is_empty() && b.title != title {
                b.title = title;
                self.dirty.bookmarks = true;
            }
            return b.id;
        }
        let title = if title.is_empty() {
            omnibox::display_host(url)
        } else {
            title
        };
        let id = self.next_bookmark_id;
        self.next_bookmark_id += 1;
        self.bookmarks.push(Bookmark {
            id,
            url: url.to_string(),
            title,
            folder,
            created: now_millis(),
        });
        self.dirty.bookmarks = true;
        id
    }

    pub fn remove_bookmark(&mut self, id: u64) {
        let before = self.bookmarks.len();
        self.bookmarks.retain(|b| b.id != id);
        if self.bookmarks.len() != before {
            self.dirty.bookmarks = true;
        }
    }

    pub fn is_bookmarked(&self, url: &str) -> bool {
        let url = url.trim();
        self.bookmarks.iter().any(|b| b.url == url)
    }

    /// Adds if missing, removes if present. Returns the new "is bookmarked" state.
    /// Removing deletes every bookmark of that URL (in any folder).
    pub fn toggle_bookmark(&mut self, url: &str, title: &str) -> bool {
        let url = url.trim();
        if self.is_bookmarked(url) {
            self.bookmarks.retain(|b| b.url != url);
            self.dirty.bookmarks = true;
            false
        } else {
            self.add_bookmark(url, title, None) != 0
        }
    }

    // ----- downloads -----

    /// Registers a started download and returns its id.
    pub fn add_download(&mut self, url: &str, path: &Path) -> u64 {
        let id = self.next_download_id;
        self.next_download_id += 1;
        self.downloads.push(DownloadEntry {
            id,
            url: url.trim().to_string(),
            path: path.to_string_lossy().into_owned(),
            file_name: file_name_of(path),
            state: "in_progress".to_string(),
            started: now_millis(),
            finished: None,
            size_bytes: None,
        });
        self.trim_downloads();
        self.dirty.downloads = true;
        id
    }

    fn trim_downloads(&mut self) {
        while self.downloads.len() > MAX_DOWNLOADS {
            match self.downloads.iter().position(|d| d.state != "in_progress") {
                Some(i) => {
                    self.downloads.remove(i);
                }
                None => break,
            }
        }
    }

    /// Marks the most recent in-progress download of `url` as completed/failed (falls back to
    /// the most recent download of `url`; creates an entry if there is none). `path` replaces
    /// the stored path when given (the engine may have picked another name). On success the
    /// file size is read from disk.
    pub fn finish_download(&mut self, url: &str, path: Option<PathBuf>, success: bool) {
        let url = url.trim();
        let idx = self
            .downloads
            .iter()
            .rposition(|d| d.url == url && d.state == "in_progress")
            .or_else(|| self.downloads.iter().rposition(|d| d.url == url));
        let id = match idx {
            Some(i) => self.downloads[i].id,
            None => {
                let p = path.clone().unwrap_or_default();
                self.add_download(url, &p)
            }
        };
        self.finish_download_by_id(id, path, success);
    }

    /// Like [`Storage::finish_download`] but addressed by id. Unknown ids are ignored.
    pub fn finish_download_by_id(&mut self, id: u64, path: Option<PathBuf>, success: bool) {
        let Some(d) = self.downloads.iter_mut().find(|d| d.id == id) else {
            return;
        };
        if let Some(p) = path.filter(|p| !p.as_os_str().is_empty()) {
            d.path = p.to_string_lossy().into_owned();
            d.file_name = file_name_of(&p);
        }
        d.state = if success { "completed" } else { "failed" }.to_string();
        d.finished = Some(now_millis());
        d.size_bytes = if success && !d.path.is_empty() {
            fs::metadata(&d.path)
                .ok()
                .filter(|m| m.is_file())
                .map(|m| m.len())
        } else {
            None
        };
        self.dirty.downloads = true;
    }

    /// All downloads, newest first.
    pub fn downloads(&self) -> Vec<DownloadEntry> {
        self.downloads.iter().rev().cloned().collect()
    }

    /// One download by id.
    pub fn download(&self, id: u64) -> Option<DownloadEntry> {
        self.downloads.iter().find(|d| d.id == id).cloned()
    }

    /// Removes one entry from the list (the file on disk is not touched).
    pub fn remove_download(&mut self, id: u64) {
        let before = self.downloads.len();
        self.downloads.retain(|d| d.id != id);
        if self.downloads.len() != before {
            self.dirty.downloads = true;
        }
    }

    /// Clears finished/failed entries; downloads still in progress stay listed.
    /// Files on disk are not touched.
    pub fn clear_downloads(&mut self) {
        let before = self.downloads.len();
        self.downloads.retain(|d| d.state == "in_progress");
        if self.downloads.len() != before {
            self.dirty.downloads = true;
        }
    }

    /// Settings.downloads_dir or the OS Downloads folder (falls back to data_dir/Downloads).
    /// The folder is not created.
    pub fn downloads_dir(&self) -> PathBuf {
        self.settings
            .downloads_dir
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .or_else(dirs::download_dir)
            .unwrap_or_else(|| self.dir.join("Downloads"))
    }

    /// A free path for saving `suggested_name` into [`Storage::downloads_dir`]: the name is
    /// sanitized and, if taken, becomes `name (1).ext`, `name (2).ext`, ...
    /// The folder is not created.
    pub fn unique_download_path(&self, suggested_name: &str) -> PathBuf {
        unique_path_in(&self.downloads_dir(), suggested_name)
    }

    // ----- session -----

    /// Stores the session (written on the next flush).
    pub fn save_session(&mut self, s: &SessionData) {
        if self.session.as_ref() != Some(s) {
            self.session = Some(s.clone());
            self.dirty.session = true;
        }
    }

    /// The last saved session, or `None` if there is none or it has no tabs.
    /// Tabs with an empty URL are dropped and `active_index` is kept in range.
    pub fn load_session(&self) -> Option<SessionData> {
        let mut s = self.session.clone()?;
        s.tabs.retain(|t| !t.url.trim().is_empty());
        if s.tabs.is_empty() {
            return None;
        }
        if let Some(i) = s.active_index {
            if i >= s.tabs.len() {
                s.active_index = Some(s.tabs.len() - 1);
            }
        }
        Some(s)
    }

    /// Forgets the saved session (deletes session.json on the next flush).
    pub fn clear_session(&mut self) {
        if self.session.take().is_some() || self.path(SESSION_FILE).exists() {
            self.dirty.session = true;
        }
    }

    // ----- workspaces (feature #52) -----

    /// Saves (or replaces) a named workspace session, written on the next flush.
    pub fn save_workspace(&mut self, ws: &WorkspaceSession) {
        if let Some(pos) = self.workspaces.iter().position(|w| w.id == ws.id) {
            if self.workspaces[pos] != *ws {
                self.workspaces[pos] = ws.clone();
                self.dirty.workspaces = true;
            }
        } else {
            self.workspaces.push(ws.clone());
            self.dirty.workspaces = true;
        }
    }

    /// Returns the named workspace, or `None` if there is no such workspace.
    pub fn load_workspace(&self, id: &str) -> Option<WorkspaceSession> {
        self.workspaces.iter().find(|w| w.id == id).cloned()
    }

    /// Removes a named workspace. Returns `true` if one was removed.
    pub fn remove_workspace(&mut self, id: &str) -> bool {
        let before = self.workspaces.len();
        self.workspaces.retain(|w| w.id != id);
        if self.workspaces.len() != before {
            self.dirty.workspaces = true;
            true
        } else {
            false
        }
    }

    /// All saved workspaces.
    pub fn workspaces(&self) -> Vec<WorkspaceSession> {
        self.workspaces.clone()
    }

    // ----- money saved -----

    /// Records `count` blocked trackers for `site` (feature #590). Accumulates across calls.
    pub fn add_blocked(&mut self, site: &str, count: u64) {
        let entry = self.money_saved.entry(site.to_string()).or_insert(0);
        *entry = entry.saturating_add(count);
        self.dirty.money = true;
    }

    /// Grand-total money-saved estimate in USD (feature #590).
    pub fn money_saved_total(&self) -> f64 {
        usd_for(self.money_saved.values().sum())
    }

    /// Per-site money-saved breakdown, sorted by blocked count descending (feature #590).
    pub fn money_saved_by_site(&self) -> Vec<MoneySavedEntry> {
        let mut entries: Vec<MoneySavedEntry> = self
            .money_saved
            .iter()
            .map(|(site, count)| MoneySavedEntry {
                site: site.clone(),
                count: *count,
                usd: usd_for(*count),
            })
            .collect();
        entries.sort_by(|a, b| b.count.cmp(&a.count));
        entries
    }

    // ----- weekly saved rollup -----

    /// Adds `seconds_saved`/`bytes_saved` to ISO week `week`, accumulating so repeated
    /// reports of the same week never double-count. Callers compute `week` with [`iso_week`]
    /// from a UTC timestamp (e.g. [`now_millis`]).
    pub fn add_weekly_saved(&mut self, week: &str, seconds_saved: u64, bytes_saved: u64) {
        let entry = self
            .weekly_saved
            .entry(week.to_string())
            .or_insert_with(|| WeeklySavedEntry {
                week: week.to_string(),
                ..Default::default()
            });
        entry.seconds_saved = entry.seconds_saved.saturating_add(seconds_saved);
        entry.bytes_saved = entry.bytes_saved.saturating_add(bytes_saved);
        self.dirty.weekly = true;
    }

    /// All weeks with saved time/data, newest week first. Empty until something is recorded.
    pub fn weekly_saved(&self) -> Vec<WeeklySavedEntry> {
        let mut v: Vec<WeeklySavedEntry> = self.weekly_saved.values().cloned().collect();
        v.sort_by(|a, b| b.week.cmp(&a.week));
        v
    }

    /// Push a closed tab onto the undo stack (feature #989). Expires entries older than TTL first.
    pub fn undo_stack_push(&mut self, entry: UndoEntry) {
        self.undo_stack.push(entry);
    }

    /// Pop the most recent non-expired entry from the undo stack (feature #989).
    pub fn undo_stack_pop(&mut self) -> Option<UndoEntry> {
        self.undo_stack.pop()
    }

    // ----- persistence -----

    /// True if something changed since the last successful flush.
    pub fn is_dirty(&self) -> bool {
        self.dirty.any()
    }

    /// Writes dirty files atomically (tmp + rename). Cheap if nothing changed.
    /// Errors are logged to stderr; the data stays dirty and is retried on the next flush.
    pub fn flush(&mut self) {
        if let Err(e) = self.try_flush() {
            eprintln!(
                "aster-storage: failed to save profile in {}: {e}",
                self.dir.display()
            );
        }
    }

    /// Like [`Storage::flush`] but reports the first error. Every dirty file is attempted.
    pub fn try_flush(&mut self) -> io::Result<()> {
        if !self.dirty.any() {
            return Ok(());
        }
        fs::create_dir_all(&self.dir)?;
        let mut first_err: Option<io::Error> = None;
        let mut record = |r: io::Result<()>| -> bool {
            match r {
                Ok(()) => true,
                Err(e) => {
                    first_err.get_or_insert(e);
                    false
                }
            }
        };
        if self.dirty.settings {
            let bytes = serde_json::to_vec_pretty(&self.settings).map_err(io::Error::other);
            let ok = record(bytes.and_then(|b| write_atomic(&self.dir.join(SETTINGS_FILE), &b)));
            self.dirty.settings = !ok;
        }
        if self.dirty.history {
            let bytes = serde_json::to_vec(&self.history).map_err(io::Error::other);
            let ok = record(bytes.and_then(|b| write_atomic(&self.dir.join(HISTORY_FILE), &b)));
            self.dirty.history = !ok;
        }
        if self.dirty.bookmarks {
            let file = BookmarksFile {
                next_id: self.next_bookmark_id,
                bookmarks: &self.bookmarks,
            };
            let bytes = serde_json::to_vec_pretty(&file).map_err(io::Error::other);
            let ok = record(bytes.and_then(|b| write_atomic(&self.dir.join(BOOKMARKS_FILE), &b)));
            self.dirty.bookmarks = !ok;
        }
        if self.dirty.downloads {
            let file = DownloadsFile {
                next_id: self.next_download_id,
                downloads: &self.downloads,
            };
            let bytes = serde_json::to_vec_pretty(&file).map_err(io::Error::other);
            let ok = record(bytes.and_then(|b| write_atomic(&self.dir.join(DOWNLOADS_FILE), &b)));
            self.dirty.downloads = !ok;
        }
        if self.dirty.session {
            let path = self.dir.join(SESSION_FILE);
            let r = match &self.session {
                Some(s) => serde_json::to_vec(s)
                    .map_err(io::Error::other)
                    .and_then(|b| write_atomic(&path, &b)),
                None => match fs::remove_file(&path) {
                    Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
                    _ => Ok(()),
                },
            };
            let ok = record(r);
            self.dirty.session = !ok;
        }
        if self.dirty.weekly {
            let mut weeks: Vec<WeeklySavedEntry> = self.weekly_saved.values().cloned().collect();
            weeks.sort_by(|a, b| b.week.cmp(&a.week));
            let file = WeeklySavedFile { weeks: &weeks };
            let bytes = serde_json::to_vec(&file).map_err(io::Error::other);
            let ok = record(bytes.and_then(|b| write_atomic(&self.dir.join(WEEKLY_SAVED_FILE), &b)));
            self.dirty.weekly = !ok;
        }
        if self.dirty.workspaces {
            let path = self.dir.join(WORKSPACES_FILE);
            let r = if self.workspaces.is_empty() {
                match fs::remove_file(&path) {
                    Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
                    _ => Ok(()),
                }
            } else {
                serde_json::to_vec(&self.workspaces)
                    .map_err(io::Error::other)
                    .and_then(|b| write_atomic(&path, &b))
            };
            let ok = record(r);
            self.dirty.workspaces = !ok;
        }
        if self.dirty.money {
            let path = self.dir.join(MONEY_SAVED_FILE);
            let r = if self.money_saved.is_empty() {
                match fs::remove_file(&path) {
                    Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
                    _ => Ok(()),
                }
            } else {
                serde_json::to_vec(&self.money_saved)
                    .map_err(io::Error::other)
                    .and_then(|b| write_atomic(&path, &b))
            };
            let ok = record(r);
            self.dirty.money = !ok;
        }
        match first_err {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    // ----- suggestions -----

    /// Ranked suggestions from bookmarks + history for the omnibox / command palette.
    ///
    /// Every query term must match the host, title or path (prefix matches on the host and on
    /// title words score highest, with a fuzzy subsequence fallback); ranking adds frecency
    /// (visit count, recency) and a bookmark boost. Deduplicated by URL (scheme, `www.`,
    /// trailing slash and fragment ignored). `kind` is "bookmark" or "history". An empty query
    /// returns the most frecent entries. `limit == 0` means [`suggest::DEFAULT_SUGGEST_LIMIT`].
    pub fn suggest(&self, query: &str, limit: usize) -> Vec<Suggestion> {
        suggest::rank(query, limit, &self.bookmarks, &self.history, now_millis())
    }
}

// ---------------------------------------------------------------------------------------------
// Rewind index — full-text search over today's browsing history + page content (feature #952)
// ---------------------------------------------------------------------------------------------

/// A single indexed page: URL, title, a content snippet, and when it was visited.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RewindEntry {
    pub url: String,
    pub title: String,
    /// Extracted page text. Empty when body text isn't available yet; wired for a future
    /// content-capture pass so full-text search can match page body, not just URL/title.
    pub content_snippet: String,
    /// unix millis of the visit
    pub timestamp: u64,
}

/// Full-text index over today's browsing history + page content.
///
/// Entries are added with [`Storage::index_entry`] on each page navigation and searched with
/// [`Storage::search_today`]. Kept in memory and rebuilt each session (not persisted to disk),
/// so a fresh start shows nothing until pages are visited again.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RewindIndex {
    entries: Vec<RewindEntry>,
}

impl RewindIndex {
    /// Records a visited page. Deduplicates by URL: a repeat visit replaces the older entry and
    /// bumps the timestamp. Internal/non-web URLs are ignored.
    pub fn index_entry(&mut self, url: &str, title: &str, content_snippet: &str, timestamp: u64) {
        if !is_recordable_url(url) {
            return;
        }
        let title = clean_title(title);
        if let Some(e) = self.entries.iter_mut().find(|e| e.url == url) {
            e.title = title;
            e.content_snippet = content_snippet.to_string();
            e.timestamp = timestamp;
        } else {
            self.entries.push(RewindEntry {
                url: url.to_string(),
                title,
                content_snippet: content_snippet.to_string(),
                timestamp,
            });
        }
    }

    /// Entries from today (UTC calendar day, computed from the system clock) whose URL, title
    /// or content snippet contains every whitespace-separated query term (case-insensitive),
    /// most recent first. An empty query returns all of today's entries.
    /// Never crashes: returns an empty vector when nothing is indexed for today.
    pub fn search_today(&self, query: &str) -> Vec<RewindEntry> {
        let today_start = today_start_millis();
        let lowered = query.trim().to_lowercase();
        let terms: Vec<&str> = lowered.split_whitespace().collect();
        let mut hits: Vec<&RewindEntry> = self
            .entries
            .iter()
            .filter(|e| e.timestamp >= today_start)
            .filter(|e| {
                terms.iter().all(|t| {
                    suggest::contains_ci(&e.url, t)
                        || suggest::contains_ci(&e.title, t)
                        || suggest::contains_ci(&e.content_snippet, t)
                })
            })
            .collect();
        hits.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
        hits.into_iter().cloned().collect()
    }
}

/// Start of today (UTC calendar day) as unix milliseconds.
fn today_start_millis() -> u64 {
    let now = now_millis();
    now - (now % MILLIS_PER_DAY)
}

/// Estimated USD for `count` blocked trackers (feature #590).
fn usd_for(count: u64) -> f64 {
    count as f64 * USD_PER_TRACKER
}

impl Storage {
    /// Records a visited page in the rewind index (see [`RewindIndex::index_entry`]).
    pub fn index_entry(&mut self, url: &str, title: &str, content_snippet: &str, timestamp: u64) {
        self.rewind_index.index_entry(url, title, content_snippet, timestamp);
    }

    /// Searches today's indexed history + content (see [`RewindIndex::search_today`]).
    pub fn search_today(&self, query: &str) -> Vec<RewindEntry> {
        self.rewind_index.search_today(query)
    }
}

impl Drop for Storage {
    /// Best-effort save of anything still dirty.
    fn drop(&mut self) {
        if self.dirty.any() {
            self.flush();
        }
    }
}

fn file_name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "download".to_string())
}

fn unique_path_in(dir: &Path, suggested_name: &str) -> PathBuf {
    let name = sanitize_file_name(suggested_name);
    let candidate = dir.join(&name);
    if !candidate.exists() {
        return candidate;
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name.as_str(), ""),
    };
    for n in 1..10_000 {
        let p = dir.join(format!("{stem} ({n}){ext}"));
        if !p.exists() {
            return p;
        }
    }
    dir.join(format!("{stem} ({}){ext}", now_millis()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tempfile::TempDir;

    fn open_tmp() -> (TempDir, Storage) {
        let dir = TempDir::new().unwrap();
        let st = Storage::open(dir.path().to_path_buf());
        (dir, st)
    }

    fn reopen(dir: &TempDir) -> Storage {
        Storage::open(dir.path().to_path_buf())
    }

    #[test]
    fn open_creates_dir_and_defaults() {
        let dir = TempDir::new().unwrap();
        let profile = dir.path().join("a").join("b");
        let st = Storage::open(profile.clone());
        assert!(profile.is_dir());
        assert_eq!(st.data_dir(), profile.as_path());
        assert_eq!(st.settings(), &Settings::default());
        assert!(st.history(None, 0).is_empty());
        assert!(st.bookmarks().is_empty());
        assert!(st.downloads().is_empty());
        assert!(st.load_session().is_none());
        assert!(!st.is_dirty());
    }

    #[test]
    fn open_with_unusable_dir_does_not_panic() {
        let dir = TempDir::new().unwrap();
        let file = dir.path().join("not-a-dir");
        fs::write(&file, b"x").unwrap();
        let mut st = Storage::open(file.clone());
        st.record_visit("https://example.com/", "Example");
        assert!(st.try_flush().is_err());
        assert!(st.is_dirty(), "stays dirty after a failed flush");
        st.flush(); // logs, does not panic
        assert_eq!(st.history(None, 0).len(), 1);
        // Avoid the Drop flush noise.
        st.dirty = Dirty::default();
    }

    #[test]
    fn settings_roundtrip_and_camel_case_on_disk() {
        let (dir, mut st) = open_tmp();
        st.set_setting("theme", json!("dark")).unwrap();
        st.set_setting("accent", json!("#ff00AA")).unwrap();
        st.set_setting("searchEngine", json!("duckduckgo")).unwrap();
        st.set_setting("sleepTabsAfterMins", json!(0)).unwrap();
        st.set_setting("defaultZoom", json!(1.25)).unwrap();
        st.set_setting("sidebarSide", json!("right")).unwrap();
        st.set_setting("trackerBlocking", json!(false)).unwrap();
        st.set_setting("downloadsDir", json!(dir.path().to_string_lossy()))
            .unwrap();
        st.set_setting("newtabWallpaper", json!("sunset")).unwrap();
        st.flush();
        assert!(!st.is_dirty());
        let raw: Value =
            serde_json::from_slice(&fs::read(dir.path().join("settings.json")).unwrap()).unwrap();
        assert_eq!(raw["theme"], "dark");
        assert_eq!(raw["sleepTabsAfterMins"], 0);
        assert_eq!(raw["searchEngine"], "duckduckgo");
        drop(st);
        let st = reopen(&dir);
        let s = st.settings();
        assert_eq!(s.theme, "dark");
        assert_eq!(s.accent, "#ff00AA");
        assert_eq!(s.search_engine, "duckduckgo");
        assert_eq!(s.sleep_tabs_after_mins, 0);
        assert_eq!(s.default_zoom, 1.25);
        assert_eq!(s.sidebar_side, "right");
        assert!(!s.tracker_blocking);
        assert_eq!(st.downloads_dir(), dir.path());
        assert!(!st.is_dirty());
    }

    #[test]
    fn set_setting_validation() {
        let (_dir, mut st) = open_tmp();
        let bad: &[(&str, Value)] = &[
            ("theme", json!("purple")),
            ("theme", json!(1)),
            ("accent", json!("red")),
            ("accent", json!("#12345")),
            ("accent", json!("#gggggg")),
            ("searchEngine", json!("yahoo")),
            ("sleepTabsAfterMins", json!(1441)),
            ("sleepTabsAfterMins", json!(-1)),
            ("sleepTabsAfterMins", json!(2.5)),
            ("sleepTabsAfterMins", json!("20")),
            ("defaultZoom", json!(0.1)),
            ("defaultZoom", json!(5.01)),
            ("defaultZoom", json!("1")),
            ("sidebarSide", json!("top")),
            ("compact", json!("true")),
            ("httpsOnly", json!(1)),
            ("downloadsDir", json!("relative/path")),
            ("downloadsDir", json!(42)),
            ("newtabWallpaper", json!("")),
            ("noSuchKey", json!(true)),
            ("theme_", json!("dark")),
        ];
        for (k, v) in bad {
            let err = st.set_setting(k, v.clone()).unwrap_err();
            assert!(!err.is_empty());
        }
        assert_eq!(
            st.settings(),
            &Settings::default(),
            "failed sets change nothing"
        );
        assert!(!st.is_dirty());
        assert!(st
            .set_setting("noSuchKey", json!(1))
            .unwrap_err()
            .contains("unknown setting"));
        assert!(st
            .set_setting("theme", json!("x"))
            .unwrap_err()
            .contains("system, light, dark"));

        // Accepted edge values.
        st.set_setting("sleepTabsAfterMins", json!(1440)).unwrap();
        st.set_setting("sleepTabsAfterMins", json!(30.0)).unwrap();
        assert_eq!(st.settings().sleep_tabs_after_mins, 30);
        st.set_setting("defaultZoom", json!(0.25)).unwrap();
        st.set_setting("defaultZoom", json!(5)).unwrap();
        assert_eq!(st.settings().default_zoom, 5.0);
        for c in ["#abc", "#abcd", "#AABBCC", "#aabbccdd"] {
            st.set_setting("accent", json!(c)).unwrap();
        }
        st.set_setting("downloadsDir", Value::Null).unwrap();
        assert_eq!(st.settings().downloads_dir, None);
        st.set_setting("downloadsDir", json!("")).unwrap();
        assert_eq!(st.settings().downloads_dir, None);
        for (id, _) in omnibox::SEARCH_ENGINES {
            st.set_setting("searchEngine", json!(id)).unwrap();
        }
        for k in Settings::KEYS {
            // Every key is known (the error, if any, is about the value).
            let e = st.set_setting(k, json!({})).unwrap_err();
            assert!(!e.contains("unknown setting"), "{k}");
        }
    }

    #[test]
    fn set_same_value_is_not_dirty_and_reset_works() {
        let (_dir, mut st) = open_tmp();
        st.set_setting("theme", json!("system")).unwrap();
        assert!(!st.is_dirty());
        st.set_setting("compact", json!(true)).unwrap();
        assert!(st.is_dirty());
        st.flush();
        st.reset_settings();
        assert_eq!(st.settings(), &Settings::default());
        assert!(st.is_dirty());
    }

    #[test]
    fn max_awake_tabs_validates_and_clamps() {
        // Feature #1: 0 means no limit; valid values stick; out-of-range and wrong type are rejected.
        let mut s = Settings::default();
        assert_eq!(s.max_awake_tabs, 0);
        assert!(s.apply("maxAwakeTabs", &json!(20)).unwrap());
        assert_eq!(s.max_awake_tabs, 20);
        assert!(s.apply("maxAwakeTabs", &json!(0)).unwrap());
        assert_eq!(s.max_awake_tabs, 0);
        assert!(s.apply("maxAwakeTabs", &json!(513)).is_err());
        assert!(s.apply("maxAwakeTabs", &json!(-1)).is_err());
        assert!(s.apply("maxAwakeTabs", &json!("lots")).is_err());
        // a rejected value leaves the setting untouched
        assert_eq!(s.max_awake_tabs, 0);
        assert!(Settings::KEYS.contains(&"maxAwakeTabs"));
    }

    #[test]
    fn lenient_settings_file() {
        let dir = TempDir::new().unwrap();
        fs::write(
            dir.path().join("settings.json"),
            br#"{"theme":"dark","accent":5,"sleepTabsAfterMins":99999,"compact":true,"futureKey":1}"#,
        )
        .unwrap();
        let st = reopen(&dir);
        assert_eq!(st.settings().theme, "dark");
        assert!(st.settings().compact);
        assert_eq!(st.settings().accent, Settings::default().accent);
        assert_eq!(st.settings().sleep_tabs_after_mins, 20);
        assert!(st.is_dirty(), "repaired file gets rewritten");
        assert!(!dir.path().join("settings.json.bak").exists());
    }

    #[test]
    fn rewind_index_dedupe_by_url_and_matches_today() {
        let mut idx = RewindIndex::default();
        let now = now_millis();
        let today_start = now - (now % MILLIS_PER_DAY);
        let t1 = today_start + 1_000;
        let t2 = today_start + 2_000;
        let t3 = today_start + 3_000;
        let yesterday = today_start.saturating_sub(1);

        idx.index_entry("https://a.com/", "Alpha", "rust", t1);
        idx.index_entry("https://b.com/", "Beta Page", "go", t2);
        // yesterday's visit must not appear in today's results
        idx.index_entry("https://old.com/", "Old Rust", "rust", yesterday);
        // non-recordable URL is skipped
        idx.index_entry("aster://settings", "Settings", "rust", t1);
        // repeat visit dedupes by URL and updates timestamp/title
        idx.index_entry("https://a.com/", "Alpha Updated", "rustacean", t3);

        let rust = idx.search_today("rust");
        assert_eq!(rust.len(), 1);
        assert_eq!(rust[0].url, "https://a.com/");
        assert_eq!(rust[0].title, "Alpha Updated");

        // case-insensitive
        assert_eq!(idx.search_today("RUST").len(), 1);

        // every term must match within the same entry
        assert!(idx.search_today("rust beta").is_empty());

        // multi-term match on one entry
        let bp = idx.search_today("beta page");
        assert_eq!(bp.len(), 1);
        assert_eq!(bp[0].url, "https://b.com/");

        // empty query returns today's entries only, most recent first
        let all = idx.search_today("");
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].url, "https://a.com/");
        assert_eq!(all[1].url, "https://b.com/");
    }

    #[test]
    fn rewind_search_empty_index_returns_empty() {
        let idx = RewindIndex::default();
        assert!(idx.search_today("anything").is_empty());
        assert!(idx.search_today("").is_empty());
    }

    #[test]
    fn storage_rewind_index_roundtrip() {
        let (_dir, mut st) = open_tmp();
        let now = now_millis();
        let today_start = now - (now % MILLIS_PER_DAY);
        st.index_entry("https://example.com/", "Example", "hello world", today_start + 1000);
        let r = st.search_today("example");
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].url, "https://example.com/");
        assert!(st.search_today("zzznonexistent").is_empty());
    }

    #[test]
    fn corrupt_files_fall_back_and_keep_bak() {
        let dir = TempDir::new().unwrap();
        for name in ALL_FILES {
            fs::write(dir.path().join(name), b"{ this is not json").unwrap();
        }
        let mut st = reopen(&dir);
        assert_eq!(st.settings(), &Settings::default());
        assert!(st.history(None, 0).is_empty());
        assert!(st.bookmarks().is_empty());
        assert!(st.downloads().is_empty());
        assert!(st.load_session().is_none());
        for name in ALL_FILES {
            let bak = dir.path().join(format!("{name}.bak"));
            assert_eq!(fs::read(&bak).unwrap(), b"{ this is not json", "{name}");
            assert!(!dir.path().join(name).exists());
        }
        st.record_visit("https://a.com/", "A");
        st.flush();
        drop(st);
        assert_eq!(reopen(&dir).history(None, 0).len(), 1);
    }

    #[test]
    fn wrong_shape_files_are_quarantined() {
        let dir = TempDir::new().unwrap();
        for name in ALL_FILES {
            fs::write(dir.path().join(name), b"{ this is not json").unwrap();
        }
        let _st = reopen(&dir);
        for name in ALL_FILES {
            assert!(dir.path().join(format!("{name}.bak")).exists(), "{name}");
        }
    }

    #[test]
    fn bad_entries_are_skipped() {
        let dir = TempDir::new().unwrap();
        fs::write(
            dir.path().join("history.json"),
            br#"[{"url":"https://a.com/","title":"A","lastVisit":5,"visitCount":2},{"bogus":true},
                {"url":"aster://settings","title":"S","lastVisit":6,"visitCount":1},
                {"url":"https://a.com/","title":"A2","lastVisit":9,"visitCount":3}]"#,
        )
        .unwrap();
        let st = reopen(&dir);
        let h = st.history(None, 0);
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].visit_count, 5, "duplicates merged");
        assert_eq!(h[0].last_visit, 9);
        assert_eq!(h[0].title, "A2");
        assert!(st.is_dirty());
    }

    #[test]
    fn flush_is_atomic_and_cheap() {
        let (dir, mut st) = open_tmp();
        st.flush();
        assert!(
            !dir.path().join("history.json").exists(),
            "nothing dirty, nothing written"
        );
        st.record_visit("https://example.com/", "Example");
        st.flush();
        let path = dir.path().join("history.json");
        assert!(path.exists());
        assert!(!dir.path().join("history.json.tmp").exists());
        let mtime = fs::metadata(&path).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        st.flush();
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), mtime);
        // A stale tmp from a crash is cleaned up on open and never read.
        fs::write(dir.path().join("history.json.tmp"), b"garbage").unwrap();
        drop(st);
        let st = reopen(&dir);
        assert!(!dir.path().join("history.json.tmp").exists());
        assert_eq!(st.history(None, 0).len(), 1);
    }

    #[test]
    fn drop_flushes() {
        let dir = TempDir::new().unwrap();
        {
            let mut st = reopen(&dir);
            st.add_bookmark("https://rust-lang.org/", "Rust", None);
        }
        assert_eq!(reopen(&dir).bookmarks().len(), 1);
    }

    #[test]
    fn history_records_dedupes_and_filters() {
        let (dir, mut st) = open_tmp();
        st.record_visit("https://example.com/", "Example");
        st.record_visit("https://example.com/", "");
        st.record_visit("https://rust-lang.org/learn", "Learn Rust");
        for u in [
            "aster://settings",
            "about:blank",
            "data:text/html,hi",
            "blob:https://example.com/uuid",
            "javascript:void(0)",
            "",
            "https://",
            "chrome-extension://abc/page.html",
        ] {
            st.record_visit(u, "x");
        }
        let h = st.history(None, 0);
        assert_eq!(h.len(), 2);
        let ex = h.iter().find(|e| e.url == "https://example.com/").unwrap();
        assert_eq!(ex.visit_count, 2);
        assert_eq!(ex.title, "Example", "empty title keeps old one");
        assert!(ex.last_visit > 1_600_000_000_000);

        assert_eq!(st.history(Some("RUST"), 0).len(), 1);
        assert_eq!(st.history(Some("learn rust"), 0).len(), 1);
        assert_eq!(st.history(Some("learn python"), 0).len(), 0);
        assert_eq!(st.history(Some("  "), 0).len(), 2);
        assert_eq!(st.history(None, 1).len(), 1);

        st.update_title(
            "https://rust-lang.org/learn",
            "Learn Rust - Rust Programming Language",
        );
        st.update_title("https://unknown.example/", "Nope");
        st.update_title("https://rust-lang.org/learn", "   ");
        assert_eq!(
            st.history(Some("rust-lang"), 0)[0].title,
            "Learn Rust - Rust Programming Language"
        );

        st.remove_history("https://example.com/");
        assert_eq!(st.history(None, 0).len(), 1);
        st.flush();
        drop(st);
        let mut st = reopen(&dir);
        assert_eq!(st.history(None, 0).len(), 1);
        st.clear_history();
        assert!(st.history(None, 0).is_empty());
        st.flush();
        drop(st);
        assert!(reopen(&dir).history(None, 0).is_empty());
    }

    #[test]
    fn history_order_is_most_recent_first() {
        let (_dir, mut st) = open_tmp();
        st.history = (0..10)
            .map(|i| HistoryEntry {
                url: format!("https://s{i}.com/"),
                title: String::new(),
                last_visit: 1000 + i,
                visit_count: 1,
            })
            .collect();
        let h = st.history(None, 3);
        let urls: Vec<&str> = h.iter().map(|e| e.url.as_str()).collect();
        assert_eq!(
            urls,
            ["https://s9.com/", "https://s8.com/", "https://s7.com/"]
        );
        st.record_visit("https://s0.com/", "");
        assert_eq!(st.history(None, 1)[0].url, "https://s0.com/");
    }

    #[test]
    fn history_is_capped_dropping_oldest() {
        let (dir, mut st) = open_tmp();
        st.history = (0..MAX_HISTORY as u64)
            .map(|i| HistoryEntry {
                url: format!("https://site{i}.example/"),
                title: format!("Site {i}"),
                last_visit: 1_000 + i,
                visit_count: 1,
            })
            .collect();
        st.record_visit("https://new.example/", "New");
        assert_eq!(st.history_len(), MAX_HISTORY);
        assert!(
            st.history(Some("site0.example"), 0).is_empty(),
            "oldest dropped"
        );
        assert_eq!(st.history(Some("site1.example/"), 0).len(), 1);
        assert_eq!(st.history(Some("new.example"), 0).len(), 1);

        // Oversized files are trimmed on load, keeping the newest.
        let mut big = st.history.clone();
        big.extend((0..10u64).map(|i| HistoryEntry {
            url: format!("https://extra{i}.example/"),
            title: String::new(),
            last_visit: 10,
            visit_count: 1,
        }));
        fs::write(
            dir.path().join("history.json"),
            serde_json::to_vec(&big).unwrap(),
        )
        .unwrap();
        st.dirty = Dirty::default();
        drop(st);
        let st = reopen(&dir);
        assert_eq!(st.history_len(), MAX_HISTORY);
        assert!(st.history(Some("extra"), 0).is_empty());
    }

    #[test]
    fn long_titles_are_truncated() {
        let (_dir, mut st) = open_tmp();
        st.record_visit("https://a.com/", &"é".repeat(2000));
        assert_eq!(
            st.history(None, 0)[0].title.chars().count(),
            MAX_TITLE_CHARS
        );
    }

    #[test]
    fn bookmarks_crud_and_monotonic_ids() {
        let (dir, mut st) = open_tmp();
        let a = st.add_bookmark("https://a.com/", "A", None);
        let b = st.add_bookmark("https://b.com/", "", Some("Work".into()));
        assert!(a >= 1 && b > a);
        assert_eq!(
            st.add_bookmark("https://a.com/", "A renamed", None),
            a,
            "same url+folder dedupes"
        );
        assert_eq!(st.bookmarks().len(), 2);
        assert_eq!(st.bookmarks()[0].title, "A renamed");
        assert_eq!(st.bookmarks()[1].title, "b.com", "empty title -> host");
        assert_eq!(st.bookmarks()[1].folder.as_deref(), Some("Work"));
        assert_eq!(st.add_bookmark("   ", "x", None), 0);
        assert_eq!(
            st.add_bookmark("https://c.com/", "C", Some("  ".into())),
            b + 1
        );
        assert_eq!(st.bookmarks()[2].folder, None);

        assert!(st.is_bookmarked("https://a.com/"));
        assert!(!st.is_bookmarked("https://zzz.com/"));
        st.remove_bookmark(b + 1);
        st.remove_bookmark(9999);
        assert_eq!(st.bookmarks().len(), 2);

        assert!(!st.toggle_bookmark("https://a.com/", "A"));
        assert!(!st.is_bookmarked("https://a.com/"));
        assert!(st.toggle_bookmark("https://a.com/", "A"));
        assert!(st.is_bookmarked("https://a.com/"));
        let last_id = st.bookmarks().iter().map(|b| b.id).max().unwrap();
        st.flush();
        drop(st);

        // Ids keep increasing after reload even when the newest bookmark was removed.
        let mut st = reopen(&dir);
        assert_eq!(st.bookmarks().len(), 2);
        st.remove_bookmark(last_id);
        st.flush();
        drop(st);
        let mut st = reopen(&dir);
        let next = st.add_bookmark("https://d.com/", "D", None);
        assert!(next > last_id, "{next} > {last_id}");
    }

    #[test]
    fn bookmarks_legacy_array_and_duplicate_ids() {
        let dir = TempDir::new().unwrap();
        fs::write(
            dir.path().join("bookmarks.json"),
            br#"[{"id":3,"url":"https://a.com/","title":"A","folder":null,"created":1},
                {"id":3,"url":"https://b.com/","title":"B","folder":null,"created":2}]"#,
        )
        .unwrap();
        let mut st = reopen(&dir);
        let ids: Vec<u64> = st.bookmarks().iter().map(|b| b.id).collect();
        assert_eq!(ids.len(), 2);
        assert_ne!(ids[0], ids[1]);
        assert!(st.add_bookmark("https://c.com/", "C", None) > *ids.iter().max().unwrap());
    }

    #[test]
    fn downloads_lifecycle() {
        let (dir, mut st) = open_tmp();
        let file = dir.path().join("file.zip");
        fs::write(&file, vec![0u8; 1234]).unwrap();
        let id1 = st.add_download("https://x.com/file.zip", &file);
        let id2 = st.add_download("https://x.com/other.bin", &dir.path().join("other.bin"));
        assert!(id2 > id1);
        let d = st.download(id1).unwrap();
        assert_eq!(d.state, "in_progress");
        assert_eq!(d.file_name, "file.zip");
        assert!(d.finished.is_none());

        st.finish_download("https://x.com/file.zip", None, true);
        let d = st.download(id1).unwrap();
        assert_eq!(d.state, "completed");
        assert_eq!(d.size_bytes, Some(1234));
        assert!(d.finished.is_some());

        let renamed = dir.path().join("other (1).bin");
        st.finish_download("https://x.com/other.bin", Some(renamed.clone()), false);
        let d = st.download(id2).unwrap();
        assert_eq!(d.state, "failed");
        assert_eq!(d.file_name, "other (1).bin");
        assert_eq!(d.path, renamed.to_string_lossy());
        assert_eq!(d.size_bytes, None);

        // Newest first.
        let list = st.downloads();
        assert_eq!(list[0].id, id2);
        assert_eq!(list[1].id, id1);

        // Finishing an unknown download creates an entry.
        st.finish_download("https://y.com/z.txt", Some(dir.path().join("z.txt")), false);
        assert_eq!(st.downloads().len(), 3);
        assert_eq!(st.downloads()[0].file_name, "z.txt");

        let id4 = st.add_download("https://x.com/big.iso", &dir.path().join("big.iso"));
        st.clear_downloads();
        let left = st.downloads();
        assert_eq!(left.len(), 1, "in-progress downloads survive clear");
        assert_eq!(left[0].id, id4);
        st.flush();
        drop(st);

        // In-progress at exit -> failed after restart; ids stay monotonic.
        let mut st = reopen(&dir);
        assert_eq!(st.download(id4).unwrap().state, "failed");
        let id5 = st.add_download("https://x.com/again", &dir.path().join("again"));
        assert!(id5 > id4);
        st.remove_download(id5);
        assert!(st.download(id5).is_none());
        st.finish_download_by_id(424242, None, true); // ignored
    }

    #[test]
    fn downloads_are_capped() {
        let (dir, mut st) = open_tmp();
        for i in 0..(MAX_DOWNLOADS + 5) {
            let id = st.add_download(
                &format!("https://x.com/{i}"),
                &dir.path().join(format!("{i}")),
            );
            st.finish_download_by_id(id, None, false);
        }
        assert_eq!(st.downloads().len(), MAX_DOWNLOADS);
        assert_eq!(st.downloads().last().unwrap().url, "https://x.com/5");
    }

    #[test]
    fn downloads_dir_fallbacks() {
        let (dir, mut st) = open_tmp();
        let expected = dirs::download_dir().unwrap_or_else(|| dir.path().join("Downloads"));
        assert_eq!(st.downloads_dir(), expected);
        let custom = dir.path().join("dl");
        st.set_setting("downloadsDir", json!(custom.to_string_lossy()))
            .unwrap();
        assert_eq!(st.downloads_dir(), custom);
    }

    #[test]
    fn unique_download_paths() {
        let (dir, mut st) = open_tmp();
        let dl = dir.path().join("dl");
        fs::create_dir_all(&dl).unwrap();
        st.set_setting("downloadsDir", json!(dl.to_string_lossy()))
            .unwrap();
        assert_eq!(st.unique_download_path("report.pdf"), dl.join("report.pdf"));
        fs::write(dl.join("report.pdf"), b"").unwrap();
        assert_eq!(
            st.unique_download_path("report.pdf"),
            dl.join("report (1).pdf")
        );
        fs::write(dl.join("report (1).pdf"), b"").unwrap();
        assert_eq!(
            st.unique_download_path("report.pdf"),
            dl.join("report (2).pdf")
        );
        assert_eq!(
            st.unique_download_path("../../etc/passwd"),
            dl.join("passwd")
        );
        assert_eq!(st.unique_download_path("a:b*c?.txt"), dl.join("a_b_c_.txt"));
        assert_eq!(st.unique_download_path(""), dl.join("download"));
        assert_eq!(st.unique_download_path("..."), dl.join("download"));
        assert_eq!(st.unique_download_path("CON.txt"), dl.join("_CON.txt"));
        let long = format!("{}.tar.gz", "x".repeat(500));
        let p = st.unique_download_path(&long);
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.len() <= 200 && name.ends_with(".gz"), "{name}");
    }

    #[test]
    fn session_roundtrip() {
        let (dir, mut st) = open_tmp();
        let s = SessionData {
            tabs: vec![
                SessionTab {
                    url: "https://a.com/".into(),
                    title: "A".into(),
                    pinned: true,
                    group: Some(1),
                },
                SessionTab {
                    url: "aster://settings".into(),
                    title: "Settings".into(),
                    pinned: false,
                    group: None,
                },
            ],
            groups: vec![SessionGroup {
                id: 1,
                name: "Work".into(),
                color: "#f00".into(),
                collapsed: false,
            }],
            active_index: Some(1),
        };
        st.save_session(&s);
        assert!(st.is_dirty());
        st.flush();
        st.save_session(&s);
        assert!(!st.is_dirty(), "unchanged session is not rewritten");
        drop(st);
        let mut st = reopen(&dir);
        assert_eq!(st.load_session(), Some(s.clone()));
        // camelCase on disk
        let raw = fs::read_to_string(dir.path().join("session.json")).unwrap();
        assert!(raw.contains("activeIndex"));

        // Sanitizing: empty tabs dropped, active index clamped, empty -> None.
        let mut s2 = s.clone();
        s2.tabs.push(SessionTab::default());
        s2.active_index = Some(10);
        st.save_session(&s2);
        assert_eq!(st.load_session().unwrap().tabs.len(), 2);
        assert_eq!(st.load_session().unwrap().active_index, Some(1));
        st.save_session(&SessionData::default());
        assert_eq!(st.load_session(), None);

        st.save_session(&s);
        st.flush();
        st.clear_session();
        assert_eq!(st.load_session(), None);
        st.flush();
        assert!(!dir.path().join("session.json").exists());
    }

    #[test]
    fn workspace_roundtrip() {
        let (dir, mut st) = open_tmp();
        let a = WorkspaceSession {
            id: "ws-1".into(),
            name: "Work".into(),
            tabs: vec![SessionTab {
                url: "https://a.com/".into(),
                title: "A".into(),
                pinned: false,
                group: None,
            }],
            groups: Vec::new(),
            active_index: Some(0),
        };
        let b = WorkspaceSession {
            id: "ws-2".into(),
            name: "Personal".into(),
            tabs: vec![
                SessionTab {
                    url: "https://x.com/".into(),
                    title: "X".into(),
                    pinned: true,
                    group: None,
                },
                SessionTab {
                    url: "https://y.com/".into(),
                    title: "Y".into(),
                    pinned: false,
                    group: None,
                },
            ],
            groups: Vec::new(),
            active_index: Some(1),
        };

        st.save_workspace(&a);
        st.save_workspace(&b);
        assert!(st.is_dirty());
        st.flush();
        assert!(!st.is_dirty());
        assert_eq!(st.workspaces().len(), 2);

        drop(st);
        let st = reopen(&dir);
        assert_eq!(st.load_workspace("ws-1"), Some(a.clone()));
        assert_eq!(st.load_workspace("ws-2"), Some(b.clone()));
        assert_eq!(st.load_workspace("missing"), None);

        // Replacing an existing workspace by id is idempotent when unchanged.
        let mut st = reopen(&dir);
        st.save_workspace(&a);
        assert!(!st.is_dirty(), "unchanged workspace is not rewritten");
        st.flush();
        assert_eq!(st.workspaces().len(), 2);

        // Removal persists.
        st.remove_workspace("ws-1");
        st.flush();
        assert_eq!(st.workspaces().len(), 1);
        assert_eq!(st.load_workspace("ws-1"), None);
        st.flush();
        assert!(dir.path().join("workspaces.json").exists());
        let raw = fs::read_to_string(dir.path().join("workspaces.json")).unwrap();
        assert!(raw.contains("ws-2") && !raw.contains("ws-1"));
    }

    #[test]
    fn suggest_through_storage() {
        let (_dir, mut st) = open_tmp();
        st.record_visit("https://github.com/", "GitHub");
        st.record_visit("https://github.com/", "GitHub");
        st.record_visit("https://gitlab.com/", "GitLab");
        st.record_visit("https://example.com/git-guide", "A guide");
        st.add_bookmark("https://docs.rs/", "Docs.rs", None);
        let s = st.suggest("git", 10);
        assert_eq!(s.len(), 3);
        assert_eq!(s[0].url, "https://github.com/");
        assert!(s.iter().all(|x| x.kind == "history"));
        let s = st.suggest("docs", 10);
        assert_eq!(s[0].kind, "bookmark");
        assert_eq!(s[0].title, "Docs.rs");
        assert!(st.suggest("zzzzqqq", 10).is_empty());
        assert_eq!(st.suggest("git", 1).len(), 1);
        // A bookmark that is also in history appears once.
        st.add_bookmark("https://github.com/", "GitHub", None);
        let s = st.suggest("github", 10);
        assert_eq!(
            s.iter().filter(|x| x.url == "https://github.com/").count(),
            1
        );
        assert_eq!(s[0].kind, "bookmark");
    }

    #[test]
    fn helpers_work() {
        assert!(is_css_hex_color("#0A84FF"));
        assert!(!is_css_hex_color("0A84FF"));
        assert!(!is_css_hex_color("#0A84F"));
        assert!(is_recordable_url("https://a.com/x"));
        assert!(is_recordable_url("HTTP://a.com"));
        assert!(is_recordable_url("file:///tmp/a.html"));
        assert!(!is_recordable_url("aster://newtab"));
        assert!(!is_recordable_url("about:blank"));
        assert!(!is_recordable_url(&format!(
            "https://a.com/{}",
            "x".repeat(MAX_HISTORY_URL_LEN)
        )));
        let a = now_millis();
        assert!(a > 1_600_000_000_000);
        assert_eq!(sanitize_file_name("a/b\\c.txt"), "c.txt");
        assert_eq!(sanitize_file_name(" .hidden "), "hidden");
        assert_eq!(sanitize_file_name("COM1"), "_COM1");
        assert_eq!(sanitize_file_name("COMPUTER.txt"), "COMPUTER.txt");
    }

    #[test]
    fn undo_stack_pop_order_and_ttl() {
        let (_dir, mut st) = open_tmp();

        // Empty stack pops to None.
        assert!(st.undo_stack.pop().is_none());

        // Push two fresh entries; pop returns most recent first.
        let now = now_millis();
        st.undo_stack.push(UndoEntry {
            url: "https://a.com/".into(),
            title: "A".into(),
            pinned: false,
            group: None,
            index: 0,
            closed_at: now,
        });
        st.undo_stack.push(UndoEntry {
            url: "https://b.com/".into(),
            title: "B".into(),
            pinned: true,
            group: None,
            index: 1,
            closed_at: now,
        });
        assert_eq!(st.undo_stack.len(), 2);

        let first = st.undo_stack.pop().unwrap();
        assert_eq!(first.url, "https://b.com/");
        assert!(first.pinned);

        let second = st.undo_stack.pop().unwrap();
        assert_eq!(second.url, "https://a.com/");
        assert!(!second.pinned);

        assert!(st.undo_stack.is_empty());

        // An entry closed long ago is expired and never restored.
        st.undo_stack.push(UndoEntry {
            url: "https://old.com/".into(),
            title: "Old".into(),
            pinned: false,
            group: None,
            index: 0,
            closed_at: 0,
        });
        assert!(st.undo_stack.pop().is_none());
        assert!(st.undo_stack.is_empty());

        // Pushing after expiry prunes expired entries first.
        st.undo_stack.push(UndoEntry {
            url: "https://fresh.com/".into(),
            title: "Fresh".into(),
            pinned: false,
            group: None,
            index: 0,
            closed_at: now,
        });
        assert_eq!(st.undo_stack.len(), 1);
    }

    #[test]
    fn iso_week_matches_known_dates() {
        // 2024-01-01 (Monday) is in ISO week 1 of 2024.
        assert_eq!(iso_week(1_704_067_200_000), "2024-W01");
        // 2023-12-31 (Sunday) belongs to 2023-W52 (week whose Thursday is Dec 28 2023).
        assert_eq!(iso_week(1_703_980_800_000), "2023-W52");
        // 2024-12-29 (Sunday) belongs to 2024-W52 (week whose Thursday is Dec 26 2024).
        assert_eq!(iso_week(1_735_430_400_000), "2024-W52");
        // 2025-01-01 (Wednesday) is in 2025-W01.
        assert_eq!(iso_week(1_735_689_600_000), "2025-W01");
        // 2026-01-01 (Thursday) is in 2026-W01.
        assert_eq!(iso_week(1_767_225_600_000), "2026-W01");
        // 2026 starts on Thursday, so it has 53 weeks; Dec 31 is Thursday of week 53.
        assert_eq!(iso_week(1_798_675_200_000), "2026-W53");
    }

    #[test]
    fn weekly_saved_accumulates_and_sorts_newest_first() {
        let (_dir, mut st) = open_tmp();
        st.add_weekly_saved("2026-W50", 100, 1000);
        st.add_weekly_saved("2026-W51", 200, 2000);
        // Same week accumulates instead of double-counting.
        st.add_weekly_saved("2026-W50", 50, 500);
        let weeks = st.weekly_saved();
        assert_eq!(weeks.len(), 2);
        assert_eq!(weeks[0].week, "2026-W51");
        assert_eq!(weeks[0].seconds_saved, 200);
        assert_eq!(weeks[0].bytes_saved, 2000);
        assert_eq!(weeks[1].week, "2026-W50");
        assert_eq!(weeks[1].seconds_saved, 150);
        assert_eq!(weeks[1].bytes_saved, 1500);
    }

    #[test]
    fn weekly_saved_roundtrips_to_disk() {
        let dir = TempDir::new().unwrap();
        {
            let mut st = Storage::open(dir.path().to_path_buf());
            st.add_weekly_saved("2026-W50", 100, 1000);
            st.flush();
            assert!(!st.is_dirty());
        }
        let st = reopen(&dir);
        let weeks = st.weekly_saved();
        assert_eq!(weeks.len(), 1);
        assert_eq!(weeks[0].week, "2026-W50");
        assert_eq!(weeks[0].seconds_saved, 100);
        assert_eq!(weeks[0].bytes_saved, 1000);
    }

    #[test]
    fn money_saved_accumulates_per_site() {
        let (_dir, mut st) = open_tmp();
        assert_eq!(st.money_saved_total(), 0.0);
        assert!(st.money_saved_by_site().is_empty());

        st.add_blocked("example.com", 3);
        st.add_blocked("other.org", 5);
        assert!(st.is_dirty());

        // Total: (3+5) * USD_PER_TRACKER
        let expected_total = 8u64 as f64 * USD_PER_TRACKER;
        assert!((st.money_saved_total() - expected_total).abs() < f64::EPSILON);

        // Per-site sorted by count descending: other.org (5) first, example.com (3) second.
        let sites = st.money_saved_by_site();
        assert_eq!(sites.len(), 2);
        assert_eq!(sites[0].site, "other.org");
        assert_eq!(sites[0].count, 5);
        assert!((sites[0].usd - 5u64 as f64 * USD_PER_TRACKER).abs() < f64::EPSILON);
        assert_eq!(sites[1].site, "example.com");
        assert_eq!(sites[1].count, 3);
    }

    #[test]
    fn money_saved_roundtrips_to_disk() {
        let dir = TempDir::new().unwrap();
        {
            let mut st = Storage::open(dir.path().to_path_buf());
            st.add_blocked("a.com", 7);
            st.add_blocked("b.com", 2);
            st.flush();
            assert!(!st.is_dirty());
        }
        let st = reopen(&dir);
        let sites = st.money_saved_by_site();
        assert_eq!(sites.len(), 2);
        assert_eq!(sites[0].site, "a.com");
        assert_eq!(sites[0].count, 7);
        assert_eq!(sites[1].site, "b.com");
        assert_eq!(sites[1].count, 2);
        let expected_total = 9u64 as f64 * USD_PER_TRACKER;
        assert!((st.money_saved_total() - expected_total).abs() < f64::EPSILON);

        // camelCase on disk
        let raw = fs::read_to_string(dir.path().join("money_saved.json")).unwrap();
        assert!(raw.contains("a.com") && raw.contains("b.com"));
    }
}
