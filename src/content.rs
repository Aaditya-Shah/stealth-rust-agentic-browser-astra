//! Content webviews: one per awake web tab. All wry handlers here only post a [`UserEvent`];
//! the few synchronous decisions (navigation policy, download path, subresource blocking) read
//! the small shared [`EngineShared`] state, which the app keeps up to date.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use aster_storage::blocker::Blocker;
use tao::event_loop::EventLoopProxy;
use tao::window::Window;
use wry::{NewWindowResponse, PageLoadEvent, Rect, WebContext, WebView, WebViewBuilder};

use crate::content_script;
use crate::events::{Source, UserEvent};
use crate::platform::WebviewHost;

/// State read synchronously by content webview handlers (all on the main thread).
pub struct EngineShared {
    pub blocker: Blocker,
    pub tracker_blocking: Cell<bool>,
    pub https_only: Cell<bool>,
    pub downloads_dir: RefCell<PathBuf>,
    /// The content init script (built once).
    pub init_script: String,
}

impl EngineShared {
    pub fn new(tracker_blocking: bool, https_only: bool, downloads_dir: PathBuf) -> EngineShared {
        EngineShared {
            blocker: Blocker::new(),
            tracker_blocking: Cell::new(tracker_blocking),
            https_only: Cell::new(https_only),
            downloads_dir: RefCell::new(downloads_dir),
            init_script: content_script::init_script(),
        }
    }
}

/// Everything needed to create one content webview.
pub struct ContentSpec<'a> {
    pub src: Source,
    pub url: &'a str,
    pub bounds: Rect,
    pub visible: bool,
    pub zoom: f64,
    pub theme: &'a str,
    /// Host of the page currently shown in the tab (first party for the blocker).
    pub page_host: Rc<RefCell<String>>,
    /// Folder of enabled extensions, handed to WebView2 (first content webview only).
    pub extensions_path: Option<PathBuf>,
    /// The WebView2 environment of the chrome webview: all webviews must share one environment
    /// (identical options, same user data folder).
    #[cfg(windows)]
    pub environment: webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Environment,
}

/// What a navigation handler decided.
#[derive(Debug, PartialEq, Eq)]
enum NavDecision {
    Allow,
    UpgradeToHttps(String),
    BlockTracker,
    Refuse,
}

fn decide_navigation(url: &str, shared: &EngineShared, page_host: &str) -> NavDecision {
    let scheme = url.split(':').next().unwrap_or("").to_ascii_lowercase();
    match scheme.as_str() {
        "http" | "https" | "ws" | "wss" => {
            if scheme == "http" && shared.https_only.get() && !is_local_url(url) {
                return NavDecision::UpgradeToHttps(format!("https{}", &url[4..]));
            }
            if shared.tracker_blocking.get() {
                let first_party = if page_host.is_empty() { None } else { Some(page_host) };
                if shared.blocker.should_block(url, first_party) {
                    return NavDecision::BlockTracker;
                }
            }
            NavDecision::Allow
        }
        "about" | "data" | "blob" | "file" => NavDecision::Allow,
        _ => NavDecision::Refuse,
    }
}

/// localhost / loopback / private names are exempt from the HTTPS-only upgrade.
pub fn is_local_url(url: &str) -> bool {
    let Ok(u) = url::Url::parse(url) else { return false };
    match u.host() {
        Some(url::Host::Domain(d)) => {
            d == "localhost" || d.ends_with(".localhost") || d.ends_with(".local") || !d.contains('.')
        }
        Some(url::Host::Ipv4(ip)) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => true,
    }
}

