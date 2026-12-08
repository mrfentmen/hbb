//! Rust parity tests for `terminal_backends.environment_output` @ a6d60ed.
//!
//! Mirrors the upstream collector truncation test, the base-environment
//! bounded-window tests, and the threaded-handle tests. Spill, control lines,
//! raw watch signals and chunked masking are checked against real temp files
//! and real byte streams. Checks are deferred to CI (RULES §0.1).

use std::collections::VecDeque;
use std::io::{self, Read};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use hermes_tools::environment_output::{
    drain_fd_windows, drain_stdout, finalize_wait_result, new_output_collector, OutputCollector,
    ProcessHandle, RawTextWatch, SecretScrubber, StdinWriter, ThreadedProcessHandle,
};
use hermes_tools::environment_output::{
    CollectorEnv, DrainSource, ExactValueScrubber, NamedPipeSource,
};
use regex::Regex;

const NOTICE: &str = r"\n\n\.\.\. \[OUTPUT TRUNCATED - ([\d,]+) chars omitted out of ([\d,]+) total\] \.\.\.\n\n";

fn text() -> String {
    (0..2000).map(|index| format!("{index:04}|")).collect()
}

fn notice(text: &str) -> (usize, usize, usize, usize) {
    let pattern = Regex::new(NOTICE).unwrap();
    let found: Vec<_> = pattern.captures_iter(text).collect();
    assert_eq!(found.len(), 1, "expected one notice in {text:?}");
    let omitted = found[0][1].replace(',', "").parse().unwrap();
    let total = found[0][2].replace(',', "").parse().unwrap();
    let span = found[0].get(0).unwrap();
    (omitted, total, span.start(), span.end())
}

fn empty_scrubber() -> Box<dyn SecretScrubber> {
    Box::new(ExactValueScrubber::new(Vec::new()))
}

#[test]
fn bounded_collector_truncates_to_one_40_60_window() {
    let source = text();
    let collector = OutputCollector::new(1000, None, "", None, &[], None);
    let mut position = 0;
    while position < source.len() {
        let end = (position + 333).min(source.len());
        collector.append(&source[position..end]);
        position = end;
    }
    let rendered = collector.render("", true);
    assert!(rendered.chars().count() <= 1000);
    let (omitted, total, start, end) = notice(&rendered);
    assert_eq!(total, 10_000);
    // The notice length rides outside the content budget; upstream converges
    // on omitted = total - (budget - notice_len), not total - budget.
    assert!((9000..9100).contains(&omitted));
    assert!(source.starts_with(&rendered[..start]));
    assert!(source.ends_with(&rendered[end..]));
    let head_len = start;
    let tail_len = rendered.len() - end;
    let ratio = head_len as f64 / (head_len + tail_len) as f64;
    assert!((ratio - 0.4).abs() < 0.01);
}

#[test]
fn short_stream_passes_through_untouched() {
    let source = text();
    let collector = OutputCollector::new(1000, None, "", None, &[], None);
    collector.append(&source[..1000]);
    assert_eq!(collector.render("", true), &source[..1000]);
}

#[test]
fn required_suffix_stays_inside_the_limit() {
    let collector = OutputCollector::new(120, None, "", None, &[], None);
    collector.append(&"A".repeat(10_000));
    let rendered = collector.render("\n[Command timed out after 1s]", true);
    assert!(rendered.chars().count() <= 120);
    assert!(rendered.ends_with("\n[Command timed out after 1s]"));
    assert!(rendered.contains("[OUTPUT TRUNCATED"));
    notice(&rendered);
}

#[test]
fn large_stream_keeps_head_and_tail_within_budget() {
    let collector = OutputCollector::new(1_000, None, "", None, &[], None);
    collector.append("HEAD-SENTINEL\n");
    for _ in 0..2000 {
        collector.append(&"x".repeat(4096));
    }
    collector.append("\nTAIL-SENTINEL");
    let rendered = collector.render("", true);
    assert!(collector.total_chars() > 8_000_000);
    assert!(collector.buffered_chars() <= 1_000);
    assert!(rendered.chars().count() <= 1_000);
    assert!(rendered.starts_with("HEAD-SENTINEL"));
    assert!(rendered.ends_with("TAIL-SENTINEL"));
    assert!(rendered.contains("[OUTPUT TRUNCATED"));
}

#[test]
fn leading_control_line_is_cut_before_the_window() {
    let collector = OutputCollector::new(1000, None, "MK", None, &[], None);
    collector.append("\nMK/tmp/workMK\nhello world");
    let rendered = collector.render("", true);
    assert_eq!(collector.control_value().as_deref(), Some("/tmp/work"));
    assert!(rendered.contains("hello world"));
    assert!(!rendered.contains("MK/tmp/workMK"));
}

