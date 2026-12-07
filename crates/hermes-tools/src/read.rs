//! File read tool: line-numbered text reads with ranges and caps.
//!
//! Binary files are never rendered; they return [`ReadError::Binary`] with a
//! safe summary. Reads beyond the byte cap set [`ReadResult::truncated`].
//!
//! Line endings: [`str::lines`] semantics apply — `\n` and `\r\n` both
//! terminate a line and neither terminator is included in the text. A file
//! without a trailing newline yields the same lines as one with it; only
//! `total_bytes` differs.

use std::fmt;
use std::path::PathBuf;

use crate::guard::{display_path, ApprovalMeta, GuardError, Risk, Sandbox};

/// Default read cap (256 KiB).
pub const DEFAULT_MAX_BYTES: u64 = 256 * 1024;

/// Bytes sniffed for NUL when deciding binary vs text.
const SNIFF_LEN: usize = 8000;

/// One numbered line. Numbers are 1-based, matching editor conventions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NumberedLine {
    /// 1-based line number in the file.
    pub number: u64,
    /// Line text without the trailing newline.
    pub text: String,
}

/// Request for one read.
#[derive(Debug, Clone)]
pub struct ReadRequest {
    /// File path (absolute or sandbox-relative).
    pub path: PathBuf,
    /// First line to return (1-based). Defaults to 1.
    pub start_line: u64,
    /// Maximum lines to return. Defaults to all lines in the cap.
    pub limit: Option<u64>,
    /// Inclusive last line to return. Overrides `limit` when set; an end
    /// before `start_line` is rejected.
    pub end_line: Option<u64>,
    /// Total bytes read from disk before truncation.
    pub max_bytes: u64,
}

impl ReadRequest {
    /// Read the whole file within `max_bytes`.
    pub fn whole(path: PathBuf) -> Self {
        ReadRequest {
            path,
            start_line: 1,
            limit: None,
            end_line: None,
            max_bytes: DEFAULT_MAX_BYTES,
        }
    }
}

/// Completed read.
#[derive(Debug)]
pub struct ReadResult {
    /// Canonical path that was read.
    pub path: PathBuf,
    /// Numbered lines in the requested range.
    pub lines: Vec<NumberedLine>,
    /// Total lines in the (capped) content.
    pub total_lines: u64,
    /// Total bytes on disk (from metadata).
    pub total_bytes: u64,
    /// True when disk content exceeded the cap.
    pub truncated: bool,
}

/// Safe binary summary, returned instead of content.
#[derive(Debug, Clone)]
pub struct BinarySummary {
    /// Canonical path.
    pub path: PathBuf,
    /// File size in bytes.
    pub size: u64,
    /// Short reason (`contains NUL byte`, `non-UTF-8 text`).
    pub reason: &'static str,
}

/// Typed read failures.
#[derive(Debug)]
pub enum ReadError {
    /// Path failed sandbox resolution.
    Guard(GuardError),
    /// File does not exist.
    NotFound(PathBuf),
    /// Path is a directory.
    IsDirectory(PathBuf),
    /// Binary content; the summary is safe to display.
    Binary(BinarySummary),
    /// Range starts past end of file (or is zero).
    Range {
        start: u64,
        limit: Option<u64>,
        total: u64,
    },
    /// Underlying I/O failure (kind only, no paths in logs beyond debug).
    Io(String),
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReadError::Guard(e) => write!(f, "read: denied: {e}"),
            ReadError::NotFound(p) => write!(f, "read: not found: {}", display_path(p)),
            ReadError::IsDirectory(p) => write!(f, "read: is a directory: {}", display_path(p)),
            ReadError::Binary(s) => {
                write!(f, "read: binary ({}): {} bytes", s.reason, s.size)
            }
            ReadError::Range {
                start,
                limit,
                total,
            } => write!(
                f,
                "read: range {start}..{:?} exceeds {total} lines",
                limit.map(|l| start + l)
            ),
            ReadError::Io(e) => write!(f, "read: i/o failed: {e}"),
        }
    }
}

impl std::error::Error for ReadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ReadError::Guard(e) => Some(e),
            _ => None,
        }
    }
}

