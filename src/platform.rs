//! Platform specific glue: profile folder, window icon, hosting child webviews, theme,
//! opening files, relaunching, and the WebView2-only features (subresource blocking, native
//! mute, extension pruning).

use std::path::{Path, PathBuf};

use tao::window::{Icon, Window};
use wry::{Rect, WebView, WebViewBuilder};

/// Value of `State.platform`.
#[cfg(windows)]
pub const PLATFORM: &str = "windows";
#[cfg(target_os = "android")]
pub const PLATFORM: &str = "android";
#[cfg(target_os = "macos")]
pub const PLATFORM: &str = "macos";
#[cfg(not(any(windows, target_os = "android", target_os = "macos")))]
pub const PLATFORM: &str = "linux";

/// Command line flag passed to the relaunched process (restartBrowser).
pub const RELAUNCH_FLAG: &str = "--aster-relaunch";

/// Whether the web engine of this platform can load Chrome extensions.
pub const ENGINE_SUPPORTS_EXTENSIONS: bool = cfg!(windows);

pub fn engine_extension_notes() -> &'static str {
    if cfg!(windows) {
        "Microsoft Edge WebView2 loads unpacked Chrome extensions (Manifest V2/V3). Popups, \
         toolbar actions and some chrome.* APIs are limited; content scripts, background \
         service workers and declarativeNetRequest work. Changes apply after a restart."
    } else {
        "WebKitGTK cannot run Chrome extensions. Extensions can be installed and managed here \
         and will load when the same profile is used on Windows."
    }
}

/// Profile folder: `<local data>/Aster`, or `./aster-data` when there is no such folder.
pub fn profile_dir() -> PathBuf {
    let dir = dirs::data_local_dir()
        .map(|d| d.join("Aster"))
        .unwrap_or_else(|| PathBuf::from("aster-data"));
    if let Err(e) = std::fs::create_dir_all(&dir) {
        eprintln!("[aster] cannot create profile folder {}: {e}", dir.display());
        let fallback = PathBuf::from("aster-data");
        let _ = std::fs::create_dir_all(&fallback);
        return fallback;
    }
    dir
}

// ---------------------------------------------------------------------------------------------
// Window icon
// ---------------------------------------------------------------------------------------------

/// Brand icon embedded at build time (also used on Linux, where there is no resource).
const ICON_PNG: &[u8] = include_bytes!("../assets/brand/aster-icon-master.png");

/// Window icon. On Windows the multi-size icon resource embedded by build.rs (id 1) is used
/// when present; otherwise the embedded master PNG.
pub fn window_icon() -> Option<Icon> {
    #[cfg(windows)]
    {
        use tao::platform::windows::IconExtWindows;
        if let Ok(icon) = Icon::from_resource(1, None) {
            return Some(icon);
        }
    }
    let (rgba, w, h) = decode_png_rgba(ICON_PNG)?;
    Icon::from_rgba(rgba, w, h).ok()
}

/// Decodes a PNG into RGBA8.
pub fn decode_png_rgba(bytes: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    buf.truncate(info.buffer_size());
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => buf.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => {
            buf.chunks_exact(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect()
        }
        png::ColorType::Grayscale => buf.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return None,
    };
    Some((rgba, info.width, info.height))
}

// ---------------------------------------------------------------------------------------------
// Hosting child webviews
// ---------------------------------------------------------------------------------------------

/// Where child webviews are created. On Windows they are child windows of the tao window
/// (`build_as_child`). On Linux they live in a `gtk::Fixed` inside the tao window, which works on
/// both X11 and Wayland (wry's X11-only `build_as_child` would not); the Fixed sits in a
/// scrolled window with EXTERNAL policies so the children's size requests never stop the window
/// from shrinking.
pub struct WebviewHost {
    #[cfg(target_os = "linux")]
    fixed: gtk::Fixed,
}

impl WebviewHost {
    pub fn new(window: &Window) -> WebviewHost {
        #[cfg(target_os = "linux")]
        {
            use gtk::prelude::*;
            use tao::platform::unix::WindowExtUnix;
            let fixed = gtk::Fixed::new();
            let scrolled = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
            scrolled.set_policy(gtk::PolicyType::External, gtk::PolicyType::External);
            scrolled.set_shadow_type(gtk::ShadowType::None);
            scrolled.add(&fixed);
            if let Some(vbox) = window.default_vbox() {
                vbox.pack_start(&scrolled, true, true, 0);
            }
            scrolled.show_all();
            WebviewHost { fixed }
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = window;
            WebviewHost {}
        }
    }

