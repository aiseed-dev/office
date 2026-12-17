//! Tests that need no internet: servers on this machine, with the loopback exception of
//! [`Policy`] for the ports of the test servers only.

use super::*;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::AtomicBool;

/// A server on 127.0.0.1 that answers each connection with what `reply` makes of the request
struct Server {
    port: u16,
    hits: Arc<AtomicUsize>,
    requests: Arc<Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
}

impl Server {
    fn start(reply: impl Fn(&str) -> Vec<u8> + Send + 'static) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let (hits, requests, stop) = (Arc::new(AtomicUsize::new(0)), Arc::new(Mutex::new(Vec::new())), Arc::new(AtomicBool::new(false)));
        let (h, r, s) = (hits.clone(), requests.clone(), stop.clone());
        std::thread::spawn(move || {
            while !s.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((mut c, _)) => {
                        h.fetch_add(1, Ordering::SeqCst);
                        c.set_nonblocking(false).unwrap();
                        c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                        let mut req = Vec::new();
                        let mut b = [0u8; 1024];
                        while !req.windows(4).any(|w| w == b"\r\n\r\n") {
                            match c.read(&mut b) {
                                Ok(0) | Err(_) => break,
                                Ok(n) => req.extend_from_slice(&b[..n]),
                            }
                        }
                        let req = String::from_utf8_lossy(&req).to_string();
                        let out = reply(&req);
                        r.lock().unwrap().push(req);
                        let _ = c.write_all(&out);
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(5)),
                }
            }
        });
        Server { port, hits, requests, stop }
    }
    fn hits(&self) -> usize {
        self.hits.load(Ordering::SeqCst)
    }
    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

fn ok(body: &[u8]) -> Vec<u8> {
    let mut v = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).into_bytes();
    v.extend_from_slice(body);
    v
}

fn redirect(to: &str) -> Vec<u8> {
    format!("HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").into_bytes()
}

/// The exception for the ports of the servers given
fn allow(ports: &[u16]) -> Policy {
    Policy { loopback_ports: ports.to_vec(), env_proxy: false }
}

fn soon() -> Instant {
    Instant::now() + Duration::from_secs(20)
}

#[test]
fn addresses_of_this_machine_and_link_local_are_refused() {
    for a in ["127.0.0.1", "127.9.9.9", "0.0.0.0", "169.254.169.254", "::1", "::", "fe80::1", "febf::1", "::ffff:127.0.0.1", "::ffff:169.254.1.1"] {
        assert!(ip_refused(a.parse().unwrap()), "{a} must be refused");
    }
    for a in ["10.1.2.3", "172.16.0.1", "172.31.255.255", "192.168.1.1", "fc00::1", "fd12::1", "8.8.8.8", "2001:db8::1", "fec0::1", "::ffff:10.0.0.1", "169.253.0.1"] {
        assert!(!ip_refused(a.parse().unwrap()), "{a} must be allowed");
    }
}

#[test]
fn host_names_of_this_machine_are_refused() {
    for h in ["localhost", "LOCALHOST", "localhost.", "a.localhost", "127.0.0.1", "[::1]", "[fe80::1]", "0.0.0.0", "2130706433", "127.1", "0x7f.0.0.1", "0x7f000001"] {
        assert!(host_refused(h), "{h} must be refused");
    }
    for h in ["example.com", "10.0.0.5", "192.168.0.10", "intranet", "a1.example.org", "[fd00::1]"] {
        assert!(!host_refused(h), "{h} must be allowed");
    }
}

#[test]
fn only_http_and_https_addresses_without_a_user_are_parsed() {
    assert!(parse("https://example.com/a.png").is_ok());
    assert!(parse("http://example.com:8080/a.png?x=1#frag").is_ok());
    for bad in ["ftp://example.com/a.png", "file:///etc/passwd", "data:image/png;base64,AAAA", "https://user:pw@example.com/a.png", "/a.png", "", "https://"] {
        assert!(parse(bad).is_err(), "{bad} must not be parsed");
    }
}

