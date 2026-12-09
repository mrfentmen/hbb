//! Parity for `plugins/platforms/discord/standalone_rest.py` @ `a6d60ed`.
//!
//! Mirrors `tests/gateway/test_discord_standalone_rate_limit.py`: a 429 sleeps `retry_after` and
//! re-POSTs the whole body, a depleted bucket refills before the next message, the refusal body is
//! capped, and a multipart body is rebuilt from its files on every attempt.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use hermes_platforms::discord_standalone_rest::{
    api_url, api_url_with_base, close_response, header_value, multipart, post_paced,
    read_bytes_limited, retry_after, seconds, BucketState, Form, Headers, LimitedBody,
    LimitedReadError, ResponseView, UploadFile, DISCORD_API_BASE, ERROR_BODY_LIMIT_BYTES,
    MAX_RATE_LIMIT_RETRIES,
};
use serde_json::json;

struct TempDir(PathBuf);

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

impl TempDir {
    fn new() -> Self {
        let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("hbb-discord-rest-{}-{id}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("temp dir");
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Debug)]
struct ChunkedBody {
    chunks: Vec<Vec<u8>>,
    index: usize,
    fail: bool,
    closed: Cell<usize>,
}

impl ChunkedBody {
    fn new(chunks: &[&[u8]]) -> Self {
        Self {
            chunks: chunks.iter().map(|chunk| chunk.to_vec()).collect(),
            index: 0,
            fail: false,
            closed: Cell::new(0),
        }
    }
}

impl LimitedBody for ChunkedBody {
    fn read_chunk(&mut self, max: usize) -> Result<Vec<u8>, LimitedReadError> {
        if self.fail {
            return Err(LimitedReadError);
        }
        let Some(chunk) = self.chunks.get(self.index) else {
            return Ok(Vec::new());
        };
        self.index += 1;
        let mut bytes = chunk.clone();
        bytes.truncate(max);
        Ok(bytes)
    }

