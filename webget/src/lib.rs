//! **Fetches pictures named by `http://` and `https://` addresses.**
//!
//! This is the only place in the workspace that opens a network connection for a picture of
//! a document. It is used only when the user chose "web" for where pictures are loaded from
//! (`typeset::adoc::ImageFrom::Web`); the engine itself has no network code. The button "Check for
//! updates" of the About page uses it too, when it is pressed (`ui::update`).
//!
//! The rules (the design record is docs/design/safety.ja.adoc, decision 6):
//!
//! * only the schemes `http` and `https`; no user name in the address
//! * at most [`MAX_REDIRECTS`] redirects, each one followed here (not by the HTTP library) so
//!   that every hop is checked; a redirect from `https` to `http`, or to another scheme, is refused
//! * connect timeout [`CONNECT_TIMEOUT`], [`PICTURE_TIMEOUT`] for one picture, and the caller's
//!   deadline for the whole document
//! * at most [`MAX_BYTES`] for one picture; only status 200 is accepted
//! * GET only, no cookies, no `Authorization`, no `Referer`, `Accept-Encoding: identity`
//! * destinations that are this machine or link-local are refused (see [`ip_refused`]), checked
//!   on the addresses the name resolves to, for the first request and for every redirect.
//!   Addresses of a private network (`10.0.0.0/8` and so on) are allowed
//! * the proxy variables (`http_proxy`, `https_proxy`, `no_proxy`) are honoured; when a proxy
//!   is used only the written host name or address can be checked here
//! * certificates are checked against the store of the OS
//!
//! Every failure is a short reason in Japanese (the same language as the notes of the engine);
//! the caller puts the address in front of it. Nothing here panics on bad input.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ureq::http::Uri;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};

/// The most bytes read for one picture (32 MiB)
pub const MAX_BYTES: u64 = 32 << 20;
/// The most redirects followed for one picture
pub const MAX_REDIRECTS: usize = 5;
/// The time allowed to open a connection
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// The time allowed for one picture, redirects and reading included
pub const PICTURE_TIMEOUT: Duration = Duration::from_secs(30);
/// The time allowed for all pictures of a document
pub const TOTAL_TIMEOUT: Duration = Duration::from_secs(60);
/// How many pictures are fetched at the same time
const WORKERS: usize = 4;

/// The text of the error the resolver gives for a refused address
const REFUSED_MARK: &str = "webget: refused address";
/// The reason given for a refused destination
const REFUSED_NOTE: &str = "この PC の中や、リンクローカルのアドレスは読み込みません";

/// True for an address that is this machine or link-local: `127.0.0.0/8`, `::1`, `0.0.0.0`,
/// `::`, `169.254.0.0/16` and `fe80::/10` (and an IPv4 address written as IPv6, `::ffff:a.b.c.d`).
/// Addresses of a private network (`10/8`, `172.16/12`, `192.168/16`, `fc00::/7`) are not refused.
pub fn ip_refused(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => v4_refused(a),
        IpAddr::V6(a) => {
            if let Some(v4) = a.to_ipv4_mapped() {
                return v4_refused(v4);
            }
            a.is_loopback() || a.is_unspecified() || (a.segments()[0] & 0xffc0) == 0xfe80
        }
    }
}

fn v4_refused(a: Ipv4Addr) -> bool {
    a.is_loopback() || a.is_unspecified() || a.is_link_local()
}

/// True for a host as it is written in an address (a name, or a literal address with the
/// brackets of IPv6) that is this machine: `localhost`, a name ending in `.localhost`, or a
/// literal address that [`ip_refused`] refuses. A name made only of numbers and dots, or a
/// number written in hexadecimal, is refused too, because the system may read it as an IPv4
/// address (`2130706433` is `127.0.0.1`).
pub fn host_refused(host: &str) -> bool {
    let h = host.trim_start_matches('[').trim_end_matches(']').trim_end_matches('.').to_ascii_lowercase();
    if h == "localhost" || h.ends_with(".localhost") {
        return true;
    }
    if let Ok(ip) = h.parse::<IpAddr>() {
        return ip_refused(ip);
    }
    // Odd IPv4 forms ("127.1", "0x7f.0.0.1", "2130706433") that are not a normal dotted address
    !h.is_empty()
        && h.split('.').all(|p| {
            !p.is_empty()
                && (p.chars().all(|c| c.is_ascii_digit()) || (p.starts_with("0x") && p.len() > 2 && p[2..].chars().all(|c| c.is_ascii_hexdigit())))
        })
}

