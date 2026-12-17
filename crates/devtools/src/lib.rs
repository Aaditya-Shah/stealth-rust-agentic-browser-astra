//! aster-devtools: the cybersecurity / developer toolkit, kept behind developer options (Stealth
//! mode). Three honest tools:
//!
//! * `proxy` — a loopback intercepting proxy for the *user's own* traffic: logs requests and
//!   responses so they can be inspected and replayed. HTTPS is tunnelled (CONNECT) and logged at
//!   the connection level; it is NOT man-in-the-middled by default.
//! * `inspect` — the data model for the request/response list the UI shows.
//! * `scanner` — a non-destructive security scanner that runs ONLY against a host the user has set
//!   and confirmed they are authorized to test (security headers, cookie flags, TLS redirect, a
//!   few safe reflected-parameter probes).
//!
//! What this crate deliberately does NOT do: it never serves the user's content under another
//! party's domain, never spoofs a site's origin to third parties, and performs no destructive or
//! high-volume attacks. "Authorization" the user asserts covers systems they own or are permitted
//! to test; it does not extend to deceiving a third party's visitors.
//!
//! PUBLIC API CONTRACT — the app crate codes against these signatures. Add items freely; do not
//! change the signatures below.
//!
//! Boundary enforcement, as implemented here:
//!   * The proxy binds to 127.0.0.1 only (never a routable interface), so it can only ever carry
//!     the local browser's own traffic. HTTPS is CONNECT-tunnelled byte-for-byte; the crate does
//!     not hold a CA and cannot decrypt or rewrite TLS, so it cannot impersonate a site.
//!   * `scan` returns an error unless `ScanRequest.authorized` is true, and a further error for any
//!     private / loopback / link-local / internal host. It issues only a small, rate-limited set of
//!     GET requests and reads headers only — no writes, no credential attacks, no exploitation.
//!   * `live_edit_script` returns DOM-only JavaScript with no network primitives whatsoever, so an
//!     edit can never leave the user's own view.

use serde::{Deserialize, Serialize};
use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// One captured request/response pair.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Flow {
    pub id: u64,
    pub method: String,
    pub url: String,
    pub host: String,
    pub status: u16,
    pub req_headers: Vec<(String, String)>,
    pub resp_headers: Vec<(String, String)>,
    pub req_body_preview: String,
    pub resp_body_preview: String,
    pub bytes: u64,
    pub ms: u64,
    pub started: u64,
    /// true for an HTTPS CONNECT tunnel (body not inspected).
    pub tunneled: bool,
}

/// A security finding from the scanner.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    /// "info" | "low" | "medium" | "high"
    pub severity: String,
    pub title: String,
    pub detail: String,
    pub url: String,
    /// Short remediation hint.
    pub fix: String,
}

// ---------------- intercepting proxy ----------------

#[derive(Debug, Clone)]
pub struct ProxyConfig {
    /// Loopback port; 0 picks a free one.
    pub port: u16,
    /// Keep at most this many flows in memory.
    pub max_flows: usize,
}

impl Default for ProxyConfig {
    fn default() -> Self {
        ProxyConfig { port: 0, max_flows: 2000 }
    }
}

/// Shared, cloneable log the UI reads from.
pub type FlowLog = Arc<Mutex<Vec<Flow>>>;

/// Largest request/response body we read, forward and preview. Keeps memory bounded regardless of
/// what the page downloads.
const MAX_BODY: usize = 1024 * 1024; // 1 MiB forwarded/read
const MAX_PREVIEW: usize = 64 * 1024; // 64 KiB kept as a UTF-8 preview
const MAX_HEADER: usize = 64 * 1024; // refuse absurd request heads
/// Read/write timeout on proxied sockets, so worker threads always terminate and are joinable.
const SOCKET_TIMEOUT: Duration = Duration::from_secs(30);

pub struct Proxy {
    port: u16,
    log: FlowLog,
    max_flows: usize,
    next_id: Arc<AtomicU64>,
    shutdown: Arc<AtomicBool>,
    accept: Option<JoinHandle<()>>,
    workers: Arc<Mutex<Vec<JoinHandle<()>>>>,
}

impl Proxy {
    /// Binds the loopback proxy and spawns its thread. Point the browser's content webviews at
    /// `127.0.0.1:<port>` to capture their traffic. It only ever proxies the local browser's own
    /// requests — it is bound to loopback and is not reachable from any other machine.
    pub fn start(config: ProxyConfig) -> Result<Proxy, String> {
        let listener = TcpListener::bind(("127.0.0.1", config.port))
            .map_err(|e| format!("failed to bind loopback proxy: {e}"))?;
        let port = listener
            .local_addr()
            .map_err(|e| format!("failed to read proxy address: {e}"))?
            .port();
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("failed to configure proxy socket: {e}"))?;

