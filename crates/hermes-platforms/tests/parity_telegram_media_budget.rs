//! Parity tests for `plugins/platforms/telegram/telegram_media_budget.py` @ a6d60ed.
//!
//! Values mirror upstream `tests/plugins/platforms/telegram/test_media_send_budget.py`
//! (64 MiB at the 128 KiB/s floor, an empty file, and 1 MiB) plus the helper
//! contract in `gateway/platforms/helpers.py`: URLs and file ids count 0, and
//! the deadline is capped at `DEADLINE_MAX`.

use std::collections::HashMap;
use std::fs::{self, File};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use hermes_platforms::telegram_media_budget::{
    media_sources, scaled_budgets, MediaSource, MediaTimeouts, DEADLINE_MAX, MEDIA_READ_TIMEOUT,
    MIN_UPLOAD_RATE,
};

/// Sparse file with a known `stat` size; removed when the test ends.
struct TempFile(PathBuf);

impl TempFile {
    fn new(size: u64) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "hbb-telegram-budget-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let file = File::create(&path).expect("create temp file");
        file.set_len(size).expect("set temp file size");
        Self(path)
    }

    fn path(&self) -> PathBuf {
        self.0.clone()
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

#[test]
fn media_sources_returns_media_payloads_only_in_upstream_order() {
    let document = TempFile::new(0);
    let thumbnail = TempFile::new(0);
    let mut kwargs = HashMap::new();
    kwargs.insert("document".to_string(), MediaSource::Path(document.path()));
    kwargs.insert("thumbnail".to_string(), MediaSource::Path(thumbnail.path()));
    // Neither caption nor filename is a payload, even when present in the call.
    kwargs.insert("caption".to_string(), MediaSource::Opaque);
    kwargs.insert("filename".to_string(), MediaSource::Opaque);

    let sources = media_sources(&kwargs);
    assert_eq!(sources.len(), 9);
    for index in [0, 1, 3, 4, 5, 6, 7] {
        assert!(sources[index].is_none(), "unexpected media at index {index}");
    }
    match sources[2] {
        Some(MediaSource::Path(path)) => assert_eq!(path, &document.path()),
        other => panic!("expected document path, got {other:?}"),
    }
    match sources[8] {
        Some(MediaSource::Path(path)) => assert_eq!(path, &thumbnail.path()),
        other => panic!("expected thumbnail path, got {other:?}"),
    }
}

#[test]
fn large_upload_widens_read_write_deadline() {
    let big = TempFile::new(64 * 1024 * 1024);
    let source = MediaSource::Path(big.path());
    let (timeouts, deadline) = scaled_budgets([Some(&source)], 20.0, 30.0);

    let transfer = 64.0 * 1024.0 * 1024.0 / MIN_UPLOAD_RATE; // 512 s at the floor rate
    assert_eq!(transfer, 512.0);
    assert_eq!(timeouts.read_timeout, 30.0 + transfer);
    assert_eq!(timeouts.write_timeout, Some(60.0 + transfer));
    assert_eq!(deadline, 20.0 + 1.5 * transfer);
    assert_eq!(timeouts.read_timeout, 542.0);
    assert_eq!(timeouts.write_timeout, Some(572.0));
    assert_eq!(deadline, 788.0);
}

#[test]
fn empty_file_keeps_fixed_budgets_and_deadline() {
    let empty = TempFile::new(0);
    let source = MediaSource::Path(empty.path());
    let (timeouts, deadline) = scaled_budgets([Some(&source)], 25.0, MEDIA_READ_TIMEOUT);

    assert_eq!(timeouts, MediaTimeouts { read_timeout: MEDIA_READ_TIMEOUT, write_timeout: None });
    assert_eq!(deadline, 25.0);
}

#[test]
fn open_file_handle_counts_on_disk_bytes() {
    let one_mib = TempFile::new(1024 * 1024);
    let handle = File::open(one_mib.path()).expect("open temp file");
    let source = MediaSource::File(handle);
    let (timeouts, deadline) = scaled_budgets([Some(&source)], 0.0, MEDIA_READ_TIMEOUT);

    assert_eq!(timeouts.read_timeout, MEDIA_READ_TIMEOUT + 8.0);
    assert_eq!(timeouts.write_timeout, Some(60.0 + 8.0));
    assert_eq!(deadline, 12.0);
}

#[test]
fn urls_file_ids_and_buffers_do_not_widen() {
    let url = MediaSource::Path(PathBuf::from("https://example.invalid/book.pdf"));
    let opaque = MediaSource::Opaque;
    let sources: Vec<Option<&MediaSource>> = vec![Some(&url), Some(&opaque), None];
    let (timeouts, deadline) = scaled_budgets(sources, 33.0, 15.0);

    assert_eq!(timeouts, MediaTimeouts { read_timeout: 15.0, write_timeout: None });
    assert_eq!(deadline, 33.0);
}

#[test]
fn multiple_sources_sum_their_transfer_time() {
    let first = TempFile::new(1024 * 1024);
    let second = TempFile::new(1024 * 1024);
    let a = MediaSource::Path(first.path());
    let b = MediaSource::Path(second.path());
    let (timeouts, deadline) =
        scaled_budgets([Some(&a), None, Some(&b)], 100.0, MEDIA_READ_TIMEOUT);

    assert_eq!(timeouts.read_timeout, MEDIA_READ_TIMEOUT + 16.0);
    assert_eq!(timeouts.write_timeout, Some(60.0 + 16.0));
    assert_eq!(deadline, 100.0 + 1.5 * 16.0);
}

#[test]
fn very_large_upload_deadline_is_capped() {
    let large = TempFile::new(1024 * 1024 * 1024);
    let source = MediaSource::Path(large.path());
    let (_, deadline) = scaled_budgets([Some(&source)], 100.0, MEDIA_READ_TIMEOUT);

    assert_eq!(deadline, DEADLINE_MAX);
}
