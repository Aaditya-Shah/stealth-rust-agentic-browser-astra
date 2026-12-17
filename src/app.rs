//! The application: one window, the chrome (UI) webview, content webviews and all state.
//!
//! Everything runs on the main thread inside the tao event loop. wry handlers and worker
//! threads only post [`UserEvent`]s; [`App`] owns and mutates all state in response.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use aster_agentbridge::{BridgeCommand, BridgeConfig, BridgeReply, BridgeRequest, BridgeServer};
use aster_devtools::{self as devtools, ProxyConfig, ScanRequest};
use aster_extensions::ExtensionManager;
use aster_providers::{ProviderConfig, ProviderDef, Providers};
use aster_storage::{now_millis, omnibox, SessionData, SessionGroup, SessionTab, Settings, Storage, UndoEntry, WorkspaceSession};
use serde_json::{json, Value};
use tao::dpi::{LogicalSize, PhysicalSize};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::window::{ResizeDirection, Window, WindowBuilder};
use wry::{WebContext, WebView, WebViewBuilder};

use crate::content::{self, ContentSpec, EngineShared};
use crate::content_script;
use crate::events::{PickKind, Source, UserEvent};
use crate::ipc::{self, ContentMessage, Outgoing, UiCommand};
use crate::platform::{self, WebviewHost};
use crate::session_meta::{Looks, PageLook, SessionMeta};
use crate::shortcuts;
use crate::tabs::{self, GroupInfo, StateInfo, Tab, TabId, TabModel, NEWTAB_URL};
use crate::ui_assets;
use crate::debug_log;

const SLEEP_CHECK_INTERVAL: Duration = Duration::from_secs(30);
const SESSION_SAVE_DEBOUNCE: Duration = Duration::from_millis(1500);
const STORAGE_FLUSH_INTERVAL: Duration = Duration::from_secs(60);
const MIN_ZOOM: f64 = 0.25;
const MAX_ZOOM: f64 = 5.0;
const MAX_WEBSTORE_CRX_BYTES: u64 = 100 * 1024 * 1024;
const OUTBOX_MAX: usize = 64;

/// Estimated USD saved per blocked tracker/ad request (feature #590).
/// Derived from the insights assumptions (`bytesPerTracker = 55_000`, `usdPerGb = 8.0`):
///   55_000 bytes / 1_073_741_824 per GB × $8.00/GB ≈ $0.00041 per tracker.
/// This is an estimate from blocked counts, not real transactions.
const USD_PER_TRACKER: f64 = 55_000.0 / (1024.0 * 1024.0 * 1024.0) * 8.0;

/// Pseudo tab id used as the source of links opened from the UI itself.
const UI_SOURCE: Source = Source { tab: 0, generation: 0 };

/// Creates everything and runs the event loop. Never returns.
pub fn run() -> ! {
    if std::env::args().any(|a| a == platform::RELAUNCH_FLAG) {
        // Give the previous instance's engine processes a moment to release the profile.
        std::thread::sleep(Duration::from_millis(1200));
    }

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    platform::install_loop_wakeup();
    let mut app = match App::new(&event_loop, proxy) {
        Ok(app) => app,
        Err(e) => {
            eprintln!("[aster] failed to start: {e}");
            std::process::exit(1);
        }
    };

    event_loop.run(move |event, _target, control_flow| {
        match event {
            Event::UserEvent(ev) => app.on_user_event(ev),
            Event::WindowEvent { event, .. } => match event {
                WindowEvent::CloseRequested => app.request_exit(),
                WindowEvent::Resized(size) => app.on_resized(size),
                WindowEvent::ScaleFactorChanged { new_inner_size, .. } => {
                    app.on_resized(*new_inner_size)
                }
                WindowEvent::ThemeChanged(_) => app.on_system_theme_changed(),
                _ => {}
            },
            Event::MainEventsCleared => app.on_events_cleared(),
            Event::LoopDestroyed => app.shutdown(),
            _ => {}
        }
        if app.exit_requested {
            app.shutdown();
            if app.restart_requested {
                if let Err(e) = platform::relaunch() {
                    eprintln!("[aster] restart failed: {e}");
                }
            }
            *control_flow = ControlFlow::Exit;
        } else {
            *control_flow = ControlFlow::WaitUntil(app.next_deadline());
        }
    })
}

pub struct App {
    // Field order matters for drop order: webviews before the window.
    model: TabModel,
    chrome: WebView,
    host: WebviewHost,
    window: Window,
    proxy: EventLoopProxy<UserEvent>,
    /// WebView2 environment shared by every webview (identical options/data folder).
    #[cfg(windows)]
    env: webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Environment,
    content_ctx: WebContext,
    _ui_ctx: WebContext,

    storage: Storage,
    ext: ExtensionManager,
    shared: Rc<EngineShared>,

    /// Content rect reported by the UI, logical px (x, y, w, h).
    content_rect: (f64, f64, f64, f64),
    content_visible: bool,
    focus_mode: bool,
    is_maximized: bool,

    ui_ready: bool,
    outbox: Vec<Value>,
    dirty_tabs: Vec<TabId>,
    state_dirty: bool,

    session_dirty_since: Option<Instant>,
    session_meta: SessionMeta,
    last_flush: Instant,
    last_sleep_check: Instant,

    blocked_total: u64,
    /// Trackers/ads blocked, grouped by the site being visited (feature #134, privacy audit).
    blocked_by_site: HashMap<String, u64>,
    /// Background tabs put to sleep this session (feature #50/#590 insights, memory saved).
    tabs_slept_total: u64,
    /// Enabled-extensions folder handed to the engine with the first content webview.
    extensions_path: Option<PathBuf>,
    extensions_synced: bool,
    pending_clear_data: bool,
    /// In-progress downloads: url -> storage id (also de-duplicates engine callbacks).
    downloads: HashMap<String, u64>,

    // ---- v0.2 features ----
    /// AI provider catalog + local key store (providers.json lives under the profile dir).
    providers: Providers,
    providers_dir: PathBuf,
    /// The intercepting capture proxy, when `proxyEnabled`.
    capture: Option<devtools::Proxy>,
    /// The agent bridge server (MCP + CLI), when `agentBridgeEnabled`.
    bridge: Option<BridgeServer>,
    bridge_token: Option<String>,
    bridge_port: u16,
    /// App-side end of the bridge-request channel: the bridge's forwarder and the agent runner
    /// push [`BridgeRequest`]s here, drained on the UI thread after a `BridgeWake`.
    bridge_tx: Sender<BridgeRequest>,
    bridge_rx: Receiver<BridgeRequest>,
    /// Flips true to stop the running agent chain.
    agent_cancel: Arc<AtomicBool>,
    agent_running: bool,
    live_edit_on: bool,

    exit_requested: bool,
    restart_requested: bool,
    shut_down: bool,
}

impl App {
    fn new(
        event_loop: &tao::event_loop::EventLoop<UserEvent>,
        proxy: EventLoopProxy<UserEvent>,
    ) -> Result<App, String> {
        let profile = platform::profile_dir();
        debug_log(&format!("profile: {}", profile.display()));
        let storage = Storage::open(profile.clone());
        let mut ext = ExtensionManager::open(&profile);
        let extensions_path = if platform::ENGINE_SUPPORTS_EXTENSIONS { ext.active_dir() } else { None };
        ext.mark_loaded();
        let settings = storage.settings().clone();

        // ---- window ----
        let mut wb = WindowBuilder::new()
            .with_title("Aster")
            .with_decorations(false)
            .with_transparent(false)
            .with_inner_size(LogicalSize::new(1280.0, 820.0))
            .with_min_inner_size(LogicalSize::new(720.0, 480.0))
            .with_theme(platform::tao_theme(&settings.theme))
            .with_window_icon(platform::window_icon());
        #[cfg(windows)]
        {
            use tao::platform::windows::WindowBuilderExtWindows;
            wb = wb.with_undecorated_shadow(true);
        }
        #[cfg(not(windows))]
        {
            wb = wb.with_visible(true);
        }
        let window = wb.build(event_loop).map_err(|e| format!("window: {e}"))?;
        let host = WebviewHost::new(&window);

        // ---- chrome (UI) webview ----
        #[cfg(windows)]
        let ui_data_dir = profile.join("WebView2");
        #[cfg(not(windows))]
        let ui_data_dir = profile.join("webkit-ui");
        let mut ui_ctx = WebContext::new(Some(ui_data_dir));
        let size = window.inner_size().to_logical::<f64>(window.scale_factor());
        let dark = match settings.theme.as_str() {
            "dark" => true,
            "light" => false,
            _ => window.theme() == tao::window::Theme::Dark,
        };
        let bg = if dark { (28, 28, 30, 255) } else { (246, 246, 248, 255) };

        let ui_proxy = proxy.clone();
        let link_proxy = proxy.clone();
        let popup_proxy = proxy.clone();
        let chrome_builder = WebViewBuilder::new_with_web_context(&mut ui_ctx)
            .with_custom_protocol(ui_assets::SCHEME.into(), |_id, req| ui_assets::handle(req))
            .with_url(ui_assets::UI_URL)
            .with_bounds(platform::logical_rect(0.0, 0.0, size.width, size.height))
            .with_background_color(bg)
            .with_devtools(true)
            .with_clipboard(true)
            .with_hotkeys_zoom(false)
            .with_focused(true)
            .with_ipc_handler(move |req| {
                let origin_ok = ui_assets::is_ui_origin(&req.uri().to_string());
                if origin_ok {
                    let _ = ui_proxy.send_event(UserEvent::UiIpc(req.into_body()));
                } else {
                    debug_log(&format!("rejected UI ipc from {}", req.uri()));
                }
            })
            .with_navigation_handler(move |url| {
                if ui_assets::is_ui_origin(&url) || url.starts_with("about:") {
                    return true;
                }
                // A link clicked in the UI (e.g. on the About page): open it as a tab.
                if url.starts_with("http://") || url.starts_with("https://") {
                    let _ = link_proxy.send_event(UserEvent::NewWindow { src: UI_SOURCE, url });
                }
                false
            })
            .with_new_window_req_handler(move |url, _| {
                if url.starts_with("http://") || url.starts_with("https://") {
                    let _ = popup_proxy.send_event(UserEvent::NewWindow { src: UI_SOURCE, url });
                }
                wry::NewWindowResponse::Deny
            });
        #[cfg(windows)]
        let chrome_builder = {
            use wry::WebViewBuilderExtWindows;
            // Environment options must be identical for every webview of the user data
            // folder: content webviews reuse this environment (with_environment).
            chrome_builder
                .with_browser_extensions_enabled(true)
                .with_https_scheme(false)
                .with_theme(platform::wry_theme(&settings.theme))
                .with_default_context_menus(true)
                // F5/Ctrl+R/Ctrl+P must not reload or print the UI itself.
                .with_browser_accelerator_keys(false)
                // Separate profile: extensions and site data never touch the UI.
                .with_profile_name("AsterUI")
        };
        let chrome = host.build(&window, chrome_builder).map_err(|e| format!("UI webview: {e}"))?;
        platform::prepare_chrome_webview(&chrome);

        #[cfg(windows)]
        let env = {
            use wry::WebViewExtWindows;
            chrome.environment()
        };

        #[cfg(windows)]
        let content_ctx = WebContext::new(Some(profile.join("WebView2")));
        #[cfg(not(windows))]
        let content_ctx = WebContext::new(Some(profile.join("webkit")));

        let shared = Rc::new(EngineShared::new(
            settings.tracker_blocking,
            settings.https_only,
            storage.downloads_dir(),
        ));

        let providers_dir = profile.clone();
        let providers = Providers::open(&providers_dir);
        let (bridge_tx, bridge_rx) = channel::<BridgeRequest>();

        let now = Instant::now();
        let mut app = App {
            model: TabModel::new(),
            chrome,
            host,
            is_maximized: window.is_maximized(),
            window,
            proxy,
            #[cfg(windows)]
            env,
            content_ctx,
            _ui_ctx: ui_ctx,
            storage,
            ext,
            shared,
            content_rect: (0.0, 0.0, 0.0, 0.0),
            content_visible: true,
            focus_mode: false,
            ui_ready: false,
            outbox: Vec::new(),
            dirty_tabs: Vec::new(),
            state_dirty: false,
            session_dirty_since: None,
            session_meta: SessionMeta::new(&profile),
            last_flush: now,
            last_sleep_check: now,
            blocked_total: 0,
            blocked_by_site: HashMap::new(),
            tabs_slept_total: 0,
            extensions_path,
            extensions_synced: false,
            pending_clear_data: false,
            downloads: HashMap::new(),
            providers,
            providers_dir,
            capture: None,
            bridge: None,
            bridge_token: None,
            bridge_port: 0,
            bridge_tx,
            bridge_rx,
            agent_cancel: Arc::new(AtomicBool::new(false)),
            agent_running: false,
            live_edit_on: false,
            exit_requested: false,
            restart_requested: false,
            shut_down: false,
        };
        app.restore_or_open_tabs();
        app.sync_features();
        Ok(app)
    }