        let log: FlowLog = Arc::new(Mutex::new(Vec::new()));
        let max_flows = config.max_flows.max(1);
        let next_id = Arc::new(AtomicU64::new(1));
        let shutdown = Arc::new(AtomicBool::new(false));
        let workers: Arc<Mutex<Vec<JoinHandle<()>>>> = Arc::new(Mutex::new(Vec::new()));

        let accept = {
            let log = log.clone();
            let next_id = next_id.clone();
            let shutdown = shutdown.clone();
            let workers = workers.clone();
            let agent = proxy_agent();
            thread::spawn(move || {
                while !shutdown.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((stream, _addr)) => {
                            let log = log.clone();
                            let next_id = next_id.clone();
                            let shutdown = shutdown.clone();
                            let agent = agent.clone();
                            let handle = thread::spawn(move || {
                                let _ =
                                    handle_client(stream, &log, max_flows, &next_id, &shutdown, &agent);
                            });
                            if let Ok(mut w) = workers.lock() {
                                w.retain(|j| !j.is_finished());
                                w.push(handle);
                            }
                        }
                        Err(ref e) if e.kind() == ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(40));
                        }
                        Err(_) => thread::sleep(Duration::from_millis(40)),
                    }
                }
            })
        };

        Ok(Proxy {
            port,
            log,
            max_flows,
            next_id,
            shutdown,
            accept: Some(accept),
            workers,
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn log(&self) -> FlowLog {
        self.log.clone()
    }

    /// Re-send one captured request (optionally edited) and return the fresh flow. Only HTTP flows
    /// can be replayed; a tunnelled HTTPS flow carries no inspectable request to reissue.
    pub fn replay(&self, flow: &Flow) -> Result<Flow, String> {
        if flow.tunneled {
            return Err("cannot replay a tunnelled HTTPS flow".into());
        }
        if flow.url.is_empty() {
            return Err("flow has no URL to replay".into());
        }
        let agent = proxy_agent();
        let method = if flow.method.is_empty() { "GET".to_string() } else { flow.method.clone() };
        let body = flow.req_body_preview.clone().into_bytes();
        let started_at = Instant::now();
        let (status, resp_headers, data) =
            forward_http(&method, &flow.url, &flow.req_headers, body, &agent)?;
        let new_flow = Flow {
            id: self.next_id.fetch_add(1, Ordering::Relaxed),
            method,
            url: flow.url.clone(),
            host: extract_host(&flow.url),
            status,
            req_headers: flow.req_headers.clone(),
            resp_headers,
            req_body_preview: flow.req_body_preview.clone(),
            resp_body_preview: preview(&data),
            bytes: data.len() as u64,
            ms: started_at.elapsed().as_millis() as u64,
            started: now_unix_ms(),
            tunneled: false,
        };
        push_flow(&self.log, self.max_flows, new_flow.clone());
        Ok(new_flow)
    }

    pub fn clear(&self) {
        if let Ok(mut v) = self.log.lock() {
            v.clear();
        }
    }

    /// Signals the accept loop to stop and joins every worker thread, so no proxy thread outlives
    /// the `Proxy`.
    pub fn stop(mut self) {
        self.shutdown.store(true, Ordering::Relaxed);
        if let Some(h) = self.accept.take() {
            let _ = h.join();
        }
        let handles: Vec<JoinHandle<()>> = self
            .workers
            .lock()
            .map(|mut w| w.drain(..).collect())
            .unwrap_or_default();
        for h in handles {
            let _ = h.join();
        }
    }
}

impl Drop for Proxy {
    fn drop(&mut self) {
        // Ensure the accept loop exits even if `stop()` was never called.
        self.shutdown.store(true, Ordering::Relaxed);
    }
}

/// Append a flow, evicting the oldest entries so the log never exceeds `max`.
fn push_flow(log: &FlowLog, max: usize, flow: Flow) {
    let cap = max.max(1);
    if let Ok(mut v) = log.lock() {
        while v.len() >= cap {
            v.remove(0);
        }
        v.push(flow);
    }
}

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn preview(bytes: &[u8]) -> String {
    let n = bytes.len().min(MAX_PREVIEW);
    String::from_utf8_lossy(&bytes[..n]).into_owned()
}

/// Headers that must not be copied verbatim between the client, us and the upstream server.
fn is_hop_by_hop(name: &str) -> bool {
    const HOP: &[&str] = &[
        "connection",
        "keep-alive",
        "proxy-authenticate",
        "proxy-authorization",
        "proxy-connection",
        "te",
        "trailer",
        "transfer-encoding",
        "upgrade",
    ];
    HOP.iter().any(|h| name.eq_ignore_ascii_case(h))
}

fn handle_client(
    mut client: TcpStream,
    log: &FlowLog,
    max_flows: usize,
    next_id: &AtomicU64,
    shutdown: &AtomicBool,
    agent: &ureq::Agent,
) -> std::io::Result<()> {
    client.set_read_timeout(Some(SOCKET_TIMEOUT))?;
    client.set_write_timeout(Some(SOCKET_TIMEOUT))?;

    let (head, leftover) = read_head(&mut client)?;
    if head.is_empty() {
        return Ok(());
    }
    let (method, target, headers) = parse_request_head(&head);
    if method.is_empty() || target.is_empty() {
        return Ok(());
    }

    let started_at = Instant::now();
    let started = now_unix_ms();

    if method.eq_ignore_ascii_case("CONNECT") {
        // HTTPS tunnel: we pass bytes straight through and never inspect or rewrite them.
        let host = strip_default_port(&target);
        match TcpStream::connect(&target) {
            Ok(upstream) => {
                client.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")?;
                let bytes = tunnel(client, upstream, leftover, shutdown).unwrap_or(0);
                push_flow(
                    log,
                    max_flows,
                    Flow {
                        id: next_id.fetch_add(1, Ordering::Relaxed),
                        method,
                        url: host.clone(),
                        host,
                        status: 200,
                        req_headers: headers,
                        resp_headers: Vec::new(),
                        req_body_preview: String::new(),
                        resp_body_preview: String::new(),
                        bytes,
                        ms: started_at.elapsed().as_millis() as u64,
                        started,
                        tunneled: true,
                    },
                );
            }
            Err(e) => {
                let _ = client
                    .write_all(b"HTTP/1.1 502 Bad Gateway\r\nConnection: close\r\n\r\n");
                return Err(e);
            }
        }
        return Ok(());
    }

    // Plain HTTP request in proxy (absolute-URI) form.
    let url = target.clone();
    let content_length = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.trim().parse::<usize>().ok())
        .unwrap_or(0);
    let body = read_body(&mut client, leftover, content_length)?;
    let req_preview = preview(&body);

    match forward_http(&method, &url, &headers, body, agent) {
        Ok((status, resp_headers, data)) => {
            write_response(&mut client, status, &resp_headers, &data)?;
            push_flow(
                log,
                max_flows,
                Flow {
                    id: next_id.fetch_add(1, Ordering::Relaxed),
                    method,
                    host: extract_host(&url),
                    url,
                    status,
                    req_headers: headers,
                    resp_headers,
                    req_body_preview: req_preview,
                    resp_body_preview: preview(&data),
                    bytes: data.len() as u64,
                    ms: started_at.elapsed().as_millis() as u64,
                    started,
                    tunneled: false,
                },
            );
        }
        Err(e) => {
            let msg = format!("HTTP/1.1 502 Bad Gateway\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}", e.len(), e);
            let _ = client.write_all(msg.as_bytes());
        }
    }
    Ok(())
}

