//! Omnibox suggestion ranking over bookmarks + history.
//!
//! Scoring per candidate = text match + frecency (+ bookmark boost). Every query term must match
//! somewhere (host, title or path), otherwise the candidate is dropped. Text matching is
//! case-insensitive and allocation-free for ASCII queries.

use crate::{Bookmark, HistoryEntry, Suggestion};
use std::collections::HashMap;

/// Default number of suggestions when `limit == 0`.
pub const DEFAULT_SUGGEST_LIMIT: usize = 8;
const MAX_TERMS: usize = 8;
const BOOKMARK_BOOST: f64 = 20.0;
const DAY_MS: f64 = 86_400_000.0;

pub(crate) fn rank(
    query: &str,
    limit: usize,
    bookmarks: &[Bookmark],
    history: &[HistoryEntry],
    now: u64,
) -> Vec<Suggestion> {
    let limit = if limit == 0 {
        DEFAULT_SUGGEST_LIMIT
    } else {
        limit
    };
    let lowered = query.trim().to_lowercase();
    let terms: Vec<&str> = lowered.split_whitespace().take(MAX_TERMS).collect();

    struct Cand<'a> {
        kind: &'static str,
        title: &'a str,
        url: &'a str,
        score: f64,
    }
    let mut out: Vec<Cand> = Vec::new();
    let mut by_key: HashMap<&str, usize> = HashMap::new();

    for b in bookmarks {
        let Some(text) = text_score(&terms, &b.url, &b.title) else {
            continue;
        };
        let score = text + BOOKMARK_BOOST + url_shape_bonus(&b.url);
        let key = dedupe_key(&b.url);
        match by_key.get(key) {
            Some(&i) => {
                if score > out[i].score {
                    out[i].score = score;
                    out[i].title = &b.title;
                }
            }
            None => {
                by_key.insert(key, out.len());
                out.push(Cand {
                    kind: "bookmark",
                    title: &b.title,
                    url: &b.url,
                    score,
                });
            }
        }
    }

    for h in history {
        let Some(text) = text_score(&terms, &h.url, &h.title) else {
            continue;
        };
        let fr = frecency(h.visit_count, h.last_visit, now);
        let key = dedupe_key(&h.url);
        match by_key.get(key) {
            Some(&i) => {
                // Already a bookmark (or a duplicate history URL): add usage signal once.
                let c = &mut out[i];
                if c.kind == "bookmark" {
                    c.score += fr;
                    if c.title.is_empty() {
                        c.title = &h.title;
                    }
                } else {
                    let s = text + fr + url_shape_bonus(&h.url);
                    if s > c.score {
                        c.score = s;
                        c.title = &h.title;
                        c.url = &h.url;
                    }
                }
            }
            None => {
                by_key.insert(key, out.len());
                let score = text + fr + url_shape_bonus(&h.url);
                out.push(Cand {
                    kind: "history",
                    title: &h.title,
                    url: &h.url,
                    score,
                });
            }
        }
    }

    // Partial selection first so large result sets don't need a full sort.
    let cmp = |a: &Cand, b: &Cand| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.url.len().cmp(&b.url.len()))
            .then_with(|| a.url.cmp(b.url))
    };
    if out.len() > limit {
        out.select_nth_unstable_by(limit - 1, cmp);
        out.truncate(limit);
    }
    out.sort_by(cmp);
    out.into_iter()
        .map(|c| Suggestion {
            kind: c.kind.to_string(),
            title: if c.title.trim().is_empty() {
                crate::omnibox::display_host(c.url)
            } else {
                c.title.to_string()
            },
            url: c.url.to_string(),
            score: (c.score * 100.0).round() / 100.0,
        })
        .collect()
}

/// `https://www.example.com/` and `http://example.com` dedupe to the same key.
fn dedupe_key(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let rest = strip_prefix_ci(rest, "www.").unwrap_or(rest);
    let rest = rest.split('#').next().unwrap_or(rest);
    rest.trim_end_matches('/')
}

fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &s[prefix.len()..])
}

/// Splits a URL into (host-ish, rest) with scheme, userinfo and `www.` removed.
fn split_url(url: &str) -> (&str, &str) {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (auth, path) = rest.split_at(end);
    let host = auth.rsplit_once('@').map_or(auth, |(_, h)| h);
    let host = strip_prefix_ci(host, "www.").unwrap_or(host);
    (host, path)
}