    // =========================================================================================
    // Startup / shutdown
    // =========================================================================================

    fn restore_or_open_tabs(&mut self) {
        let relaunched = std::env::args().any(|a| a == platform::RELAUNCH_FLAG);
        let restore = self.storage.settings().restore_session || relaunched;
        if restore {
            if let Some(session) = self.storage.load_session() {
                self.restore_session(session);
            }
        }
        // URLs passed on the command line (e.g. when set as the default browser).
        let engine = self.storage.settings().search_engine.clone();
        let urls: Vec<String> = std::env::args()
            .skip(1)
            .filter(|a| !a.starts_with("--"))
            .map(|a| omnibox::resolve_input(&a, &engine))
            .filter(|u| !u.is_empty())
            .collect();
        for url in urls {
            self.open_tab(&url, false, None);
        }
        if self.model.tabs.is_empty() {
            self.open_tab(NEWTAB_URL, false, None);
        }
        if let Some(id) = self.model.active {
            self.activate(id);
        }
    }

    fn restore_session(&mut self, session: SessionData) {
        for g in session.groups {
            self.model.restore_group(GroupInfo {
                id: g.id,
                name: g.name,
                color: g.color,
                collapsed: g.collapsed,
                workspace: None,
            });
        }
        let zoom = self.storage.settings().default_zoom;
        let looks = self.session_meta.load();
        for st in session.tabs {
            if st.url.is_empty() {
                continue;
            }
            let id = self.model.alloc_tab_id();
            let mut tab = Tab::new(id, &st.url, zoom);
            if !st.title.is_empty() {
                tab.info.title = st.title;
            }
            if let Some(look) = looks.get(&st.url) {
                tab.info.favicon = look.favicon.clone();
                tab.info.theme_color = look.theme_color.clone();
            }
            tab.info.pinned = st.pinned;
            // Pinned tabs are never in a group (older sessions may say otherwise).
            tab.info.group = st.group.filter(|g| !st.pinned && self.model.has_group(*g));
            tab.refresh_sleeping();
            self.model.insert(tab, None);
        }
        self.model.prune_empty_groups();
        let active = session
            .active_index
            .and_then(|i| self.model.tabs.get(i))
            .or_else(|| self.model.tabs.first())
            .map(|t| t.id());
        self.model.active = active;
    }

    /// Favicon / theme colour of the open web tabs, for `session_meta`.
    fn session_looks(&self) -> Looks {
        const MAX_FAVICON_LEN: usize = 4096; // skip big inline data: icons
        self.model
            .tabs
            .iter()
            .filter(|t| t.info.url.starts_with("http://") || t.info.url.starts_with("https://"))
            .filter_map(|t| {
                let favicon = t.info.favicon.clone().filter(|f| f.len() <= MAX_FAVICON_LEN);
                let theme_color = t.info.theme_color.clone();
                (favicon.is_some() || theme_color.is_some())
                    .then(|| (t.info.url.clone(), PageLook { favicon, theme_color }))
            })
            .collect()
    }

    fn session_data(&self) -> SessionData {
        SessionData {
            tabs: self
                .model
                .tabs
                .iter()
                .map(|t| SessionTab {
                    url: t.info.url.clone(),
                    title: t.info.title.clone(),
                    pinned: t.info.pinned,
                    group: t.info.group,
                })
                .collect(),
            groups: self
                .model
                .groups
                .iter()
                .map(|g| SessionGroup {
                    id: g.id,
                    name: g.name.clone(),
                    color: g.color.clone(),
                    collapsed: g.collapsed,
                })
                .collect(),
            active_index: self.model.active.and_then(|id| self.model.index_of(id)),
        }
    }

    fn save_session(&mut self) {
        let data = self.session_data();
        self.storage.save_session(&data);
        self.session_meta.save(self.session_looks());
        // `save_session` only updates storage's in-memory copy; write it now (the call is
        // debounced) so a crash or kill doesn't lose up to a minute of tab changes.
        self.storage.flush();
        self.last_flush = Instant::now();
        self.session_dirty_since = None;
    }

    // ----- workspace helpers (#52) -----

    /// Persists the current workspace's tabs/groups to storage, keeping its existing name.
    /// Does nothing when no workspace is active.
    fn save_current_workspace(&mut self) {
        let Some(id) = self.model.workspace() else { return };
        let Some(existing) = self.storage.load_workspace(id) else { return };
        let data = self.session_data();
        let updated = WorkspaceSession {
            id: existing.id,
            name: existing.name,
            tabs: data.tabs,
            groups: data.groups,
            active_index: data.active_index,
        };
        self.storage.save_workspace(&updated);
    }

    /// Restores `ws` into the model (clearing the current tabs/groups first) and marks it as
    /// the active workspace. Session persistence: the previous workspace was already saved by
    /// the caller (`save_current_workspace`), so no tabs are lost.
    fn restore_workspace(&mut self, ws: &WorkspaceSession) {
        let data = SessionData {
            tabs: ws.tabs.clone(),
            groups: ws.groups.clone(),
            active_index: ws.active_index,
        };
        self.restore_session(data);
        self.model.set_workspace(&ws.id);
    }

    /// Returns a workspace id derived from `name`, unique among saved workspaces.
    fn next_workspace_id(&self, name: &str) -> String {
        let mut id = name.to_string();
        let mut n = 1u64;
        while self.storage.load_workspace(&id).is_some() {
            n += 1;
            id = format!("{name} {n}");
        }
        id
    }

    fn request_exit(&mut self) {
        self.exit_requested = true;
    }

    /// Saves everything and releases the webviews. Idempotent.
    fn shutdown(&mut self) {
        if self.shut_down {
            return;
        }
        self.shut_down = true;
        self.save_session();
        self.save_current_workspace();
        self.storage.flush();
        for tab in &mut self.model.tabs {
            tab.webview = None;
        }
        debug_log("shutdown complete");
    }

    // =========================================================================================
    // Event loop hooks
    // =========================================================================================

    fn next_deadline(&self) -> Instant {
        let mut deadline = self.last_sleep_check + SLEEP_CHECK_INTERVAL;
        deadline = deadline.min(self.last_flush + STORAGE_FLUSH_INTERVAL);
        if let Some(since) = self.session_dirty_since {
            deadline = deadline.min(since + SESSION_SAVE_DEBOUNCE);
        }
        deadline
    }

    fn on_events_cleared(&mut self) {
        self.flush_ui_updates();
        let now = Instant::now();
        if let Some(since) = self.session_dirty_since {
            if now >= since + SESSION_SAVE_DEBOUNCE {
                self.save_session();
            }
        }
        if now >= self.last_flush + STORAGE_FLUSH_INTERVAL {
            self.storage.flush();
            self.last_flush = now;
        }
        if now >= self.last_sleep_check + SLEEP_CHECK_INTERVAL {
            self.last_sleep_check = now;
            self.sleep_idle_tabs();
            self.flush_ui_updates();
        }
    }

    fn on_resized(&mut self, size: PhysicalSize<u32>) {
        let logical = size.to_logical::<f64>(self.window.scale_factor());
        let _ = self
            .chrome
            .set_bounds(platform::logical_rect(0.0, 0.0, logical.width, logical.height));
        self.layout_active_content();
        let maximized = self.window.is_maximized();
        if maximized != self.is_maximized {
            self.is_maximized = maximized;
            self.state_dirty = true;
        }
    }

    fn on_system_theme_changed(&mut self) {
        // "system" theme follows the OS; the webviews pick it up through prefers-color-scheme.
        if self.storage.settings().theme == "system" {
            self.apply_theme_to_webviews();
        }
    }

    // =========================================================================================
    // Messages to the UI
    // =========================================================================================

    fn send(&mut self, msg: Value) {
        if !self.ui_ready {
            if self.outbox.len() < OUTBOX_MAX {
                self.outbox.push(msg);
            }
            return;
        }
        let script = ipc::receive_script(&msg);
        if crate::debug_enabled() {
            let mut s = msg.to_string();
            if s.len() > 300 {
                let mut cut = 300;
                while !s.is_char_boundary(cut) {
                    cut -= 1;
                }
                s.truncate(cut);
                s.push('…');
            }
            debug_log(&format!("-> ui {s}"));
        }
        if let Err(e) = self.chrome.evaluate_script(&script) {
            eprintln!("[aster] failed to message UI: {e}");
        }
    }

    fn toast(&mut self, text: &str, kind: &str) {
        self.send(Outgoing::toast(text, kind));
    }

    fn mark_tab(&mut self, id: TabId) {
        if !self.dirty_tabs.contains(&id) {
            self.dirty_tabs.push(id);
        }
    }

    fn mark_state(&mut self) {
        self.state_dirty = true;
        self.mark_session();
    }

    fn mark_session(&mut self) {
        if self.session_dirty_since.is_none() {
            self.session_dirty_since = Some(Instant::now());
        }
    }

    fn state_json(&self) -> Value {
        let state = StateInfo {
            tabs: self.model.tabs.iter().map(|t| &t.info).collect(),
            groups: &self.model.groups,
            active_id: self.model.active,
            active_workspace: self.model.workspace().map(String::from),
            focus_mode: self.focus_mode,
            is_maximized: self.is_maximized,
            platform: platform::PLATFORM,
            memory: self.model.memory(),
        };
        json!({ "type": "state", "state": state })
    }

    fn flush_ui_updates(&mut self) {
        if !self.ui_ready {
            return;
        }
        if self.state_dirty {
            self.state_dirty = false;
            self.dirty_tabs.clear();
            let msg = self.state_json();
            self.send(msg);
            return;
        }
        if self.dirty_tabs.is_empty() {
            return;
        }
        let ids = std::mem::take(&mut self.dirty_tabs);
        for id in ids {
            let msg = match self.model.get(id) {
                Some(t) => json!({ "type": "tab", "tab": &t.info }),
                None => continue,
            };
            self.send(msg);
        }
    }

    fn send_settings(&mut self) {
        let msg = json!({ "type": "settings", "settings": self.storage.settings() });
        self.send(msg);
    }

    fn send_bookmarked_for_active(&mut self) {
        if !self.ui_ready {
            return; // sent on `ready`
        }
        let Some(url) = self.model.active_tab().map(|t| t.info.url.clone()) else { return };
        let bookmarked = self.storage.is_bookmarked(&url);
        self.send(Outgoing::bookmarked(&url, bookmarked));
    }

    // =========================================================================================
    // Content webviews
    // =========================================================================================

    /// The content rect clamped to the window, logical px.
    fn content_bounds(&self) -> wry::Rect {
        let win = self.window.inner_size().to_logical::<f64>(self.window.scale_factor());
        let (x, y, w, h) = self.content_rect;
        let x = x.clamp(0.0, win.width);
        let y = y.clamp(0.0, win.height);
        let w = w.min(win.width - x).max(0.0);
        let h = h.min(win.height - y).max(0.0);
        platform::logical_rect(x, y, w, h)
    }

    fn layout_active_content(&mut self) {
        let bounds = self.content_bounds();
        if let Some(wv) = self.model.active_tab().and_then(|t| t.webview.as_ref()) {
            let _ = wv.set_bounds(bounds);
        }
    }

    /// Shows only the active tab's webview (if visible content is wanted).
    fn update_visibility(&mut self) {
        let active = self.model.active;
        let visible = self.content_visible;
        let bounds = self.content_bounds();
        for tab in &self.model.tabs {
            if let Some(wv) = &tab.webview {
                let show = visible && Some(tab.id()) == active;
                if show {
                    let _ = wv.set_bounds(bounds);
                }
                let _ = wv.set_visible(show);
            }
        }
    }