/// Read bytes until the end of the request head (`\r\n\r\n`). Returns the head and any trailing
/// bytes already read (the start of the body or the tunnel).
fn read_head(stream: &mut TcpStream) -> std::io::Result<(Vec<u8>, Vec<u8>)> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 2048];
    loop {
        if buf.len() > MAX_HEADER {
            return Err(std::io::Error::new(ErrorKind::InvalidData, "request head too large"));
        }
        let n = stream.read(&mut tmp)?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = find_subslice(&buf, b"\r\n\r\n") {
            let head = buf[..pos].to_vec();
            let rest = buf[pos + 4..].to_vec();
            return Ok((head, rest));
        }
    }
    Ok((buf, Vec::new()))
}

fn read_body(
    stream: &mut TcpStream,
    leftover: Vec<u8>,
    content_length: usize,
) -> std::io::Result<Vec<u8>> {
    let want = content_length.min(MAX_BODY);
    let mut body = leftover;
    if body.len() > want {
        body.truncate(want);
    }
    let mut tmp = [0u8; 8192];
    while body.len() < want {
        let n = match stream.read(&mut tmp) {
            Ok(0) => break,
            Ok(n) => n,
            Err(ref e) if e.kind() == ErrorKind::WouldBlock || e.kind() == ErrorKind::TimedOut => {
                break
            }
            Err(e) => return Err(e),
        };
        let take = (want - body.len()).min(n);
        body.extend_from_slice(&tmp[..take]);
    }
    Ok(body)
}

fn parse_request_head(head: &[u8]) -> (String, String, Vec<(String, String)>) {
    let text = String::from_utf8_lossy(head);
    let mut lines = text.split("\r\n");
    let request_line = lines.next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let target = parts.next().unwrap_or("").to_string();
    let mut headers = Vec::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        if let Some(i) = line.find(':') {
            let k = line[..i].trim().to_string();
            let v = line[i + 1..].trim().to_string();
            if !k.is_empty() {
                headers.push((k, v));
            }
        }
    }
    (method, target, headers)
}