#[test]
fn a_location_is_joined_to_the_address_it_came_from() {
    let base: Uri = "https://example.com/a/b/c.png".parse().unwrap();
    assert_eq!(join(&base, "https://other.org/x").unwrap(), "https://other.org/x");
    assert_eq!(join(&base, "//cdn.org/x").unwrap(), "https://cdn.org/x");
    assert_eq!(join(&base, "/x.png").unwrap(), "https://example.com/x.png");
    assert_eq!(join(&base, "d.png").unwrap(), "https://example.com/a/b/d.png");
    assert_eq!(join(&base, "ftp://example.com/x").unwrap(), "ftp://example.com/x");
    assert_eq!(join(&base, "file:///etc/passwd").unwrap(), "file:///etc/passwd");
}

#[test]
fn a_redirect_from_https_to_http_is_refused() {
    let s: Uri = "https://example.com/a".parse().unwrap();
    let p: Uri = "http://example.com/a".parse().unwrap();
    assert!(redirect_check(&s, &p).is_err());
    assert!(redirect_check(&p, &s).is_ok());
    assert!(redirect_check(&s, &s).is_ok());
    assert!(redirect_check(&p, &p).is_ok());
}

#[test]
fn this_machine_is_refused_before_any_connection() {
    let s = Server::start(|_| ok(b"secret"));
    let e = fetch(&s.url("/a.png"), soon()).unwrap_err();
    assert!(e.contains("リンクローカル"), "{e}");
    let e = fetch(&format!("http://localhost:{}/a.png", s.port), soon()).unwrap_err();
    assert!(e.contains("リンクローカル"), "{e}");
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(s.hits(), 0, "no connection is made to a refused address");
}

#[test]
fn a_name_that_resolves_to_this_machine_is_refused_by_the_resolver() {
    // `localhost` is caught by name; a name the system resolves to 127.0.0.1 is caught on the
    // resolved address. "localhost6" or "ip6-localhost" exist on some systems only, so the test
    // uses the policy with an address check on a literal given in a form the host check lets
    // through: an IPv4-mapped IPv6 literal is caught by `ip_refused` in both places.
    let s = Server::start(|_| ok(b"secret"));
    let e = fetch(&format!("http://[::ffff:127.0.0.1]:{}/a.png", s.port), soon()).unwrap_err();
    assert!(e.contains("リンクローカル"), "{e}");
    assert_eq!(s.hits(), 0);
}

#[test]
fn a_picture_is_fetched_with_the_plain_request_headers() {
    let s = Server::start(|_| ok(b"PICTURE"));
    let got = fetch_with(&allow(&[s.port]), &s.url("/a.png"), soon()).unwrap();
    assert_eq!(got, b"PICTURE");
    let req = s.requests.lock().unwrap()[0].to_ascii_lowercase();
    assert!(req.starts_with("get /a.png http/1.1"), "{req}");
    assert!(req.contains("user-agent: aiseed-office"), "{req}");
    assert!(req.contains("accept-encoding: identity"), "{req}");
    for h in ["cookie:", "authorization:", "referer:"] {
        assert!(!req.contains(h), "{h} must not be sent: {req}");
    }
}

#[test]
fn a_redirect_to_this_machine_is_refused_and_not_followed() {
    let target = Server::start(|_| ok(b"secret"));
    let tp = target.port;
    let first = Server::start(move |_| redirect(&format!("http://127.0.0.1:{tp}/secret.png")));
    let e = fetch_with(&allow(&[first.port]), &first.url("/a.png"), soon()).unwrap_err();
    assert!(e.contains("リンクローカル"), "{e}");
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(first.hits(), 1);
    assert_eq!(target.hits(), 0, "the redirect target must not be contacted");
}

#[test]
fn a_redirect_to_another_scheme_is_refused() {
    let s = Server::start(|_| redirect("ftp://example.com/a.png"));
    let e = fetch_with(&allow(&[s.port]), &s.url("/a.png"), soon()).unwrap_err();
    assert!(e.contains("以外のアドレスへの転送"), "{e}");
    let s = Server::start(|_| redirect("file:///etc/passwd"));
    let e = fetch_with(&allow(&[s.port]), &s.url("/a.png"), soon()).unwrap_err();
    assert!(e.contains("以外のアドレスへの転送"), "{e}");
}