    /// Creates the webview of a web tab (wakes a sleeping tab).
    fn wake(&mut self, id: TabId) {
        let visible = self.model.active == Some(id) && self.content_visible;
        let bounds = self.content_bounds();
        let theme = self.storage.settings().theme.clone();
        let extensions_path = if self.extensions_synced {
            None
        } else {
            self.extensions_path.clone().filter(|p| p.is_dir())
        };
        let Some(tab) = self.model.get_mut(id) else { return };
        if tab.is_internal() || tab.webview.is_some() {
            return;
        }
        tab.generation = tab.generation.wrapping_add(1);
        let src = Source { tab: id, generation: tab.generation };
        let url = tab.info.url.clone();
        let mut built = Err(wry::Error::InitScriptError);
        // A broken extension folder must never stop pages from opening: retry without it.
        let attempts: &[Option<PathBuf>] = if extensions_path.is_some() {
            &[extensions_path.clone(), None]
        } else {
            &[None]
        };
        for ext_path in attempts {
            let spec = ContentSpec {
                src,
                url: &url,
                bounds,
                visible,
                zoom: tab.info.zoom,
                theme: &theme,
                page_host: tab.page_host.clone(),
                extensions_path: ext_path.clone(),
                #[cfg(windows)]
                environment: self.env.clone(),
            };
            built = content::build_content_webview(
                &self.window,
                &self.host,
                &mut self.content_ctx,
                &self.shared,
                &self.proxy,
                spec,
            );
            match &built {
                Ok(_) => break,
                Err(e) if ext_path.is_some() => {
                    eprintln!("[aster] loading extensions failed ({e}); continuing without them");
                }
                Err(_) => {}
            }
        }
        match built {
            Ok(wv) => {
                if self.pending_clear_data {
                    self.pending_clear_data = false;
                    let _ = wv.clear_all_browsing_data();
                }
                if tab.info.muted {
                    apply_mute(&wv, true);
                }
                tab.webview = Some(wv);
                tab.info.loading = true;
                tab.refresh_sleeping();
                debug_log(&format!("tab {id} awake: {url}"));
                if !self.extensions_synced {
                    self.extensions_synced = true;
                    #[cfg(windows)]
                    if let Some(wv) = &tab.webview {
                        let enabled: Vec<_> =
                            self.ext.list().into_iter().filter(|e| e.enabled).collect();
                        let ids = enabled.iter().map(|e| e.id.clone()).collect();
                        let names = enabled.iter().map(|e| e.name.clone()).collect();
                        platform::webview2::prune_extensions(wv, ids, names);
                    }
                }
                self.mark_tab(id);
                self.state_dirty = true;
            }
            Err(e) => {
                eprintln!("[aster] cannot create webview for {url}: {e}");
                self.toast(&format!("Couldn't open the page: {e}"), "error");
            }
        }
    }

    /// Destroys a tab's webview (sleep, internal page, close). Bumps the generation so late
    /// events from it are ignored.
    fn drop_webview(&mut self, id: TabId) {
        if let Some(tab) = self.model.get_mut(id) {
            if tab.webview.take().is_some() {
                tab.generation = tab.generation.wrapping_add(1);
                tab.reader_mode = false;
                tab.refresh_sleeping();
                self.state_dirty = true;
                self.mark_tab(id);
            }
        }
    }

    fn sleep_tab(&mut self, id: TabId) {
        if self.model.active == Some(id) {
            return; // the visible tab can't sleep
        }
        if self.model.get(id).map(|t| t.is_awake()).unwrap_or(false) {
            debug_log(&format!("tab {id} sleeping"));
            self.drop_webview(id);
            self.tabs_slept_total = self.tabs_slept_total.saturating_add(1);
        }
    }

    fn sleep_idle_tabs(&mut self) {
        let mins = self.storage.settings().sleep_tabs_after_mins;
        if mins == 0 {
            return;
        }
        let limit = Duration::from_secs(u64::from(mins) * 60);
        let now = Instant::now();
        let active = self.model.active;
        let idle: Vec<TabId> = self
            .model
            .tabs
            .iter()
            .filter(|t| {
                Some(t.id()) != active
                    && t.is_awake()
                    && !t.info.audible
                    && now.duration_since(t.last_active) >= limit
            })
            .map(|t| t.id())
            .collect();
        for id in idle {
            self.sleep_tab(id);
        }
        self.enforce_awake_cap();
    }

    /// The tab an event refers to, if its webview is still the one that sent it.
    fn tab_for(&mut self, src: Source) -> Option<&mut Tab> {
        self.model
            .get_mut(src.tab)
            .filter(|t| t.generation == src.generation && t.webview.is_some())
    }

    // =========================================================================================
    // Tab operations
    // =========================================================================================

    /// Opens a tab. `index`: position in the tab strip (None = end).
    fn open_tab(&mut self, url: &str, background: bool, index: Option<usize>) -> TabId {
        let id = self.model.alloc_tab_id();
        let zoom = self.storage.settings().default_zoom;
        let url = self.upgrade_url(url);
        let mut tab = Tab::new(id, &url, zoom);
        tab.refresh_sleeping();
        self.model.insert(tab, index);
        if !tabs::is_internal_url(&url) {
            self.wake(id);
        }
        if background && self.model.active.is_some() {
            self.mark_state();
        } else {
            self.activate(id);
        }
        id
    }

    fn activate(&mut self, id: TabId) {
        if self.model.get(id).is_none() {
            return;
        }
        let now = Instant::now();
        if let Some(prev) = self.model.active_tab_mut() {
            prev.last_active = now;
        }
        self.model.active = Some(id);
        if let Some(tab) = self.model.get_mut(id) {
            tab.last_active = now;
        }
        let needs_wake = self
            .model
            .get(id)
            .map(|t| !t.is_internal() && t.webview.is_none())
            .unwrap_or(false);
        if needs_wake {
            self.wake(id);
        }
        self.update_visibility();
        self.focus_active_view();
        self.send_bookmarked_for_active();
        self.enforce_awake_cap();
        self.mark_state();
    }

    /// Keeps at most `maxAwakeTabs` tabs loaded at once (feature #1): when more than the cap are
    /// awake, the least-recently-active background tabs sleep. 0 = no limit. The active and any
    /// audio-playing tab are always kept awake.
    fn enforce_awake_cap(&mut self) {
        let cap = self.storage.settings().max_awake_tabs;
        if cap == 0 {
            return;
        }
        let cap = cap as usize;
        let active = self.model.active;
        // Awake, sleepable (not active, not playing audio) tabs, oldest-active first.
        let mut awake: Vec<(TabId, Instant)> = self
            .model
            .tabs
            .iter()
            .filter(|t| t.is_awake())
            .map(|t| (t.id(), t.last_active))
            .collect();
        let total_awake = awake.len();
        if total_awake <= cap {
            return;
        }
        awake.sort_by_key(|&(_, last)| last);
        let mut to_sleep = total_awake - cap;
        for (id, _) in awake {
            if to_sleep == 0 {
                break;
            }
            let sleepable = self
                .model
                .get(id)
                .map(|t| Some(id) != active && !t.info.audible)
                .unwrap_or(false);
            if sleepable {
                self.sleep_tab(id);
                to_sleep -= 1;
            }
        }
    }

    /// Gives keyboard focus to what the user now looks at: the active page, or the UI for an
    /// internal page (its new-tab search field, settings...). The focused webview otherwise
    /// stays the previous, possibly hidden, page and swallows every key press. Skipped while
    /// an overlay covers the content: the UI owns the focus then.
    fn focus_active_view(&self) {
        if !self.content_visible {
            return;
        }
        let result = match self.active_webview() {
            Some(wv) => wv.focus(),
            None => self.chrome.focus(),
        };
        if let Err(e) = result {
            debug_log(&format!("focus: {e}"));
        }
    }

    fn close_tab(&mut self, id: TabId) {
        let group = self.model.get(id).and_then(|t| t.info.group);
        let label = self.model.get(id).map(|t| {
            let t = t.info.title.trim();
            if t.is_empty() {
                "tab".to_string()
            } else if t.chars().count() > 40 {
                format!("{}…", t.chars().take(40).collect::<String>())
            } else {
                t.to_string()
            }
        });
        let index = self.model.index_of(id);
        let Some(tab) = self.model.remove(id) else { return };
        // Feature #989: push to the 30s undo stack before the webview is dropped.
        self.storage.undo_stack_push(UndoEntry {
            url: tab.info.url.clone(),
            title: tab.info.title.clone(),
            pinned: tab.info.pinned,
            group: tab.info.group,
            index: index.unwrap_or(0),
            closed_at: now_millis(),
        });
        drop(tab); // releases the webview
        // Feature #989: offer a one-click undo for the close (30s TTL).
        if let Some(label) = label {
            self.send(Outgoing::toast_action(
                &format!("Closed \"{label}\""),
                "info",
                "Undo",
                "undoCloseTab",
            ));
        }
        if let Some(g) = group {
            if !self.model.tabs.iter().any(|t| t.info.group == Some(g)) {
                self.model.remove_group(g);
            }
        }
        if self.model.tabs.is_empty() {
            self.open_tab(NEWTAB_URL, false, None);
            return;
        }
        if let Some(active) = self.model.active {
            self.activate(active);
        }
        self.mark_state();
    }

    /// Applies HTTPS-only to a URL we are about to load.
    fn upgrade_url(&self, url: &str) -> String {
        if self.shared.https_only.get()
            && url.len() > 7
            && url[..7].eq_ignore_ascii_case("http://")
            && !content::is_local_url(url)
        {
            format!("https://{}", &url[7..])
        } else {
            url.to_string()
        }
    }

    /// Loads `url` (already resolved) in tab `id`.
    fn load_in_tab(&mut self, id: TabId, url: &str) {
        let url = self.upgrade_url(url);
        let is_active = self.model.active == Some(id);
        let Some(tab) = self.model.get_mut(id) else { return };
        let was_internal = tab.is_internal();
        if tabs::is_internal_url(&url) {
            tab.prev_internal = None;
            tab.set_url(&url);
            self.drop_webview(id);
            if let Some(tab) = self.model.get_mut(id) {
                tab.refresh_sleeping();
            }
        } else {
            if was_internal {
                tab.prev_internal = Some(tab.info.url.clone());
            }
            tab.pending_revert = Some(tab.snapshot());
            tab.set_url(&url);
            tab.info.loading = true;
            tab.info.blocked = 0;
            tab.reader_mode = false;
            if let Some(wv) = &tab.webview {
                if let Err(e) = wv.load_url(&url) {
                    eprintln!("[aster] load_url failed: {e}");
                }
            } else {
                self.wake(id);
            }
        }
        self.mark_tab(id);
        self.mark_session();
        if is_active {
            self.update_visibility();
            self.send_bookmarked_for_active();
        }
    }

    fn navigate(&mut self, input: &str, id: Option<TabId>) {
        let input = input.trim();
        if input.is_empty() {
            return;
        }
        let url = if tabs::is_internal_url(input) {
            input.to_string()
        } else {
            let engine = self.storage.settings().search_engine.clone();
            omnibox::resolve_input(input, &engine)
        };
        if url.is_empty() {
            return;
        }
        let target = id.or(self.model.active);
        match target.filter(|t| self.model.get(*t).is_some()) {
            Some(t) => {
                self.load_in_tab(t, &url);
                if self.model.active == Some(t) {
                    // Like other browsers: after Enter in the address bar, keys go to the page.
                    self.focus_active_view();
                }
            }
            None => {
                self.open_tab(&url, false, None);
            }
        }
    }

    fn active_webview(&self) -> Option<&WebView> {
        self.model.active_tab().and_then(|t| t.webview.as_ref())
    }

    fn refresh_history_flags(&mut self, id: TabId) {
        if let Some(tab) = self.model.get_mut(id) {
            if let Some(wv) = &tab.webview {
                let back = wv.can_go_back().unwrap_or(false) || tab.prev_internal.is_some();
                let fwd = wv.can_go_forward().unwrap_or(false);
                if back != tab.info.can_go_back || fwd != tab.info.can_go_forward {
                    tab.info.can_go_back = back;
                    tab.info.can_go_forward = fwd;
                    self.mark_tab(id);
                }
            }
        }
    }