/// Builds a content webview for `spec`.
pub fn build_content_webview(
    window: &Window,
    host: &WebviewHost,
    context: &mut WebContext,
    shared: &Rc<EngineShared>,
    proxy: &EventLoopProxy<UserEvent>,
    spec: ContentSpec<'_>,
) -> wry::Result<WebView> {
    let src = spec.src;

    let ipc_proxy = proxy.clone();
    let nav_proxy = proxy.clone();
    let load_proxy = proxy.clone();
    let title_proxy = proxy.clone();
    let window_proxy = proxy.clone();
    let dl_start_proxy = proxy.clone();
    let dl_done_proxy = proxy.clone();
    let nav_shared = shared.clone();
    let dl_shared = shared.clone();
    let nav_host = spec.page_host.clone();

    let builder = WebViewBuilder::new_with_web_context(context)
        .with_url(spec.url)
        .with_bounds(spec.bounds)
        .with_visible(spec.visible)
        .with_focused(spec.visible)
        .with_devtools(true)
        .with_clipboard(true)
        .with_hotkeys_zoom(false)
        .with_autoplay(true)
        .with_initialization_script(shared.init_script.as_str())
        .with_ipc_handler(move |req| {
            let body = req.into_body();
            let _ = ipc_proxy.send_event(UserEvent::ContentIpc { src, body });
        })
        .with_navigation_handler(move |url| {
            let decision = decide_navigation(&url, &nav_shared, nav_host.borrow().as_str());
            match decision {
                NavDecision::Allow => true,
                NavDecision::UpgradeToHttps(https) => {
                    let _ = nav_proxy.send_event(UserEvent::UpgradeToHttps { src, url: https });
                    false
                }
                NavDecision::BlockTracker => {
                    let _ = nav_proxy.send_event(UserEvent::NavigationBlocked { src, url });
                    false
                }
                NavDecision::Refuse => {
                    let _ = nav_proxy.send_event(UserEvent::NavigationRefused { src, url });
                    false
                }
            }
        })
        .with_on_page_load_handler(move |event, url| {
            let finished = matches!(event, PageLoadEvent::Finished);
            let _ = load_proxy.send_event(UserEvent::PageLoad { src, url, finished });
        })
        .with_document_title_changed_handler(move |title| {
            let _ = title_proxy.send_event(UserEvent::TitleChanged { src, title });
        })
        .with_new_window_req_handler(move |url, _features| {
            // Popups / target=_blank open as a new tab instead of a native window.
            if !url.is_empty() && url != "about:blank" {
                let _ = window_proxy.send_event(UserEvent::NewWindow { src, url });
            }
            NewWindowResponse::Deny
        })
        .with_download_started_handler(move |url, path| {
            let dir = dl_shared.downloads_dir.borrow().clone();
            if let Err(e) = std::fs::create_dir_all(&dir) {
                eprintln!("[aster] cannot create downloads folder {}: {e}", dir.display());
            }
            let name = download_file_name(&url, path);
            let target = unique_path(&dir, &name);
            *path = target.clone();
            let _ = dl_start_proxy.send_event(UserEvent::DownloadStarted { url, path: target });
            true
        })
        .with_download_completed_handler(move |url, path, success| {
            let _ = dl_done_proxy.send_event(UserEvent::DownloadFinished { url, path, success });
        });

    #[cfg(windows)]
    let builder = {
        use wry::WebViewBuilderExtWindows;
        let mut b = builder
            .with_environment(spec.environment.clone())
            .with_browser_extensions_enabled(true)
            .with_https_scheme(false)
            .with_theme(crate::platform::wry_theme(spec.theme))
            .with_default_context_menus(true)
            .with_browser_accelerator_keys(true);
        if let Some(path) = &spec.extensions_path {
            b = b.with_extensions_path(path.clone());
        }
        b
    };
    #[cfg(not(windows))]
    let _ = (&spec.theme, &spec.extensions_path);

    let webview = host.build(window, builder)?;

    #[cfg(target_os = "linux")]
    crate::platform::download_unsupported_responses(&webview);

    if (spec.zoom - 1.0).abs() > f64::EPSILON {
        let _ = webview.zoom(spec.zoom);
    }

    #[cfg(windows)]
    if let Err(e) = crate::platform::webview2::install_request_blocker(
        &webview,
        src,
        spec.page_host.clone(),
        shared.clone(),
        proxy.clone(),
    ) {
        eprintln!("[aster] subresource blocking unavailable: {e}");
    }
    // Linux (WebKitGTK): wry exposes no per-request interception for the UI process, so only
    // navigations (top-level and, since WebKit asks the policy for frames too, iframes) are
    // blocked by the navigation handler above; scripts/images/XHR to tracker hosts still load.

    Ok(webview)
}

/// File name for a download: the engine's suggestion, else the last URL path segment.
fn download_file_name(url: &str, suggested: &Path) -> String {
    let from_suggestion = suggested
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .filter(|n| !n.trim().is_empty());
    let from_url = || {
        url::Url::parse(url).ok().and_then(|u| {
            u.path_segments()
                .and_then(|mut s| s.next_back().map(str::to_string))
                .filter(|s| !s.is_empty())
        })
    };
    let raw = from_suggestion.or_else(from_url).unwrap_or_else(|| "download".to_string());
    sanitize_file_name(&raw)
}

/// Removes characters that are invalid in file names on any supported OS.
pub fn sanitize_file_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let cleaned = cleaned.trim().trim_matches('.').to_string();
    if cleaned.is_empty() {
        "download".to_string()
    } else {
        cleaned
    }
}

/// `dir/name`, or `dir/name (1).ext`, `dir/name (2).ext`... if taken.
pub fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    (1..10_000)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(|p| !p.exists())
        .unwrap_or(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn navigation_policy() {
        let shared = EngineShared::new(true, true, PathBuf::from("."));
        assert_eq!(
            decide_navigation("http://example.com/a", &shared, ""),
            NavDecision::UpgradeToHttps("https://example.com/a".into())
        );
        assert_eq!(decide_navigation("http://localhost:3000/", &shared, ""), NavDecision::Allow);
        assert_eq!(decide_navigation("https://example.com/", &shared, ""), NavDecision::Allow);
        assert_eq!(decide_navigation("mailto:a@b.c", &shared, ""), NavDecision::Refuse);
        assert_eq!(decide_navigation("aster://settings", &shared, ""), NavDecision::Refuse);
        assert_eq!(decide_navigation("about:blank", &shared, ""), NavDecision::Allow);
        shared.https_only.set(false);
        assert_eq!(decide_navigation("http://example.com/", &shared, ""), NavDecision::Allow);
    }

    #[test]
    fn local_urls() {
        assert!(is_local_url("http://localhost:8080/"));
        assert!(is_local_url("http://192.168.1.4/"));
        assert!(is_local_url("http://nas/"));
        assert!(!is_local_url("http://example.com/"));
    }

    #[test]
    fn file_names() {
        assert_eq!(sanitize_file_name("a/b:c?.txt"), "a_b_c_.txt");
        assert_eq!(sanitize_file_name(".."), "download");
        assert_eq!(download_file_name("https://x.com/files/report.pdf?x=1", Path::new("")), "report.pdf");
        let dir = std::env::temp_dir().join(format!("aster-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("f.txt"), b"x").unwrap();
        assert_eq!(unique_path(&dir, "f.txt"), dir.join("f (1).txt"));
        assert_eq!(unique_path(&dir, "g.txt"), dir.join("g.txt"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