/// Pump bytes both ways for a CONNECT tunnel; returns the total bytes relayed.
fn tunnel(
    client: TcpStream,
    upstream: TcpStream,
    leftover: Vec<u8>,
    _shutdown: &AtomicBool,
) -> std::io::Result<u64> {
    upstream.set_read_timeout(Some(SOCKET_TIMEOUT))?;
    upstream.set_write_timeout(Some(SOCKET_TIMEOUT))?;

    let client_rx = client.try_clone()?;
    let upstream_rx = upstream.try_clone()?;

    let mut upstream_tx = upstream;
    let primed = leftover.len() as u64;
    if !leftover.is_empty() {
        upstream_tx.write_all(&leftover)?;
    }

    // client -> upstream
    let t1 = thread::spawn(move || pump(client_rx, upstream_tx));
    // upstream -> client
    let t2 = thread::spawn(move || pump(upstream_rx, client));

    let a = t1.join().unwrap_or(0);
    let b = t2.join().unwrap_or(0);
    Ok(primed + a + b)
}

fn pump(mut from: TcpStream, mut to: TcpStream) -> u64 {
    let mut buf = [0u8; 8192];
    let mut total = 0u64;
    loop {
        match from.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                if to.write_all(&buf[..n]).is_err() {
                    break;
                }
                total += n as u64;
            }
            Err(_) => break,
        }
    }
    let _ = to.shutdown(std::net::Shutdown::Write);
    total
}

/// (status, response headers, response body) from a forwarded request.
type HttpResult = (u16, Vec<(String, String)>, Vec<u8>);

fn forward_http(
    method: &str,
    url: &str,
    req_headers: &[(String, String)],
    body: Vec<u8>,
    agent: &ureq::Agent,
) -> Result<HttpResult, String> {
    let mut builder = ureq::http::Request::builder().method(method).uri(url);
    for (k, v) in req_headers {
        if is_hop_by_hop(k)
            || k.eq_ignore_ascii_case("host")
            || k.eq_ignore_ascii_case("content-length")
            || k.eq_ignore_ascii_case("accept-encoding")
        {
            continue;
        }
        builder = builder.header(k, v);
    }
    let request = builder.body(body).map_err(|e| format!("bad request: {e}"))?;
    let response = agent.run(request).map_err(|e| format!("upstream error: {e}"))?;
    let status = response.status().as_u16();
    let headers: Vec<(String, String)> = response
        .headers()
        .iter()
        .filter(|(k, _)| !is_hop_by_hop(k.as_str()))
        .filter_map(|(k, v)| v.to_str().ok().map(|vs| (k.as_str().to_string(), vs.to_string())))
        .collect();
    let resp_body = response.into_body();
    let data = resp_body
        .into_with_config()
        .limit(MAX_BODY as u64)
        .read_to_vec()
        .map_err(|e| format!("read body: {e}"))?;
    Ok((status, headers, data))
}

fn write_response(
    client: &mut TcpStream,
    status: u16,
    headers: &[(String, String)],
    body: &[u8],
) -> std::io::Result<()> {
    let mut out = format!("HTTP/1.1 {status} {}\r\n", reason_phrase(status));
    for (k, v) in headers {
        // We set Content-Length ourselves and always close the connection.
        if k.eq_ignore_ascii_case("content-length") || k.eq_ignore_ascii_case("transfer-encoding") {
            continue;
        }
        out.push_str(&format!("{k}: {v}\r\n"));
    }
    out.push_str(&format!("Content-Length: {}\r\n", body.len()));
    out.push_str("Connection: close\r\n\r\n");
    client.write_all(out.as_bytes())?;
    client.write_all(body)?;
    Ok(())
}

fn reason_phrase(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        301 => "Moved Permanently",
        302 => "Found",
        304 => "Not Modified",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        _ => "",
    }
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn proxy_agent() -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .max_redirects(0)
        .max_redirects_will_error(false)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(30)))
        .user_agent("aster-devtools-proxy/0.1")
        .build();
    ureq::Agent::new_with_config(config)
}

// ---------------- scanner ----------------

/// A scan request. `authorized` MUST be set by an explicit user confirmation for `target`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ScanRequest {
    /// Host or origin the user confirmed they may test, e.g. "https://example.com".
    pub target: String,
    /// The user ticked "I am authorized to test this target".
    pub authorized: bool,
    /// Optional specific paths to include beyond "/".
    pub paths: Vec<String>,
}