    fn go_back(&mut self) {
        let Some(id) = self.model.active else { return };
        let Some(tab) = self.model.get(id) else { return };
        let engine_back = tab.webview.as_ref().map(|w| w.can_go_back().unwrap_or(false));
        match engine_back {
            Some(true) => {
                if let Some(wv) = &tab.webview {
                    let _ = wv.go_back();
                }
            }
            _ => {
                if let Some(prev) = tab.prev_internal.clone() {
                    self.load_in_tab(id, &prev);
                }
            }
        }
    }

    fn set_zoom(&mut self, id: TabId, zoom: f64, custom: bool) {
        let zoom = ((zoom * 100.0).round() / 100.0).clamp(MIN_ZOOM, MAX_ZOOM);
        if let Some(tab) = self.model.get_mut(id) {
            tab.info.zoom = zoom;
            tab.custom_zoom = custom;
            if let Some(wv) = &tab.webview {
                let _ = wv.zoom(zoom);
            }
            self.mark_tab(id);
        }
    }

    fn set_muted(&mut self, id: TabId, muted: bool) {
        if let Some(tab) = self.model.get_mut(id) {
            tab.info.muted = muted;
            if muted {
                tab.info.audible = false;
            }
            if let Some(wv) = &tab.webview {
                apply_mute(wv, muted);
            }
            self.mark_tab(id);
        }
    }

    // =========================================================================================
    // Settings
    // =========================================================================================

    fn apply_settings_change(&mut self, old: &Settings) {
        let new = self.storage.settings().clone();
        if new.theme != old.theme {
            self.window.set_theme(platform::tao_theme(&new.theme));
            self.apply_theme_to_webviews();
        }
        self.shared.tracker_blocking.set(new.tracker_blocking);
        self.shared.https_only.set(new.https_only);
        *self.shared.downloads_dir.borrow_mut() = self.storage.downloads_dir();
        if (new.default_zoom - old.default_zoom).abs() > f64::EPSILON {
            let ids: Vec<TabId> =
                self.model.tabs.iter().filter(|t| !t.custom_zoom).map(|t| t.id()).collect();
            for id in ids {
                self.set_zoom(id, new.default_zoom, false);
            }
        }
        if new.sleep_tabs_after_mins != old.sleep_tabs_after_mins {
            // Re-check soon with the new limit.
            self.last_sleep_check = Instant::now() - SLEEP_CHECK_INTERVAL;
        }
    }

    fn apply_theme_to_webviews(&mut self) {
        let theme = self.storage.settings().theme.clone();
        platform::apply_webview_theme(&self.chrome, &theme);
        for tab in &self.model.tabs {
            if let Some(wv) = &tab.webview {
                platform::apply_webview_theme(wv, &theme);
            }
        }
    }

    // =========================================================================================
    // User events
    // =========================================================================================

    fn on_user_event(&mut self, ev: UserEvent) {
        match ev {
            UserEvent::UiIpc(body) => self.on_ui_ipc(&body),
            UserEvent::ContentIpc { src, body } => self.on_content_ipc(src, &body),
            UserEvent::PageLoad { src, url, finished } => self.on_page_load(src, url, finished),
            UserEvent::TitleChanged { src, title } => {
                let Some(tab) = self.tab_for(src) else { return };
                let title = title.trim().to_string();
                tab.info.title =
                    if title.is_empty() { tabs::initial_title(&tab.info.url) } else { title };
                let (url, title) = (tab.info.url.clone(), tab.info.title.clone());
                if url.starts_with("http") {
                    self.storage.update_title(&url, &title);
                }
                self.mark_tab(src.tab);
                self.mark_session();
            }
            UserEvent::UpgradeToHttps { src, url } => {
                if self.tab_for(src).is_some() {
                    self.load_in_tab(src.tab, &url);
                }
            }
            UserEvent::NavigationBlocked { src, url } => {
                let Some(tab) = self.tab_for(src) else { return };
                tab.info.blocked += 1;
                tab.info.loading = false;
                self.blocked_total += 1;
                self.mark_tab(src.tab);
                self.record_block(src.tab);
                let host = tabs::host_of(&url).unwrap_or(url);
                if self.model.active == Some(src.tab) {
                    self.toast(&format!("Blocked a tracker: {host}"), "info");
                }
            }
            UserEvent::NavigationRefused { src, url } => {
                if self.tab_for(src).is_none() || tabs::is_internal_url(&url) {
                    return;
                }
                let scheme = url.split(':').next().unwrap_or("").to_string();
                if self.model.active == Some(src.tab) && !scheme.is_empty() {
                    self.toast(&format!("Aster can't open {scheme}: links"), "info");
                }
            }
            UserEvent::SubresourceBlocked { src } => {
                let Some(tab) = self.tab_for(src) else { return };
                tab.info.blocked += 1;
                self.blocked_total += 1;
                self.mark_tab(src.tab);
                self.record_block(src.tab);
            }
            UserEvent::NewWindow { src, url } => self.on_new_window(src, &url),
            UserEvent::DownloadStarted { url, path } => self.on_download_started(url, &path),
            UserEvent::DownloadFinished { url, path, success } => {
                self.on_download_finished(url, path, success)
            }
            UserEvent::Picked { kind, path } => self.on_picked(kind, path),
            UserEvent::WebStoreFetched { id, result } => self.on_webstore_fetched(&id, result),
            UserEvent::BridgeWake => self.drain_bridge(),
            UserEvent::EmitUi(msg) => {
                // The agent chain is finished once it emits a terminal phase.
                if msg.get("type").and_then(Value::as_str) == Some("agent") {
                    let phase = msg.get("phase").and_then(Value::as_str).unwrap_or("");
                    if phase == "result" || phase == "error" {
                        self.agent_running = false;
                    }
                }
                self.send(msg);
            }
        }
    }

    fn on_page_load(&mut self, src: Source, url: String, finished: bool) {
        let is_active = self.model.active == Some(src.tab);
        let Some(tab) = self.tab_for(src) else { return };
        let mut url_changed = false;
        // The navigation we started never committed (it became a download, failed before a
        // response, or was refused): the engine reports the page it still shows. Show that
        // page's title/icon/tint again instead of a blank tab for it.
        let abandoned = finished
            && tab.pending_revert.as_ref().is_some_and(|snap| snap.url == url && url != tab.info.url);
        if abandoned {
            if let Some(snap) = tab.pending_revert.take() {
                tab.restore(snap);
                url_changed = true;
            }
        } else if !url.is_empty() && url != "about:blank" && url != tab.info.url {
            tab.set_url(&url);
            url_changed = true;
        }
        let muted = tab.info.muted;
        if finished {
            tab.info.loading = false;
            let (u, t) = (tab.info.url.clone(), tab.info.title.clone());
            if !abandoned && (u.starts_with("http://") || u.starts_with("https://")) {
                self.storage.record_visit(&u, &t);
                // Feature #952: index the visit for rewind search. Body-text capture is a
                // follow-up (needs an async content-script round trip); for now URL + title
                // are indexed and searchable, and content_snippet is wired for later.
                self.storage.index_entry(&u, &t, "", now_millis());
            }
        } else {
            tab.info.loading = true;
            tab.info.blocked = 0;
            tab.info.audible = false;
            tab.reader_mode = false;
            tab.pending_revert = None;
        }
        if muted && !cfg!(windows) {
            // The JS mute lives in the page: re-apply after each navigation.
            if let Some(wv) = self.model.get(src.tab).and_then(|t| t.webview.as_ref()) {
                let _ = wv.evaluate_script(&content_script::mute_call(true));
            }
        }
        self.refresh_history_flags(src.tab);
        self.mark_tab(src.tab);
        if url_changed {
            self.mark_session();
            if is_active {
                self.send_bookmarked_for_active();
            }
        }
    }

    fn on_new_window(&mut self, src: Source, url: &str) {
        if src != UI_SOURCE && self.tab_for(src).is_none() {
            return;
        }
        let lower = url.to_ascii_lowercase();
        if !(lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("blob:"))
        {
            return;
        }
        let index = self.model.index_of(src.tab).map(|i| i + 1);
        let group = self.model.get(src.tab).and_then(|t| t.info.group);
        let id = self.open_tab(url, false, index);
        if let (Some(g), Some(tab)) = (group, self.model.get_mut(id)) {
            tab.info.group = Some(g);
            self.mark_state();
        }
    }

    fn download_json(&self, id: u64) -> Option<Value> {
        self.storage
            .downloads()
            .into_iter()
            .find(|d| d.id == id)
            .map(|d| json!({ "type": "download", "download": d }))
    }

    fn on_download_started(&mut self, url: String, path: &Path) {
        if self.downloads.contains_key(&url) {
            return; // engine reported the same download twice
        }
        let id = self.storage.add_download(&url, path);
        self.downloads.insert(url.clone(), id);
        self.revert_download_navigation(&url);
        if let Some(msg) = self.download_json(id) {
            self.send(msg);
        }
    }

    /// A navigation we showed in the address bar turned into a download: show the previous
    /// page again (the engine stays on it).
    fn revert_download_navigation(&mut self, url: &str) {
        let Some(id) = self
            .model
            .tabs
            .iter()
            .find(|t| t.pending_revert.is_some() && t.info.url == url)
            .map(|t| t.id())
        else {
            return;
        };
        let Some(tab) = self.model.get_mut(id) else { return };
        let Some(snap) = tab.pending_revert.take() else { return };
        if tabs::is_internal_url(&snap.url) || snap.url.is_empty() {
            let target = if snap.url.is_empty() { NEWTAB_URL.to_string() } else { snap.url };
            self.load_in_tab(id, &target);
            return;
        }
        tab.restore(snap);
        self.mark_tab(id);
        if self.model.active == Some(id) {
            self.send_bookmarked_for_active();
        }
    }

    fn on_download_finished(&mut self, url: String, path: Option<PathBuf>, success: bool) {
        // Only the first completion callback counts (WebKitGTK may report it once per webview).
        // The UI shows its own toasts for `download` messages; no toast here.
        let Some(id) = self.downloads.remove(&url) else { return };
        self.storage.finish_download(&url, path, success);
        if let Some(msg) = self.download_json(id) {
            self.send(msg);
        }
    }

    // =========================================================================================
    // Content IPC
    // =========================================================================================

    fn on_content_ipc(&mut self, src: Source, body: &str) {
        let Some(msg) = ipc::parse_content_message(body) else {
            debug_log(&format!("ignored content ipc from tab {}", src.tab));
            return;
        };
        if crate::debug_enabled() {
            debug_log(&format!("<- tab {} {:?}", src.tab, msg));
        }
        let is_active = self.model.active == Some(src.tab);
        match msg {
            ContentMessage::PageMeta { favicon, theme_color, title, url, audible } => {
                let Some(tab) = self.tab_for(src) else { return };
                let mut changed = false;
                let mut url_changed = false;
                if let Some(u) = url.filter(|u| u.len() < 8192) {
                    // SPA navigation (pushState): same origin only, so a page can't spoof the
                    // address bar.
                    if u != tab.info.url && tabs::origin_of(&u) == tabs::origin_of(&tab.info.url) {
                        tab.set_url(&u);
                        changed = true;
                        url_changed = true;
                    }
                }
                let favicon = favicon.filter(|f| valid_favicon(f));
                if favicon != tab.info.favicon {
                    tab.info.favicon = favicon;
                    changed = true;
                }
                let theme_color = theme_color.filter(|c| valid_color(c));
                if theme_color != tab.info.theme_color {
                    tab.info.theme_color = theme_color;
                    changed = true;
                }
                if let Some(t) = title.map(|t| t.trim().to_string()).filter(|t| !t.is_empty()) {
                    if t != tab.info.title {
                        tab.info.title = t;
                        changed = true;
                    }
                }
                if let Some(a) = audible {
                    let a = a && !tab.info.muted;
                    if a != tab.info.audible {
                        tab.info.audible = a;
                        changed = true;
                    }
                }
                if changed {
                    self.mark_tab(src.tab);
                    self.mark_session();
                }
                if url_changed {
                    // SPA route change: it is a visit like any other.
                    if let Some(t) = self.model.get(src.tab) {
                        let (u, title) = (t.info.url.clone(), t.info.title.clone());
                        if u.starts_with("http://") || u.starts_with("https://") {
                            self.storage.record_visit(&u, &title);
                        }
                    }
                    self.refresh_history_flags(src.tab);
                    if is_active {
                        self.send_bookmarked_for_active();
                    }
                }
            }
            ContentMessage::Shortcut { action } => {
                if self.tab_for(src).is_none() || !shortcuts::is_known_action(&action) {
                    return;
                }
                // Actions that put the caret in the UI (address bar, find bar, palette) need the
                // chrome webview to hold keyboard focus, or typing would still go to the page.
                // The UI runs the action once, from the `command` message.
                if shortcuts::needs_ui_focus(&action) {
                    let _ = self.chrome.focus();
                }
                self.send(Outgoing::command(&action));
            }
            ContentMessage::FindResult { matches } => {
                if self.tab_for(src).is_some() && is_active {
                    self.send(Outgoing::find(Some(matches)));
                }
            }
            // Counts come from the engine-side blocker; a page's own claim is ignored.
            ContentMessage::BlockedCount { .. } => {}
        }
    }

