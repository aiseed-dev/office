//! writer の外との出入り(main.rs から純移動 2026-08-08。部屋割りの4歩目)。
//! 排他ロック・署名の鍵・網(HTTP)・URL の組み立てと名乗り。**純移動**

// 排他ロック・署名の鍵・16進は ops(calc と writer で1本。2026-08-12 段A)。
// 訳の要る文言だけ、ここで包む(calc 側と同文 — ずれてよいのは言葉だけ)
// 16進と .sig の道の組み立ては、署名の中身ごと ops へ移りました
// (2026-08-21)。ここから使う物だけ残します
pub(crate) use ops::{lock_identity, lock_path_for};

/// 先客のロックを読む(あれば名乗りを返す)。自分自身のロックは先客と見ない。
pub(crate) fn foreign_lock(p: &std::path::Path) -> Option<String> {
    ops::foreign_lock(p, ui::t!("someone"))
}

/// **自動復旧の控え**(2026-08-21 の B-3)。
///
/// 表にしかありませんでした。落ちたとき・電源が切れたときに失う分を
/// 減らすための別の控えで、**原本は上書きしません**。無事に保存できたら
/// 消します。置き場と道の作り方は `ops` の1本で、表と共通です。
///
/// The content is in the format the document is saved in (`ext`), so that nothing of its look is
/// lost and recovering is opening the copy.
pub(crate) fn backup_path(orig: Option<&std::path::Path>, ext: &str) -> std::path::PathBuf {
    ops::recover_path_for(orig, ext, "未保存の文書")
}

/// 鍵が用意できなかった理由を、その言語の文で言う(本体は ops)。
///
/// **鍵を読む所そのものは ops の1本**です(2026-08-21 に署名の中身も
/// そちらへ移しました)。ここに残るのは訳の要る文言だけで、置き場を
/// アプリ側にするのは、訳の走査が `calc/src` `writer/src` `ui/src` しか
/// 見ないからです。
pub(crate) fn key_err_msg(e: ops::KeyErr) -> String {
    match e {
        ops::KeyErr::Corrupt => ui::t!("key_file_damaged_config").to_string(),
        ops::KeyErr::NoRandom(e) => ui::tf!("cant_get_random_numbers", e).to_string(),
        ops::KeyErr::CantStore(e) => ui::tf!("cant_store_key", e).to_string(),
    }
}

/// The parts of an `http://` or `https://` address: whether it is https, the host, the port,
/// the host as it is written in the address, and the path with its query (no fragment). `None`
/// for any other text, and for one with a line break or another control character in it.
fn url_parts(url: &str) -> Option<(bool, String, u16, String, String)> {
    let cut = |scheme: &str| url.get(..scheme.len()).filter(|s| s.eq_ignore_ascii_case(scheme)).map(|_| &url[scheme.len()..]);
    let (https, rest) = match (cut("https://"), cut("http://")) {
        (Some(r), _) => (true, r),
        (_, Some(r)) => (false, r),
        _ => return None,
    };
    if rest.chars().any(char::is_control) {
        return None;
    }
    let rest = rest.split('#').next().unwrap_or("");
    let end = rest.find(['/', '?']).unwrap_or(rest.len());
    let (shown, path) = (&rest[..end], rest[end..].replace(' ', "%20"));
    let (host, port) = match shown.strip_prefix('[') {
        Some(r) => r.split_once(']').map(|(h, p)| (h, p.strip_prefix(':')))?,
        None => shown.split_once(':').map_or((shown, None), |(h, p)| (h, Some(p))),
    };
    let port = match port {
        Some(p) => p.parse().ok()?,
        None if https => 443,
        None => 80,
    };
    if host.is_empty() || host.contains(['@', ' ', '\\']) {
        return None;
    }
    let path = if path.starts_with('/') { path } else { format!("/{path}") };
    Some((https, host.to_ascii_lowercase(), port, shown.to_string(), path))
}

/// Whether two addresses are of the same scheme, host and port.
pub(crate) fn same_origin(a: &str, b: &str) -> bool {
    match (url_parts(a), url_parts(b)) {
        (Some(a), Some(b)) => (a.0, a.1, a.2) == (b.0, b.1, b.2),
        _ => false,
    }
}

/// The largest answer that is taken from a server.
const LARGEST_ANSWER: u64 = 64 << 20;