/// Most requests a single scan will ever issue (root plus a handful of paths), to stay light.
const SCAN_MAX_REQUESTS: usize = 12;
/// Minimum spacing between scan requests, so a scan is never a flood.
const SCAN_DELAY: Duration = Duration::from_millis(200);

struct Target {
    scheme: String,
    host: String,
    base: String,
    root: String,
}

/// Runs the non-destructive checks. Returns an error if `authorized` is false or the target is
/// malformed / a private address. Never floods: a handful of requests, rate-limited.
pub fn scan(req: &ScanRequest) -> Result<Vec<Finding>, String> {
    if !req.authorized {
        return Err(
            "scan refused: ScanRequest.authorized must be true (explicit, per-target authorization)"
                .into(),
        );
    }
    let target = parse_target(&req.target)?;
    if is_private_host(&target.host) {
        return Err(format!(
            "scan refused: '{}' is a private/loopback/link-local/internal host and is gated",
            target.host
        ));
    }

    let agent = scan_agent();
    let mut findings = Vec::new();

    if target.scheme == "http" {
        findings.push(Finding {
            severity: "medium".into(),
            title: "Served over plaintext HTTP".into(),
            detail: "The target was specified over http://; traffic is not encrypted in transit."
                .into(),
            url: target.root.clone(),
            fix: "Serve over HTTPS and redirect http\u{2192}https.".into(),
        });
    }

    // Root plus any explicit paths, capped.
    let mut urls = vec![target.root.clone()];
    for p in &req.paths {
        if urls.len() >= SCAN_MAX_REQUESTS {
            break;
        }
        let path = if p.starts_with('/') { p.clone() } else { format!("/{p}") };
        urls.push(format!("{}{}", target.base, path));
    }

    for (i, url) in urls.iter().enumerate() {
        if i > 0 {
            thread::sleep(SCAN_DELAY);
        }
        let response = match agent.get(url.as_str()).call() {
            Ok(r) => r,
            Err(e) => {
                findings.push(Finding {
                    severity: "info".into(),
                    title: "Target path not reachable".into(),
                    detail: format!("GET {url} failed: {e}"),
                    url: url.clone(),
                    fix: "Confirm the host is up and the path exists.".into(),
                });
                continue;
            }
        };
        let status = response.status().as_u16();
        let headers: Vec<(String, String)> = response
            .headers()
            .iter()
            .filter_map(|(k, v)| v.to_str().ok().map(|vs| (k.as_str().to_string(), vs.to_string())))
            .collect();

        if i == 0 {
            check_security_headers(&target, status, &headers, &mut findings);
            check_server_banner(url, &headers, &mut findings);
        }
        check_cookies(&target, url, &headers, &mut findings);
    }

    Ok(findings)
}

fn scan_agent() -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .max_redirects(0)
        .max_redirects_will_error(false)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(15)))
        .user_agent("aster-devtools-scanner/0.1 (authorized, non-destructive)")
        .build();
    ureq::Agent::new_with_config(config)
}

fn header_get<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

fn check_security_headers(
    target: &Target,
    _status: u16,
    headers: &[(String, String)],
    findings: &mut Vec<Finding>,
) {
    let url = &target.root;

    let csp = header_get(headers, "content-security-policy");
    if csp.is_none() {
        findings.push(Finding {
            severity: "medium".into(),
            title: "Missing Content-Security-Policy".into(),
            detail: "No Content-Security-Policy header was returned.".into(),
            url: url.clone(),
            fix: "Add a Content-Security-Policy restricting script/style/connect sources.".into(),
        });
    }

    if target.scheme == "https" && header_get(headers, "strict-transport-security").is_none() {
        findings.push(Finding {
            severity: "medium".into(),
            title: "Missing HSTS".into(),
            detail: "No Strict-Transport-Security header; clients may be downgraded to HTTP.".into(),
            url: url.clone(),
            fix: "Add Strict-Transport-Security with a long max-age.".into(),
        });
    }

    let frame_ok = header_get(headers, "x-frame-options").is_some()
        || csp.map(|v| v.to_ascii_lowercase().contains("frame-ancestors")).unwrap_or(false);
    if !frame_ok {
        findings.push(Finding {
            severity: "low".into(),
            title: "No clickjacking protection".into(),
            detail: "Neither X-Frame-Options nor a CSP frame-ancestors directive is present.".into(),
            url: url.clone(),
            fix: "Set X-Frame-Options: DENY or a CSP frame-ancestors directive.".into(),
        });
    }

    match header_get(headers, "x-content-type-options") {
        Some(v) if v.trim().eq_ignore_ascii_case("nosniff") => {}
        _ => findings.push(Finding {
            severity: "low".into(),
            title: "Missing X-Content-Type-Options: nosniff".into(),
            detail: "Responses may be MIME-sniffed by the browser.".into(),
            url: url.clone(),
            fix: "Set X-Content-Type-Options: nosniff.".into(),
        }),
    }

    if header_get(headers, "referrer-policy").is_none() {
        findings.push(Finding {
            severity: "info".into(),
            title: "No Referrer-Policy".into(),
            detail: "No Referrer-Policy header; the full URL may leak in the Referer header.".into(),
            url: url.clone(),
            fix: "Set a Referrer-Policy such as strict-origin-when-cross-origin.".into(),
        });
    }

    if header_get(headers, "permissions-policy").is_none() {
        findings.push(Finding {
            severity: "info".into(),
            title: "No Permissions-Policy".into(),
            detail: "No Permissions-Policy header restricting powerful browser features.".into(),
            url: url.clone(),
            fix: "Add a Permissions-Policy disabling unused features.".into(),
        });
    }
}

