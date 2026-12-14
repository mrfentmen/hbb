//! Parity oracles for `optional-skills/security/unbroker/scripts/scan.py` @ a6d60ed.
//! Upstream hermetic suite: `.upstream-pin/a6d60ed/tests/skills/test_unbroker_skill.py`
//! (stdlib only, no live network). Network paths here replay against a local
//! `127.0.0.1` fixture server; no live backend is contacted.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;

use hermes_tools::unbroker_scan::{looks_listed, USER_AGENT, fetch};

fn serve_once(status: u16, body: &'static str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind fixture server");
    let addr = listener.local_addr().expect("fixture addr");
    thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let reason = if status == 200 { "OK" } else { "Not Found" };
            let response = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });
    format!("http://{addr}/")
}

#[test]
fn user_agent_matches_upstream() {
    assert_eq!(
        USER_AGENT,
        "Mozilla/5.0 (compatible; unbroker/1.0; data opt-out)"
    );
}

#[test]
fn looks_listed_rejects_empty_inputs() {
    assert!(!looks_listed("", Some("spokeo")));
    assert!(!looks_listed("some html", None));
    assert!(!looks_listed("some html", Some("")));
    assert!(!looks_listed("", None));
}

#[test]
fn looks_listed_is_case_insensitive_substring() {
    assert!(looks_listed("Found at Spokeo.com/listing", Some("spokeo")));
    assert!(looks_listed("SPOKEO LISTING", Some("Spokeo")));
    assert!(!looks_listed("no match here", Some("spokeo")));
}

#[test]
fn fetch_success_returns_status_and_body() {
    let url = serve_once(200, "hello spokeo");
    let (status, body) = fetch(&url, 5);
    assert_eq!(status, 200);
    assert_eq!(body, "hello spokeo");
}

#[test]
fn fetch_http_error_returns_code_and_empty_body() {
    let url = serve_once(404, "should be dropped");
    let (status, body) = fetch(&url, 5);
    assert_eq!(status, 404);
    assert_eq!(body, "");
}

#[test]
fn fetch_bad_url_returns_zero_and_empty_body() {
    let (status, body) = fetch("http://", 2);
    assert_eq!(status, 0);
    assert_eq!(body, "");
}
