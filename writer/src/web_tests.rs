//! The small HTTP client and the forms of an HTML page, against a server of the test itself,
//! and the answers of the socket when something is refused or fails.

use crate::io::{http_fetch, same_origin};
use crate::*;
use std::io::{Read as _, Write as _};

/// Answers one request after another with `answers`; gives the address and the requests read
fn server(answers: Vec<String>) -> (String, std::thread::JoinHandle<Vec<String>>) {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://{}", l.local_addr().unwrap());
    let t = std::thread::spawn(move || {
        let mut seen = Vec::new();
        for a in answers {
            let (mut s, _) = l.accept().unwrap();
            let (mut got, mut buf) = (Vec::new(), [0u8; 4096]);
            loop {
                let n = s.read(&mut buf).unwrap();
                got.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&got).to_string();
                let long = text.lines().find_map(|l| l.strip_prefix("Content-Length: ")).map_or(0, |x| x.parse().unwrap());
                if n == 0 || text.split_once("\r\n\r\n").is_some_and(|(_, b)| b.len() >= long) {
                    seen.push(text);
                    break;
                }
            }
            let _ = s.write_all(a.as_bytes());
        }
        seen
    });
    (at, t)
}

fn moved(code: &str, to: &str) -> String {
    format!("HTTP/1.1 {code} x\r\nLocation: {to}\r\n\r\n")
}

const OK: &str = "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n\r\n<p>受け付けました</p>";

#[test]
fn a_request_has_one_header_a_line_and_a_form_becomes_a_get_after_a_redirect() {
    let (at, t) = server(vec![moved("303", "done page?x=1#end"), OK.into()]);
    let (body, last) = http_fetch(&format!("{at}/a/form"), Some("name=%E8%8A%B1")).unwrap();
    assert!(String::from_utf8(body).unwrap().contains("受け付けました"));
    assert_eq!(last, format!("{at}/a/done page?x=1#end"));
    let seen = t.join().unwrap();
    assert!(seen[0].starts_with("POST /a/form HTTP/1.0\r\nHost: 127.0.0.1:"), "{}", seen[0]);
    assert!(seen[0].ends_with("\r\nContent-Length: 14\r\n\r\nname=%E8%8A%B1"), "{}", seen[0]);
    assert!(seen[0].lines().all(|l| !l.starts_with(' ')), "{}", seen[0]);
    assert!(seen[1].starts_with("GET /a/done%20page?x=1 HTTP/1.0\r\n") && !seen[1].contains("name="), "{}", seen[1]);
}

#[test]
fn a_form_is_not_carried_on_to_another_server() {
    let (at, t) = server(vec![moved("307", "http://127.0.0.1:1/take")]);
    assert_eq!(http_fetch(&format!("{at}/form"), Some("secret=1")).unwrap_err(), ui::t!("target_differs_origin_not"));
    assert_eq!(t.join().unwrap().len(), 1);
}

#[test]
fn the_origin_is_the_scheme_the_host_and_the_port() {
    for (a, b) in [("http://h.example", "HTTP://H.example:80/x"), ("https://h.example/a?b", "https://h.example:443"), ("http://[::1]:8/", "http://[::1]:8/x")] {
        assert!(same_origin(a, b), "{a} {b}");
    }
    for (a, b) in [
        ("http://h.example", "http://h.example.evil.example/"),
        ("http://h.example", "http://h.example@evil.example/"),
        ("http://h.example", "https://h.example/"),
        ("http://h.example", "http://h.example:8080/"),
        ("http://h.example", "ftp://h.example/"),
        ("x", "x"),
    ] {
        assert!(!same_origin(a, b), "{a} {b}");
    }
    // A line break would begin a header of its own
    assert!(http_fetch("http://127.0.0.1:1/a\r\nX: y", None).unwrap_err().contains(ui::t!("use_http_https_url")));
}

#[gpui::test]
fn a_form_goes_only_to_the_origin_of_its_page(cx: &mut gpui::TestAppContext) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, cx| {
        for (action, sent) in [
            ("http://h.invalid.evil.invalid/x", false),
            ("https://other.invalid/x", false),
            ("//other.invalid/x", false),
            ("http://h.invalid/x", true),
            ("send", true),
            ("", true),
        ] {
            this.adopt_fetched("http://h.invalid/a/page.html", format!("<form action=\"{action}\" method=\"post\"><input name=\"n\" value=\"v\"></form>").as_bytes());
            assert_eq!(this.html_forms.len(), 1, "{action}");
            this.fm_submit(cx);
            let want = if sent { ui::t!("sending") } else { ui::t!("target_differs_origin_not") };
            assert_eq!(this.status.to_string(), want, "{action}");
        }
    });
}

#[gpui::test]
fn the_socket_refuses_a_style_in_a_protected_document_and_tells_a_failed_pdf(cx: &mut gpui::TestAppContext) {
    let d = std::env::temp_dir().join(format!("ow-webt-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, _| {
        let style = r#"{"cmd":"set_style","id":"標準","size":30}"#;
        this.view_only = true;
        let r = crate::rpc::handle(this, style);
        assert!(r.contains("\"err\"") && r.contains("docx_view_only"), "{r}");
        this.view_only = false;
        let pdf = |p: &std::path::Path| format!("{{\"cmd\":\"to_pdf\",\"path\":\"{}\"}}", p.display().to_string().replace('\\', "/"));
        let r = crate::rpc::handle(this, &pdf(&d.join("a.pdf")));
        assert!(r.contains("\"ok\":true") && d.join("a.pdf").exists(), "{r}");
        let r = crate::rpc::handle(this, &pdf(&d.join("no/a.pdf")));
        assert!(r.contains("\"err\""), "{r}");
    });
    std::fs::remove_dir_all(&d).unwrap();
}