#[test]
fn a_relative_redirect_is_followed_up_to_five_times() {
    // /1 -> /2 -> ... -> /5 -> /done is 5 redirects and works
    let s = Server::start(|req| {
        let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
        match path.as_str() {
            "/done" => ok(b"END"),
            "/a" => redirect("/1"),
            "/1" => redirect("/2"),
            "/2" => redirect("/3"),
            "/3" => redirect("/4"),
            "/4" => redirect("/done"),
            _ => redirect("/loop"),
        }
    });
    let p = allow(&[s.port]);
    assert_eq!(fetch_with(&p, &s.url("/a"), soon()).unwrap(), b"END");
    // Six redirects are too many; an endless loop ends the same way
    let e = fetch_with(&p, &s.url("/loop"), soon()).unwrap_err();
    assert!(e.contains("転送が 5 回を超えました"), "{e}");
}

#[test]
fn only_status_200_is_accepted() {
    let s = Server::start(|_| b"HTTP/1.1 404 Not Found\r\nContent-Length: 2\r\nConnection: close\r\n\r\nno".to_vec());
    let e = fetch_with(&allow(&[s.port]), &s.url("/a.png"), soon()).unwrap_err();
    assert!(e.contains("404"), "{e}");
    let s = Server::start(|_| b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n".to_vec());
    let e = fetch_with(&allow(&[s.port]), &s.url("/a.png"), soon()).unwrap_err();
    assert!(e.contains("204"), "{e}");
}

#[test]
fn a_picture_over_the_limit_is_refused_by_its_announced_length() {
    let s = Server::start(|_| format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\nxx", MAX_BYTES + 1).into_bytes());
    let e = fetch_with(&allow(&[s.port]), &s.url("/a.png"), soon()).unwrap_err();
    assert!(e.contains("大きすぎます"), "{e}");
}

#[test]
fn reading_stops_at_the_limit_when_the_length_is_not_announced() {
    // No Content-Length: the body ends when the connection closes
    let s = Server::start(|_| {
        let mut v = b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n".to_vec();
        v.resize(v.len() + MAX_BYTES as usize + 1024, b'x');
        v
    });
    let e = fetch_with(&allow(&[s.port]), &s.url("/a.png"), soon()).unwrap_err();
    assert!(e.contains("大きすぎます"), "{e}");
}

#[test]
fn a_deadline_that_has_passed_gives_a_note_and_makes_no_connection() {
    let s = Server::start(|_| ok(b"x"));
    let urls = vec![s.url("/a.png"), s.url("/b.png")];
    let got = fetch_all_with(&allow(&[s.port]), &urls, Duration::ZERO);
    assert_eq!(got.len(), 2);
    for u in &urls {
        assert!(got[u].as_ref().unwrap_err().contains("時間切れ"), "{:?}", got[u]);
    }
    assert_eq!(s.hits(), 0);
}

#[test]
fn many_pictures_are_fetched_and_each_failure_has_its_own_note() {
    let s = Server::start(|req| {
        let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
        if path == "/missing.png" { b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec() } else { ok(path.as_bytes()) }
    });
    let urls: Vec<String> = ["/a.png", "/b.png", "/c.png", "/missing.png", "/d.png"].iter().map(|p| s.url(p)).collect();
    let got = fetch_all_with(&allow(&[s.port]), &urls, Duration::from_secs(20));
    assert_eq!(got.len(), 5);
    assert_eq!(got[&s.url("/a.png")].as_ref().unwrap(), b"/a.png");
    assert_eq!(got[&s.url("/d.png")].as_ref().unwrap(), b"/d.png");
    assert!(got[&s.url("/missing.png")].as_ref().unwrap_err().contains("404"));
}

#[test]
fn a_refused_address_is_a_note_for_that_picture_only() {
    let s = Server::start(|_| ok(b"fine"));
    let urls = vec![s.url("/a.png"), "https://user:pw@example.com/b.png".to_string(), "ftp://example.com/c.png".to_string()];
    let got = fetch_all_with(&allow(&[s.port]), &urls, Duration::from_secs(20));
    assert_eq!(got[&urls[0]].as_ref().unwrap(), b"fine");
    assert!(got[&urls[1]].is_err());
    assert!(got[&urls[2]].is_err());
}