/// Approval metadata: path summary, Read risk, deny default.
pub fn approval(request: &ReadRequest) -> ApprovalMeta {
    ApprovalMeta {
        summary: format!("read {}", request.path.display()),
        risk: Risk::Read,
    }
}

/// File reads bound to a sandbox. Implements [`crate::registry::ToolHandler`].
pub struct ReadTool {
    /// Sandbox every path resolves against.
    pub sandbox: Sandbox,
}

impl ReadTool {
    /// JSON schema for the `read` tool arguments.
    pub fn arg_schema() -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "required": ["path"],
            "properties": {
                "path": {"type": "string"},
                "start_line": {"type": "integer", "minimum": 1},
                "limit": {"type": "integer", "minimum": 1},
                "end_line": {"type": "integer", "minimum": 1},
                "max_bytes": {"type": "integer", "minimum": 1}
            }
        })
    }
}

impl crate::registry::ToolHandler for ReadTool {
    fn call(
        &self,
        args: serde_json::Value,
        _task_id: Option<&str>,
        _user_task: Option<&str>,
    ) -> crate::registry::ToolResult {
        let text = || -> Result<String, String> {
            let path = crate::guard::arg_str(&args, "path")?;
            let mut req = ReadRequest::whole(PathBuf::from(path));
            if let Some(n) = crate::guard::arg_opt_u64(&args, "start_line")? {
                req.start_line = n.max(1);
            }
            req.limit = crate::guard::arg_opt_u64(&args, "limit")?;
            req.end_line = crate::guard::arg_opt_u64(&args, "end_line")?;
            if let Some(n) = crate::guard::arg_opt_u64(&args, "max_bytes")? {
                req.max_bytes = n.max(1);
            }
            let res = read(&self.sandbox, &req).map_err(|e| format!("error: {e}"))?;
            let mut out = String::new();
            for line in &res.lines {
                out.push_str(&format!("{}: {}\n", line.number, line.text));
            }
            if res.truncated {
                out.push_str(&format!("[truncated after {} lines]\n", res.lines.len()));
            }
            Ok(out)
        };
        match text() {
            Ok(t) => crate::registry::ToolResult::Text(t),
            Err(e) => crate::registry::ToolResult::Text(e),
        }
    }
}

/// Read `request` through `sandbox`.
pub fn read(sandbox: &Sandbox, request: &ReadRequest) -> Result<ReadResult, ReadError> {
    read_impl(sandbox, request, true)
}

/// Read like [`read`], but decode invalid UTF-8 lossily instead of
/// returning a binary summary. NUL bytes still refuse the file: binary
/// content is never rendered. Used by content search so one bad line does
/// not drop the whole file.
pub fn read_lossy(sandbox: &Sandbox, request: &ReadRequest) -> Result<ReadResult, ReadError> {
    read_impl(sandbox, request, false)
}