/// Which addresses the checks refuse. [`Policy::default`] is the real one; the tests make an
/// exception for the ports of their own servers on this machine.
#[derive(Clone, Debug)]
struct Policy {
    /// Ports on a loopback address that are allowed (the tests only)
    loopback_ports: Vec<u16>,
    /// Whether the proxy variables are read (false in the tests)
    env_proxy: bool,
}

impl Default for Policy {
    fn default() -> Self {
        Policy { loopback_ports: Vec::new(), env_proxy: true }
    }
}

impl Policy {
    fn addr_refused(&self, a: SocketAddr) -> bool {
        ip_refused(a.ip()) && !self.loopback_ports.contains(&a.port())
    }
    fn host_refused(&self, host: &str, port: u16) -> bool {
        host_refused(host) && !self.loopback_ports.contains(&port)
    }
}

/// Resolves a name with the system and keeps only addresses that are allowed. The address of a
/// proxy is not checked: a proxy on this machine is a normal setup.
#[derive(Debug)]
struct Guard {
    policy: Policy,
}

impl Resolver for Guard {
    fn resolve(&self, uri: &Uri, config: &ureq::config::Config, timeout: NextTimeout) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let found = DefaultResolver::default().resolve(uri, config, timeout)?;
        if let Some(p) = config.proxy() {
            if p.uri().authority() == uri.authority() {
                return Ok(found);
            }
        }
        let mut kept = self.empty();
        for a in found.iter() {
            if !self.policy.addr_refused(*a) {
                kept.push(*a);
            }
        }
        if kept.is_empty() {
            return Err(ureq::Error::Io(std::io::Error::new(std::io::ErrorKind::PermissionDenied, REFUSED_MARK)));
        }
        Ok(kept)
    }
}

struct Agent {
    inner: ureq::Agent,
    policy: Policy,
}

// The ring provider is marked deprecated only because it has no post-quantum key exchange,
// which a picture fetch does not need; it is the provider the workspace already builds.
#[allow(deprecated)]
fn agent(policy: &Policy) -> Agent {
    let tls = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .root_certs(RootCerts::PlatformVerifier)
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .build();
    let mut cfg = ureq::config::Config::builder()
        .tls_config(tls)
        // Redirects are followed by `Agent::get`, so that every hop is checked
        .max_redirects(0)
        .http_status_as_error(false)
        .user_agent("aiseed-office")
        .accept_encoding("identity")
        .timeout_connect(Some(CONNECT_TIMEOUT));
    if !policy.env_proxy {
        cfg = cfg.proxy(None);
    }
    Agent { inner: ureq::Agent::with_parts(cfg.build(), DefaultConnector::default(), Guard { policy: policy.clone() }), policy: policy.clone() }
}

/// Parses an address for a fetch: `http` or `https`, with a host and without a user name
fn parse(url: &str) -> Result<Uri, String> {
    let url = url.trim();
    let url = url.split('#').next().unwrap_or(url);
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return Err("http と https 以外のアドレスは読み込みません".to_string());
    }
    let uri: Uri = url.parse().map_err(|_| "アドレスを読めません".to_string())?;
    let Some(auth) = uri.authority() else { return Err("アドレスにサーバー名がありません".to_string()) };
    if auth.as_str().contains('@') {
        return Err("ユーザー名の入ったアドレスは読み込みません".to_string());
    }
    Ok(uri)
}

fn port_of(uri: &Uri) -> u16 {
    uri.port_u16().unwrap_or(if uri.scheme_str() == Some("https") { 443 } else { 80 })
}

/// The address a `Location` header names, taken from the address `base` it was answered for
fn join(base: &Uri, location: &str) -> Option<String> {
    let location = location.trim();
    let scheme = base.scheme_str()?;
    let auth = base.authority()?.as_str();
    // A scheme in front ("https://…", "ftp://…", "file:///…", "data:…") makes it a whole address
    if let Some(i) = location.find(':') {
        let head = &location[..i];
        if !head.is_empty() && !head.contains('/') && head.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)) {
            return Some(location.to_string());
        }
    }
    if let Some(rest) = location.strip_prefix("//") {
        return Some(format!("{scheme}://{rest}"));
    }
    if location.starts_with('/') {
        return Some(format!("{scheme}://{auth}{location}"));
    }
    let path = base.path();
    let dir = &path[..path.rfind('/').map_or(0, |i| i + 1)];
    Some(format!("{scheme}://{auth}{dir}{location}"))
}