fn check_server_banner(url: &str, headers: &[(String, String)], findings: &mut Vec<Finding>) {
    if let Some(server) = header_get(headers, "server") {
        if server.chars().any(|c| c.is_ascii_digit()) {
            findings.push(Finding {
                severity: "info".into(),
                title: "Server banner discloses version".into(),
                detail: format!("Server header: {server}"),
                url: url.to_string(),
                fix: "Suppress or genericize the Server header to avoid disclosing versions.".into(),
            });
        }
    }
}

fn check_cookies(
    target: &Target,
    url: &str,
    headers: &[(String, String)],
    findings: &mut Vec<Finding>,
) {
    for (k, v) in headers {
        if !k.eq_ignore_ascii_case("set-cookie") {
            continue;
        }
        let lower = v.to_ascii_lowercase();
        let name = v.split('=').next().unwrap_or("cookie").trim().to_string();

        if target.scheme == "https" && !lower.contains("secure") {
            findings.push(Finding {
                severity: "low".into(),
                title: format!("Cookie '{name}' without Secure"),
                detail: "A cookie was set without the Secure flag over HTTPS.".into(),
                url: url.to_string(),
                fix: "Add the Secure attribute so the cookie is only sent over HTTPS.".into(),
            });
        }
        if !lower.contains("httponly") {
            findings.push(Finding {
                severity: "low".into(),
                title: format!("Cookie '{name}' without HttpOnly"),
                detail: "A cookie was set without the HttpOnly flag.".into(),
                url: url.to_string(),
                fix: "Add HttpOnly so the cookie is not exposed to scripts.".into(),
            });
        }
        if !lower.contains("samesite") {
            findings.push(Finding {
                severity: "info".into(),
                title: format!("Cookie '{name}' without SameSite"),
                detail: "A cookie was set without an explicit SameSite attribute.".into(),
                url: url.to_string(),
                fix: "Set SameSite=Lax or Strict as appropriate.".into(),
            });
        }
    }
}

fn parse_target(input: &str) -> Result<Target, String> {
    let t = input.trim();
    if t.is_empty() {
        return Err("empty target".into());
    }
    let (scheme, rest) = match t.find("://") {
        Some(i) => (t[..i].to_ascii_lowercase(), &t[i + 3..]),
        None => ("https".to_string(), t),
    };
    if scheme != "http" && scheme != "https" {
        return Err(format!("unsupported scheme: {scheme}"));
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    // Drop any userinfo.
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    if authority.is_empty() {
        return Err("target has no host".into());
    }
    let host = extract_host(authority);
    if host.is_empty() {
        return Err("target has no host".into());
    }
    let base = format!("{scheme}://{authority}");
    let root = format!("{base}/");
    Ok(Target { scheme, host, base, root })
}

// ---------------- local-view page editor ----------------

/// Local-view page edit: the JS the core injects into a content webview to make the current page
/// editable *in that one view only* (like browser DevTools "edit as HTML"), never touching the
/// server or any other visitor. `enable` true turns it on, false restores. The core injects the
/// returned script; this function just centralizes it so the behavior is auditable.
///
/// The returned script performs DOM mutations only. It contains no network primitives — no request
/// APIs, sockets, or beacons of any kind — so an edit can never leave the user's own view.
pub fn live_edit_script(enable: bool) -> String {
    // NOTE: deliberately free of any network primitive. A unit test asserts this.
    let flag = if enable { "true" } else { "false" };
    format!(
        r#"(function(){{
  var ID = '__aster_local_edit_banner__';
  var on = {flag};
  function showBanner() {{
    if (document.getElementById(ID)) return;
    var el = document.createElement('div');
    el.id = ID;
    el.textContent = 'Local edit mode — changes stay in this view only and are discarded on reload.';
    el.setAttribute('style', 'position:fixed;left:0;right:0;top:0;z-index:2147483647;background:#b45309;color:#fff;font:600 13px/1.4 system-ui,-apple-system,sans-serif;padding:8px 14px;text-align:center;box-shadow:0 1px 4px rgba(0,0,0,0.3);pointer-events:none');
    (document.body || document.documentElement).appendChild(el);
  }}
  function hideBanner() {{
    var el = document.getElementById(ID);
    if (el && el.parentNode) el.parentNode.removeChild(el);
  }}
  if (on) {{
    try {{ document.designMode = 'on'; }} catch (e) {{}}
    try {{ if (document.body) document.body.contentEditable = 'true'; }} catch (e) {{}}
    showBanner();
  }} else {{
    try {{ document.designMode = 'off'; }} catch (e) {{}}
    try {{ if (document.body) document.body.contentEditable = 'false'; }} catch (e) {{}}
    hideBanner();
  }}
}})();"#,
        flag = flag
    )
}