#[test]
fn trailing_marker_lines_are_cut_into_control_lines() {
    let collector = OutputCollector::new(1000, None, "", Some(empty_scrubber()), &["CWD"], None);
    collector.append("before\nCWD/tmp/xCWD\n");
    let rendered = collector.render("", true);
    assert_eq!(
        collector.control_lines().get("CWD"),
        Some(&Some("/tmp/x".to_string()))
    );
    assert!(rendered.contains("before"));
    assert!(!rendered.contains("CWD/tmp/xCWD"));
}

#[test]
fn raw_watch_signals_are_limited_to_the_retained_window() {
    let watch = RawTextWatch::new("sudo", &["sudo"]);
    let collector = OutputCollector::new(100, None, "", Some(empty_scrubber()), &[], Some(watch));
    collector.append("sudo: sorry, try again\n");
    collector.append(&"x".repeat(1000));
    collector.append("sudo: failure\n");
    let rendered = collector.render("", true);
    assert!(collector.seen().contains(&"sudo".to_string()));
    assert!(rendered.contains("[OUTPUT TRUNCATED"));
}

#[test]
fn secret_split_across_chunks_is_masked_whole_before_the_cut() {
    let scrubber = Box::new(ExactValueScrubber::new(vec![(
        "sk-secret123".to_string(),
        "[REDACTED]".to_string(),
    )]));
    let collector = OutputCollector::new(200, None, "", Some(scrubber), &[], None);
    collector.append("key is sk-se");
    assert_eq!(collector.held_back(), "sk-se");
    let snapshot = collector.render("", false);
    assert!(!snapshot.contains("sk-se"));
    collector.append("cret123 done");
    let rendered = collector.render("", true);
    assert!(rendered.contains("[REDACTED]"));
    assert!(!rendered.contains("sk-secret123"));
    assert!(rendered.contains("done"));
}

#[test]
fn spill_holds_the_full_stream_and_result_carries_metadata() {
    let dir = tempfile::tempdir().unwrap();
    let env = CollectorEnv {
        capture_limit: 100,
        hosted: false,
        spill_dir: dir.path().to_path_buf(),
        registered_values: Vec::new(),
        process_tag: 7,
    };
    let collector = new_output_collector(true, "", &[], None, env);
    let source = "abcdefghij".repeat(30);
    for chunk in source.as_bytes().chunks(50) {
        collector.append(std::str::from_utf8(chunk).unwrap());
    }
    let rendered = collector.render("", true);
    assert!(rendered.contains("[OUTPUT TRUNCATED"));
    let result = finalize_wait_result(&collector, &rendered, Some(0));
    assert_eq!(result["returncode"], 0);
    assert_eq!(result["output_total_chars"].as_u64(), Some(300));
    let path = result["full_output_path"].as_str().unwrap();
    assert!(path.starts_with(dir.path().to_str().unwrap()));
    assert_eq!(std::fs::read_to_string(path).unwrap(), source);
    assert_eq!(collector.close_spill(), None);
}

#[test]
fn hosted_capture_never_writes_a_spill_file() {
    let dir = tempfile::tempdir().unwrap();
    let env = CollectorEnv {
        capture_limit: 100,
        hosted: true,
        spill_dir: dir.path().to_path_buf(),
        registered_values: Vec::new(),
        process_tag: 7,
    };
    let collector = new_output_collector(true, "", &[], None, env);
    collector.append(&"z".repeat(300));
    let rendered = collector.render("", true);
    let result = finalize_wait_result(&collector, &rendered, Some(1));
    assert!(result.get("full_output_path").is_none());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn unbounded_capture_keeps_every_char() {
    let collector = new_output_collector(
        false,
        "",
        &[],
        None,
        CollectorEnv {
            capture_limit: 10,
            hosted: false,
            spill_dir: std::path::PathBuf::new(),
            registered_values: Vec::new(),
            process_tag: 0,
        },
    );
    let source = "q".repeat(5000);
    collector.append(&source);
    assert_eq!(collector.render("", true), source);
}

#[test]
fn threaded_handle_executes_polls_cancels_and_streams_unicode() {
    let handle = ThreadedProcessHandle::new(|| ("hello world".to_string(), 0), None);
    assert_eq!(handle.wait(Some(Duration::from_secs(5))), Some(0));
    assert_eq!(handle.poll(), Some(0));
    let mut stdout = handle.stdout();
    let mut output = String::new();
    stdout.read_to_string(&mut output).unwrap();
    assert!(output.contains("hello world"));

    let running = Arc::new(AtomicBool::new(false));
    let release = Arc::clone(&running);
    let gated = ThreadedProcessHandle::new(
        move || {
            while !release.load(Ordering::SeqCst) {
                std::thread::yield_now();
            }
            ("done".to_string(), 0)
        },
        None,
    );
    assert_eq!(gated.poll(), None);
    running.store(true, Ordering::SeqCst);
    assert_eq!(gated.wait(Some(Duration::from_secs(5))), Some(0));
    assert_eq!(gated.poll(), Some(0));

    let cancelled = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&cancelled);
    let cancel: Arc<dyn Fn() + Send + Sync> = Arc::new(move || flag.store(true, Ordering::SeqCst));
    let long = ThreadedProcessHandle::new(|| ("".to_string(), 0), Some(cancel));
    long.kill();
    assert!(cancelled.load(Ordering::SeqCst));

    let unicode = ThreadedProcessHandle::new(|| ("hello 世界 🌍\n".to_string(), 0), None);
    assert_eq!(unicode.wait(Some(Duration::from_secs(5))), Some(0));
    let mut stdout = unicode.stdout();
    let mut output = String::new();
    stdout.read_to_string(&mut output).unwrap();
    assert!(output.contains('世'));
    assert!(output.contains('🌍'));

    let lines = ThreadedProcessHandle::new(|| ("line1\nline2\nline3\n".to_string(), 0), None);
    assert_eq!(lines.wait(Some(Duration::from_secs(5))), Some(0));
    let mut stdout = lines.stdout();
    let mut output = String::new();
    stdout.read_to_string(&mut output).unwrap();
    assert_eq!(output.lines().count(), 3);
    assert_eq!(output.lines().next(), Some("line1"));
}