    // =========================================================================================
    // UI IPC
    // =========================================================================================

    fn on_ui_ipc(&mut self, body: &str) {
        let cmd: UiCommand = match serde_json::from_str(body) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("[aster] bad UI command ({e}): {}", truncate(body, 200));
                return;
            }
        };
        if crate::debug_enabled() {
            debug_log(&format!("<- ui {}", truncate(body, 300)));
        }
        self.handle_command(cmd);
    }

    fn handle_command(&mut self, cmd: UiCommand) {
        match cmd {
            // ---------------------------------------------------------------- window
            UiCommand::Ready => {
                self.ui_ready = true;
                self.send_settings();
                self.state_dirty = false;
                self.dirty_tabs.clear();
                let state = self.state_json();
                self.send(state);
                self.send_bookmarked_for_active();
                for msg in std::mem::take(&mut self.outbox) {
                    self.send(msg);
                }
            }
            UiCommand::WindowMinimize => self.window.set_minimized(true),
            UiCommand::WindowToggleMaximize => {
                let max = !self.window.is_maximized();
                self.window.set_maximized(max);
                self.is_maximized = max;
                self.state_dirty = true;
            }
            UiCommand::WindowClose => self.request_exit(),
            UiCommand::WindowDrag => {
                if let Err(e) = self.window.drag_window() {
                    debug_log(&format!("drag_window: {e}"));
                }
            }
            UiCommand::WindowResize { edge } => {
                if let Some(dir) = resize_direction(&edge) {
                    if let Err(e) = self.window.drag_resize_window(dir) {
                        debug_log(&format!("drag_resize_window: {e}"));
                    }
                }
            }
            UiCommand::SetContentRect { x, y, width, height } => {
                let finite = [x, y, width, height].iter().all(|v| v.is_finite());
                if finite {
                    self.content_rect = (x, y, width.max(0.0), height.max(0.0));
                    self.layout_active_content();
                }
            }
            UiCommand::SetContentVisible { visible } => {
                self.content_visible = visible;
                self.update_visibility();
                if !visible {
                    // Keyboard focus must not stay in an invisible page.
                    let _ = self.chrome.focus();
                }
            }

            // ---------------------------------------------------------------- tabs
            UiCommand::NewTab { url, background } => {
                let url = match url.map(|u| u.trim().to_string()).filter(|u| !u.is_empty()) {
                    Some(u) if tabs::is_internal_url(&u) => u,
                    Some(u) => {
                        let engine = self.storage.settings().search_engine.clone();
                        omnibox::resolve_input(&u, &engine)
                    }
                    None => NEWTAB_URL.to_string(),
                };
                self.open_tab(&url, background.unwrap_or(false), None);
            }
            UiCommand::CloseTab { id } => self.close_tab(id),
            UiCommand::ReopenClosedTab => {
                if let Some(closed) = self.model.closed.pop() {
                    let id = self.open_tab(&closed.url, false, Some(closed.index));
                    if let Some(tab) = self.model.get_mut(id) {
                        if !closed.title.is_empty() && tab.webview.is_none() {
                            tab.info.title = closed.title;
                        }
                        tab.info.group = closed.group;
                    }
                    if let Some(g) = closed.group {
                        if !self.model.has_group(g) {
                            if let Some(tab) = self.model.get_mut(id) {
                                tab.info.group = None;
                            }
                        }
                    }
                    if closed.pinned {
                        self.model.set_pinned(id, true);
                    }
                    self.mark_state();
                }
            }
            /// Restore the most recently closed tab that hasn't expired (feature #989: 30s TTL).
            UiCommand::UndoCloseTab => {
                let Some(entry) = self.storage.undo_stack_pop() else { return };
                let id = self.open_tab(&entry.url, false, Some(entry.index));
                if let Some(tab) = self.model.get_mut(id) {
                    if !entry.title.is_empty() && tab.webview.is_none() {
                        tab.info.title = entry.title;
                    }
                    tab.info.group = entry.group;
                }
                if let Some(g) = entry.group {
                    if !self.model.has_group(g) {
                        if let Some(tab) = self.model.get_mut(id) {
                            tab.info.group = None;
                        }
                    }
                }
                if entry.pinned {
                    self.model.set_pinned(id, true);
                }
                self.mark_state();
            }
            UiCommand::ActivateTab { id } => self.activate(id),
            UiCommand::Navigate { input, id } => self.navigate(&input, id),
            UiCommand::Back => self.go_back(),
            UiCommand::Forward => {
                if let Some(wv) = self.active_webview() {
                    let _ = wv.go_forward();
                }
            }
            UiCommand::Reload => {
                let Some(id) = self.model.active else { return };
                match self.model.get(id).map(|t| (t.is_internal(), t.webview.is_some())) {
                    Some((false, true)) => {
                        if let Some(wv) = self.active_webview() {
                            let _ = wv.reload();
                        }
                    }
                    Some((false, false)) => self.wake(id),
                    _ => {}
                }
            }
            UiCommand::Stop => {
                if let Some(wv) = self.active_webview() {
                    let _ = wv.evaluate_script("window.stop()");
                }
                if let Some(id) = self.model.active {
                    if let Some(tab) = self.model.get_mut(id) {
                        tab.info.loading = false;
                    }
                    self.mark_tab(id);
                }
            }
            UiCommand::Home => {
                if let Some(id) = self.model.active {
                    self.load_in_tab(id, NEWTAB_URL);
                }
            }
            UiCommand::MoveTab { id, index } => {
                if self.model.move_tab(id, index) {
                    self.mark_state();
                }
            }
            UiCommand::PinTab { id, pinned } => {
                if self.model.set_pinned(id, pinned) {
                    self.model.prune_empty_groups();
                    self.mark_state();
                }
            }
            UiCommand::MuteTab { id, muted } => self.set_muted(id, muted),
            UiCommand::DuplicateTab { id } => {
                let Some((url, pinned, group, zoom)) = self
                    .model
                    .get(id)
                    .map(|t| (t.info.url.clone(), t.info.pinned, t.info.group, t.info.zoom))
                else {
                    return;
                };
                let index = self.model.index_of(id).map(|i| i + 1);
                let new_id = self.open_tab(&url, false, index);
                if let Some(tab) = self.model.get_mut(new_id) {
                    tab.info.group = group;
                }
                if pinned {
                    self.model.set_pinned(new_id, true);
                }
                self.set_zoom(new_id, zoom, true);
                self.mark_state();
            }
            UiCommand::SleepTab { id } => self.sleep_tab(id),
            UiCommand::CloseOtherTabs { id } => {
                if self.model.get(id).is_none() {
                    return;
                }
                let others: Vec<TabId> = self
                    .model
                    .tabs
                    .iter()
                    .filter(|t| t.id() != id && !t.info.pinned)
                    .map(|t| t.id())
                    .collect();
                for other in others {
                    if let Some(tab) = self.model.remove(other) {
                        drop(tab);
                    }
                }
                self.model.prune_empty_groups();
                self.activate(id);
            }
            UiCommand::CreateGroup { name, color, tab_ids } => {
                let gid = self.model.create_group(name, color);
                for tid in tab_ids {
                    if let Some(tab) = self.model.get_mut(tid).filter(|t| !t.info.pinned) {
                        tab.info.group = Some(gid);
                    }
                }
                // Drops the tabs' previous groups if they are now empty (and the new one if
                // no valid tab was given).
                self.model.prune_empty_groups();
                self.mark_state();
            }
            UiCommand::UpdateGroup { id, name, color, collapsed } => {
                if let Some(g) = self.model.group_mut(id) {
                    if let Some(n) = name {
                        g.name = n;
                    }
                    if let Some(c) = color {
                        g.color = c;
                    }
                    if let Some(c) = collapsed {
                        g.collapsed = c;
                    }
                    self.mark_state();
                }
            }
            UiCommand::RemoveGroup { id } => {
                if self.model.remove_group(id) {
                    self.mark_state();
                }
            }
            UiCommand::SetTabGroup { id, group } => {
                let group = group.filter(|g| self.model.has_group(*g));
                if let Some(tab) = self.model.get_mut(id).filter(|t| !t.info.pinned) {
                    tab.info.group = group;
                    self.model.prune_empty_groups();
                    self.mark_state();
                }
            }
            UiCommand::Zoom { delta } => {
                if let Some(tab) = self.model.active_tab() {
                    if delta.is_finite() {
                        let (id, z) = (tab.id(), tab.info.zoom + delta);
                        self.set_zoom(id, z, true);
                    }
                }
            }
            UiCommand::ZoomReset => {
                if let Some(id) = self.model.active {
                    let z = self.storage.settings().default_zoom;
                    self.set_zoom(id, z, false);
                }
            }
            UiCommand::FindInPage { text, forward } => match self.active_webview() {
                Some(wv) if !text.is_empty() => {
                    let _ = wv.evaluate_script(&content_script::find_call(&text, forward));
                }
                Some(wv) => {
                    let _ = wv.evaluate_script(content_script::STOP_FIND);
                    self.send(Outgoing::find(Some(0)));
                }
                None => self.send(Outgoing::find(Some(0))),
            },
            UiCommand::StopFind => {
                if let Some(wv) = self.active_webview() {
                    let _ = wv.evaluate_script(content_script::STOP_FIND);
                }
            }
            UiCommand::Devtools => match self.active_webview() {
                Some(wv) => wv.open_devtools(),
                None => self.chrome.open_devtools(),
            },
            UiCommand::Print => {
                if let Some(wv) = self.active_webview() {
                    let _ = wv.print();
                }
            }
            UiCommand::ReaderMode => {
                let Some(id) = self.model.active else { return };
                if let Some(tab) = self.model.get_mut(id) {
                    if let Some(wv) = &tab.webview {
                        tab.reader_mode = !tab.reader_mode;
                        let _ = wv.evaluate_script(content_script::READER_TOGGLE);
                    } else {
                        self.toast("Reader view is available on web pages", "info");
                    }
                }
            }
            UiCommand::ToggleFocusMode => {
                self.focus_mode = !self.focus_mode;
                self.state_dirty = true;
            }

            // ---------------------------------------------------------------- data
            UiCommand::Request { req_id, kind, query, limit, target, authorized, paths } => {
                if kind == "scan" {
                    self.start_scan(req_id, target.unwrap_or_default(), authorized.unwrap_or(false), paths);
                } else {
                    let msg = match self.answer_request(&kind, query.as_deref(), limit) {
                        Ok(data) => Outgoing::response_ok(req_id, data),
                        Err(e) => Outgoing::response_err(req_id, &e),
                    };
                    self.send(msg);
                }
            }
            UiCommand::MoneySavedReport => {
                // Feature #590: money saved report from blocked trackers.
                // Estimate = blocked tracker count × per-tracker rate (not real transactions).
                self.send(json!({
                    "type": "moneySavedReport",
                    "totalBlocked": self.blocked_total,
                    "totalUsd": self.money_saved_total(),
                    "usdPerTracker": USD_PER_TRACKER,
                    "sites": self.money_saved_by_site(),
                }));
            }
            UiCommand::WeeklySavedReport => {
                // Feature #50: weekly time & data saved rollup keyed by ISO week.
                // Seconds/bytes saved per week, newest week first; never double-counted.
                let weeks: Vec<Value> = self
                    .storage
                    .weekly_saved()
                    .iter()
                    .map(|e| {
                        json!({
                            "week": e.week,
                            "secondsSaved": e.seconds_saved,
                            "bytesSaved": e.bytes_saved,
                        })
                    })
                    .collect();
                self.send(json!({ "type": "weeklySavedReport", "weeks": weeks }));
            }
            UiCommand::ToggleBookmark { url, title } => {
                let active = self.model.active_tab().map(|t| (t.info.url.clone(), t.info.title.clone()));
                let (url, title) = match (url.filter(|u| !u.is_empty()), active) {
                    (Some(u), _) => {
                        let t = title.unwrap_or_else(|| tabs::initial_title(&u));
                        (u, t)
                    }
                    (None, Some((u, t))) => (u, title.unwrap_or(t)),
                    (None, None) => return,
                };
                if tabs::is_internal_url(&url) {
                    self.toast("Internal pages can't be bookmarked", "info");
                    return;
                }
                let now = self.storage.toggle_bookmark(&url, &title);
                self.send(Outgoing::bookmarked(&url, now));
            }
            UiCommand::RemoveBookmark { id } => {
                self.storage.remove_bookmark(id);
                self.send_bookmarked_for_active();
            }
            UiCommand::RemoveHistory { url } => self.storage.remove_history(&url),
            UiCommand::ClearHistory => self.storage.clear_history(),
            UiCommand::RewindSearch { query } => {
                let results = self.storage.search_today(&query);
                self.send(json!({ "type": "rewind", "query": query, "results": results }));
            }
            UiCommand::ClearDownloads => self.storage.clear_downloads(),
            UiCommand::OpenDownload { id } => {
                if let Some(path) = self.download_path(id) {
                    if let Err(e) = platform::open_path(&path) {
                        self.toast(&format!("Can't open file: {e}"), "error");
                    }
                }
            }
            UiCommand::ShowDownloadInFolder { id } => {
                if let Some(path) = self.download_path(id) {
                    if let Err(e) = platform::reveal_path(&path) {
                        self.toast(&format!("Can't show file: {e}"), "error");
                    }
                }
            }
            UiCommand::SetSetting { key, value } => {
                let old = self.storage.settings().clone();
                match self.storage.set_setting(&key, value) {
                    Ok(()) => {
                        self.apply_settings_change(&old);
                        // Toggling a mode-defining feature under a preset makes the mode "custom".
                        if is_mode_feature(&key) && old.mode != "custom" {
                            let _ = self.storage.set_setting("mode", json!("custom"));
                        }
                        self.sync_features();
                    }
                    Err(e) => self.toast(&format!("Invalid setting: {e}"), "error"),
                }
                self.send_settings();
            }
            UiCommand::ResetSettings => {
                let old = self.storage.settings().clone();
                self.storage.reset_settings();
                self.apply_settings_change(&old);
                self.sync_features();
                self.send_settings();
                self.toast("Settings reset", "success");
            }
            UiCommand::ClearBrowsingData => {
                self.storage.clear_history();
                let cleared = self
                    .model
                    .tabs
                    .iter()
                    .find_map(|t| t.webview.as_ref())
                    .map(|wv| wv.clear_all_browsing_data().is_ok())
                    .unwrap_or(false);
                if !cleared {
                    // No web page is open: clear when the next one is created (same profile).
                    self.pending_clear_data = true;
                }
                self.toast("Browsing data cleared", "success");
            }

            // ---------------------------------------------------------------- extensions
            UiCommand::InstallExtensionFolder { path } => match path.filter(|p| !p.is_empty()) {
                Some(p) => self.install_extension(PickKind::ExtensionFolder, PathBuf::from(p)),
                None => self.spawn_picker(PickKind::ExtensionFolder),
            },
            UiCommand::InstallExtensionCrx { path } => match path.filter(|p| !p.is_empty()) {
                Some(p) => self.install_extension(PickKind::ExtensionCrx, PathBuf::from(p)),
                None => self.spawn_picker(PickKind::ExtensionCrx),
            },
            UiCommand::InstallFromWebStore { input } => self.install_from_webstore(&input),
            UiCommand::ToggleExtension { id, enabled } => {
                let r = self.ext.set_enabled(&id, enabled);
                self.after_extension_change(r.map(|_| None));
            }
            UiCommand::RemoveExtension { id } => {
                let r = self.ext.remove(&id);
                self.after_extension_change(r.map(|_| None));
            }
            UiCommand::SetExtensionConfig { config } => {
                let r = self.ext.set_config(config);
                self.after_extension_change(r.map(|_| None));
            }
            UiCommand::RestartBrowser => {
                self.restart_requested = true;
                self.request_exit();
            }

            // ---------------------------------------------------------------- v0.2: providers
            UiCommand::SetProviderConfig { id, enabled, api_key, endpoint, model } => {
                let mut cfg = self.providers.config(&id);
                if let Some(e) = enabled {
                    cfg.enabled = e;
                }
                if let Some(k) = api_key {
                    cfg.api_key = k;
                }
                if let Some(ep) = endpoint {
                    cfg.endpoint = ep;
                }
                if let Some(m) = model {
                    cfg.model = m;
                }
                match self.providers.set_config(&id, cfg) {
                    Ok(()) => self.toast("Provider saved", "success"),
                    Err(e) => self.toast(&format!("Couldn't save provider: {e}"), "error"),
                }
            }
            UiCommand::AddProvider { def, config } => match parse_provider_def(&def) {
                Ok(pdef) => {
                    let cfg = parse_provider_config(&config);
                    match self.providers.add_custom(pdef, cfg) {
                        Ok(()) => self.toast("Custom provider added", "success"),
                        Err(e) => self.toast(&format!("Couldn't add provider: {e}"), "error"),
                    }
                }
                Err(e) => self.toast(&format!("Invalid provider: {e}"), "error"),
            },
            UiCommand::RemoveProvider { id } => match self.providers.remove_custom(&id) {
                Ok(()) => self.toast("Provider removed", "success"),
                Err(e) => self.toast(&format!("Couldn't remove provider: {e}"), "error"),
            },
            UiCommand::TestProvider { id } => {
                let proxy = self.proxy.clone();
                let dir = self.providers_dir.clone();
                self.toast("Testing provider…", "info");
                let _ = std::thread::Builder::new()
                    .name("aster-provider-test".into())
                    .spawn(move || crate::agent::run_provider_test(id, dir, proxy));
            }

            // ---------------------------------------------------------------- v0.2: voice / agent
            UiCommand::AgentTask { prompt } => self.start_agent(prompt),
            UiCommand::AgentCancel => {
                self.agent_cancel.store(true, Ordering::Relaxed);
            }

            // ---------------------------------------------------------------- v0.2: dev tools
            UiCommand::LiveEdit { on } => self.set_live_edit(on),
            UiCommand::ClearFlows => {
                if let Some(cap) = &self.capture {
                    cap.clear();
                }
            }
            UiCommand::ReplayFlow { id } => self.replay_flow(id),

            // ---------------------------------------------------------------- v0.3: page tools
            UiCommand::ExportTables => {
                self.run_on_active_page(content_script::TABLE_EXPORT, "Open a web page to export its tables")
            }
            UiCommand::ReadAloud => {
                self.run_on_active_page(content_script::READ_ALOUD, "Open a web page to read it aloud")
            }

            // ---------------------------------------------------------------- v0.2: workspaces (#52)
            UiCommand::WorkspaceCreate { name } => {
                let name = name.trim();
                if name.is_empty() {
                    self.toast("Workspace name cannot be empty", "error");
                } else {
                    self.save_current_workspace();
                    let id = self.next_workspace_id(name);
                    let ws = WorkspaceSession {
                        id: id.clone(),
                        name: name.to_string(),
                        tabs: Vec::new(),
                        groups: Vec::new(),
                        active_index: None,
                    };
                    self.storage.save_workspace(&ws);
                    self.storage.flush();
                    self.model.tabs.clear();
                    self.model.groups.clear();
                    self.model.active = None;
                    self.model.set_workspace(&id);
                    self.mark_state();
                    self.toast(&format!("Workspace '{name}' created"), "info");
                }
            }
            UiCommand::WorkspaceSwitch { id } => {
                self.save_current_workspace();
                if let Some(ws) = self.storage.load_workspace(&id) {
                    self.model.tabs.clear();
                    self.model.groups.clear();
                    self.model.active = None;
                    self.restore_workspace(&ws);
                    self.mark_state();
                } else {
                    self.toast("Workspace not found", "error");
                }
            }
            UiCommand::WorkspaceList => {
                let workspaces: Vec<Value> = self.storage
                    .workspaces()
                    .iter()
                    .map(|ws| json!({ "id": ws.id, "name": ws.name }))
                    .collect();
                self.send(json!({ "type": "workspaces", "workspaces": workspaces }));
            }
        }
    }

    /// Runs a self-contained content script on the active web tab, or toasts `no_page` if the
    /// active tab is an internal page (or asleep).
    fn run_on_active_page(&mut self, script: &str, no_page: &str) {
        match self.active_webview() {
            Some(wv) => {
                let _ = wv.evaluate_script(script);
            }
            None => self.toast(no_page, "info"),
        }
    }

    /// Records one blocked tracker against the host of the page that tried to load it, for the
    /// privacy audit (feature #134). Tabs with no real host (internal pages) are skipped.
    fn record_block(&mut self, tab: TabId) {
        let host = self.model.get(tab).and_then(|t| tabs::host_of(&t.info.url));
        if let Some(host) = host {
            *self.blocked_by_site.entry(host).or_insert(0) += 1;
        }
    }

    /// Estimated USD saved for `count` blocked trackers (feature #590).
    fn usd_for(count: u64) -> f64 {
        count as f64 * USD_PER_TRACKER
    }

    /// Grand-total money saved estimate for the session (feature #590).
    fn money_saved_total(&self) -> f64 {
        Self::usd_for(self.blocked_total)
    }

    /// Per-site money-saved breakdown from the session's blocked tracker counters
    /// (feature #590). Sorted by blocked count descending, most blocked site first.
    fn money_saved_by_site(&self) -> Vec<Value> {
        let mut sites: Vec<Value> = self
            .blocked_by_site
            .iter()
            .map(|(site, count)| {
                json!({ "site": site, "count": count, "usd": Self::usd_for(*count) })
            })
            .collect();
        sites.sort_by(|a, b| {
            b["count"]
                .as_u64()
                .unwrap_or(0)
                .cmp(&a["count"].as_u64().unwrap_or(0))
        });
        sites
    }

    fn download_path(&self, id: u64) -> Option<PathBuf> {
        self.storage
            .downloads()
            .into_iter()
            .find(|d| d.id == id)
            .map(|d| PathBuf::from(d.path))
            .filter(|p| !p.as_os_str().is_empty())
    }

    // =========================================================================================
    // Data requests
    // =========================================================================================

    fn answer_request(
        &self,
        kind: &str,
        query: Option<&str>,
        limit: Option<usize>,
    ) -> Result<Value, String> {
        let query = query.map(str::trim).filter(|q| !q.is_empty());
        let to_value = |v: Result<Value, serde_json::Error>| v.map_err(|e| e.to_string());
        match kind {
            "history" => to_value(serde_json::to_value(
                self.storage.history(query, limit.unwrap_or(1000).min(10_000)),
            )),
            "bookmarks" => to_value(serde_json::to_value(self.storage.bookmarks())),
            "downloads" => to_value(serde_json::to_value(self.storage.downloads())),
            "suggest" => {
                let limit = limit.unwrap_or(8).clamp(1, 50);
                let mut out: Vec<Value> = Vec::new();
                if let Some(q) = query {
                    let ql = q.to_lowercase();
                    for t in &self.model.tabs {
                        if out.len() >= 3 {
                            break;
                        }
                        if Some(t.id()) == self.model.active || t.is_internal() {
                            continue;
                        }
                        if t.info.title.to_lowercase().contains(&ql)
                            || t.info.url.to_lowercase().contains(&ql)
                        {
                            out.push(json!({
                                "kind": "tab",
                                "title": t.info.title,
                                "url": t.info.url,
                                "score": 100.0,
                                "tabId": t.id(),
                            }));
                        }
                    }
                    for s in self.storage.suggest(q, limit) {
                        if out.len() >= limit + 3 {
                            break;
                        }
                        out.push(to_value(serde_json::to_value(s))?);
                    }
                }
                Ok(Value::Array(out))
            }
            "extensions" => Ok(json!({
                "config": self.ext.config(),
                "items": self.ext.list(),
                "needsRestart": self.ext.needs_restart(),
                "engineSupport": {
                    "extensions": platform::ENGINE_SUPPORTS_EXTENSIONS,
                    "notes": platform::engine_extension_notes(),
                },
            })),
            "stats" => {
                let mem = self.model.memory();
                Ok(json!({
                    "blockedTotal": self.blocked_total,
                    "rules": self.shared.blocker.rule_count(),
                    "awakeTabs": mem.awake_tabs,
                    "sleepingTabs": mem.sleeping_tabs,
                    "version": env!("CARGO_PKG_VERSION"),
                }))
            }
            "insights" => {
                // Features #50 (time & data saved) and #590 (money saved), folded into one
                // transparent report. The UI multiplies these raw counts by the stated
                // assumptions below so every number shows its own working — nothing is faked.
                let mem = self.model.memory();
                Ok(json!({
                    "blockedTotal": self.blocked_total,
                    "tabsSlept": self.tabs_slept_total,
                    "sleepingTabs": mem.sleeping_tabs,
                    "pagesVisited": self.storage.history_len(),
                    "rules": self.shared.blocker.rule_count(),
                    // Stated estimate assumptions (the UI shows these so the maths is honest).
                    "assume": {
                        "bytesPerTracker": 55_000,   // a typical blocked ad/tracker payload
                        "secsPerTracker": 0.35,      // rough load time saved per blocked request
                        "mbPerSleepingTab": 90,      // approx RAM freed by sleeping one tab
                        "usdPerGb": 8.0,             // a modest mobile-data price, for money saved
                    },
                }))
            }
            "providers" => Ok(json!({
                "active": self.storage.settings().active_provider,
                "items": self.providers.list(),
            })),
            "bridgeInfo" => {
                let running = self.bridge.is_some();
                let base = format!("http://127.0.0.1:{}", self.bridge_port);
                Ok(json!({
                    "running": running,
                    "port": self.bridge_port,
                    "mcpUrl": if running { format!("{base}/mcp") } else { String::new() },
                    "rpcUrl": if running { format!("{base}/rpc") } else { String::new() },
                    "token": self.bridge_token.clone().unwrap_or_default(),
                    "tools": aster_agentbridge::mcp_tools(),
                }))
            }
            "flows" => {
                let flows: Vec<Value> = match &self.capture {
                    Some(cap) => cap
                        .log()
                        .lock()
                        .map(|f| f.iter().rev().take(500).map(flow_to_ui).collect())
                        .unwrap_or_default(),
                    None => Vec::new(),
                };
                Ok(json!({ "running": self.capture.is_some(), "flows": flows }))
            }
            "privacyAudit" => {
                // Feature #134: trackers blocked, broken down by the site that tried to load them.
                let mut sites: Vec<Value> = self
                    .blocked_by_site
                    .iter()
                    .map(|(site, count)| json!({ "site": site, "count": count }))
                    .collect();
                sites.sort_by(|a, b| {
                    b["count"]
                        .as_u64()
                        .unwrap_or(0)
                        .cmp(&a["count"].as_u64().unwrap_or(0))
                });
                let mem = self.model.memory();
                Ok(json!({
                    "totalBlocked": self.blocked_total,
                    "rules": self.shared.blocker.rule_count(),
                    "trackerBlocking": self.storage.settings().tracker_blocking,
                    "httpsOnly": self.storage.settings().https_only,
                    "mode": self.storage.settings().mode,
                    "awakeTabs": mem.awake_tabs,
                    "sleepingTabs": mem.sleeping_tabs,
                    "sites": sites,
                }))
            }
            other => Err(format!("unknown request kind: {other}")),
        }
    }

    // =========================================================================================
    // Extensions
    // =========================================================================================

    fn spawn_picker(&mut self, kind: PickKind) {
        let proxy = self.proxy.clone();
        #[cfg(target_os = "linux")]
        {
            let (folder, title, filter) = match kind {
                PickKind::ExtensionFolder => (true, "Choose an unpacked extension folder", None),
                PickKind::ExtensionCrx => {
                    (false, "Choose a Chrome extension (.crx)", Some(("Chrome extension", "*.crx")))
                }
            };
            platform::pick_path(&self.window, folder, title, filter, move |path| {
                let _ = proxy.send_event(UserEvent::Picked { kind, path });
            });
        }
        #[cfg(not(target_os = "linux"))]
        let spawned = std::thread::Builder::new().name("aster-picker".into()).spawn(move || {
            let dialog = rfd::FileDialog::new();
            let path = match kind {
                PickKind::ExtensionFolder => {
                    dialog.set_title("Choose an unpacked extension folder").pick_folder()
                }
                PickKind::ExtensionCrx => dialog
                    .set_title("Choose a Chrome extension (.crx)")
                    .add_filter("Chrome extension", &["crx"])
                    .pick_file(),
            };
            let _ = proxy.send_event(UserEvent::Picked { kind, path });
        });
        #[cfg(not(target_os = "linux"))]
        if spawned.is_err() {
            self.toast("Couldn't open the file picker", "error");
        }
    }

    fn on_picked(&mut self, kind: PickKind, path: Option<PathBuf>) {
        if let Some(path) = path {
            self.install_extension(kind, path);
        }
    }

    fn install_extension(&mut self, kind: PickKind, path: PathBuf) {
        let result = match kind {
            PickKind::ExtensionFolder => self.ext.install_unpacked(&path),
            PickKind::ExtensionCrx => self.ext.install_crx(&path),
        };
        self.after_extension_change(result.map(Some));
    }

    fn install_from_webstore(&mut self, input: &str) {
        if !self.ext.config().allow_webstore_install {
            self.toast("Installing from the Chrome Web Store is turned off", "error");
            return;
        }
        let Some(id) = ExtensionManager::parse_webstore_id(input) else {
            self.toast("That doesn't look like a Chrome Web Store link or extension id", "error");
            return;
        };
        let url = ExtensionManager::webstore_crx_url(&id);
        if url.is_empty() {
            self.toast("Chrome Web Store download is unavailable", "error");
            return;
        }
        self.toast("Downloading extension…", "info");
        let proxy = self.proxy.clone();
        let spawned = std::thread::Builder::new().name("aster-webstore".into()).spawn(move || {
            let result = fetch_bytes(&url, MAX_WEBSTORE_CRX_BYTES);
            let _ = proxy.send_event(UserEvent::WebStoreFetched { id, result });
        });
        if spawned.is_err() {
            self.toast("Couldn't start the download", "error");
        }
    }

    fn on_webstore_fetched(&mut self, id: &str, result: Result<Vec<u8>, String>) {
        match result {
            Ok(bytes) => {
                let r = self.ext.install_crx_bytes(&bytes, "webstore");
                self.after_extension_change(r.map(Some));
            }
            Err(e) => self.toast(&format!("Couldn't download extension {id}: {e}"), "error"),
        }
    }

    fn after_extension_change(
        &mut self,
        result: Result<Option<aster_extensions::ExtensionInfo>, String>,
    ) {
        match result {
            Ok(installed) => {
                let restart = if self.ext.needs_restart() && platform::ENGINE_SUPPORTS_EXTENSIONS {
                    " Restart Aster to apply."
                } else {
                    ""
                };
                let text = match installed {
                    Some(info) => format!("Installed {}.{restart}", info.name),
                    None => format!("Extensions updated.{restart}"),
                };
                self.toast(text.trim(), "success");

                // Using an extension under a preset that keeps them off (e.g. Lite) switches the
                // extensions toggle on and moves the browser to the Custom profile.
                let has_enabled = self.ext.list().iter().any(|e| e.enabled);
                let settings = self.storage.settings();
                if has_enabled && !settings.extensions_enabled {
                    let was_preset = settings.mode != "custom";
                    let _ = self.storage.set_setting("extensionsEnabled", json!(true));
                    if was_preset {
                        let _ = self.storage.set_setting("mode", json!("custom"));
                    }
                    self.send_settings();
                }
            }
            Err(e) => self.toast(&e, "error"),
        }
    }

    // =========================================================================================
    // v0.2: feature sync (modes), agent bridge, capture proxy
    // =========================================================================================

    /// Brings the running capture proxy and agent bridge into line with the current settings.
    /// Called after any settings change and once at startup.
    fn sync_features(&mut self) {
        let (want_proxy, want_bridge) = {
            let s = self.storage.settings();
            (s.proxy_enabled, s.agent_bridge_enabled)
        };

        if want_proxy && self.capture.is_none() {
            match devtools::Proxy::start(ProxyConfig::default()) {
                Ok(p) => self.capture = Some(p),
                Err(e) => self.toast(&format!("Couldn't start the capture proxy: {e}"), "error"),
            }
        } else if !want_proxy {
            if let Some(p) = self.capture.take() {
                p.stop();
            }
        }

        if want_bridge && self.bridge.is_none() {
            self.start_bridge();
        } else if !want_bridge && self.bridge.is_some() {
            self.stop_bridge();
        }
    }

    fn start_bridge(&mut self) {
        if self.bridge.is_some() {
            return;
        }
        let token = self.bridge_token.clone().unwrap_or_else(gen_token);
        let port = self.storage.settings().agent_bridge_port as u16;

        // The bridge server pushes requests on `fwd_tx`; a forwarder relays each into the app's
        // own channel and wakes the event loop so `drain_bridge` runs it on the UI thread.
        let (fwd_tx, fwd_rx) = channel::<BridgeRequest>();
        let app_tx = self.bridge_tx.clone();
        let proxy = self.proxy.clone();
        let _ = std::thread::Builder::new().name("aster-bridge-fwd".into()).spawn(move || {
            while let Ok(req) = fwd_rx.recv() {
                if app_tx.send(req).is_err() {
                    break;
                }
                let _ = proxy.send_event(UserEvent::BridgeWake);
            }
        });

        let cfg = BridgeConfig { port, token: Some(token.clone()), allow_eval: false };
        match BridgeServer::start(cfg, fwd_tx) {
            Ok(server) => {
                self.bridge_port = server.port();
                self.bridge_token = Some(token);
                self.bridge = Some(server);
                self.toast(&format!("Agent bridge on 127.0.0.1:{}", self.bridge_port), "success");
            }
            Err(e) => self.toast(&format!("Couldn't start the agent bridge: {e}"), "error"),
        }
    }

    fn stop_bridge(&mut self) {
        if let Some(server) = self.bridge.take() {
            server.stop();
        }
        self.bridge_port = 0;
    }

    /// Runs every pending bridge request on the UI thread (woken by [`UserEvent::BridgeWake`]).
    fn drain_bridge(&mut self) {
        while let Ok(req) = self.bridge_rx.try_recv() {
            self.execute_bridge(req.cmd, req.reply);
        }
    }

    /// Executes one bridge command. Most reply synchronously; page reads/actions reply from the
    /// webview callback, and `Batch` replies from a worker thread.
    fn execute_bridge(&mut self, cmd: BridgeCommand, reply: Sender<BridgeReply>) {
        use BridgeCommand as C;
        // Arms that read or act on a page, or batch, consume `reply` in a callback / worker and
        // return early. The rest produce a reply that is sent right after the match.
        let sync: BridgeReply = match cmd {
            C::State => BridgeReply::ok(self.bridge_state()),
            C::ListTabs => BridgeReply::ok(json!({ "tabs": self.bridge_tab_list() })),
            C::NewTab { url, background } => {
                let target = url.as_deref().unwrap_or(NEWTAB_URL);
                let id = self.open_tab(target, background.unwrap_or(false), None);
                BridgeReply::ok(json!({ "id": id }))
            }
            C::CloseTab { id } => {
                if self.model.get(id).is_none() {
                    BridgeReply::err("no such tab")
                } else {
                    self.close_tab(id);
                    BridgeReply::ok(json!({ "closed": id }))
                }
            }
            C::ActivateTab { id } => {
                if self.model.get(id).is_none() {
                    BridgeReply::err("no such tab")
                } else {
                    self.activate(id);
                    BridgeReply::ok(json!({ "activeId": id }))
                }
            }
            C::Navigate { input, id } => {
                self.navigate(&input, id);
                BridgeReply::ok(json!({ "navigated": true }))
            }
            C::Back { id } => {
                if let Some(i) = id {
                    self.activate(i);
                }
                self.go_back();
                BridgeReply::ok(json!({ "ok": true }))
            }
            C::Forward { id } => {
                if let Some(i) = id {
                    self.activate(i);
                }
                if let Some(wv) = self.active_webview() {
                    let _ = wv.go_forward();
                }
                BridgeReply::ok(json!({ "ok": true }))
            }
            C::Reload { id } => {
                if let Some(i) = id {
                    self.activate(i);
                }
                if let Some(wv) = self.active_webview() {
                    let _ = wv.reload();
                }
                BridgeReply::ok(json!({ "ok": true }))
            }
            C::ReadText { id } => {
                self.bridge_read(id, false, reply);
                return;
            }
            C::ReadHtml { id } => {
                self.bridge_read(id, true, reply);
                return;
            }
            C::Eval { .. } => BridgeReply::err("eval is disabled on this bridge"),
            C::Click { id, selector } => {
                let sel = json_str(&selector);
                let script = format!(
                    "(function(){{var el=document.querySelector({sel});\
if(!el)return false;el.scrollIntoView({{block:'center'}});el.click();return true;}})()"
                );
                self.bridge_action(id, script, "clicked", reply);
                return;
            }
            C::Type { id, selector, text, submit } => {
                let sel = json_str(&selector);
                let val = json_str(&text);
                let submit_js = if submit.unwrap_or(false) {
                    "if(el.form){el.form.requestSubmit?el.form.requestSubmit():el.form.submit();}"
                } else {
                    ""
                };
                let script = format!(
                    "(function(){{var el=document.querySelector({sel});if(!el)return false;\
el.focus();if('value' in el){{el.value={val};}}else{{el.textContent={val};}}\
el.dispatchEvent(new Event('input',{{bubbles:true}}));\
el.dispatchEvent(new Event('change',{{bubbles:true}}));{submit_js}return true;}})()"
                );
                self.bridge_action(id, script, "typed", reply);
                return;
            }
            C::Screenshot { .. } => BridgeReply::err("screenshot is not available yet"),
            C::Batch { steps } => {
                self.bridge_batch(steps, reply);
                return;
            }
            C::AgentTask { prompt } => {
                self.start_agent(prompt);
                BridgeReply::ok(json!({ "started": true }))
            }
        };
        let _ = reply.send(sync);
    }

    fn bridge_state(&self) -> Value {
        json!({
            "mode": self.storage.settings().mode,
            "activeId": self.model.active,
            "tabs": self.bridge_tab_list(),
        })
    }

    fn bridge_tab_list(&self) -> Vec<Value> {
        self.model
            .tabs
            .iter()
            .map(|t| {
                json!({
                    "id": t.id(),
                    "title": t.info.title,
                    "url": t.info.url,
                    "active": Some(t.id()) == self.model.active,
                    "loading": t.info.loading,
                })
            })
            .collect()
    }

    fn webview_of(&self, id: Option<TabId>) -> Option<&WebView> {
        match id {
            Some(i) => self.model.get(i).and_then(|t| t.webview.as_ref()),
            None => self.active_webview(),
        }
    }

    /// Reads the active (or given) page's text/HTML and replies from the webview callback.
    fn bridge_read(&mut self, id: Option<TabId>, html: bool, reply: Sender<BridgeReply>) {
        let Some(wv) = self.webview_of(id) else {
            let _ = reply.send(BridgeReply::err("no web page in that tab"));
            return;
        };
        let script = if html {
            "document.documentElement.outerHTML"
        } else {
            "document.body?document.body.innerText:''"
        };
        let field = if html { "html" } else { "text" };
        let reply_err = reply.clone();
        let res = wv.evaluate_script_with_callback(script, move |result| {
            let text = serde_json::from_str::<String>(&result).unwrap_or(result);
            let mut obj = serde_json::Map::new();
            obj.insert(field.to_string(), Value::String(text));
            let _ = reply.send(BridgeReply::ok(Value::Object(obj)));
        });
        if res.is_err() {
            let _ = reply_err.send(BridgeReply::err("couldn't read the page"));
        }
    }

    /// Runs a JS snippet that returns a JSON value and replies `{field: value}` from the callback.
    fn bridge_action(
        &mut self,
        id: Option<TabId>,
        script: String,
        field: &'static str,
        reply: Sender<BridgeReply>,
    ) {
        let Some(wv) = self.webview_of(id) else {
            let _ = reply.send(BridgeReply::err("no web page in that tab"));
            return;
        };
        let reply_err = reply.clone();
        let res = wv.evaluate_script_with_callback(&script, move |result| {
            let v: Value = serde_json::from_str(&result).unwrap_or(Value::Null);
            let mut obj = serde_json::Map::new();
            obj.insert(field.to_string(), v);
            let _ = reply.send(BridgeReply::ok(Value::Object(obj)));
        });
        if res.is_err() {
            let _ = reply_err.send(BridgeReply::err("couldn't run that on the page"));
        }
    }

    /// Runs a batch on a worker thread, re-submitting each step through the bridge so every
    /// sub-command executes on the UI thread without re-entering it here.
    fn bridge_batch(&mut self, steps: Vec<BridgeCommand>, reply: Sender<BridgeReply>) {
        let tx = self.bridge_tx.clone();
        let proxy = self.proxy.clone();
        let _ = std::thread::Builder::new().name("aster-batch".into()).spawn(move || {
            let mut out = Vec::with_capacity(steps.len());
            for step in steps {
                let r = crate::agent::drive(&tx, &proxy, step);
                out.push(serde_json::to_value(&r).unwrap_or(Value::Null));
            }
            let _ = reply.send(BridgeReply::ok(json!({ "replies": out })));
        });
    }

    // =========================================================================================
    // v0.2: voice / agent chain
    // =========================================================================================

    fn start_agent(&mut self, prompt: String) {
        if self.agent_running {
            self.toast("An agent task is already running", "info");
            return;
        }
        let provider_id = self.storage.settings().active_provider.clone();
        self.agent_cancel.store(false, Ordering::Relaxed);
        self.agent_running = true;
        let cfg = crate::agent::AgentCfg {
            prompt,
            provider_id,
            providers_dir: self.providers_dir.clone(),
            bridge_tx: self.bridge_tx.clone(),
            proxy: self.proxy.clone(),
            cancel: self.agent_cancel.clone(),
        };
        let spawned = std::thread::Builder::new()
            .name("aster-agent".into())
            .spawn(move || crate::agent::run_agent(cfg));
        if spawned.is_err() {
            self.agent_running = false;
            self.toast("Couldn't start the agent", "error");
        }
    }

    // =========================================================================================
    // v0.2: developer / cybersecurity tools
    // =========================================================================================

    fn start_scan(&mut self, req_id: Value, target: String, authorized: bool, paths: Vec<String>) {
        if !authorized {
            self.send(Outgoing::response_err(
                req_id,
                "Confirm you're authorized to test this target before scanning.",
            ));
            return;
        }
        if target.trim().is_empty() {
            self.send(Outgoing::response_err(req_id, "Enter a target to scan."));
            return;
        }
        let request = ScanRequest { target, authorized, paths };
        let data_dir = self.providers_dir.clone();
        let proxy = self.proxy.clone();
        let spawned = std::thread::Builder::new()
            .name("aster-scan".into())
            .spawn(move || crate::agent::run_scan(req_id, request, data_dir, proxy));
        if spawned.is_err() {
            self.toast("Couldn't start the scan", "error");
        }
    }

    /// Toggles local-only "edit as HTML" in the active web tab. This changes only the user's own
    /// rendered view; it never touches the real server or any other visitor.
    fn set_live_edit(&mut self, on: bool) {
        let Some(wv) = self.active_webview() else {
            self.toast("Open a web page to edit it", "info");
            return;
        };
        let script = devtools::live_edit_script(on);
        if wv.evaluate_script(&script).is_ok() {
            self.live_edit_on = on;
            let msg = if on {
                "Live edit on — changes stay in your view only"
            } else {
                "Live edit off"
            };
            self.toast(msg, "info");
        } else {
            self.toast("Couldn't toggle live edit on this page", "error");
        }
    }

    fn replay_flow(&mut self, id: u64) {
        let outcome = match &self.capture {
            None => Err("Capture isn't running".to_string()),
            Some(cap) => {
                let flow =
                    cap.log().lock().ok().and_then(|f| f.iter().find(|x| x.id == id).cloned());
                match flow {
                    Some(flow) => cap.replay(&flow).map(|_| ()),
                    None => Err("That request is no longer in the capture log".to_string()),
                }
            }
        };
        match outcome {
            Ok(()) => self.toast("Request replayed", "success"),
            Err(e) => self.toast(&e, "error"),
        }
    }
}

