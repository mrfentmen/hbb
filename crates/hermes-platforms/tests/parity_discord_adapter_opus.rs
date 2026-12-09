//! Parity tests for `plugins/platforms/discord/adapter_opus.py` @ a6d60ed.
//!
//! Oracle: `tests/gateway/test_discord_connect.py::test_opus_probe_runs_off_the_loop_once_per_process`
//! (probe off the loop, at most once per process). Candidate order and the
//! Windows/Homebrew branches are source-as-oracle (no dedicated upstream test).
//! The codec, `find_library` and file probe are injected exactly as upstream's
//! monkeypatch does; production code reads no process environment.

use hermes_platforms::platforms::discord::adapter_opus as opus;
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

// The probe flag is process-global, as upstream's `_probed` is.
static PROBE_LOCK: Mutex<()> = Mutex::new(());

struct FakeCodec {
    loaded: Cell<bool>,
    loaded_by_load: Cell<bool>,
    attempts: RefCell<Vec<PathBuf>>,
    fail_on: RefCell<Option<PathBuf>>,
}

impl FakeCodec {
    fn new() -> Self {
        Self {
            loaded: Cell::new(false),
            loaded_by_load: Cell::new(true),
            attempts: RefCell::new(Vec::new()),
            fail_on: RefCell::new(None),
        }
    }

    fn preloaded() -> Self {
        let codec = Self::new();
        codec.loaded.set(true);
        codec
    }
}

impl opus::OpusCodec for FakeCodec {
    fn is_loaded(&self) -> bool {
        self.loaded.get()
    }

    fn load_opus(&self, path: &Path) -> Result<(), String> {
        self.attempts.borrow_mut().push(path.to_path_buf());
        if self.fail_on.borrow().as_deref() == Some(path) {
            return Err("dlopen failed".to_string());
        }
        if self.loaded_by_load.get() {
            self.loaded.set(true);
        }
        Ok(())
    }
}

fn bundled_dll() -> PathBuf {
    let bits = if cfg!(target_pointer_width = "64") {
        "x64"
    } else {
        "x86"
    };
    PathBuf::from(format!("/pkg/discord/bin/libopus-0.{bits}.dll"))
}

// TIER: oracle — candidate order: bundled DLL, then find_library (lines 37-44).
#[test]
fn windows_candidates_bundled_then_find_library() {
    let candidates = opus::opus_candidates(
        opus::Platform::Windows,
        Some(Path::new("/pkg/discord/opus.py")),
        &|_| Some("libopus.so.0".to_string()),
        &|_| true,
    );
    assert_eq!(
        candidates,
        vec![bundled_dll(), PathBuf::from("libopus.so.0")]
    );
}

// TIER: oracle — non-Windows never looks at the bundled DLL.
#[test]
fn non_windows_ignores_bundled_dll() {
    let candidates = opus::opus_candidates(
        opus::Platform::Darwin,
        Some(Path::new("/pkg/discord/opus.py")),
        &|_| Some("libopus.so.0".to_string()),
        &|_| true,
    );
    assert_eq!(candidates, vec![PathBuf::from("libopus.so.0")]);
}

// TIER: oracle — Homebrew paths are only a fallback when find_library misses,
// and the first existing path wins (lines 44-48).
#[test]
fn homebrew_fallback_only_when_find_library_misses() {
    let first = opus::opus_candidates(opus::Platform::Darwin, None, &|_| None, &|path: &Path| {
        path == Path::new(opus::HOMEBREW_OPUS[0])
    });
    assert_eq!(first, vec![PathBuf::from(opus::HOMEBREW_OPUS[0])]);

    let second = opus::opus_candidates(opus::Platform::Darwin, None, &|_| None, &|path: &Path| {
        path == Path::new(opus::HOMEBREW_OPUS[1])
    });
    assert_eq!(second, vec![PathBuf::from(opus::HOMEBREW_OPUS[1])]);

    let none = opus::opus_candidates(opus::Platform::Darwin, None, &|_| None, &|_| false);
    assert!(none.is_empty());
}