    /// Builds a child webview.
    pub fn build(&self, window: &Window, builder: WebViewBuilder<'_>) -> wry::Result<WebView> {
        #[cfg(target_os = "linux")]
        {
            use wry::WebViewBuilderExtUnix;
            let _ = window;
            builder.build_gtk(&self.fixed)
        }
        #[cfg(not(target_os = "linux"))]
        {
            builder.build_as_child(window)
        }
    }
}

/// Logical rect helper.
pub fn logical_rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect {
        position: wry::dpi::LogicalPosition::new(x, y).into(),
        size: wry::dpi::LogicalSize::new(w.max(0.0), h.max(0.0)).into(),
    }
}

/// Makes the chrome webview's container window clip its siblings so it never paints over the
/// content webviews stacked above it.
pub fn prepare_chrome_webview(webview: &WebView) {
    #[cfg(windows)]
    {
        use windows::Win32::UI::WindowsAndMessaging::{
            GetWindowLongPtrW, SetWindowLongPtrW, GWL_STYLE, WS_CLIPSIBLINGS,
        };
        use wry::WebViewExtWindows;
        let hwnd = webview.hwnd();
        unsafe {
            let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
            SetWindowLongPtrW(hwnd, GWL_STYLE, style | WS_CLIPSIBLINGS.0 as isize);
        }
    }
    #[cfg(not(windows))]
    let _ = webview;
}

/// WebKitGTK ignores responses whose MIME type it can't display (e.g. application/zip) unless
/// they are attachments; browsers download them instead. Error responses (a 404 page, a proxy
/// refusal...) are never saved as files.
#[cfg(target_os = "linux")]
pub fn download_unsupported_responses(webview: &WebView) {
    use gtk::glib::prelude::Cast;
    use webkit2gtk::{PolicyDecisionExt, ResponsePolicyDecisionExt, URIResponseExt, WebViewExt};
    use webkit2gtk::{PolicyDecisionType, ResponsePolicyDecision};
    use wry::WebViewExtUnix;

    webview.webview().connect_decide_policy(|_, decision, kind| {
        if kind != PolicyDecisionType::Response {
            return false;
        }
        let Some(response) = decision.downcast_ref::<ResponsePolicyDecision>() else {
            return false;
        };
        // 0 = no HTTP status (data:, blob:, file:).
        let status = response.response().map(|r| r.status_code()).unwrap_or(0);
        if response.is_mime_type_supported() || status >= 400 {
            return false;
        }
        decision.download();
        true
    });
}

/// Shows a native "choose folder" / "choose file" dialog over `window` without blocking the
/// event loop; `done` receives the chosen path (None when cancelled).
///
/// rfd's Linux backends (xdg portal over D-Bus, then `zenity`) silently return None where
/// neither exists, so the button did nothing. GTK is already running here, and
/// `FileChooserNative` uses the portal when there is one and a GTK dialog otherwise.
#[cfg(target_os = "linux")]
pub fn pick_path(
    window: &Window,
    folder: bool,
    title: &str,
    filter: Option<(&str, &str)>,
    done: impl FnOnce(Option<PathBuf>) + 'static,
) {
    use gtk::prelude::{FileChooserExt, NativeDialogExt};
    use gtk::{FileChooserAction, FileChooserNative, FileFilter, ResponseType};
    use std::cell::RefCell;
    use tao::platform::unix::WindowExtUnix;

    thread_local! {
        // The dialog is not a widget, so nothing else keeps it alive while it is shown.
        static OPEN: RefCell<Option<FileChooserNative>> = const { RefCell::new(None) };
    }
    if OPEN.with(|o| o.borrow().is_some()) {
        return; // one picker at a time
    }
    let action = if folder { FileChooserAction::SelectFolder } else { FileChooserAction::Open };
    let dialog = FileChooserNative::new(
        Some(title),
        Some(window.gtk_window()),
        action,
        Some("Open"),
        Some("Cancel"),
    );
    dialog.set_modal(true);
    if let Some((name, pattern)) = filter {
        let f = FileFilter::new();
        f.set_name(Some(name));
        f.add_pattern(pattern);
        dialog.add_filter(f);
    }
    let done = RefCell::new(Some(done));
    dialog.connect_response(move |d, response| {
        let path = if response == ResponseType::Accept { d.filename() } else { None };
        if let Some(done) = done.borrow_mut().take() {
            done(path);
        }
        OPEN.with(|o| o.borrow_mut().take());
    });
    dialog.show();
    OPEN.with(|o| *o.borrow_mut() = Some(dialog));
}