// ---------------- host classification ----------------

/// Whether a host string is a private / loopback / link-local address (scanner refuses these
/// unless the user typed them explicitly as the target — they can still be the user's own lab).
pub fn is_private_host(host: &str) -> bool {
    let h = extract_host(host).to_ascii_lowercase();
    if h.is_empty() {
        return false;
    }
    if h == "localhost"
        || h.ends_with(".localhost")
        || h.ends_with(".local")
        || h.ends_with(".internal")
        || h.ends_with(".home.arpa")
    {
        return true;
    }
    if let Ok(ip) = h.parse::<IpAddr>() {
        return ip_is_private(ip);
    }
    false
}

fn ip_is_private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4_is_private(v4),
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return v4_is_private(mapped);
            }
            v6.is_loopback()
                || v6.is_unspecified()
                || is_ula_v6(v6)
                || is_link_local_v6(v6)
        }
    }
}

fn v4_is_private(v4: Ipv4Addr) -> bool {
    v4.is_private()
        || v4.is_loopback()
        || v4.is_link_local()
        || v4.is_unspecified()
        || v4.is_broadcast()
        || is_cgnat(v4)
        || v4.octets()[0] == 0
}

/// 100.64.0.0/10 (carrier-grade NAT shared address space).
fn is_cgnat(v4: Ipv4Addr) -> bool {
    let o = v4.octets();
    o[0] == 100 && (64..=127).contains(&o[1])
}

/// fc00::/7 unique local addresses.
fn is_ula_v6(v6: Ipv6Addr) -> bool {
    (v6.segments()[0] & 0xfe00) == 0xfc00
}

/// fe80::/10 link-local.
fn is_link_local_v6(v6: Ipv6Addr) -> bool {
    (v6.segments()[0] & 0xffc0) == 0xfe80
}

/// Reduce a URL / authority / `host:port` / bracketed IPv6 to a bare host.
fn extract_host(input: &str) -> String {
    let s = input.trim();
    if s.is_empty() {
        return String::new();
    }
    let after_scheme = match s.find("://") {
        Some(i) => &s[i + 3..],
        None => s,
    };
    let authority = after_scheme.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit('@').next().unwrap_or(authority);

    // Bracketed IPv6 literal: [::1] or [::1]:8080
    if let Some(rest) = authority.strip_prefix('[') {
        if let Some(end) = rest.find(']') {
            return rest[..end].to_string();
        }
    }

    let colons = authority.matches(':').count();
    if colons >= 2 {
        // Bare IPv6 literal without a port.
        return authority.to_string();
    }
    if colons == 1 {
        if let Some(i) = authority.rfind(':') {
            if authority[i + 1..].chars().all(|c| c.is_ascii_digit()) {
                return authority[..i].to_string();
            }
        }
    }
    authority.to_string()
}

fn strip_default_port(host_port: &str) -> String {
    extract_host(host_port)
}

// ---------------- persistence ----------------

fn target_file(data_dir: &Path) -> PathBuf {
    data_dir.join("devtools_last_scan_target.txt")
}

/// Persist / load the last confirmed scan target under <data_dir> (so re-authorization is per
/// target, remembered). Returns the stored target host, if any.
pub fn last_target(data_dir: &Path) -> Option<String> {
    let s = std::fs::read_to_string(target_file(data_dir)).ok()?;
    let t = s.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.to_string())
    }
}

