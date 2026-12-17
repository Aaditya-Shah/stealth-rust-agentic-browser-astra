//! Built-in tracker & ad blocker (domain based).
//!
//! The rule list (`trackers.txt`) is embedded in the binary and parsed once per process into a
//! `HashSet<&'static str>` that borrows from the embedded text, so creating more `Blocker`s is
//! free and matching never allocates: a host is lowercased into a stack buffer, then the host
//! and each of its parent domains are looked up in the set.

use std::collections::HashSet;
use std::sync::OnceLock;

const LIST: &str = include_str!("trackers.txt");

/// Longest valid DNS name (without trailing dot).
const MAX_HOST_LEN: usize = 253;

/// Second-level labels that act as public suffixes under a 2-letter country TLD
/// (`example.co.uk`, `example.com.au`, `example.ac.jp`...).
const SECOND_LEVEL_SUFFIXES: &[&str] = &[
    "co", "com", "org", "net", "ac", "gov", "edu", "ne", "or", "go", "mil", "gob", "ltd", "plc",
    "sch", "nom",
];

fn rules() -> &'static HashSet<&'static str> {
    static RULES: OnceLock<HashSet<&'static str>> = OnceLock::new();
    RULES.get_or_init(|| {
        LIST.lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .collect()
    })
}

pub struct Blocker {
    hosts: &'static HashSet<&'static str>,
}

impl Blocker {
    /// Loads the embedded list.
    pub fn new() -> Self {
        Blocker { hosts: rules() }
    }

    /// True if a request to `url` should be blocked. `first_party_host` is the host of the
    /// page making the request (requests to the same site are never blocked).
    ///
    /// Only network URLs (`http`, `https`, `ws`, `wss`, `ftp`, or scheme-relative `//host`)
    /// can be blocked. `first_party_host` may also be given as a full URL or `host:port`.
    pub fn should_block(&self, url: &str, first_party_host: Option<&str>) -> bool {
        let Some(host) = url_host(url) else {
            return false;
        };
        if let Some(fp) = first_party_host {
            let fp_host =
                url_host(fp).unwrap_or_else(|| strip_port(fp.trim()).trim_end_matches('.'));
            if !fp_host.is_empty() && same_site(host, fp_host) {
                return false;
            }
        }
        self.is_tracker_host(host)
    }

    /// True if `host` or any of its parent domains is on the list. Case-insensitive; a
    /// trailing dot is ignored. Never allocates.
    pub fn is_tracker_host(&self, host: &str) -> bool {
        let host = host.trim_end_matches('.');
        if host.is_empty() || host.len() > MAX_HOST_LEN {
            return false;
        }
        let mut buf = [0u8; MAX_HOST_LEN];
        let bytes = &mut buf[..host.len()];
        bytes.copy_from_slice(host.as_bytes());
        bytes.make_ascii_lowercase();
        // Only ASCII bytes were changed, so this is still valid UTF-8.
        let Ok(mut candidate) = std::str::from_utf8(bytes) else {
            return false;
        };
        loop {
            if self.hosts.contains(candidate) {
                return true;
            }
            match candidate.find('.') {
                Some(i) => candidate = &candidate[i + 1..],
                None => return false,
            }
        }
    }

    /// Number of host rules loaded.
    pub fn rule_count(&self) -> usize {
        self.hosts.len()
    }
}

impl Default for Blocker {
    fn default() -> Self {
        Self::new()
    }
}

/// Extracts the host of a network URL without allocating: `https://user@Ads.Example.com:8080/x`
/// -> `Ads.Example.com` (case preserved). IPv6 hosts keep their brackets. Returns `None` for
/// non-network schemes (`data:`, `blob:`, `about:`, `aster:`, `file:`...) or a missing host.
pub fn url_host(url: &str) -> Option<&str> {
    let url = url.trim();
    let rest = if let Some(i) = url.find("://") {
        let scheme = &url[..i];
        let network = ["http", "https", "ws", "wss", "ftp"]
            .iter()
            .any(|s| scheme.eq_ignore_ascii_case(s));
        if !network {
            return None;
        }
        &url[i + 3..]
    } else {
        url.strip_prefix("//")?
    };
    let end = rest.find(['/', '?', '#', '\\']).unwrap_or(rest.len());
    let authority = &rest[..end];
    let authority = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = strip_port(authority).trim_end_matches('.');
    if host.is_empty() {
        None
    } else {
        Some(host)
    }
}

/// `example.com:8080` -> `example.com`, `[::1]:80` -> `[::1]`.
fn strip_port(authority: &str) -> &str {
    if authority.starts_with('[') {
        match authority.find(']') {
            Some(i) => &authority[..=i],
            None => authority,
        }
    } else {
        authority.split(':').next().unwrap_or(authority)
    }
}

fn is_ipv4(host: &str) -> bool {
    let mut parts = 0;
    for part in host.split('.') {
        parts += 1;
        if part.is_empty() || part.len() > 3 || !part.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        if part.parse::<u16>().map_or(true, |n| n > 255) {
            return false;
        }
    }
    parts == 4
}