/// Whether a redirect from `from` to `to` may be followed
fn redirect_check(from: &Uri, to: &Uri) -> Result<(), String> {
    if from.scheme_str() == Some("https") && to.scheme_str() == Some("http") {
        return Err("https から http への転送は読み込みません".to_string());
    }
    Ok(())
}

/// The reason for an error of the HTTP library
fn explain(e: &ureq::Error) -> String {
    use ureq::Error as E;
    match e {
        E::Timeout(_) => "時間切れです".to_string(),
        E::HostNotFound => "サーバーが見つかりません".to_string(),
        E::BodyExceedsLimit(_) => format!("大きすぎます({} MB まで)", MAX_BYTES >> 20),
        E::Io(io) if io.kind() == std::io::ErrorKind::PermissionDenied && io.to_string() == REFUSED_MARK => REFUSED_NOTE.to_string(),
        E::Io(io) => format!("つながりません({})", io.kind()),
        E::ConnectionFailed => "つながりません".to_string(),
        E::Tls(_) | E::Rustls(_) | E::Pem(_) => "証明書または TLS の確認に失敗しました".to_string(),
        _ => "読み込めません".to_string(),
    }
}

impl Agent {
    /// Gets one picture: follows redirects, checks every hop, stops at `deadline`
    fn get(&self, url: &str, deadline: Instant) -> Result<Vec<u8>, String> {
        let mut uri = parse(url)?;
        let mut hops = 0usize;
        loop {
            if self.policy.host_refused(uri.host().unwrap_or(""), port_of(&uri)) {
                return Err(REFUSED_NOTE.to_string());
            }
            let left = deadline.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()).ok_or_else(|| "時間切れです".to_string())?;
            let mut resp =
                self.inner.get(uri.clone()).config().timeout_global(Some(left)).build().call().map_err(|e| explain(&e))?;
            let status = resp.status().as_u16();
            if matches!(status, 301 | 302 | 303 | 307 | 308) {
                hops += 1;
                if hops > MAX_REDIRECTS {
                    return Err(format!("転送が {MAX_REDIRECTS} 回を超えました"));
                }
                let loc = resp
                    .headers()
                    .get("location")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|l| join(&uri, l))
                    .ok_or_else(|| "転送先が分かりません".to_string())?;
                let next = parse(&loc).map_err(|e| if e.starts_with("http と https") { "http と https 以外のアドレスへの転送は読み込みません".to_string() } else { e })?;
                redirect_check(&uri, &next)?;
                uri = next;
                continue;
            }
            if status != 200 {
                return Err(format!("サーバーの答えが 200 ではありません({status})"));
            }
            if resp.body().content_length().is_some_and(|n| n > MAX_BYTES) {
                return Err(format!("大きすぎます({} MB まで)", MAX_BYTES >> 20));
            }
            return resp.body_mut().with_config().limit(MAX_BYTES).read_to_vec().map_err(|e| explain(&e));
        }
    }
}

/// Gets one picture; `deadline` is when the caller stops waiting. The time for the picture is
/// [`PICTURE_TIMEOUT`] or less.
pub fn fetch(url: &str, deadline: Instant) -> Result<Vec<u8>, String> {
    fetch_with(&Policy::default(), url, deadline)
}

fn fetch_with(policy: &Policy, url: &str, deadline: Instant) -> Result<Vec<u8>, String> {
    agent(policy).get(url, deadline.min(Instant::now() + PICTURE_TIMEOUT))
}

/// Gets many pictures, a few at a time, within `total` for all of them. A picture not started
/// by then gets the reason "時間切れです". The result has one entry for each address given.
pub fn fetch_all(urls: &[String], total: Duration) -> HashMap<String, Result<Vec<u8>, String>> {
    fetch_all_with(&Policy::default(), urls, total)
}

fn fetch_all_with(policy: &Policy, urls: &[String], total: Duration) -> HashMap<String, Result<Vec<u8>, String>> {
    let deadline = Instant::now() + total;
    let agent = agent(policy);
    let next = AtomicUsize::new(0);
    let done: Mutex<HashMap<String, Result<Vec<u8>, String>>> = Mutex::new(HashMap::new());
    std::thread::scope(|s| {
        for _ in 0..WORKERS.min(urls.len()) {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::SeqCst);
                let Some(url) = urls.get(i) else { break };
                let r = agent.get(url, deadline.min(Instant::now() + PICTURE_TIMEOUT));
                if let Ok(mut m) = done.lock() {
                    m.insert(url.clone(), r);
                }
            });
        }
    });
    done.into_inner().unwrap_or_default()
}

#[cfg(test)]
mod tests;
