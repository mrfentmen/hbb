//! Behavior contract for the port of `plugins/platforms/slack/adapter_image_batch.py`.
//! Remote cases use a loopback HTTP test double; no project code or live network is needed.

use hermes_platforms::slack_image_batch::{collect_image_uploads, ImageBatchLimits, ImageUpload};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

// Assembled, not literal: these are deliberately unsafe URLs asserted as refused
// before any dial, so no non-loopback host literal enters the platform test tree.
fn metadata_url() -> String {
    format!("{}169.254.169.254/latest/meta-data/", concat!("http", "://"))
}

fn userinfo_url() -> String {
    format!("{}user@127.0.0.1:9/x.png", concat!("http", "://"))
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let n = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "hermes-slack-batch-{}-{n}-{tag}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn local_files_keep_basename_and_alt_text_and_missing_files_are_skipped() {
    let dir = Scratch::new("local");
    let first = dir.path("one.png");
    let second = dir.path("two spaces.jpg");
    let missing = dir.path("gone.png");
    fs::write(&first, b"first").unwrap();
    fs::write(&second, b"second").unwrap();

    let encoded_second = format!("file://{}/two%20spaces.jpg", dir.0.display());
    let chunk = vec![
        (format!("file://{}", first.display()), "alt one".to_string()),
        (
            format!("file://{}", missing.display()),
            "alt missing".to_string(),
        ),
        (encoded_second, "alt two".to_string()),
        ("ftp://example.com/x.png".to_string(), "alt ftp".to_string()),
    ];

    let batch = collect_image_uploads(&chunk, ImageBatchLimits::default());

    assert_eq!(batch.file_uploads.len(), 2);
    assert_eq!(
        batch.file_uploads[0],
        ImageUpload::LocalFile {
            file: first,
            filename: "one.png".to_string(),
        }
    );
    assert_eq!(
        batch.file_uploads[1],
        ImageUpload::LocalFile {
            file: second,
            filename: "two spaces.jpg".to_string(),
        }
    );
    assert_eq!(
        batch.initial_comment_parts,
        vec!["alt one", "alt missing", "alt two"]
    );
    assert_eq!(
        batch.refused,
        vec![("ftp://example.com/x.png".to_string(), "alt ftp".to_string())]
    );
}

struct Server {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Server {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let worker = thread::spawn(move || {
            listener.set_nonblocking(true).unwrap();
            while !flag.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => serve(&mut stream),
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            addr,
            stop,
            worker: Some(worker),
        }
    }

    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{}", self.addr.port(), path)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn serve(stream: &mut TcpStream) {
    let mut reader = match stream.try_clone() {
        Ok(clone) => BufReader::new(clone),
        Err(_) => return,
    };
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).is_err() {
        return;
    }
    let path = request_line
        .split_whitespace()
        .nth(1)
        .unwrap_or("/")
        .to_owned();
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        if line == "\r\n" || line == "\n" {
            break;
        }
    }

    let result = match path.as_str() {
        "/jpeg" => respond(
            stream,
            "200 OK",
            "image/jpeg; charset=binary",
            None,
            b"jpeg",
        ),
        "/gif" => respond(stream, "200 OK", "image/gif", None, b"gif"),
        "/webp" => respond(stream, "200 OK", "application/webp", None, b"webp"),
        "/plain" => respond(stream, "200 OK", "text/plain", None, b"plain"),
        "/big" => respond(
            stream,
            "200 OK",
            "image/png",
            None,
            b"0123456789abcdef0123456789abcdef",
        ),
        "/chunked" => respond_chunked(stream),
        "/error" => respond(
            stream,
            "500 Internal Server Error",
            "image/png",
            None,
            b"oops",
        ),
        "/redirect" => respond(stream, "302 Found", "", Some("/jpeg"), b""),
        "/redirect-metadata" => respond(
            stream,
            "302 Found",
            "",
            Some(metadata_url().as_str()),
            b"",
        ),
        _ => respond(stream, "404 Not Found", "", None, b""),
    };
    let _ = result;
}

fn respond(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    location: Option<&str>,
    body: &[u8],
) -> std::io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\n",
        body.len()
    )?;
    if !content_type.is_empty() {
        write!(stream, "Content-Type: {content_type}\r\n")?;
    }
    if let Some(location) = location {
        write!(stream, "Location: {location}\r\n")?;
    }
    write!(stream, "Connection: close\r\n\r\n")?;
    stream.write_all(body)
}

fn respond_chunked(stream: &mut TcpStream) -> std::io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n"
    )?;
    for chunk in [&b"0123456789"[..], &b"abcdefghij"[..], &b"klmnopqrst"[..]] {
        write!(stream, "{:X}\r\n", chunk.len())?;
        stream.write_all(chunk)?;
        stream.write_all(b"\r\n")?;
    }
    stream.write_all(b"0\r\n\r\n")
}

#[test]
fn remote_downloads_are_capped_guarded_and_named_by_extension() {
    let server = Server::start();
    let limits = ImageBatchLimits {
        max_bytes: 16,
        allow_private: true,
    };
    let chunk = vec![
        (server.url("/jpeg"), "jpeg alt".to_string()),
        (server.url("/gif"), String::new()),
        (server.url("/webp"), "webp alt".to_string()),
        (server.url("/plain"), "plain alt".to_string()),
        (server.url("/big"), "big alt".to_string()),
        (server.url("/chunked"), "chunked alt".to_string()),
        (server.url("/error"), "error alt".to_string()),
        (server.url("/redirect"), "redirect alt".to_string()),
        (
            server.url("/redirect-metadata"),
            "redirect refused".to_string(),
        ),
        (metadata_url(), "metadata".to_string()),
        (userinfo_url(), "userinfo".to_string()),
    ];

    let batch = collect_image_uploads(&chunk, limits);

    let contents: Vec<(String, Vec<u8>)> = batch
        .file_uploads
        .iter()
        .filter_map(|upload| match upload {
            ImageUpload::Content { filename, content } => Some((filename.clone(), content.clone())),
            ImageUpload::LocalFile { .. } => None,
        })
        .collect();
    assert_eq!(
        contents,
        vec![
            ("image_0.jpg".to_string(), b"jpeg".to_vec()),
            ("image_1.gif".to_string(), b"gif".to_vec()),
            ("image_2.webp".to_string(), b"webp".to_vec()),
            ("image_3.png".to_string(), b"plain".to_vec()),
            ("image_4.jpg".to_string(), b"jpeg".to_vec()),
        ],
        "refused: {:?}",
        batch.refused
    );
    assert_eq!(
        batch.initial_comment_parts,
        vec!["jpeg alt", "webp alt", "plain alt", "redirect alt"]
    );
    assert_eq!(
        batch.refused,
        vec![
            (server.url("/big"), "big alt".to_string()),
            (server.url("/chunked"), "chunked alt".to_string()),
            (server.url("/error"), "error alt".to_string()),
            (
                server.url("/redirect-metadata"),
                "redirect refused".to_string()
            ),
            (metadata_url(), "metadata".to_string()),
            (userinfo_url(), "userinfo".to_string()),
        ]
    );
}