/// Small bonus for short / root URLs, which are usually what people want first.
fn url_shape_bonus(url: &str) -> f64 {
    let (_, path) = split_url(url);
    let root = if path.is_empty() || path == "/" {
        4.0
    } else {
        0.0
    };
    root - (url.len() as f64 / 40.0).min(5.0)
}

/// Visits (log-scaled) + recency (half-life one week).
pub(crate) fn frecency(visits: u32, last_visit: u64, now: u64) -> f64 {
    let age_days = now.saturating_sub(last_visit) as f64 / DAY_MS;
    8.0 * (1.0 + visits as f64).ln() + 20.0 * 0.5f64.powf(age_days / 7.0)
}

/// Text relevance of a candidate, or `None` if any term doesn't match.
fn text_score(terms: &[&str], url: &str, title: &str) -> Option<f64> {
    if terms.is_empty() {
        return Some(0.0);
    }
    let (host, path) = split_url(url);
    let mut total = 0.0;
    for (i, t) in terms.iter().enumerate() {
        let mut s: f64 = 0.0;
        if starts_with_ci(host, t) {
            s = if i == 0 { 40.0 } else { 25.0 };
        } else if label_prefix(host, t) {
            s = 25.0;
        } else if contains_ci(host, t) {
            s = 12.0;
        }
        if word_prefix(title, t) {
            s = s.max(18.0);
        } else if contains_ci(title, t) {
            s = s.max(10.0);
        }
        if s == 0.0 && contains_ci(path, t) {
            s = 6.0;
        }
        if s == 0.0
            && t.chars().count() >= 3
            && (subsequence_ci(host, t) || subsequence_ci(title, t))
        {
            s = 2.0;
        }
        if s == 0.0 {
            return None;
        }
        total += s;
    }
    // Whole query is a prefix of the host: the classic "inline autocomplete" match.
    if terms.len() == 1 && starts_with_ci(host, terms[0]) && host.len() == terms[0].len() {
        total += 10.0;
    }
    Some(total)
}

/// `needle` must already be lowercase.
pub(crate) fn starts_with_ci(hay: &str, needle: &str) -> bool {
    if needle.is_ascii() {
        hay.len() >= needle.len()
            && hay.as_bytes()[..needle.len()].eq_ignore_ascii_case(needle.as_bytes())
    } else {
        hay.to_lowercase().starts_with(needle)
    }
}

/// `needle` must already be lowercase.
pub(crate) fn contains_ci(hay: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    if needle.is_ascii() {
        let n = needle.as_bytes();
        let h = hay.as_bytes();
        h.len() >= n.len() && h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n))
    } else {
        hay.to_lowercase().contains(needle)
    }
}

/// True if a dot-separated label of `host` (other than the first) starts with `needle`.
fn label_prefix(host: &str, needle: &str) -> bool {
    host.match_indices('.')
        .any(|(i, _)| starts_with_ci(&host[i + 1..], needle))
}

/// True if a word of `text` starts with `needle` (word = run after a non-alphanumeric char).
fn word_prefix(text: &str, needle: &str) -> bool {
    if !needle.is_ascii() {
        let lower = text.to_lowercase();
        return lower
            .split(|c: char| !c.is_alphanumeric())
            .any(|w| w.starts_with(needle));
    }
    let mut prev_alnum = false;
    for (i, c) in text.char_indices() {
        if !prev_alnum && c.is_alphanumeric() && starts_with_ci(&text[i..], needle) {
            return true;
        }
        prev_alnum = c.is_alphanumeric();
    }
    false
}

