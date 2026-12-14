//! Tiny local OTLP/HTTP capture collector for gateway health smoke tests.
//!
//! PARITY: `scripts/observability/otel_capture_collector.py` @ `a6d60ed`
//! (59 LOC, ported 1:1 on observable behavior).
//!
//! Chosen module name: `observability_otel_capture_collector` — `src/` is
//! flat with no `observability/` hierarchy, and bare
//! `otel_capture_collector` is too generic next to unrelated collector
//! helpers. Inventory key `scripts.observability.otel_capture_collector`,
//! leaf `otel_capture_collector`.
//!
//! Upstream accepts OTLP protobuf POSTs on `/v1/traces`, `/v1/metrics` and
//! `/v1/logs`, records request metadata as JSONL, and returns 200 so local
//! exporters can be exercised without Docker or a vendor backend. The
//! handler records every POST path (the docstring names the three OTLP
//! signals; `do_POST` itself does not filter), which is what
//! `gateway_health_export_probe.py` asserts on.
//!
//! DOCUMENTED DIVERGENCES:
//! - Upstream runs on `ThreadingHTTPServer` (one thread per connection,
//!   keep-alive, `Server`/`Date` headers). Here each accepted connection is
//!   handled inline and closed (`Connection: close`); responses carry only
//!   the minimal headers the assertion surface needs. Concurrency callers
//!   need threads around [`handle_connection`] or [`serve_n`].
//! - Upstream `int(headers.get("content-length") or 0)` raises on a
//!   non-numeric value (the handler returns 500). Here a missing or
//!   unparsable `Content-Length` means an empty body instead of a 500.
//! - Upstream resolves the log path with `Path.resolve()` (symlinks
//!   resolved). Here `~` is expanded and relative paths are joined onto the
//!   current directory; symlinks are left unresolved.
//! - Upstream decodes header values as ISO-8859-1 and silences access logs
//!   via `log_message`. Here headers are decoded lossy-UTF-8 and nothing is
//!   ever logged to stderr.
//! - Header blocks over 64 KiB or requests without a header terminator are
//!   rejected with an `io::Error` instead of the stdlib's 400 HTML page.

use std::fs;
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Upstream `argparse` default for `--host`.
pub const DEFAULT_HOST: &str = "127.0.0.1";
/// Upstream `argparse` default for `--port`.
pub const DEFAULT_PORT: u16 = 4318;
/// Upstream `body[:24]` slice kept as hex.
pub const BODY_PREFIX_LEN: usize = 24;
/// Upstream `self.wfile.write(b"{}")` response body.
pub const RESPONSE_BODY: &str = "{}";
/// OTLP signals the smoke probe asserts on (docstring contract).
pub const KNOWN_OTLP_PATHS: [&str; 3] = ["/v1/traces", "/v1/metrics", "/v1/logs"];
/// Header block cap; upstream `http.server` has none.
pub const MAX_HEAD_BYTES: usize = 64 * 1024;

/// Collector endpoint plus JSONL log file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollectorConfig {
    pub host: String,
    pub port: u16,
    pub log_path: PathBuf,
}

impl CollectorConfig {
    /// Mirror the `argparse` defaults; `log` is still required upstream.
    pub fn new(host: impl Into<String>, port: u16, log_path: impl Into<PathBuf>) -> Self {
        Self {
            host: host.into(),
            port,
            log_path: log_path.into(),
        }
    }

    /// `CollectorConfig` with upstream `--host`/`--port` defaults.
    pub fn with_defaults(log_path: impl Into<PathBuf>) -> Self {
        Self::new(DEFAULT_HOST, DEFAULT_PORT, log_path)
    }

    /// Upstream `print(f"OTLP capture collector listening on ...")` line.
    pub fn listening_message(&self) -> String {
        listening_message(&self.host, self.port, &self.log_path)
    }
}

/// Upstream `print(...)` line in `main`, kept exact for smoke-test greps.
pub fn listening_message(host: &str, port: u16, log_path: &Path) -> String {
    format!(
        "OTLP capture collector listening on http://{host}:{port}; log={}",
        log_path.display()
    )
}

/// One JSONL row. Field-for-field the upstream `record` dict.
#[derive(Debug, Clone, PartialEq)]
pub struct CaptureRecord {
    pub ts: f64,
    pub path: String,
    pub content_type: Option<String>,
    pub content_length: usize,
    pub body_prefix_hex: String,
}

/// Seconds since the Unix epoch, mirroring upstream `time.time()`.
pub fn now_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// Upstream `body[:24].hex()`: lowercase hex of the first 24 bytes.
pub fn body_prefix_hex(body: &[u8]) -> String {
    let mut out = String::with_capacity(BODY_PREFIX_LEN * 2);
    for byte in body.iter().take(BODY_PREFIX_LEN) {
        out.push(char::from_digit(u32::from(byte >> 4), 16).unwrap_or('0'));
        out.push(char::from_digit(u32::from(byte & 0x0f), 16).unwrap_or('0'));
    }
    out
}

/// Mirror `do_POST`'s record construction for an already-read body.
pub fn build_record(path: &str, content_type: Option<&str>, body: &[u8]) -> CaptureRecord {
    CaptureRecord {
        ts: now_secs(),
        path: path.to_string(),
        content_type: content_type.map(str::to_string),
        content_length: body.len(),
        body_prefix_hex: body_prefix_hex(body),
    }
}

fn json_string(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "\"\"".to_string())
}