#[test]
fn cancel_function_exception_does_not_fail_kill() {
    let cancel: Arc<dyn Fn() + Send + Sync> = Arc::new(|| panic!("cancel failed"));
    let handle = ThreadedProcessHandle::new(|| ("ok".to_string(), 0), Some(cancel));
    handle.kill();
    assert_eq!(handle.wait(Some(Duration::from_secs(5))), Some(0));
}

#[test]
fn stdin_writer_payload_reaches_a_real_child() {
    let mut child = Command::new("cat")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let stdin = child.stdin.take().unwrap();
    let mut writer = StdinWriter::new(stdin, b"piped payload\n".to_vec());
    let output = child.wait_with_output().unwrap();
    writer.join();
    assert!(writer.errors().is_empty());
    assert_eq!(String::from_utf8_lossy(&output.stdout), "piped payload\n");
}

struct Exited;

impl ProcessHandle for Exited {
    fn poll(&self) -> Option<i32> {
        Some(0)
    }

    fn kill(&self) {}

    fn wait(&self, _timeout: Option<Duration>) -> Option<i32> {
        Some(0)
    }

    fn returncode(&self) -> Option<i32> {
        Some(0)
    }
}

struct OnceThenIdle {
    data: VecDeque<u8>,
}

impl OnceThenIdle {
    fn new(bytes: &[u8]) -> Self {
        Self {
            data: bytes.iter().copied().collect(),
        }
    }
}

impl DrainSource for OnceThenIdle {
    fn wait_readable(&self, _timeout: Duration) -> bool {
        !self.data.is_empty()
    }

    fn read_chunk(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let count = buf.len().min(self.data.len());
        for slot in buf[..count].iter_mut() {
            *slot = self.data.pop_front().unwrap_or(0);
        }
        Ok(count)
    }
}

impl NamedPipeSource for OnceThenIdle {
    fn available(&self) -> io::Result<usize> {
        Ok(self.data.len())
    }

    fn read_chunk(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        DrainSource::read_chunk(self, buf)
    }
}

#[test]
fn drain_stops_shortly_after_exit_when_the_writer_stays_open() {
    let collector = OutputCollector::unbounded("");
    let mut source = OnceThenIdle::new(b"hello from child process\n");
    let started = Instant::now();
    drain_stdout(&Exited, &mut source, &collector, None);
    assert!(started.elapsed() < Duration::from_secs(2));
    assert!(collector.render("", true).contains("hello from child process"));
}

struct ChunkedSource {
    chunks: VecDeque<Vec<u8>>,
}

impl DrainSource for ChunkedSource {
    fn wait_readable(&self, _timeout: Duration) -> bool {
        !self.chunks.is_empty()
    }

    fn read_chunk(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let Some(chunk) = self.chunks.pop_front() else {
            return Ok(0);
        };
        let count = buf.len().min(chunk.len());
        buf[..count].copy_from_slice(&chunk[..count]);
        Ok(count)
    }
}

#[test]
fn drain_buffers_utf8_split_across_raw_reads() {
    let unicode = "世界 🌍".as_bytes();
    let mut chunks = VecDeque::new();
    chunks.push_back(unicode[..2].to_vec());
    chunks.push_back(unicode[2..].to_vec());
    let mut source = ChunkedSource { chunks };
    let collector = OutputCollector::unbounded("");
    drain_stdout(&Exited, &mut source, &collector, None);
    assert_eq!(collector.render("", true), "世界 🌍");
}

#[test]
fn windows_drain_uses_the_same_post_exit_bound() {
    let collector = OutputCollector::unbounded("");
    let mut source = OnceThenIdle::new(b"windows bytes\n");
    let started = Instant::now();
    drain_fd_windows(&Exited, &mut source, &collector, None);
    assert!(started.elapsed() < Duration::from_secs(2));
    assert!(collector.render("", true).contains("windows bytes"));
}