/// tao's GTK backend implements `ControlFlow::WaitUntil` by blocking in GTK until the next
/// event, so an idle window would never reach its deadline (sleep timer, session save).
/// A cheap periodic GLib timeout wakes the loop so deadlines are honoured.
pub fn install_loop_wakeup() {
    #[cfg(target_os = "linux")]
    {
        gtk::glib::timeout_add_local(std::time::Duration::from_millis(1000), || {
            gtk::glib::ControlFlow::Continue
        });
    }
}

// ---------------------------------------------------------------------------------------------
// Theme
// ---------------------------------------------------------------------------------------------

#[cfg(windows)]
pub fn wry_theme(theme: &str) -> wry::Theme {
    match theme {
        "dark" => wry::Theme::Dark,
        "light" => wry::Theme::Light,
        _ => wry::Theme::Auto,
    }
}

pub fn tao_theme(theme: &str) -> Option<tao::window::Theme> {
    match theme {
        "dark" => Some(tao::window::Theme::Dark),
        "light" => Some(tao::window::Theme::Light),
        _ => None,
    }
}

/// Applies the color scheme (prefers-color-scheme) to an existing webview where supported.
pub fn apply_webview_theme(webview: &WebView, theme: &str) {
    #[cfg(windows)]
    {
        use wry::WebViewExtWindows;
        if let Err(e) = webview.set_theme(wry_theme(theme)) {
            crate::debug_log(&format!("set_theme failed: {e}"));
        }
    }
    #[cfg(not(windows))]
    let _ = (webview, theme);
}

// ---------------------------------------------------------------------------------------------
// Files
// ---------------------------------------------------------------------------------------------

pub fn open_path(path: &Path) -> Result<(), String> {
    opener::open(path).map_err(|e| e.to_string())
}

/// Shows a file in the system file manager (selecting it where the platform allows).
pub fn reveal_path(path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // explorer.exe parses its own command line: `/select,"<path>"` must be passed raw.
        let arg = format!("/select,\"{}\"", path.display());
        std::process::Command::new("explorer.exe")
            .raw_arg(arg)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    #[cfg(not(windows))]
    {
        let dir = if path.is_dir() { path } else { path.parent().unwrap_or(path) };
        opener::open(dir).map_err(|e| e.to_string())
    }
}

/// Starts a new instance of the browser (used by restartBrowser). The new process waits a
/// moment at startup so the old web engine processes can release the profile.
pub fn relaunch() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let args: Vec<String> = std::env::args().skip(1).filter(|a| a != RELAUNCH_FLAG).collect();
    std::process::Command::new(exe)
        .args(args)
        .arg(RELAUNCH_FLAG)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------------------------
// WebView2-only features
// ---------------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    #[test]
    fn brand_icon_decodes() {
        let (rgba, w, h) = super::decode_png_rgba(super::ICON_PNG).expect("decodes");
        assert_eq!(rgba.len(), (w * h * 4) as usize);
        assert!(w >= 16 && h >= 16);
    }
}

#[cfg(windows)]
pub mod webview2 {
    use std::cell::RefCell;
    use std::rc::Rc;