// =============================================================================================
// Helpers
// =============================================================================================

/// Maps a captured [`devtools::Flow`] to the shape the UI's network panel expects.
fn flow_to_ui(f: &devtools::Flow) -> Value {
    json!({
        "id": f.id,
        "method": f.method,
        "url": f.url,
        "host": f.host,
        "status": f.status,
        "size": f.bytes,
        "durationMs": f.ms,
        "time": f.started,
        "tunneled": f.tunneled,
    })
}

/// True for a setting whose toggle flips a preset mode to "custom".
fn is_mode_feature(key: &str) -> bool {
    matches!(key, "extensionsEnabled" | "devToolsEnabled" | "proxyEnabled" | "agentBridgeEnabled")
}

/// Serializes a Rust string as a JS string literal (JSON is a subset of ES), safe to interpolate.
fn json_str(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".to_string())
}

/// A short random hex token to guard the agent bridge.
fn gen_token() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let mut seed = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(1);
    seed ^= (&seed as *const u128) as u128;
    let mut out = String::with_capacity(32);
    for _ in 0..32 {
        // xorshift-ish; this guards a loopback-only port, it is not a crypto secret.
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        out.push(char::from_digit((seed & 0xf) as u32, 16).unwrap_or('0'));
    }
    out
}

/// Builds a [`ProviderDef`] from the UI's JSON (camelCase fields).
fn parse_provider_def(def: &Value) -> Result<ProviderDef, String> {
    serde_json::from_value(def.clone()).map_err(|e| e.to_string())
}