/// A small HTTP client (http and https, 2026-08-04). It asks with HTTP/1.0, so that no answer
/// comes in chunks. Redirects are followed up to five times: a form goes on only to the origin
/// it was sent to (307 and 308), and becomes a GET otherwise, as in a browser. GET has no body;
/// POST has an urlencoded form. Returns the content and the last address
pub(crate) fn http_fetch(url: &str, body: Option<&str>) -> Result<(Vec<u8>, String), String> {
    use std::io::{BufRead as _, Read as _, Write as _};
    use std::net::ToSocketAddrs as _;
    let wait = std::time::Duration::from_secs(15);
    let (mut url, mut body) = (url.to_string(), body);
    for _ in 0..5 {
        let Some((https, host, port, shown, path)) = url_parts(&url) else {
            return Err(ui::t!("use_http_https_url").into());
        };
        let cant = |e: std::io::Error| ui::tf!("cant_connect", shown, e).to_string();
        let mut sock = Err(std::io::ErrorKind::NotFound.into());
        for a in (host.as_str(), port).to_socket_addrs().map_err(cant)? {
            sock = std::net::TcpStream::connect_timeout(&a, wait);
            if sock.is_ok() {
                break;
            }
        }
        let sock = sock.map_err(cant)?;
        sock.set_read_timeout(Some(wait)).ok();
        sock.set_write_timeout(Some(wait)).ok();
        let head = format!("Host: {shown}\r\nUser-Agent: aiseed-writer\r\nConnection: close\r\n");
        let req = match body {
            Some(b) => format!(
                "POST {path} HTTP/1.0\r\n{head}Content-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{b}",
                b.len()
            ),
            None => format!("GET {path} HTTP/1.0\r\n{head}\r\n"),
        };
        // http and https are read in the same way
        let mut stream: Box<dyn ReadWrite> = if https {
            let mut roots = rustls::RootCertStore::empty();
            roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
            // Deprecated only because it has no post-quantum key exchange (see webget)
            #[allow(deprecated)]
            let cfg = rustls::ClientConfig::builder_with_provider(std::sync::Arc::new(rustls::crypto::ring::default_provider()))
                .with_safe_default_protocol_versions()
                .map_err(|e| e.to_string())?
                .with_root_certificates(roots)
                .with_no_client_auth();
            let name = rustls::pki_types::ServerName::try_from(host.clone())
                .map_err(|_| ui::tf!("bad_host_name", host))?;
            let conn = rustls::ClientConnection::new(std::sync::Arc::new(cfg), name)
                .map_err(|e| e.to_string())?;
            Box::new(rustls::StreamOwned::new(conn, sock))
        } else {
            Box::new(sock)
        };
        stream.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
        let mut r = std::io::BufReader::new(stream.take(LARGEST_ANSWER));
        let mut status = String::new();
        r.read_line(&mut status).map_err(|e| e.to_string())?;
        let code = status.split_whitespace().nth(1).unwrap_or("").to_string();
        let mut location: Option<String> = None;
        let mut line = Vec::new();
        loop {
            line.clear();
            if r.read_until(b'\n', &mut line).map_err(|e| e.to_string())? == 0 || line.trim_ascii().is_empty() {
                break;
            }
            let l = String::from_utf8_lossy(&line);
            if let Some((_, v)) = l.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case("location")) {
                location = Some(v.trim().to_string());
            }
        }
        if let (Some(loc), "301" | "302" | "303" | "307" | "308") = (&location, code.as_str()) {
            let next = resolve_url(&url, loc);
            if body.is_some() && matches!(code.as_str(), "307" | "308") {
                if !same_origin(&url, &next) {
                    return Err(ui::t!("target_differs_origin_not").into());
                }
            } else {
                body = None;
            }
            url = next;
            continue;
        }
        if code != "200" {
            return Err(ui::tf!("server_response", status.trim()));
        }
        let mut out = Vec::new();
        r.read_to_end(&mut out).map_err(|e| e.to_string())?;
        if r.get_ref().limit() == 0 {
            return Err(ui::tf!("server_response", format!("> {} MB", LARGEST_ANSWER >> 20)));
        }
        return Ok((out, url));
    }
    Err(ui::t!("too_many_redirects_5").into())
}

trait ReadWrite: std::io::Read + std::io::Write {}
impl<T: std::io::Read + std::io::Write> ReadWrite for T {}

/// 相対の URL を今の場所から解く(部分集合)
pub(crate) fn resolve_url(base: &str, href: &str) -> String {
    if href.starts_with("http://") || href.starts_with("https://") {
        return href.to_string();
    }
    let scheme_end = base.find("://").map(|i| i + 3).unwrap_or(0);
    let host_end = base[scheme_end..]
        .find('/')
        .map(|i| scheme_end + i)
        .unwrap_or(base.len());
    if let Some(rest) = href.strip_prefix("//") {
        return format!("{}{rest}", &base[..scheme_end]);
    }
    if href.starts_with('/') {
        return format!("{}{href}", &base[..host_end]);
    }
    match base.rfind('/').filter(|i| *i > host_end) {
        Some(i) => format!("{}{href}", &base[..i + 1]),
        None => format!("{}/{href}", &base[..host_end]),
    }
}

pub(crate) fn urlenc(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                o.push(b as char)
            }
            b' ' => o.push('+'),
            _ => o.push_str(&format!("%{b:02X}")),
        }
    }
    o
}