    fn close(&self) {
        self.closed.set(self.closed.get() + 1);
    }
}

#[test]
fn api_url_and_seconds_follow_upstream() {
    assert_eq!(
        api_url("channels/123/messages"),
        format!("{}/channels/123/messages", DISCORD_API_BASE)
    );
    assert_eq!(
        api_url("/channels/123"),
        format!("{}/channels/123", DISCORD_API_BASE)
    );
    assert_eq!(
        api_url_with_base("http://127.0.0.1:8080/api/", "/channels/1"),
        "http://127.0.0.1:8080/api/channels/1"
    );
    assert_eq!(seconds(Some("0.25")), 0.25);
    assert_eq!(seconds(Some("-3")), 0.0);
    assert_eq!(seconds(Some("120")), 60.0);
    assert_eq!(seconds(Some("not a number")), 1.0);
    assert_eq!(seconds(None), 1.0);
}

#[test]
fn headers_are_case_insensitive() {
    let headers: Headers = vec![("retry-after".into(), "0.5".into())];
    assert_eq!(header_value(&headers, "Retry-After"), Some("0.5"));
    assert_eq!(header_value(&headers, "X-RateLimit-Remaining"), None);
}

#[test]
fn read_bytes_limited_caps_the_body_and_closes_the_response() {
    let mut body = ChunkedBody::new(&[b"ab", b"cdef"]);
    assert_eq!(
        read_bytes_limited(Some(&mut body), 4),
        (Some(b"abcd".to_vec()), true)
    );
    assert_eq!(body.closed.get(), 1);
    close_response(&body);
    assert_eq!(body.closed.get(), 2);

    let mut exact = ChunkedBody::new(&[b"abcd"]);
    assert_eq!(
        read_bytes_limited(Some(&mut exact), 4),
        (Some(b"abcd".to_vec()), false)
    );
    assert_eq!(exact.closed.get(), 0);

    let mut failed = ChunkedBody::new(&[b"abc"]);
    failed.fail = true;
    assert_eq!(read_bytes_limited(Some(&mut failed), 8), (None, false));
    assert_eq!(read_bytes_limited::<ChunkedBody>(None, 8), (None, false));
}

#[test]
fn retry_after_prefers_the_capped_body_and_falls_back_to_the_header() {
    let headers: Headers = vec![("Retry-After".into(), "0.5".into())];
    let json_body = br#"{"retry_after":0.25}"#;
    assert_eq!(
        retry_after(&headers, Some(&json_body[..]), false).as_deref(),
        Some("0.25")
    );
    let text_body = br#"{"retry_after":"2"}"#;
    assert_eq!(
        retry_after(&Headers::new(), Some(&text_body[..]), false).as_deref(),
        Some("2")
    );
    assert_eq!(
        retry_after(&headers, Some(&json_body[..]), true).as_deref(),
        Some("0.5")
    );
    assert_eq!(
        retry_after(&headers, Some(&b"not json"[..]), false).as_deref(),
        Some("0.5")
    );
    assert_eq!(retry_after(&headers, None, false).as_deref(), Some("0.5"));
}

#[test]
fn multipart_reopens_files_for_every_attempt() {
    let temp = TempDir::new();
    let path = temp.0.join("chart.png");
    std::fs::write(&path, b"one").unwrap();
    let files = vec![UploadFile {
        field: "files".into(),
        path: path.clone(),
        filename: "chart.png".into(),
    }];
    let form = multipart(Some(json!({"text": "see chart"})), files);

    let first = form.build().unwrap();
    assert_eq!(first.fields.len(), 2);
    assert_eq!(first.fields[0].name, "payload_json");
    assert_eq!(
        first.fields[0].content_type.as_deref(),
        Some("application/json")
    );
    assert_eq!(first.fields[1].name, "files");
    assert_eq!(first.fields[1].filename.as_deref(), Some("chart.png"));
    assert_eq!(first.fields[1].bytes, b"one".to_vec());

    std::fs::write(&path, b"two").unwrap();
    let second = form.build().unwrap();
    assert_eq!(second.fields[1].bytes, b"two");
}

fn response(status: u16, headers: Headers, body: &[u8]) -> ResponseView {
    ResponseView {
        status,
        headers,
        body: Some(body.to_vec()),
        truncated: false,
    }
}

#[test]
fn a_429_sleeps_retry_after_and_reposts_the_whole_body() {
    let mut state = BucketState::default();
    let clock = Cell::new(0.0);
    let sleeps = RefCell::new(Vec::new());
    let now = || clock.get();
    let sleep = |delay: Duration| {
        sleeps.borrow_mut().push(delay);
        clock.set(clock.get() + delay.as_secs_f64());
    };
    let mut attempts = 0;
    let post = |_url: &str, _form: Option<Form>| {
        attempts += 1;
        if attempts == 1 {
            response(429, Headers::new(), br#"{"retry_after":0.25}"#)
        } else {
            response(200, Headers::new(), b"{}")
        }
    };
    let read = |resp: &ResponseView| (resp.status, "Discord API error".to_string());

    let result = post_paced(
        &mut state,
        &format!("{}/channels/1", DISCORD_API_BASE),
        post,
        read,
        None::<fn() -> Form>,
        now,
        sleep,
    );

    assert_eq!(result, (200, "Discord API error".to_string()));
    assert_eq!(attempts, 2);
    assert_eq!(*sleeps.borrow(), vec![Duration::from_secs_f64(0.25)]);
}

#[test]
fn a_depleted_bucket_refills_before_the_next_message() {
    let mut state = BucketState::default();
    let clock = Cell::new(0.0);
    let sleeps = RefCell::new(Vec::new());
    let now = || clock.get();
    let sleep = |delay: Duration| {
        sleeps.borrow_mut().push(delay);
        clock.set(clock.get() + delay.as_secs_f64());
    };
    let url = format!("{}/channels/2/messages", DISCORD_API_BASE);
    let depleted = || {
        response(
            200,
            vec![
                ("X-RateLimit-Remaining".into(), "0".into()),
                ("X-RateLimit-Reset-After".into(), "0.5".into()),
            ],
            b"{}",
        )
    };
    let read = |resp: &ResponseView| resp.status;

    assert_eq!(
        post_paced(
            &mut state,
            &url,
            |_url: &str, _form: Option<Form>| depleted(),
            read,
            None::<fn() -> Form>,
            now,
            sleep,
        ),
        200
    );
    assert!(sleeps.borrow().is_empty());
    assert_eq!(
        post_paced(
            &mut state,
            &url,
            |_url: &str, _form: Option<Form>| response(200, Headers::new(), b"{}"),
            read,
            None::<fn() -> Form>,
            now,
            sleep,
        ),
        200
    );
    assert_eq!(*sleeps.borrow(), vec![Duration::from_secs_f64(0.5)]);
}

#[test]
fn retries_are_bounded_and_the_final_answer_is_returned() {
    let mut state = BucketState::default();
    let clock = Cell::new(0.0);
    let sleeps = RefCell::new(Vec::new());
    let now = || clock.get();
    let sleep = |delay: Duration| {
        sleeps.borrow_mut().push(delay);
        clock.set(clock.get() + delay.as_secs_f64());
    };
    let mut attempts = 0;
    let post = |_url: &str, _form: Option<Form>| {
        attempts += 1;
        response(429, Headers::new(), br#"{"retry_after":0.1}"#)
    };
    let mut reads = 0;
    let read = |resp: &ResponseView| {
        reads += 1;
        resp.status
    };

    let status = post_paced(
        &mut state,
        &format!("{}/channels/3", DISCORD_API_BASE),
        post,
        read,
        None::<fn() -> Form>,
        now,
        sleep,
    );

    assert_eq!(status, 429);
    assert_eq!(attempts, MAX_RATE_LIMIT_RETRIES + 1);
    assert_eq!(reads, 1);
    assert_eq!(sleeps.borrow().len(), MAX_RATE_LIMIT_RETRIES);
    assert_eq!(sleeps.borrow()[0], Duration::from_secs_f64(0.1));
}

#[test]
fn truncated_429_body_waits_the_header_and_form_is_rebuilt_per_attempt() {
    let temp = TempDir::new();
    let path = temp.0.join("reply.txt");
    std::fs::write(&path, b"first").unwrap();
    let file_path = path.clone();
    let factory = move || {
        multipart(
            None,
            vec![UploadFile {
                field: "files".into(),
                path: file_path.clone(),
                filename: "reply.txt".into(),
            }],
        )
        .build()
        .unwrap()
    };

    let mut state = BucketState::default();
    let clock = Cell::new(0.0);
    let sleeps = RefCell::new(Vec::new());
    let now = || clock.get();
    let sleep = |delay: Duration| {
        sleeps.borrow_mut().push(delay);
        clock.set(clock.get() + delay.as_secs_f64());
    };
    let mut sent = Vec::new();
    let post = |_url: &str, form: Option<Form>| {
        let bytes = form.expect("a multipart body").fields[0].bytes.clone();
        sent.push(bytes);
        if sent.len() == 1 {
            let body = br#"{"retry_after":9}"#;
            let mut resp = response(429, vec![("Retry-After".into(), "0.25".into())], body);
            resp.truncated = true;
            resp
        } else {
            response(200, Headers::new(), b"{}")
        }
    };
    let read = |resp: &ResponseView| resp.status;

    let status = post_paced(
        &mut state,
        &format!("{}/channels/4", DISCORD_API_BASE),
        post,
        read,
        Some(factory),
        now,
        sleep,
    );

    assert_eq!(status, 200);
    assert_eq!(sent, vec![b"first".to_vec(), b"first".to_vec()]);
    assert_eq!(*sleeps.borrow(), vec![Duration::from_secs_f64(0.25)]);
    assert_eq!(ERROR_BODY_LIMIT_BYTES, 8 * 1024);
}
