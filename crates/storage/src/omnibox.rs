//! Turns what the user typed in the address bar into a URL.

use url::Url;

/// Known search engines: `(id, display name)`. The id is what `Settings::search_engine` holds.
pub const SEARCH_ENGINES: &[(&str, &str)] = &[
    ("google", "Google"),
    ("duckduckgo", "DuckDuckGo"),
    ("bing", "Bing"),
    ("brave", "Brave Search"),
    ("startpage", "Startpage"),
    ("ecosia", "Ecosia"),
];

/// True if `id` is one of [`SEARCH_ENGINES`].
pub fn is_known_engine(id: &str) -> bool {
    SEARCH_ENGINES.iter().any(|(e, _)| *e == id)
}

/// What an empty address bar resolves to.
pub const NEW_TAB_URL: &str = "aster://newtab";

/// Common file extensions / language names that are not real TLDs (or are far more likely to be
/// meant as a search): `node.js`, `main.rs`, `notes.txt` are searches, not URLs.
const NOT_TLDS: &[&str] = &[
    "js", "mjs", "cjs", "jsx", "ts", "tsx", "py", "rs", "rb", "txt", "exe", "dll", "json", "cpp",
    "hpp", "cc", "h", "c", "java", "kt", "kts", "cs", "php", "pl", "sh", "bat", "ps1", "jpg",
    "jpeg", "png", "gif", "svg", "webp", "bmp", "ico", "pdf", "doc", "docx", "xls", "xlsx", "ppt",
    "pptx", "csv", "yaml", "yml", "toml", "lock", "log", "ini", "cfg", "conf", "html", "htm",
    "css", "scss", "sass", "less", "vue", "svelte", "swift", "go", "lua", "mp3", "mp4", "wav",
    "flac", "ogg", "mkv", "avi", "iso", "tar", "gz", "tgz", "bz2", "xz", "rar", "7z", "dmg", "apk",
    "msi", "deb", "rpm", "jar", "wasm", "sql", "db", "bak", "tmp", "old", "orig",
];

/// "example.com" -> "https://example.com/", "foo bar" -> search URL, "localhost:3000" -> http,
/// "aster://settings" stays as-is, "about:blank" stays as-is.
///
/// Rules:
/// - empty input -> [`NEW_TAB_URL`]; a leading `?` forces a search (`?example.com`).
/// - explicit schemes: `http(s)://`, `ws(s)://`, `ftp://`, `file:` are normalized with the URL
///   parser; `aster:` and `about:` are kept (lowercased page name); `data:`, `blob:`,
///   `view-source:`, `mailto:`, `tel:` are passed through; `javascript:` is always a search.
/// - text containing whitespace is a search.
/// - `localhost`, `*.localhost`, IPv4 and `[IPv6]` hosts (optional port/path) get `http://`.
/// - a dotted host name with a plausible TLD gets `https://`; a single word without a dot,
///   `user@host` and `name.ext` with a file-extension "TLD" (`node.js`) are searches.
pub fn resolve_input(input: &str, search_engine: &str) -> String {
    let s = input.trim();
    if s.is_empty() {
        return NEW_TAB_URL.to_string();
    }
    if let Some(q) = s.strip_prefix('?') {
        return search_url(q, search_engine);
    }
    classify(s).unwrap_or_else(|| search_url(s, search_engine))
}

/// True if [`resolve_input`] would navigate to `input` rather than search for it.
pub fn looks_like_url(input: &str) -> bool {
    let s = input.trim();
    !s.is_empty() && !s.starts_with('?') && classify(s).is_some()
}

/// Search URL template for an engine id (see Settings::search_engine).
/// Unknown engines fall back to Google. The query is form-urlencoded (`a b&c` -> `a+b%26c`).
pub fn search_url(query: &str, search_engine: &str) -> String {
    let base = match search_engine.trim().to_ascii_lowercase().as_str() {
        "duckduckgo" => "https://duckduckgo.com/?q=",
        "bing" => "https://www.bing.com/search?q=",
        "brave" => "https://search.brave.com/search?q=",
        "startpage" => "https://www.startpage.com/sp/search?query=",
        "ecosia" => "https://www.ecosia.org/search?q=",
        _ => "https://www.google.com/search?q=",
    };
    let encoded: String = url::form_urlencoded::byte_serialize(query.trim().as_bytes()).collect();
    format!("{base}{encoded}")
}