/// Mirror `json.dumps(record, sort_keys=True)`: keys in alphabetical order
/// (`body_prefix_hex`, `content_length`, `content_type`, `path`, `ts`),
/// `None` content type as `null`.
pub fn format_record_json(record: &CaptureRecord) -> String {
    let content_type = match &record.content_type {
        Some(value) => json_string(value),
        None => "null".to_string(),
    };
    let ts = serde_json::to_string(&record.ts).unwrap_or_else(|_| "0.0".to_string());
    format!(
        "{{\"body_prefix_hex\":{},\"content_length\":{},\"content_type\":{},\"path\":{},\"ts\":{}}}",
        json_string(&record.body_prefix_hex),
        record.content_length,
        content_type,
        json_string(&record.path),
        ts
    )
}

/// Append one JSONL row, mirroring the `open("a")` write in `do_POST`.
pub fn append_record(log_path: &Path, record: &CaptureRecord) -> io::Result<()> {
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)?;
    file.write_all(format_record_json(record).as_bytes())?;
    file.write_all(b"\n")?;
    Ok(())
}

/// Expand a leading `~` with `$HOME`; leave everything else untouched.
pub fn expand_log_path(raw: &str) -> PathBuf {
    let expanded = if raw == "~" || raw.starts_with("~/") {
        let home = std::env::var("HOME").unwrap_or_default();
        if raw.len() == 1 {
            home
        } else {
            format!("{home}{}", &raw[1..])
        }
    } else {
        raw.to_string()
    };
    let path = PathBuf::from(expanded);
    if path.is_absolute() {
        path
    } else {
        std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")).join(path)
    }
}

/// Mirror `main`'s log setup: create parents, truncate to empty.
pub fn init_log_file(raw: &str) -> io::Result<PathBuf> {
    let path = expand_log_path(raw);
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    fs::write(&path, "")?;
    Ok(path)
}

/// Minimal parsed POST: method, raw path, content type, and full body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpRequest {
    pub method: String,
    pub path: String,
    pub content_type: Option<String>,
    pub content_length: usize,
    pub body: Vec<u8>,
}

/// Parse the head block (everything before `\r\n\r\n`). Header names match
/// case-insensitively; a missing or unparsable `Content-Length` is 0.
pub fn parse_head(head: &str) -> Option<(String, String, Option<String>, usize)> {
    let mut lines = head.split("\r\n");
    let request_line = lines.next()?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next()?.to_string();
    let path = parts.next()?.to_string();
    let mut content_type: Option<String> = None;
    let mut content_length: usize = 0;
    for line in lines {
        let (name, value) = line.split_once(':')?;
        if name.trim().eq_ignore_ascii_case("content-type") {
            content_type = Some(value.trim().to_string());
        } else if name.trim().eq_ignore_ascii_case("content-length") {
            content_length = value.trim().parse::<usize>().unwrap_or(0);
        }
    }
    Some((method, path, content_type, content_length))
}

/// Minimal `200 OK` with the upstream `{}` body.
pub fn ok_response() -> Vec<u8> {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{}",
        RESPONSE_BODY.len(),
        RESPONSE_BODY
    )
    .into_bytes()
}

/// Minimal `501` for non-POST methods (`BaseHTTPRequestHandler` default).
pub fn unimplemented_response() -> Vec<u8> {
    let body = "method not implemented";
    format!(
        "HTTP/1.1 501 Not Implemented\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

/// Handle one connection: read headers plus exactly `Content-Length` body
/// bytes, append the JSONL row for POSTs, and answer `200` (`501` for other
/// methods). Returns `true` when a row was logged.
pub fn handle_connection(stream: &mut TcpStream, log_path: &Path) -> io::Result<bool> {
    let mut buffered = Vec::new();
    let mut chunk = [0u8; 4096];
    let head_end = loop {
        let n = stream.read(&mut chunk)?;
        if n == 0 {
            break None;
        }
        buffered.extend_from_slice(&chunk[..n]);
        if buffered.len() > MAX_HEAD_BYTES + 4 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "HTTP header block too large",
            ));
        }
        if let Some(pos) = find_head_end(&buffered) {
            break Some(pos);
        }
    };
    let head_end = match head_end {
        Some(pos) => pos,
        None => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "missing HTTP header terminator",
            ))
        }
    };
    let head = String::from_utf8_lossy(&buffered[..head_end]).into_owned();
    let (method, path, content_type, content_length) = parse_head(&head).ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidData, "bad request line")
    })?;
    let mut body = buffered[head_end + 4..].to_vec();
    while body.len() < content_length {
        let n = stream.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(content_length);
    if method != "POST" {
        stream.write_all(&unimplemented_response())?;
        return Ok(false);
    }
    let record = build_record(&path, content_type.as_deref(), &body);
    append_record(log_path, &record)?;
    stream.write_all(&ok_response())?;
    Ok(true)
}

fn find_head_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

/// Bind `host:port`, mirroring `ThreadingHTTPServer((host, port), ...)`.
pub fn bind(host: &str, port: u16) -> io::Result<TcpListener> {
    TcpListener::bind((host, port))
}

/// Accept exactly `max_requests` connections, handling each inline.
/// Returns the number of POST rows logged.
pub fn serve_n(listener: TcpListener, log_path: &Path, max_requests: usize) -> io::Result<usize> {
    let mut logged = 0;
    for _ in 0..max_requests {
        let (mut stream, _) = listener.accept()?;
        if handle_connection(&mut stream, log_path)? {
            logged += 1;
        }
    }
    Ok(logged)
}

/// Mirror `serve_forever`: accept and handle until the process exits.
pub fn serve_forever(listener: TcpListener, log_path: &Path) -> io::Result<()> {
    loop {
        let (mut stream, _) = listener.accept()?;
        let _ = handle_connection(&mut stream, log_path);
    }
}