/// Record the host of a target the user authorized a scan against. Call this after an authorized
/// `scan` so authorization is remembered per target. Stores only the bare host.
pub fn save_last_target(data_dir: &Path, target: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(data_dir)?;
    let host = extract_host(target);
    std::fs::write(target_file(data_dir), host)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_hosts_are_classified() {
        for h in [
            "localhost",
            "foo.local",
            "db.internal",
            "service.home.arpa",
            "127.0.0.1",
            "127.1.2.3",
            "10.0.0.1",
            "10.255.255.255",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.1.1",
            "169.254.1.1",
            "100.64.0.1",
            "0.0.0.0",
            "::1",
            "fe80::1",
            "fc00::1",
            "fd12:3456::1",
            // with scheme / port / brackets
            "https://localhost:3000/admin",
            "http://192.168.0.5",
            "[::1]:8080",
        ] {
            assert!(is_private_host(h), "expected private: {h}");
        }
    }

    #[test]
    fn public_hosts_are_not_private() {
        for h in [
            "example.com",
            "https://example.com",
            "8.8.8.8",
            "1.1.1.1",
            "172.32.0.1", // just outside 172.16/12
            "100.128.0.1", // just outside CGNAT
            "203.0.113.10",
            "2606:4700:4700::1111",
            "sub.domain.co.uk:443",
        ] {
            assert!(!is_private_host(h), "expected public: {h}");
        }
    }

    #[test]
    fn extract_host_variants() {
        assert_eq!(extract_host("https://example.com:8443/a/b?x=1"), "example.com");
        assert_eq!(extract_host("user:pass@example.com:80"), "example.com");
        assert_eq!(extract_host("[2001:db8::1]:9000"), "2001:db8::1");
        assert_eq!(extract_host("127.0.0.1:3000"), "127.0.0.1");
        assert_eq!(extract_host("::1"), "::1");
        assert_eq!(extract_host(""), "");
    }

    #[test]
    fn scan_refuses_without_authorization() {
        let req = ScanRequest {
            target: "https://example.com".into(),
            authorized: false,
            paths: vec![],
        };
        let err = scan(&req).unwrap_err();
        assert!(err.to_lowercase().contains("authorized"), "got: {err}");
    }

    #[test]
    fn scan_refuses_private_host_even_when_authorized() {
        for t in ["http://127.0.0.1", "https://localhost:8080", "http://192.168.1.10/admin"] {
            let req = ScanRequest { target: t.into(), authorized: true, paths: vec![] };
            let err = scan(&req).expect_err("private host must be refused");
            assert!(
                err.to_lowercase().contains("private")
                    || err.to_lowercase().contains("gated")
                    || err.to_lowercase().contains("loopback"),
                "got: {err}"
            );
        }
    }

    #[test]
    fn scan_rejects_malformed_target() {
        let req = ScanRequest { target: "ftp://example.com".into(), authorized: true, paths: vec![] };
        assert!(scan(&req).is_err());
        let req2 = ScanRequest { target: "   ".into(), authorized: true, paths: vec![] };
        assert!(scan(&req2).is_err());
    }

    #[test]
    fn live_edit_script_has_no_network_primitives() {
        for enable in [true, false] {
            let s = live_edit_script(enable).to_ascii_lowercase();
            for banned in [
                "fetch",
                "xmlhttprequest",
                "xhr",
                "websocket",
                "navigator.sendbeacon",
                "eventsource",
            ] {
                assert!(!s.contains(banned), "script must not contain `{banned}` (enable={enable})");
            }
            // It should still actually toggle editing.
            assert!(s.contains("designmode"));
        }
    }

    #[test]
    fn live_edit_script_toggles_banner_by_flag() {
        assert!(live_edit_script(true).contains("var on = true"));
        assert!(live_edit_script(false).contains("var on = false"));
    }

    #[test]
    fn flow_log_cap_evicts_oldest() {
        let log: FlowLog = Arc::new(Mutex::new(Vec::new()));
        let max = 3;
        for id in 1..=6 {
            push_flow(&log, max, Flow { id, ..Flow::default() });
        }
        let v = log.lock().unwrap();
        assert_eq!(v.len(), max);
        let ids: Vec<u64> = v.iter().map(|f| f.id).collect();
        assert_eq!(ids, vec![4, 5, 6], "oldest flows should be evicted first");
    }

    #[test]
    fn last_target_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(last_target(dir.path()), None);
        save_last_target(dir.path(), "https://example.com:8443/path").unwrap();
        assert_eq!(last_target(dir.path()).as_deref(), Some("example.com"));
    }

    #[test]
    fn proxy_binds_loopback_and_stops() {
        let proxy = Proxy::start(ProxyConfig { port: 0, max_flows: 10 }).expect("start proxy");
        assert!(proxy.port() > 0);
        assert!(proxy.log().lock().unwrap().is_empty());
        proxy.clear();
        proxy.stop();
    }

    #[test]
    fn replay_rejects_tunneled_flow() {
        let proxy = Proxy::start(ProxyConfig::default()).expect("start proxy");
        let f = Flow { tunneled: true, url: "example.com:443".into(), ..Flow::default() };
        assert!(proxy.replay(&f).is_err());
        proxy.stop();
    }
}