/// Short display form for the address bar: "https://www.example.com/a?b" -> "example.com".
///
/// Web URLs show their host (without `www.`, with a non-default port); IDN hosts stay in
/// punycode (anti-spoofing). `file:` URLs show their path; other URLs (`aster://settings`,
/// `about:blank`, `data:`...) are returned unchanged.
pub fn display_host(url: &str) -> String {
    let s = url.trim();
    if let Ok(u) = Url::parse(s) {
        match u.scheme() {
            "http" | "https" | "ws" | "wss" | "ftp" => {
                if let Some(host) = u.host_str() {
                    let host = strip_www(host);
                    return match u.port() {
                        Some(p) => format!("{host}:{p}"),
                        None => host.to_string(),
                    };
                }
            }
            "file" => {
                let path = u.to_file_path().ok().map(|p| p.display().to_string());
                return path.unwrap_or_else(|| u.path().to_string());
            }
            _ => return s.to_string(),
        }
    }
    // Not parseable: best effort manual strip.
    let rest = s.split_once("://").map_or(s, |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    strip_www(host).to_ascii_lowercase()
}

fn strip_www(host: &str) -> &str {
    match host.get(..4) {
        Some(p) if p.eq_ignore_ascii_case("www.") && host.len() > 4 => &host[4..],
        _ => host,
    }
}

/// Returns the URL to navigate to, or `None` if the input should be searched.
fn classify(s: &str) -> Option<String> {
    if let Some(colon) = s.find(':') {
        let scheme = &s[..colon];
        let rest = &s[colon + 1..];
        if is_scheme(scheme) {
            match scheme.to_ascii_lowercase().as_str() {
                "aster" => return normalize_internal("aster", rest),
                "about" => return normalize_internal("about", rest),
                "http" | "https" | "ws" | "wss" | "ftp" => {
                    if s.chars().any(char::is_whitespace) && !rest.starts_with("//") {
                        return None;
                    }
                    let u = Url::parse(s).ok()?;
                    return u
                        .host_str()
                        .filter(|h| !h.is_empty())
                        .map(|_| u.to_string());
                }
                "file" => {
                    return Some(Url::parse(s).map_or_else(|_| s.to_string(), |u| u.to_string()))
                }
                "data" | "blob" | "view-source" | "mailto" | "tel" => return Some(s.to_string()),
                "javascript" | "vbscript" => return None,
                _ => {} // e.g. "localhost:3000", "example.com:8080", "foo:bar" — handled below
            }
        }
    }
    if s.chars().any(char::is_whitespace) {
        return None;
    }
    let end = s.find(['/', '?', '#']).unwrap_or(s.len());
    let authority = &s[..end];
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let (host, port) = split_host_port(authority)?;
    if let Some(p) = port {
        if p.is_empty()
            || !p.bytes().all(|b| b.is_ascii_digit())
            || p.parse::<u16>().map_or(true, |n| n == 0)
        {
            return None;
        }
    }
    let host_trim = host.trim_end_matches('.');
    let lower = host_trim.to_ascii_lowercase();
    let scheme = if lower == "localhost"
        || lower.ends_with(".localhost")
        || is_ipv4(host_trim)
        || is_ipv6_literal(host_trim)
    {
        "http"
    } else if is_domain(host_trim, port.is_some()) {
        "https"
    } else {
        return None;
    };
    let u = Url::parse(&format!("{scheme}://{s}")).ok()?;
    u.host_str()
        .filter(|h| !h.is_empty())
        .map(|_| u.to_string())
}

fn is_scheme(s: &str) -> bool {
    let mut chars = s.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

/// `aster:settings`, `aster://Settings/` -> `aster://settings`; `about:Blank` -> `about:blank`.
fn normalize_internal(scheme: &str, rest: &str) -> Option<String> {
    if rest.chars().any(char::is_whitespace) {
        return None;
    }
    let body = if scheme == "aster" {
        rest.trim_start_matches('/')
    } else {
        rest
    };
    let split = body.find(['?', '#']).unwrap_or(body.len());
    let page = body[..split].trim_end_matches('/').to_ascii_lowercase();
    let tail = &body[split..];
    if page.is_empty() && scheme == "aster" {
        return Some(NEW_TAB_URL.to_string());
    }
    Some(match scheme {
        "aster" => format!("aster://{page}{tail}"),
        _ => format!("{scheme}:{page}{tail}"),
    })
}

/// Splits `host[:port]` / `[v6][:port]`. Returns `None` for malformed brackets.
fn split_host_port(authority: &str) -> Option<(&str, Option<&str>)> {
    if authority.starts_with('[') {
        let close = authority.find(']')?;
        let host = &authority[..=close];
        let after = &authority[close + 1..];
        return match after.strip_prefix(':') {
            Some(p) => Some((host, Some(p))),
            None if after.is_empty() => Some((host, None)),
            None => None,
        };
    }
    match authority.split_once(':') {
        Some((h, p)) => Some((h, Some(p))),
        None => Some((authority, None)),
    }
}

fn is_ipv4(host: &str) -> bool {
    let parts: Vec<&str> = host.split('.').collect();
    parts.len() == 4
        && parts.iter().all(|p| {
            !p.is_empty()
                && p.len() <= 3
                && p.bytes().all(|b| b.is_ascii_digit())
                && p.parse::<u16>().is_ok_and(|n| n <= 255)
        })
}

fn is_ipv6_literal(host: &str) -> bool {
    host.len() > 2
        && host.starts_with('[')
        && host.ends_with(']')
        && host[1..host.len() - 1]
            .parse::<std::net::Ipv6Addr>()
            .is_ok()
}

/// A dotted host name with valid labels and a plausible TLD.
fn is_domain(host: &str, has_port: bool) -> bool {
    if host.len() > 253 || !host.contains('.') {
        return false;
    }
    let labels: Vec<&str> = host.split('.').collect();
    let label_ok = |l: &&str| {
        !l.is_empty()
            && l.len() <= 63
            && !l.starts_with('-')
            && !l.ends_with('-')
            && l.chars()
                .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
    };
    if !labels.iter().all(label_ok) {
        return false;
    }
    let tld = labels[labels.len() - 1];
    let tld_lower = tld.to_lowercase();
    let tld_ok = tld_lower.starts_with("xn--")
        || (tld.chars().count() >= 2 && tld.chars().all(char::is_alphabetic));
    if !tld_ok {
        return false;
    }
    has_port || !NOT_TLDS.contains(&tld_lower.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(s: &str) -> String {
        resolve_input(s, "google")
    }
    fn g(q: &str) -> String {
        format!("https://www.google.com/search?q={q}")
    }

    #[test]
    fn domains_get_https() {
        assert_eq!(r("example.com"), "https://example.com/");
        assert_eq!(r("  Example.COM  "), "https://example.com/");
        assert_eq!(r("www.example.com"), "https://www.example.com/");
        assert_eq!(
            r("sub.example.co.uk/path"),
            "https://sub.example.co.uk/path"
        );
        assert_eq!(r("example.com/a?b=c#d"), "https://example.com/a?b=c#d");
        assert_eq!(r("example.com:8443"), "https://example.com:8443/");
        assert_eq!(r("github.io"), "https://github.io/");
        assert_eq!(r("my-site.dev/docs"), "https://my-site.dev/docs");
        assert_eq!(r("example.com."), "https://example.com./");
        // IDN gets punycoded by the URL parser.
        assert_eq!(r("bücher.de"), "https://xn--bcher-kva.de/");
    }

    #[test]
    fn local_hosts_get_http() {
        assert_eq!(r("localhost"), "http://localhost/");
        assert_eq!(r("localhost:3000"), "http://localhost:3000/");
        assert_eq!(r("LOCALHOST:8080/api"), "http://localhost:8080/api");
        assert_eq!(r("app.localhost"), "http://app.localhost/");
        assert_eq!(r("127.0.0.1"), "http://127.0.0.1/");
        assert_eq!(r("192.168.1.1:8080"), "http://192.168.1.1:8080/");
        assert_eq!(r("10.0.0.5/admin"), "http://10.0.0.5/admin");
        assert_eq!(r("[::1]:8080"), "http://[::1]:8080/");
    }

    #[test]
    fn explicit_schemes() {
        assert_eq!(r("http://example.com"), "http://example.com/");
        assert_eq!(r("HTTPS://Example.com/A"), "https://example.com/A");
        assert_eq!(r("https://example.com/a b"), "https://example.com/a%20b");
        assert_eq!(r("file:///home/user/a.html"), "file:///home/user/a.html");
        assert_eq!(r("aster://settings"), "aster://settings");
        assert_eq!(r("aster://Settings/"), "aster://settings");
        assert_eq!(r("aster:history"), "aster://history");
        assert_eq!(r("aster://history?q=rust"), "aster://history?q=rust");
        assert_eq!(r("aster://"), NEW_TAB_URL);
        assert_eq!(r("about:blank"), "about:blank");
        assert_eq!(r("About:Blank"), "about:blank");
        assert_eq!(r("data:text/plain,hi"), "data:text/plain,hi");
        assert_eq!(r("mailto:a@b.com"), "mailto:a@b.com");
        assert_eq!(r("javascript:alert(1)"), g("javascript%3Aalert%281%29"));
        assert_eq!(r("https://"), g("https%3A%2F%2F"));
    }

    #[test]
    fn searches() {
        assert_eq!(r(""), NEW_TAB_URL);
        assert_eq!(r("   "), NEW_TAB_URL);
        assert_eq!(r("rust"), g("rust"));
        assert_eq!(r("how to rust"), g("how+to+rust"));
        assert_eq!(r("example.com is down"), g("example.com+is+down"));
        assert_eq!(r("node.js"), g("node.js"));
        assert_eq!(r("main.rs"), g("main.rs"));
        assert_eq!(r("v1.2"), g("v1.2"));
        assert_eq!(r("1.5"), g("1.5"));
        assert_eq!(r("999.1.1.1"), g("999.1.1.1"));
        assert_eq!(r("e.g"), g("e.g"));
        assert_eq!(r("user@example.com"), g("user%40example.com"));
        assert_eq!(r("foo:bar"), g("foo%3Abar"));
        assert_eq!(r("intranet"), g("intranet"));
        assert_eq!(r("example.com:99999"), g("example.com%3A99999"));
        assert_eq!(r("?example.com"), g("example.com"));
        assert_eq!(r("c++ & rust"), g("c%2B%2B+%26+rust"));
        assert_eq!(r("日本語"), g("%E6%97%A5%E6%9C%AC%E8%AA%9E"));
        assert!(!looks_like_url("rust lang"));
        assert!(looks_like_url("rust-lang.org"));
    }

    #[test]
    fn engines() {
        assert_eq!(
            search_url("a b", "google"),
            "https://www.google.com/search?q=a+b"
        );
        assert_eq!(
            search_url("a b", "duckduckgo"),
            "https://duckduckgo.com/?q=a+b"
        );
        assert_eq!(
            search_url("a b", "bing"),
            "https://www.bing.com/search?q=a+b"
        );
        assert_eq!(
            search_url("a b", "brave"),
            "https://search.brave.com/search?q=a+b"
        );
        assert_eq!(
            search_url("a b", "startpage"),
            "https://www.startpage.com/sp/search?query=a+b"
        );
        assert_eq!(
            search_url("a b", "ecosia"),
            "https://www.ecosia.org/search?q=a+b"
        );
        assert_eq!(
            search_url("a b", "DuckDuckGo"),
            "https://duckduckgo.com/?q=a+b"
        );
        assert_eq!(search_url("x", "nope"), "https://www.google.com/search?q=x");
        assert_eq!(
            search_url("a&b=c#d?e/f", "bing"),
            "https://www.bing.com/search?q=a%26b%3Dc%23d%3Fe%2Ff"
        );
        assert_eq!(
            resolve_input("hello world", "ecosia"),
            "https://www.ecosia.org/search?q=hello+world"
        );
        for (id, _) in SEARCH_ENGINES {
            assert!(is_known_engine(id));
            assert!(search_url("q", id).starts_with("https://"));
        }
        assert!(!is_known_engine("yahoo"));
    }

    #[test]
    fn display_hosts() {
        assert_eq!(display_host("https://www.example.com/a?b"), "example.com");
        assert_eq!(
            display_host("http://example.com:8080/x"),
            "example.com:8080"
        );
        assert_eq!(display_host("https://example.com:443/x"), "example.com");
        assert_eq!(
            display_host("https://sub.example.co.uk/path#x"),
            "sub.example.co.uk"
        );
        assert_eq!(
            display_host("https://user:pw@www.example.com/"),
            "example.com"
        );
        assert_eq!(display_host("http://[::1]:3000/"), "[::1]:3000");
        assert_eq!(display_host("aster://settings"), "aster://settings");
        assert_eq!(display_host("about:blank"), "about:blank");
        assert_eq!(display_host("https://www."), "www.");
        assert_eq!(display_host("www.Example.com/path"), "example.com");
        assert_eq!(display_host(""), "");
        #[cfg(unix)]
        assert_eq!(display_host("file:///home/a%20b.txt"), "/home/a b.txt");
    }
}