// TIER: oracle — the upstream test's central contract: one probe per process,
// even across a second (re)connect. A worker thread calls this synchronously.
#[test]
fn probe_runs_once_per_process() {
    let _guard = PROBE_LOCK.lock().unwrap();
    opus::reset_for_tests();
    let codec = FakeCodec::new();
    let finder_calls = Cell::new(0);
    let finder = |name: &str| {
        assert_eq!(name, "opus");
        finder_calls.set(finder_calls.get() + 1);
        Some("libopus.so.0".to_string())
    };

    assert!(opus::load_opus_codec(&codec, None, &finder));
    assert!(opus::load_opus_codec(&codec, None, &finder));
    assert_eq!(finder_calls.get(), 1);
    assert_eq!(
        *codec.attempts.borrow(),
        vec![PathBuf::from("libopus.so.0")]
    );
}

// TIER: oracle — `discord.opus.is_loaded()` at entry short-circuits the probe.
#[test]
fn already_loaded_short_circuits() {
    let _guard = PROBE_LOCK.lock().unwrap();
    opus::reset_for_tests();
    let codec = FakeCodec::preloaded();
    let finder_calls = Cell::new(0);

    assert!(opus::load_opus_codec(&codec, None, &|name: &str| {
        assert_eq!(name, "opus");
        finder_calls.set(finder_calls.get() + 1);
        None
    }));
    assert_eq!(finder_calls.get(), 0);
    assert!(codec.attempts.borrow().is_empty());
}

// TIER: oracle — a candidate that raises still lets the next candidate load
// (lines 49-55); the failure is only a warning.
#[test]
fn failed_candidate_does_not_stop_the_probe() {
    let _guard = PROBE_LOCK.lock().unwrap();
    opus::reset_for_tests();
    let codec = FakeCodec::new();
    codec.fail_on.replace(Some(bundled_dll()));

    assert!(opus::load_opus_codec_with(
        opus::Platform::Windows,
        &codec,
        Some(Path::new("/pkg/discord/opus.py")),
        &|_| Some("libopus.so.0".to_string()),
        &|_| true,
    ));
    assert_eq!(
        *codec.attempts.borrow(),
        vec![bundled_dll(), PathBuf::from("libopus.so.0")]
    );
}

// TIER: oracle — a successful load that does not set `is_loaded()` is not a
// success; the loop moves on (line 52).
#[test]
fn load_without_loaded_flag_keeps_searching() {
    let _guard = PROBE_LOCK.lock().unwrap();
    opus::reset_for_tests();
    let codec = FakeCodec::new();
    codec.loaded_by_load.set(false);

    assert!(!opus::load_opus_codec_with(
        opus::Platform::Windows,
        &codec,
        Some(Path::new("/pkg/discord/opus.py")),
        &|_| Some("libopus.so.0".to_string()),
        &|_| true,
    ));
    assert_eq!(
        *codec.attempts.borrow(),
        vec![bundled_dll(), PathBuf::from("libopus.so.0")]
    );
}

// TIER: oracle — no candidates means no load attempts and voice playback stays
// disabled (line 56).
#[test]
fn no_candidates_leaves_codec_unloaded() {
    let _guard = PROBE_LOCK.lock().unwrap();
    opus::reset_for_tests();
    let codec = FakeCodec::new();

    assert!(!opus::load_opus_codec_with(
        opus::Platform::Darwin,
        &codec,
        None,
        &|_| None,
        &|_| false,
    ));
    assert!(codec.attempts.borrow().is_empty());
}

// TIER: oracle — a failed probe is sticky: a later call with a working finder
// must not retry, matching "a libopus installed later needs a restart".
#[test]
fn failed_probe_is_not_retried() {
    let _guard = PROBE_LOCK.lock().unwrap();
    opus::reset_for_tests();
    let codec = FakeCodec::new();
    assert!(!opus::load_opus_codec_with(
        opus::Platform::Darwin,
        &codec,
        None,
        &|_| None,
        &|_| false,
    ));

    assert!(!opus::load_opus_codec_with(
        opus::Platform::Darwin,
        &codec,
        None,
        &|_| Some("libopus.so.0".to_string()),
        &|_| true,
    ));
    assert!(codec.attempts.borrow().is_empty());
}