/// The "registrable-ish" domain of a host, without allocating: the last two labels, or the last
/// three when the second-level label is a common public-suffix part under a 2-letter country
/// TLD (`a.b.example.co.uk` -> `example.co.uk`). IP addresses are returned whole.
pub fn registrable_domain(host: &str) -> &str {
    let h = host.trim_end_matches('.');
    if h.starts_with('[') || is_ipv4(h) {
        return h;
    }
    let Some(last) = h.rfind('.') else { return h };
    let Some(second) = h[..last].rfind('.') else {
        return h;
    };
    let tld = &h[last + 1..];
    let sld = &h[second + 1..last];
    let cc_tld = tld.len() == 2 && tld.bytes().all(|b| b.is_ascii_alphabetic());
    if cc_tld
        && SECOND_LEVEL_SUFFIXES
            .iter()
            .any(|s| sld.eq_ignore_ascii_case(s))
    {
        match h[..second].rfind('.') {
            Some(third) => &h[third + 1..],
            None => h,
        }
    } else {
        &h[second + 1..]
    }
}

/// True if both hosts belong to the same site (same registrable domain, case-insensitive).
pub fn same_site(a: &str, b: &str) -> bool {
    registrable_domain(a).eq_ignore_ascii_case(registrable_domain(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries() -> Vec<&'static str> {
        LIST.lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .collect()
    }

    #[test]
    fn list_is_large_clean_and_unique() {
        let e = entries();
        assert!(e.len() >= 400, "only {} rules", e.len());
        let b = Blocker::new();
        assert_eq!(b.rule_count(), e.len(), "duplicate entries in trackers.txt");
        for h in &e {
            assert!(h.contains('.'), "{h}: not a domain");
            assert!(
                h.bytes().all(|c| c.is_ascii_lowercase()
                    || c.is_ascii_digit()
                    || c == b'.'
                    || c == b'-'),
                "{h}: must be lowercase ascii"
            );
            assert!(
                !h.starts_with('.') && !h.ends_with('.') && !h.contains(".."),
                "{h}"
            );
        }
        // No entry may be redundant (a subdomain of another entry).
        let set: HashSet<&str> = e.iter().copied().collect();
        for h in &e {
            let mut rest = *h;
            while let Some(i) = rest.find('.') {
                rest = &rest[i + 1..];
                assert!(!set.contains(rest), "{h} is redundant with {rest}");
            }
        }
    }

    #[test]
    fn well_known_trackers_are_listed() {
        let b = Blocker::new();
        for h in [
            "doubleclick.net",
            "stats.g.doubleclick.net",
            "www.google-analytics.com",
            "www.googletagmanager.com",
            "pagead2.googlesyndication.com",
            "connect.facebook.net",
            "sb.scorecardresearch.com",
            "static.hotjar.com",
            "api.segment.io",
            "api-js.mixpanel.com",
            "static.criteo.net",
            "cdn.taboola.com",
            "widgets.outbrain.com",
            "ib.adnxs.com",
            "aax.amazon-adsystem.com",
            "bat.bing.com",
            "mc.yandex.ru",
            "hm.baidu.com",
            "ADS.Pubmatic.COM",
            "cdn.segment.com.",
        ] {
            assert!(b.is_tracker_host(h), "{h} should be a tracker");
        }
    }

    #[test]
    fn essential_hosts_are_never_listed() {
        let b = Blocker::new();
        for h in [
            "google.com",
            "www.google.com",
            "gstatic.com",
            "fonts.googleapis.com",
            "ajax.googleapis.com",
            "www.youtube.com",
            "facebook.com",
            "www.facebook.com",
            "static.xx.fbcdn.net",
            "twitter.com",
            "x.com",
            "t.co",
            "linkedin.com",
            "static.licdn.com",
            "cdn.jsdelivr.net",
            "unpkg.com",
            "cdnjs.cloudflare.com",
            "amazon.com",
            "m.media-amazon.com",
            "github.com",
            "wikipedia.org",
            "yandex.ru",
            "baidu.com",
            "reddit.com",
            "bing.com",
            "microsoft.com",
            "apple.com",
            "",
            "com",
            "net",
        ] {
            assert!(!b.is_tracker_host(h), "{h} must not be blocked");
        }
    }

    #[test]
    fn parent_walk_does_not_match_partial_labels() {
        let b = Blocker::new();
        assert!(!b.is_tracker_host("notdoubleclick.net"));
        assert!(!b.is_tracker_host("doubleclick.net.example.com"));
        assert!(b.is_tracker_host("a.b.c.doubleclick.net"));
        let long = "a.".repeat(200) + "doubleclick.net";
        assert!(!b.is_tracker_host(&long), "over-long hosts are invalid");
    }

    #[test]
    fn should_block_urls() {
        let b = Blocker::new();
        assert!(b.should_block(
            "https://www.google-analytics.com/analytics.js",
            Some("example.com")
        ));
        assert!(b.should_block("https://securepubads.g.doubleclick.net/tag/js/gpt.js", None));
        assert!(b.should_block(
            "//connect.facebook.net/en_US/fbevents.js",
            Some("news.example.org")
        ));
        assert!(b.should_block(
            "http://user:pw@ads.pubmatic.com:8080/x?y#z",
            Some("example.com")
        ));
        assert!(b.should_block("wss://ws.hotjar.com/socket", Some("shop.example.com")));
        assert!(b.should_block("HTTPS://STATS.G.DOUBLECLICK.NET/x", Some("example.com")));
        assert!(!b.should_block("https://example.com/app.js", Some("example.com")));
        assert!(!b.should_block("https://cdn.jsdelivr.net/npm/x", Some("example.com")));
        // non-network schemes and garbage
        assert!(!b.should_block("data:text/html,doubleclick.net", None));
        assert!(!b.should_block("blob:https://doubleclick.net/uuid", None));
        assert!(!b.should_block("aster://settings", None));
        assert!(!b.should_block("about:blank", None));
        assert!(!b.should_block("doubleclick.net", None));
        assert!(!b.should_block("", None));
        assert!(!b.should_block("https://", None));
    }

    #[test]
    fn first_party_is_never_blocked() {
        let b = Blocker::new();
        // Visiting the tracker's own site.
        assert!(!b.should_block("https://www.criteo.com/logo.png", Some("criteo.com")));
        assert!(!b.should_block("https://cdn.taboola.com/x.js", Some("www.taboola.com")));
        assert!(!b.should_block(
            "https://mixpanel.com/track",
            Some("https://docs.mixpanel.com/page")
        ));
        assert!(!b.should_block("https://api.segment.io/v1", Some("app.segment.io:443")));
        // Subdomain-listed trackers on their parent's site are first-party.
        assert!(!b.should_block("https://analytics.twitter.com/i", Some("twitter.com")));
        // But a different site loading them is third-party.
        assert!(b.should_block("https://analytics.twitter.com/i", Some("example.com")));
        // co.uk-style suffixes: different sites under the same public suffix.
        assert!(b.should_block("https://adskeeper.co.uk/x", Some("bbc.co.uk")));
        assert!(!b.should_block("https://adskeeper.co.uk/x", Some("www.adskeeper.co.uk")));
        // An empty first party does not exempt anything.
        assert!(b.should_block("https://doubleclick.net/x", Some("")));
    }

    #[test]
    fn registrable_domains() {
        assert_eq!(registrable_domain("www.example.com"), "example.com");
        assert_eq!(registrable_domain("example.com"), "example.com");
        assert_eq!(registrable_domain("localhost"), "localhost");
        assert_eq!(registrable_domain("a.b.example.co.uk"), "example.co.uk");
        assert_eq!(registrable_domain("example.co.uk"), "example.co.uk");
        assert_eq!(registrable_domain("co.uk"), "co.uk");
        assert_eq!(registrable_domain("shop.example.com.au"), "example.com.au");
        assert_eq!(registrable_domain("news.example.ac.jp."), "example.ac.jp");
        // "co" under a long TLD is a normal label.
        assert_eq!(registrable_domain("x.co.example"), "co.example");
        assert_eq!(registrable_domain("192.168.1.10"), "192.168.1.10");
        assert_eq!(registrable_domain("[::1]"), "[::1]");
        assert!(same_site("A.Example.COM", "b.example.com"));
        assert!(!same_site("example.co.uk", "other.co.uk"));
        assert!(!same_site("10.0.0.1", "10.0.0.2"));
    }

    #[test]
    fn url_host_extraction() {
        assert_eq!(url_host("https://Example.com/a"), Some("Example.com"));
        assert_eq!(
            url_host("http://u:p@h.example.com:81?q"),
            Some("h.example.com")
        );
        assert_eq!(url_host("https://[::1]:8080/"), Some("[::1]"));
        assert_eq!(url_host("https://example.com.#x"), Some("example.com"));
        assert_eq!(url_host("file:///etc/passwd"), None);
        assert_eq!(url_host("mailto:a@b.com"), None);
        assert_eq!(url_host("https:///path"), None);
    }

    #[test]
    fn blocking_is_fast() {
        let b = Blocker::new();
        let start = std::time::Instant::now();
        let mut n = 0usize;
        for i in 0..100_000 {
            let url = if i % 2 == 0 {
                "https://a.b.c.d.e.static.example-cdn.com/lib.js"
            } else {
                "https://stats.g.doubleclick.net/collect"
            };
            n += usize::from(b.should_block(url, Some("www.example.com")));
        }
        assert_eq!(n, 50_000);
        // Very generous bound so debug builds on slow machines pass; real cost is ~100ns/call.
        assert!(start.elapsed().as_secs() < 5);
    }
}