/// Shared read path. `strict` selects exact UTF-8 decoding; otherwise the
/// content is decoded lossily.
fn read_impl(
    sandbox: &Sandbox,
    request: &ReadRequest,
    strict: bool,
) -> Result<ReadResult, ReadError> {
    if request.start_line == 0 {
        return Err(ReadError::Range {
            start: 0,
            limit: request.limit,
            total: 0,
        });
    }
    if request.limit == Some(0) {
        return Err(ReadError::Range {
            start: request.start_line,
            limit: Some(0),
            total: 0,
        });
    }
    if let Some(end) = request.end_line {
        if end < request.start_line || end == 0 {
            return Err(ReadError::Range {
                start: request.start_line,
                limit: request.limit,
                total: 0,
            });
        }
    }
    let path = sandbox.resolve(&request.path).map_err(ReadError::Guard)?;
    let meta = std::fs::metadata(&path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            ReadError::NotFound(path.clone())
        } else {
            ReadError::Io(format!("{:?}", e.kind()))
        }
    })?;
    if meta.is_dir() {
        return Err(ReadError::IsDirectory(path));
    }
    sandbox.recheck(&path).map_err(ReadError::Guard)?;

    let total_bytes = meta.len();
    let cap = request.max_bytes as usize;
    let (bytes, truncated) =
        read_capped(&path, cap).map_err(|e| ReadError::Io(format!("{e:?}")))?;
    sniff_nul(&path, &bytes, total_bytes)?;

    let text: String = if strict {
        String::from_utf8(bytes).map_err(|_| {
            ReadError::Binary(BinarySummary {
                path: path.clone(),
                size: total_bytes,
                reason: "non-UTF-8 text",
            })
        })?
    } else {
        String::from_utf8_lossy(&bytes).into_owned()
    };
    let all: Vec<&str> = text.lines().collect();
    let total_lines = all.len() as u64;
    if request.start_line > total_lines && total_lines > 0 {
        return Err(ReadError::Range {
            start: request.start_line,
            limit: request.limit,
            total: total_lines,
        });
    }
    // Empty file: any start beyond line 1 is past EOF.
    if total_lines == 0 && request.start_line > 1 {
        return Err(ReadError::Range {
            start: request.start_line,
            limit: request.limit,
            total: 0,
        });
    }
    let start_idx = (request.start_line - 1) as usize;
    // Inclusive end: end_line wins, then start + limit, else capped content.
    let mut end_idx = match request.end_line {
        Some(e) => (e as usize).min(all.len()),
        None => all.len(),
    };
    if let Some(l) = request.limit {
        end_idx = end_idx.min(start_idx.saturating_add(l as usize));
    }
    end_idx = end_idx.min(all.len());
    // A bounded range that reaches past the capped content is rejected
    // instead of silently returning a short page: the caller asked for
    // lines the cap did not deliver.
    let requested_end = match (request.end_line, request.limit) {
        (Some(e), _) => e,
        (None, Some(l)) => request.start_line.saturating_add(l).saturating_sub(1),
        (None, None) => u64::MAX,
    };
    if truncated && requested_end != u64::MAX && requested_end > total_lines {
        return Err(ReadError::Range {
            start: request.start_line,
            limit: request.limit,
            total: total_lines,
        });
    }
    let lines = all[start_idx.min(all.len())..end_idx]
        .iter()
        .enumerate()
        .map(|(i, s)| NumberedLine {
            number: request.start_line + i as u64,
            text: (*s).to_owned(),
        })
        .collect();

    Ok(ReadResult {
        path,
        lines,
        total_lines,
        total_bytes,
        truncated,
    })
}

/// Read at most `cap + 1` bytes. Returns the content (truncated to `cap`)
/// plus whether the file held more than the cap at read time.
fn read_capped(path: &std::path::Path, cap: usize) -> std::io::Result<(Vec<u8>, bool)> {
    use std::io::Read;
    let file = std::fs::File::open(path)?;
    let mut buf = Vec::new();
    file.take(cap as u64 + 1).read_to_end(&mut buf)?;
    let truncated = buf.len() as u64 > cap as u64;
    buf.truncate(cap);
    Ok((buf, truncated))
}

