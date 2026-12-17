//! The browser UI (assets/ui) embedded in the binary and served through the `asterui` custom
//! protocol to the chrome webview.

use std::borrow::Cow;

use wry::http::{header, Request, Response, StatusCode};

/// Custom protocol name.
pub const SCHEME: &str = "asterui";

/// URL the chrome webview loads. wry maps custom protocols to `http://<scheme>.localhost/` on
/// Windows and Android (see wry's custom_protocol_workaround; with_https_scheme(false)), and to
/// `<scheme>://localhost/` on Linux/macOS.
#[cfg(any(windows, target_os = "android"))]
pub const UI_URL: &str = "http://asterui.localhost/index.html";
#[cfg(not(any(windows, target_os = "android")))]
pub const UI_URL: &str = "asterui://localhost/index.html";

/// Origin prefixes from which UI IPC messages are accepted.
#[cfg(any(windows, target_os = "android"))]
const UI_ORIGINS: &[&str] = &["http://asterui.localhost/"];
#[cfg(not(any(windows, target_os = "android")))]
const UI_ORIGINS: &[&str] = &["asterui://localhost/"];

struct Asset {
    path: &'static str,
    mime: &'static str,
    body: &'static [u8],
}

const ASSETS: &[Asset] = &[
    Asset {
        path: "index.html",
        mime: "text/html; charset=utf-8",
        body: include_bytes!("../assets/ui/index.html"),
    },
    Asset {
        path: "style.css",
        mime: "text/css; charset=utf-8",
        body: include_bytes!("../assets/ui/style.css"),
    },
    Asset {
        path: "app.js",
        mime: "text/javascript; charset=utf-8",
        body: include_bytes!("../assets/ui/app.js"),
    },
    Asset {
        path: "logo.svg",
        mime: "image/svg+xml",
        body: include_bytes!("../assets/ui/logo.svg"),
    },
    Asset {
        path: "logo.png",
        mime: "image/png",
        body: include_bytes!("../assets/ui/logo.png"),
    },
];

/// Content-Security-Policy of the UI. The UI talks to the core through `window.ipc` only, shows
/// remote favicons/images, and must never run injected script (page titles etc. are untrusted).
const CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
img-src * data: blob:; font-src 'self' data:; media-src 'self' data: blob:; connect-src 'self'; \
object-src 'none'; frame-src 'none'; base-uri 'none'; form-action 'none'";

/// True if an IPC request URL comes from the embedded UI (not from some page that ended up in
/// the chrome webview).
pub fn is_ui_origin(url: &str) -> bool {
    UI_ORIGINS.iter().any(|o| url.starts_with(o))
}

/// Custom protocol handler: `asterui://localhost/<file>`.
pub fn handle(request: Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    let path = request.uri().path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };

    match ASSETS.iter().find(|a| a.path == path) {
        Some(asset) => {
            let body = dev_override(asset.path).map(Cow::Owned).unwrap_or(Cow::Borrowed(asset.body));
            let mut builder = Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, asset.mime)
                .header(header::CACHE_CONTROL, "no-store")
                .header("X-Content-Type-Options", "nosniff");
            if asset.mime.starts_with("text/html") {
                builder = builder.header("Content-Security-Policy", CSP);
            }
            builder
                .body(body)
                .unwrap_or_else(|_| error_response(StatusCode::INTERNAL_SERVER_ERROR))
        }
        None => error_response(StatusCode::NOT_FOUND),
    }
}

/// Development aid: with `ASTER_UI_DIR=<folder>` the UI files are read from disk on every
/// request (edit + reload without rebuilding). Only the embedded file names are served.
fn dev_override(name: &str) -> Option<Vec<u8>> {
    let dir = std::env::var_os("ASTER_UI_DIR")?;
    std::fs::read(std::path::Path::new(&dir).join(name)).ok()
}

fn error_response(status: StatusCode) -> Response<Cow<'static, [u8]>> {
    let mut resp = Response::new(Cow::Borrowed(&b"not found"[..]));
    *resp.status_mut() = status;
    resp.headers_mut()
        .insert(header::CONTENT_TYPE, header::HeaderValue::from_static("text/plain"));
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    fn get(path: &str) -> Response<Cow<'static, [u8]>> {
        handle(Request::builder().uri(format!("asterui://localhost{path}")).body(vec![]).unwrap())
    }

    #[test]
    fn serves_assets_with_mime() {
        let r = get("/");
        assert_eq!(r.status(), StatusCode::OK);
        assert!(r.headers()[header::CONTENT_TYPE].to_str().unwrap().starts_with("text/html"));
        let r = get("/app.js");
        assert_eq!(r.headers()[header::CONTENT_TYPE], "text/javascript; charset=utf-8");
        assert_eq!(get("/nope.txt").status(), StatusCode::NOT_FOUND);
        assert_eq!(get("/../Cargo.toml").status(), StatusCode::NOT_FOUND);
    }

    #[test]
    fn origin_check() {
        assert!(is_ui_origin(UI_URL));
        assert!(!is_ui_origin("https://evil.example/"));
    }
}