/// Builds a [`ProviderConfig`] from the UI's JSON; missing fields fall back to defaults.
fn parse_provider_config(config: &Value) -> ProviderConfig {
    serde_json::from_value(config.clone()).unwrap_or_default()
}

fn apply_mute(webview: &WebView, muted: bool) {
    #[cfg(windows)]
    {
        if platform::webview2::set_muted(webview, muted) {
            return;
        }
    }
    let _ = webview.evaluate_script(&content_script::mute_call(muted));
}

fn resize_direction(edge: &str) -> Option<ResizeDirection> {
    Some(match edge {
        "n" => ResizeDirection::North,
        "s" => ResizeDirection::South,
        "e" => ResizeDirection::East,
        "w" => ResizeDirection::West,
        "ne" => ResizeDirection::NorthEast,
        "nw" => ResizeDirection::NorthWest,
        "se" => ResizeDirection::SouthEast,
        "sw" => ResizeDirection::SouthWest,
        _ => return None,
    })
}

fn valid_favicon(f: &str) -> bool {
    (f.starts_with("https://") || f.starts_with("http://") || f.starts_with("data:image/"))
        && f.len() <= 128 * 1024
}

fn valid_color(c: &str) -> bool {
    !c.is_empty()
        && c.len() <= 64
        && c.chars().all(|ch| ch.is_ascii_alphanumeric() || " #(),.%-/".contains(ch))
}

fn truncate(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut cut = max;
    while !s.is_char_boundary(cut) {
        cut -= 1;
    }
    &s[..cut]
}

/// Downloads `url` (blocking; call from a worker thread).
fn fetch_bytes(url: &str, max: u64) -> Result<Vec<u8>, String> {
    let mut response = ureq::get(url)
        .header("User-Agent", concat!("Aster/", env!("CARGO_PKG_VERSION")))
        .call()
        .map_err(|e| e.to_string())?;
    let bytes = response
        .body_mut()
        .with_config()
        .limit(max)
        .read_to_vec()
        .map_err(|e| e.to_string())?;
    if bytes.is_empty() {
        return Err("empty response".into());
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers() {
        assert!(resize_direction("se").is_some());
        assert!(resize_direction("x").is_none());
        assert!(valid_color("#0a84ff"));
        assert!(valid_color("rgb(1, 2, 3)"));
        assert!(!valid_color("red;}</style><script>"));
        assert!(valid_favicon("https://a.com/f.ico"));
        assert!(!valid_favicon("javascript:alert(1)"));
        assert_eq!(truncate("héllo", 2), "h");
    }
}