/// Reject binary content before decoding: any NUL byte in the sniffed head
/// means binary, never rendered.
fn sniff_nul(path: &std::path::Path, bytes: &[u8], total_bytes: u64) -> Result<(), ReadError> {
    let head = &bytes[..bytes.len().min(SNIFF_LEN)];
    if head.contains(&0) {
        return Err(ReadError::Binary(BinarySummary {
            path: path.to_path_buf(),
            size: total_bytes,
            reason: "contains NUL byte",
        }));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(0);

    fn sandbox() -> (PathBuf, Sandbox) {
        let dir = std::env::temp_dir().join(format!(
            "hermes-read-test-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::SeqCst)
        ));
        fs::create_dir_all(&dir).expect("tempdir");
        let sb = Sandbox::new(&dir).expect("sandbox");
        (dir, sb)
    }

    fn write_fixture(dir: &std::path::Path, name: &str, content: &[u8]) -> PathBuf {
        let p = dir.join(name);
        fs::write(&p, content).unwrap();
        p
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn zero_size_pseudo_file_reads_content() {
        // Task 462: pseudo-files report size 0 but yield bytes on read.
        // /proc/version is reached through an extra root (it lives outside
        // any workspace); Linux-only, since /proc exists only there.
        let (dir, sb) = sandbox();
        let sb = sb
            .with_extra_roots(&[PathBuf::from("/proc")])
            .expect("extra root");
        assert_eq!(std::fs::metadata("/proc/version").unwrap().len(), 0);
        let res = read(&sb, &ReadRequest::whole(PathBuf::from("/proc/version"))).unwrap();
        assert!(!res.truncated);
        assert!(res.total_lines >= 1, "version line missing");
        assert!(
            res.lines[0].text.contains("Linux"),
            "unexpected: {}",
            res.lines[0].text
        );
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn whole_file_numbered() {
        let (dir, sb) = sandbox();
        write_fixture(&dir, "a.txt", b"one\ntwo\nthree\n");
        let res = read(&sb, &ReadRequest::whole(PathBuf::from("a.txt"))).unwrap();
        assert_eq!(res.total_lines, 3);
        assert_eq!(
            res.lines[0],
            NumberedLine {
                number: 1,
                text: "one".into()
            }
        );
        assert_eq!(
            res.lines[2],
            NumberedLine {
                number: 3,
                text: "three".into()
            }
        );
        assert!(!res.truncated);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn range_slice() {
        let (dir, sb) = sandbox();
        write_fixture(&dir, "a.txt", b"one\ntwo\nthree\nfour\n");
        let req = ReadRequest {
            path: PathBuf::from("a.txt"),
            start_line: 2,
            limit: Some(2),
            end_line: None,
            max_bytes: DEFAULT_MAX_BYTES,
        };
        let res = read(&sb, &req).unwrap();
        assert_eq!(res.lines.len(), 2);
        assert_eq!(res.lines[0].number, 2);
        assert_eq!(res.lines[1].text, "three");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn range_past_eof_rejected() {
        let (dir, sb) = sandbox();
        write_fixture(&dir, "a.txt", b"one\n");
        let req = ReadRequest {
            path: PathBuf::from("a.txt"),
            start_line: 9,
            limit: None,
            end_line: None,
            max_bytes: DEFAULT_MAX_BYTES,
        };
        assert!(matches!(read(&sb, &req), Err(ReadError::Range { .. })));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn zero_start_rejected() {
        let (dir, sb) = sandbox();
        write_fixture(&dir, "a.txt", b"one\n");
        let req = ReadRequest {
            path: PathBuf::from("a.txt"),
            start_line: 0,
            limit: None,
            end_line: None,
            max_bytes: DEFAULT_MAX_BYTES,
        };
        assert!(matches!(read(&sb, &req), Err(ReadError::Range { .. })));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn binary_summary_not_content() {
        let (dir, sb) = sandbox();
        let mut content = b"GIF89a".to_vec();
        content.extend_from_slice(&[0, 1, 2, 3]);
        write_fixture(&dir, "img.bin", &content);
        match read(&sb, &ReadRequest::whole(PathBuf::from("img.bin"))) {
            Err(ReadError::Binary(s)) => assert_eq!(s.size, content.len() as u64),
            other => panic!("want Binary, got {other:?}"),
        }
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn cap_truncates_and_reports() {
        let (dir, sb) = sandbox();
        write_fixture(&dir, "big.txt", &vec![b'x'; 1024]);
        let req = ReadRequest {
            path: PathBuf::from("big.txt"),
            start_line: 1,
            limit: None,
            end_line: None,
            max_bytes: 100,
        };
        let res = read(&sb, &req).unwrap();
        assert!(res.truncated);
        assert_eq!(res.total_bytes, 1024);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn outside_sandbox_denied() {
        let (dir, sb) = sandbox();
        assert!(matches!(
            read(&sb, &ReadRequest::whole(PathBuf::from("/etc/passwd"))),
            Err(ReadError::Guard(_))
        ));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn directory_denied() {
        let (dir, sb) = sandbox();
        fs::create_dir_all(dir.join("sub")).unwrap();
        assert!(matches!(
            read(&sb, &ReadRequest::whole(PathBuf::from("sub"))),
            Err(ReadError::IsDirectory(_))
        ));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn crlf_lines_split_cleanly() {
        let (dir, sb) = sandbox();
        write_fixture(&dir, "win.txt", b"one\r\ntwo\r\n");
        let res = read(&sb, &ReadRequest::whole(PathBuf::from("win.txt"))).unwrap();
        assert_eq!(res.total_lines, 2);
        assert_eq!(res.lines[0].text, "one");
        assert_eq!(res.lines[1].text, "two");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn read_at_eof_is_past_eof() {
        let (dir, sb) = sandbox();
        write_fixture(&dir, "a.txt", b"one\ntwo\n");
        // Line 3 is one past the end: rejected, not an empty page.
        let req = ReadRequest {
            path: PathBuf::from("a.txt"),
            start_line: 3,
            limit: None,
            end_line: None,
            max_bytes: DEFAULT_MAX_BYTES,
        };
        assert!(matches!(read(&sb, &req), Err(ReadError::Range { .. })));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn start_after_end_rejected() {
        let (dir, sb) = sandbox();
        write_fixture(&dir, "a.txt", b"one\ntwo\nthree\n");
        let req = ReadRequest {
            path: PathBuf::from("a.txt"),
            start_line: 5,
            limit: None,
            end_line: Some(9),
            max_bytes: DEFAULT_MAX_BYTES,
        };
        assert!(matches!(read(&sb, &req), Err(ReadError::Range { .. })));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn lossy_read_survives_invalid_utf8() {
        let (dir, sb) = sandbox();
        let mut bytes = b"ok line\nbad \xff\xfe line\nlast line\n".to_vec();
        write_fixture(&dir, "u.bin", &bytes);
        bytes.pop();
        let req = ReadRequest::whole(PathBuf::from("u.bin"));
        // Strict read still reports non-UTF8 as binary.
        assert!(matches!(read(&sb, &req), Err(ReadError::Binary(_))));
        // Lossy read recovers all three lines with replacements.
        let res = read_lossy(&sb, &req).unwrap();
        assert!(!res.truncated);
        assert_eq!(res.total_lines, 3);
        assert!(res.lines[1].text.contains('\u{fffd}'));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn missing_is_not_found() {
        let (dir, sb) = sandbox();
        assert!(matches!(
            read(&sb, &ReadRequest::whole(PathBuf::from("gone.txt"))),
            Err(ReadError::Guard(_)) | Err(ReadError::NotFound(_))
        ));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn inclusive_end_line_range() {
        let (dir, sb) = sandbox();
        write_fixture(&dir, "a.txt", b"one\ntwo\nthree\nfour\n");
        let req = ReadRequest {
            path: PathBuf::from("a.txt"),
            start_line: 2,
            limit: None,
            end_line: Some(3),
            max_bytes: DEFAULT_MAX_BYTES,
        };
        let res = read(&sb, &req).unwrap();
        assert_eq!(res.lines.len(), 2);
        assert_eq!(res.lines[0].number, 2);
        assert_eq!(res.lines[1].number, 3);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn end_before_start_rejected() {
        let (dir, sb) = sandbox();
        write_fixture(&dir, "a.txt", b"one\ntwo\n");
        let req = ReadRequest {
            path: PathBuf::from("a.txt"),
            start_line: 2,
            limit: None,
            end_line: Some(1),
            max_bytes: DEFAULT_MAX_BYTES,
        };
        assert!(matches!(read(&sb, &req), Err(ReadError::Range { .. })));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn bounded_range_past_cap_rejected() {
        let (dir, sb) = sandbox();
        write_fixture(&dir, "big.txt", b"a\nb\nc\nd\ne\nf\n");
        let req = ReadRequest {
            path: PathBuf::from("big.txt"),
            start_line: 1,
            limit: None,
            end_line: Some(99),
            max_bytes: 8,
        };
        // Whole-file reads truncate and report; a bounded range that the
        // cap cannot satisfy is rejected instead of short-paged.
        assert!(matches!(read(&sb, &req), Err(ReadError::Range { .. })));
        let unbounded = ReadRequest::whole(PathBuf::from("big.txt"));
        let mut capped = unbounded.clone();
        capped.max_bytes = 8;
        let res = read(&sb, &capped).unwrap();
        assert!(res.truncated);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn trailing_newline_locked() {
        let (dir, sb) = sandbox();
        // Trailing newline is not represented as an extra line; both forms
        // expose the same lines but different byte counts.
        write_fixture(&dir, "nl.txt", b"a\n");
        write_fixture(&dir, "nonl.txt", b"a");
        let with = read(&sb, &ReadRequest::whole(PathBuf::from("nl.txt"))).unwrap();
        let without = read(&sb, &ReadRequest::whole(PathBuf::from("nonl.txt"))).unwrap();
        assert_eq!(with.lines, without.lines);
        assert_eq!(with.total_lines, 1);
        assert_eq!(with.total_bytes, 2);
        assert_eq!(without.total_bytes, 1);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn empty_one_line_huge() {
        let (dir, sb) = sandbox();
        write_fixture(&dir, "empty.txt", b"");
        let empty = read(&sb, &ReadRequest::whole(PathBuf::from("empty.txt"))).unwrap();
        assert!(empty.lines.is_empty());
        assert_eq!(empty.total_lines, 0);
        write_fixture(&dir, "one.txt", b"solo");
        let one = read(&sb, &ReadRequest::whole(PathBuf::from("one.txt"))).unwrap();
        assert_eq!(one.lines.len(), 1);
        assert_eq!(one.lines[0].number, 1);
        let huge = vec![b'x'; 300 * 1024];
        write_fixture(&dir, "huge.bin", &huge);
        let req = ReadRequest {
            path: PathBuf::from("huge.bin"),
            start_line: 1,
            limit: None,
            end_line: None,
            max_bytes: DEFAULT_MAX_BYTES,
        };
        let got = read(&sb, &req).unwrap();
        assert!(got.truncated);
        assert_eq!(got.total_bytes, huge.len() as u64);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn trailing_slash_on_file_rejected() {
        let (dir, sb) = sandbox();
        write_fixture(&dir, "a.txt", b"hi");
        // A trailing slash addresses a directory; files are refused.
        assert!(matches!(
            read(&sb, &ReadRequest::whole(PathBuf::from("a.txt/"))),
            Err(ReadError::Guard(_))
        ));
        assert!(matches!(
            read(&sb, &ReadRequest::whole(PathBuf::from("missing.txt/"))),
            Err(ReadError::Guard(_))
        ));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn write_then_read_sees_bytes() {
        // Task 261: a write through the tool is visible to a read in the
        // same session; no stale cache sits between them.
        let (dir, sb) = sandbox();
        crate::write::write(&sb, std::path::Path::new("w.txt"), b"one\ntwo\n").unwrap();
        let res = read(&sb, &ReadRequest::whole(PathBuf::from("w.txt"))).unwrap();
        assert_eq!(res.total_lines, 2);
        assert_eq!(res.lines[1].text, "two");
        assert!(!res.truncated);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn symlink_swap_between_resolve_and_read_fails() {
        // Task 266: a link swapped to the outside world after listing is
        // denied on the fresh read, never followed out.
        let (dir, sb) = sandbox();
        write_fixture(&dir, "inside.txt", b"v1");
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.join("inside.txt"), dir.join("link.txt")).unwrap();
        #[cfg(unix)]
        {
            assert!(read(&sb, &ReadRequest::whole(PathBuf::from("link.txt"))).is_ok());
            std::fs::remove_file(dir.join("link.txt")).unwrap();
            std::os::unix::fs::symlink("/etc/hosts", dir.join("link.txt")).unwrap();
            assert!(matches!(
                read(&sb, &ReadRequest::whole(PathBuf::from("link.txt"))),
                Err(ReadError::Guard(_))
            ));
        }
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn error_table() {
        // Task 267: every failure class, one row each.
        let (dir, sb) = sandbox();
        write_fixture(&dir, "ok.txt", b"alpha\n");
        write_fixture(&dir, "bin.dat", [0u8, 1].as_slice());
        fs::create_dir_all(dir.join("sub")).unwrap();
        let rows: Vec<(PathBuf, &str)> = vec![
            (PathBuf::from("../../etc/passwd"), "Guard"),
            (PathBuf::from("ghost.txt"), "NotFound"),
            (PathBuf::from("sub"), "IsDirectory"),
            (PathBuf::from("bin.dat"), "Binary"),
        ];
        for (path, want) in rows {
            let got = match read(&sb, &ReadRequest::whole(path)) {
                Err(ReadError::Guard(_)) => "Guard",
                Err(ReadError::NotFound(_)) => "NotFound",
                Err(ReadError::IsDirectory(_)) => "IsDirectory",
                Err(ReadError::Binary(_)) => "Binary",
                Err(ReadError::Range { .. }) => "Range",
                Err(ReadError::Io(_)) => "Io",
                Ok(_) => "Ok",
            };
            assert_eq!(got, want);
        }
        // Range errors need a successful open first: start past EOF.
        assert!(matches!(
            read(
                &sb,
                &ReadRequest {
                    path: PathBuf::from("ok.txt"),
                    start_line: 9,
                    limit: None,
                    end_line: None,
                    max_bytes: DEFAULT_MAX_BYTES,
                }
            ),
            Err(ReadError::Range { .. })
        ));
        // Io errors need a permission failure: unreadable file, skipped for root.
        if unsafe { libc::geteuid() } != 0 {
            use std::os::unix::fs::PermissionsExt;
            let locked = dir.join("locked.txt");
            fs::write(&locked, b"x").unwrap();
            fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
            let denied = matches!(
                read(&sb, &ReadRequest::whole(PathBuf::from("locked.txt"))),
                Err(ReadError::Io(_))
            );
            fs::set_permissions(&locked, fs::Permissions::from_mode(0o644)).unwrap();
            assert!(denied, "unreadable file must surface Io");
        }
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn read_after_write_visible_in_one_session() {
        // O1Q 261: within one sandbox session, a read sees exactly what the
        // last write put down, after create and after each overwrite. No
        // cache, no staleness.
        let (dir, sb) = sandbox();
        let rel = PathBuf::from("notes.txt");
        crate::write::write(&sb, &rel, b"alpha\nbeta\n").unwrap();
        let first = read(&sb, &ReadRequest::whole(rel.clone())).unwrap();
        assert_eq!(first.total_lines, 2);
        assert_eq!(first.lines[0].number, 1);
        assert_eq!(first.lines[0].text, "alpha");
        assert_eq!(first.lines[1].text, "beta");
        assert!(!first.truncated);
        // Overwrite: the next read must see the new bytes, not the old.
        crate::write::write(&sb, &rel, b"gamma\ndelta\nepsilon\n").unwrap();
        let second = read(&sb, &ReadRequest::whole(rel.clone())).unwrap();
        assert_eq!(second.total_lines, 3);
        assert_eq!(second.lines[0].text, "gamma");
        assert_eq!(second.lines[2].number, 3);
        assert_eq!(second.lines[2].text, "epsilon");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn read_of_file_deleted_mid_read_is_typed_or_complete() {
        // O1Q 263: a deletion racing the read must never panic, hang, or
        // return torn content. POSIX keeps an open handle alive across
        // unlink, so the reader either wins (complete content, no
        // truncation) or loses the race before open (typed NotFound).
        let (dir, sb) = sandbox();
        let rel = PathBuf::from("vanishing.txt");
        let full = "x".repeat(50_000);
        crate::write::write(&sb, &rel, full.as_bytes()).unwrap();
        let request = ReadRequest::whole(rel.clone());
        let reader = std::thread::spawn(move || read(&sb, &request));
        std::fs::remove_file(dir.join("vanishing.txt")).unwrap();
        let result = reader.join().expect("reader thread must not panic");
        match result {
            Ok(out) => {
                assert!(!out.truncated, "unlinked handle must read fully");
                assert_eq!(out.total_bytes, 50_000);
                assert_eq!(out.lines.len(), 1);
                assert_eq!(out.lines[0].text, full);
            }
            Err(ReadError::NotFound(_)) => {}
            Err(other) => panic!("unexpected read error: {other:?}"),
        }
        fs::remove_dir_all(&dir).ok();
    }
}