/// Fuzzy: all chars of `needle` appear in order in `hay` (ASCII case-insensitive).
fn subsequence_ci(hay: &str, needle: &str) -> bool {
    let mut it = needle.chars().peekable();
    for c in hay.chars() {
        match it.peek() {
            Some(n) if c.to_lowercase().eq(std::iter::once(*n)) => {
                it.next();
            }
            Some(_) => {}
            None => break,
        }
    }
    it.peek().is_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_700_000_000_000;

    fn h(url: &str, title: &str, visits: u32, age_days: u64) -> HistoryEntry {
        HistoryEntry {
            url: url.into(),
            title: title.into(),
            last_visit: NOW - age_days * 86_400_000,
            visit_count: visits,
        }
    }
    fn b(id: u64, url: &str, title: &str) -> Bookmark {
        Bookmark {
            id,
            url: url.into(),
            title: title.into(),
            folder: None,
            created: NOW,
        }
    }

    #[test]
    fn helpers() {
        assert!(starts_with_ci("GitHub.com", "git"));
        assert!(!starts_with_ci("gi", "git"));
        assert!(contains_ci("The Rust Book", "rust b"));
        assert!(contains_ci("ÄBC", "äb"));
        assert!(label_prefix("mail.google.com", "goo"));
        assert!(!label_prefix("google.com", "goo"));
        assert!(word_prefix("The Rust Programming Language", "prog"));
        assert!(!word_prefix("Trusty", "rust"));
        assert!(word_prefix("Über alles", "üb"));
        assert!(subsequence_ci("github.com", "gthb"));
        assert!(!subsequence_ci("github.com", "bhtg"));
        assert_eq!(dedupe_key("https://www.Example.com/"), "Example.com");
        assert_eq!(dedupe_key("http://example.com/#top"), "example.com");
    }

    #[test]
    fn host_prefix_beats_substring() {
        let hist = vec![
            h("https://example.com/github-mirror", "Mirror", 1, 0),
            h("https://github.com/", "GitHub", 1, 0),
        ];
        let s = rank("git", 10, &[], &hist, NOW);
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].url, "https://github.com/");
        assert_eq!(s[0].kind, "history");
    }

    #[test]
    fn frecency_and_bookmarks_matter() {
        let hist = vec![
            h("https://news.example.com/a", "News A", 1, 60),
            h("https://news.example.com/b", "News B", 50, 0),
        ];
        let s = rank("news", 10, &[], &hist, NOW);
        assert_eq!(s[0].url, "https://news.example.com/b");

        // A bookmark beats a moderately used page...
        let hist = vec![
            h("https://news.example.com/a", "News A", 1, 60),
            h("https://news.example.com/b", "News B", 3, 10),
        ];
        let bms = vec![b(1, "https://news.example.com/a", "News A")];
        let s = rank("news", 10, &bms, &hist, NOW);
        assert_eq!(s.len(), 2, "deduped by URL");
        assert_eq!(s[0].url, "https://news.example.com/a");
        assert_eq!(s[0].kind, "bookmark");
    }

    #[test]
    fn all_terms_must_match_and_limit_applies() {
        let hist: Vec<HistoryEntry> = (0..50)
            .map(|i| h(&format!("https://site{i}.com/"), &format!("Site {i}"), 1, 0))
            .collect();
        assert_eq!(rank("site", 5, &[], &hist, NOW).len(), 5);
        assert_eq!(
            rank("site", 0, &[], &hist, NOW).len(),
            DEFAULT_SUGGEST_LIMIT
        );
        assert_eq!(rank("site zzzz", 10, &[], &hist, NOW).len(), 0);
        let s = rank("site 7", 10, &[], &hist, NOW);
        assert!(!s.is_empty());
        assert_eq!(s[0].url, "https://site7.com/");
        // Sorted descending.
        let all = rank("site", 50, &[], &hist, NOW);
        assert!(all.windows(2).all(|w| w[0].score >= w[1].score));
    }

    #[test]
    fn title_word_prefix_and_fuzzy() {
        let hist = vec![h(
            "https://doc.rust-lang.org/book/",
            "The Rust Programming Language",
            3,
            1,
        )];
        assert_eq!(rank("programming", 5, &[], &hist, NOW).len(), 1);
        assert_eq!(rank("RUST book", 5, &[], &hist, NOW).len(), 1);
        assert_eq!(
            rank("rstlng", 5, &[], &hist, NOW).len(),
            1,
            "fuzzy subsequence"
        );
        assert_eq!(rank("python", 5, &[], &hist, NOW).len(), 0);
    }

    #[test]
    fn empty_query_returns_most_frecent() {
        let hist = vec![
            h("https://a.com/", "A", 1, 30),
            h("https://b.com/", "B", 40, 0),
        ];
        let s = rank("  ", 1, &[], &hist, NOW);
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].url, "https://b.com/");
    }

    #[test]
    fn empty_titles_fall_back_to_host() {
        let hist = vec![h("https://www.example.com/x", "", 1, 0)];
        let s = rank("exa", 5, &[], &hist, NOW);
        assert_eq!(s[0].title, "example.com");
    }

    #[test]
    fn fast_on_full_history() {
        let hist: Vec<HistoryEntry> = (0..20_000)
            .map(|i| {
                h(
                    &format!("https://host{i}.example.com/page/{i}"),
                    &format!("Page number {i}"),
                    i % 7,
                    (i % 90) as u64,
                )
            })
            .collect();
        let start = std::time::Instant::now();
        let s = rank("host12 page", 8, &[], &hist, NOW);
        assert_eq!(s.len(), 8);
        assert!(start.elapsed().as_secs() < 2);
    }
}