    use tao::event_loop::EventLoopProxy;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2Profile7, ICoreWebView2_13, ICoreWebView2_22, ICoreWebView2_8,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL, COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
    };
    use webview2_com::{
        BrowserExtensionRemoveCompletedHandler, ProfileGetBrowserExtensionsCompletedHandler,
        WebResourceRequestedEventHandler,
    };
    use windows::core::{Interface, HSTRING, PWSTR};
    use wry::{WebView, WebViewExtWindows};

    use crate::content::EngineShared;
    use crate::events::{Source, UserEvent};

    /// Real subresource blocking: every request of the page (scripts, images, XHR/fetch,
    /// iframes, websockets...) goes through WebResourceRequested; requests the blocker flags
    /// are answered with an empty 403 before they leave the machine.
    pub fn install_request_blocker(
        webview: &WebView,
        src: Source,
        page_host: Rc<RefCell<String>>,
        shared: Rc<EngineShared>,
        proxy: EventLoopProxy<UserEvent>,
    ) -> windows::core::Result<()> {
        let core = webview.webview();
        let env = webview.environment();
        unsafe {
            let filter = HSTRING::from("*");
            // With source kinds (runtime 1.0.2420+) requests made by iframes and workers are
            // intercepted too; older runtimes only report the main document's requests.
            match core.cast::<ICoreWebView2_22>() {
                Ok(core22) => core22.AddWebResourceRequestedFilterWithRequestSourceKinds(
                    &filter,
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                    COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
                )?,
                Err(_) => {
                    core.AddWebResourceRequestedFilter(&filter, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?
                }
            }
            let handler = WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                if !shared.tracker_blocking.get() {
                    return Ok(());
                }
                let request = args.Request()?;
                let mut uri = PWSTR::null();
                request.Uri(&mut uri)?;
                let uri = webview2_com::take_pwstr(uri);
                if !(uri.starts_with("https:")
                    || uri.starts_with("http:")
                    || uri.starts_with("wss:")
                    || uri.starts_with("ws:"))
                {
                    return Ok(());
                }
                let blocked = {
                    let host = page_host.borrow();
                    let first_party = if host.is_empty() { None } else { Some(host.as_str()) };
                    shared.blocker.should_block(&uri, first_party)
                };
                if blocked {
                    let response = env.CreateWebResourceResponse(
                        None,
                        403,
                        &HSTRING::from("Blocked by Aster"),
                        &HSTRING::from("Content-Type: text/plain"),
                    )?;
                    args.SetResponse(&response)?;
                    let _ = proxy.send_event(UserEvent::SubresourceBlocked { src });
                }
                Ok(())
            }));
            let mut token = 0i64;
            core.add_WebResourceRequested(&handler, &mut token)?;
        }
        Ok(())
    }

    /// Native mute (covers cross-origin iframes and WebAudio).
    pub fn set_muted(webview: &WebView, muted: bool) -> bool {
        let core = webview.webview();
        unsafe {
            match core.cast::<ICoreWebView2_8>() {
                Ok(c8) => c8.SetIsMuted(muted).is_ok(),
                Err(_) => false,
            }
        }
    }

    /// Removes extensions the profile still has from an earlier run but which are no longer
    /// enabled (WebView2 persists added extensions in the profile). An installed extension is
    /// kept when its id or its name matches an enabled one.
    pub fn prune_extensions(webview: &WebView, keep_ids: Vec<String>, keep_names: Vec<String>) {
        // Unresolved i18n names can't be compared with what WebView2 reports: don't risk
        // removing an enabled extension.
        if keep_names.iter().any(|n| n.starts_with("__MSG_")) {
            return;
        }
        let core = webview.webview();
        let result: windows::core::Result<()> = unsafe {
            (|| {
                let profile = core.cast::<ICoreWebView2_13>()?.Profile()?.cast::<ICoreWebView2Profile7>()?;
                profile.GetBrowserExtensions(&ProfileGetBrowserExtensionsCompletedHandler::create(
                    Box::new(move |hr, list| {
                        hr?;
                        let Some(list) = list else { return Ok(()) };
                        let mut count = 0u32;
                        list.Count(&mut count)?;
                        for i in 0..count {
                            let ext = list.GetValueAtIndex(i)?;
                            let mut name = PWSTR::null();
                            ext.Name(&mut name)?;
                            let name = webview2_com::take_pwstr(name);
                            let mut id = PWSTR::null();
                            ext.Id(&mut id)?;
                            let id = webview2_com::take_pwstr(id);
                            if !keep_ids.contains(&id) && !keep_names.contains(&name) {
                                crate::debug_log(&format!("removing stale extension {name}"));
                                ext.Remove(&BrowserExtensionRemoveCompletedHandler::create(
                                    Box::new(|_| Ok(())),
                                ))?;
                            }
                        }
                        Ok(())
                    }),
                ))
            })()
        };
        if let Err(e) = result {
            crate::debug_log(&format!("prune_extensions: {e}"));
        }
    }
}
