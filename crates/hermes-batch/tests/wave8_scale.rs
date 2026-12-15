//! Batch scale hardening 1 — `hermes-batch` (vibe.md V65, tasks 651 to 660):
//! the 10k-item paginated run, the 10k-event trajectory on the real capped
//! path, the scale-1 fixture replay, the decision-table snapshot, the
//! no-live-network audit, the no-marker audit, the secret scan, the
//! documented limits and residual risks, the memory-cap notes made real,
//! and the changelog pin — over the crate's real public API, namely
//! `Batch`, `BatchItem`, `JobId`, `JobState`, `Usage`, `ItemResult`,
//! `MAX_ITEMS`, the `run_batch` runner with `RunConfig`, `CancelToken`,
//! `ItemExecutor`, `RunReport` and `RunnerError`, plus the `Trajectory`
//! record/replay surface with `TRAJECTORY_FORMAT_VERSION`,
//! `MAX_TRAJECTORY_BYTES` and the typed `TrajectoryError`.
//!
//! Companion to `tests/wave7_batch.rs` (V60, tasks 601–610); same house
//! rules: the code under test is never replaced by a test double — the
//! only doubles in this file are the executor and record helpers defined
//! here, while pagination is a CALLER-SIDE helper over the real runner's
//! full result set (the task-455 pattern; the crate has no pagination
//! module) and the dead-letter bound is a CALLER-SIDE mirror of the
//! platform crate's real bounded store (fs-pinned) — and a capability
//! that does not exist is pinned as an asserted-absent audit or a
//! documented gap, never invented green. No network, no services, no
//! environment reads, no live credentials. Every scan needle is assembled
//! with `concat!` of two or more fragments so cross-file audits and the
//! xtask scans can never flag this file.
//!
//! REVIEWED SURFACE (read before writing; every assertion below targets
//! one of these or documents why it cannot):
//!
//! `src/lib.rs` — `Batch` (`from_items`, `from_jsonl`, `load`, `load_dir`,
//! `items`, `len`), `BatchItem`, `JobId`, `JobState`, `Usage`, `ItemResult`,
//! `BatchError` (`TooManyItems` with the exact got count), `MAX_ITEMS`
//! (= 10,000; the scale-1 corpus sits exactly at this cap).
//!
//! `src/runner.rs` — `run_batch` (six positional parameters; results in
//! input order; `on_progress` fires once per resolved item with
//! `(resolved, total)`), `RunConfig` (exactly `parallelism`, `item_timeout`,
//! `budget`), `CancelToken`, `ItemExecutor`, `RunReport`, `RunnerError`.
//!
//! `src/trajectories.rs` — `Trajectory` (`to_json`, `to_json_capped` with
//! the `TooLarge { size, max }` refusal reporting the MEASURED size,
//! `write_atomic` temp+rename, `read`, `from_json` and its format-version
//! gate), `TrajectoryEvent` (Message/ToolCall/ToolResult), `ItemOutcome`,
//! `TRAJECTORY_FORMAT_VERSION` (= 1), `MAX_TRAJECTORY_BYTES` (= 2 MiB).
//!
//! The established wave files (fs-pinned, they are the precedent this wave
//! re-uses): `tests/wave4_batch.rs` — the task-455 stable-index cursor
//! pagination over the full results Vec; `tests/wave5_trajectory.rs` — the
//! task-512 streaming pattern (one document in flight per step, the
//! on-disk count advancing exactly one per step); `tests/wave3_batch.rs` —
//! the task-404 caller-side typed dead-letter quarantine. The sibling
//! crates — NOT dev-dependencies of this crate (checked first; the fs
//! channel is the established alternative), so their REAL APIs are pinned
//! from source, never invented: `hermes-platforms/src/security.rs`
//! (`DeadLetter<T>`, the V57 bounded store: `DEAD_LETTER_MAX` = 1000, push
//! evicts the oldest entry and counts it, `dropped_count` keeps the
//! overflow observable) and `hermes-agent/src/compression.rs` (the real
//! context-compression machinery: `CompressionSettings`,
//! `CompressionStatus`, `CompressionError`, `request_compression` — the
//! owner of the compaction capability the batch crate does not have).
//!
//! ## SPEC CORRECTIONS found while reading the code (documented, never
//! invented into the tests)
//!
//! 1. There is no pagination module in the batch crate: result pagination
//!    is the task-455 caller-side pattern — `run_batch` returns the full
//!    result set at once and the caller slices it with stable index
//!    cursors (the cursor is the index of the page's first item; slicing
//!    is a pure function of (cursor, size), so a re-slice returns the same
//!    page). Task 651 re-pins exactly that pattern at 10k items; nothing
//!    else is invented.
//! 2. "Compacted" for a 10k-event trajectory means the only compaction the
//!    batch crate has: serde's compact JSON serialization on the real
//!    capped path (`to_json`/`to_json_capped`). Context compaction —
//!    shrinking an oversized event log — does not exist in the batch
//!    crate (pinned absent, task 652); it is the agent crate's compression
//!    module's job (fs-pinned with its public surface).
//! 3. The memory-cap reality is documented notes, not a runtime enforcer
//!    (the task-659 brief, verified against the source): the crate's real
//!    bounds are two DOCUMENT-SIZE constants (`MAX_ITEMS`,
//!    `MAX_TRAJECTORY_BYTES`) and two caller patterns (the task-512
//!    one-slot streaming buffer, the V57 bounded dead letter); nothing in
//!    the crate measures process memory. Task 659 pins all four as they
//!    are — constants proven live at and one past their boundaries,
//!    patterns proven live at scale — and pins the enforcer absent.
//! 4. The 10k-job corpus file is not committed: a 10k-line file would add
//!    repository weight with zero information over the manifest that
//!    determines it. The committed scale-1 corpus is the manifest plus the
//!    commands document; the jobs are generated at test time, by the
//!    manifest's counts and names, into a scratch directory, and loaded
//!    through the real loader by path and by directory. The decision is
//!    published in the decision table and the gap ledger.
//! 5. The scale replay is file-backed only for the page-boundary sample:
//!    10,000 atomic checkpoint writes measured ~1.6 s (temp write + rename
//!    each), over the fast-gate budget, so the full-corpus replay replays
//!    the captured documents through the real `from_json` reader in
//!    memory, and the file-only replay covers the boundary sample through
//!    the real `read` path. Both are documented, not hidden.
//!
//! ## The scale-1 decision table (task 654)
//!
//! Published here and pinned row-by-row by
//! `task_654_scale1_decision_table_pinned`; the machine-readable half is
//! the `decision_table` function below.
//!
//! | task | decision | this tree's answer |
//! |------|----------|--------------------|
//! | 651 | 10k-item batch paginated | the full 10k-item batch — exactly the crate's MAX_ITEMS cap — runs through the real runner once and the full result Vec pages with the stable index cursors (the task-455 caller-side pattern): twenty pages of five hundred, every page boundary exact, a re-slice reproduces its page, the concatenated pages reproduce the full set in order with no loss and no duplication, off-lattice and past-the-end cursors clamp to empty pages without panic, and the run plus the walk finish far inside the generous wall-clock ceiling |
//! | 652 | 10k-event trajectory compacted | the batch crate has no context compaction (pinned absent; the real machinery is the agent crate's compression module, fs-pinned); the real capped write/read/replay path carries a 10k-event document whole under the two-mebibyte cap with byte-size and timing assertions, the replay is byte-identical through the real reader, and the serialization is deterministic |
//! | 653 | scale-1 fixtures replay without services | the committed scale-1 corpus is the manifest and the commands document in their own fixtures subdirectory; the 10k-job corpus is generated at test time from the manifest, loaded through the real loader by path and by dir, recorded once with a deterministic local executor, capped per document, checkpointed at the page boundaries through the real atomic writer, and replayed twice identically — the sample from the checkpoint files alone, the full corpus through the real reader from the captured documents; the flat fixture set stays the two pre-existing batch inputs (`batch.jsonl`, `sample_batch.jsonl`) |
//! | 654 | snapshot the scale-1 decision table | this table: published in the module docs, mirrored in the machine-readable half, serde-pinned, every named pinning test present in this file, and the rows re-checked against the real seams |
//! | 655 | no scale test touches the live network | this file and the scale-1 fixtures are scanned for socket, connection, vendor-URL and environment-read surfaces (needles assembled at build time so this file stays clean); the scan is proven live on a runtime-assembled positive and a clean negative; the batch manifest's dependency table carries no network client; and the workspace's only documented test-side environment reads remain the resilience proxy guard, pinned in place, not added to |
//! | 656 | no-marker audit for scale-1 code | every batch production source (comment lines dropped) is still free of placeholder, dummy and deferred-work markers, and the scale wave added no production file to the census; a hit is allowed only on a line carrying the audit's allow marker; the executor census is exactly one impl, behind the cfg(test) gate; and the scale doubles live in this file only |
//! | 657 | secret scan for scale-1 fixtures | every Rust file in the crate and every fixture file (the scale-1 corpus included) is scanned for the vendor token shapes and private-key blocks; a hit is allowed only on a line carrying the scan's allow marker; the scanner is proven live on runtime-assembled positives and marker-spared negatives; committed .json fixtures must parse as JSON; the generated 10k-job corpus scans clean line by line; no environment reads |
//! | 658 | scale-1 limits and residual risks documented | documented in this file's header (Limits / Residual risks) and re-checked against the real constants, the live scans and the fs pins by the pinning test |
//! | 659 | memory caps hold under load | the memory-cap reality is documented notes, not a runtime enforcer (pinned absent); what exists is pinned live: MAX_ITEMS refuses the 10,001st item, MAX_TRAJECTORY_BYTES refuses a document one past the cap reporting its measured size, the task-512 streaming pattern's one-slot buffer holds at most one in-flight document per step with the cap gate inside the loop and the on-disk count advancing exactly one per step, and the platform crate's bounded dead-letter store (V57: one thousand entries, oldest evicted and counted) is fs-pinned and mirrored caller-side at scale with exact overflow accounting |
//! | 660 | changelog entry pinned newest-first | the repo-root changelog carries the scale-1 entry as the FIRST entry under [Unreleased], ahead of the ninth-rollup entry, naming this wave's test file and fixture directory |
//!
//! ## GAP LEDGER (tasks 652, 653, 659 and 660)
//!
//! The scale capabilities that are genuinely missing from the batch crate
//! are pinned here rather than invented; each entry names its owner and
//! the decision that pins it. Context compaction for an oversized event
//! log: absent from the batch crate (the code-only production scan carries
//! no compaction identifier — pinned in task 652); owner: the agent
//! crate's compression module (`CompressionSettings`, `CompressionStatus`,
//! `CompressionError`, `request_compression`, fs-pinned in task 652); the
//! day a batch-side compaction lands, that pin fails and forces this
//! ledger to be re-pinned. A batch-side dead-letter store: absent; the
//! typed quarantine is caller-side (the task-404 decision, re-pinned via
//! the wave-3 precedent in task 659) and the bounded store lives in the
//! platform crate's security module (V57, fs-pinned); owner: the task-404
//! decision and the platform crate. A runtime memory enforcer (allocator
//! statistics, RSS caps): absent (pinned absent in task 659); owner: the
//! task-659 brief, which settles the reality as documented notes — the
//! sentinel is the note itself, and the day an enforcer lands the pin
//! fails. Streaming result pagination (an iterator over results inside the
//! runner): absent; pagination is caller-side slicing with stable index
//! cursors (the task-455 decision, re-pinned in task 651); owner: the
//! task-455 decision. A committed 10k-job corpus file: absent by design
//! (the manifest determines it; a committed 10k-line file adds repository
//! weight with zero information); owner: this wave's decision, published
//! in the commands document and the decision table; the day the corpus is
//! committed, the fixture-set pin in task 653 fails and forces a conscious
//! re-pin. The day any of these surfaces lands, the pinning assertions
//! fail and force this ledger and the covering tests to be re-pinned.
//!
//! ## Limits (task 658)
//!
//! - The memory caps are documented notes, not a runtime enforcer: the
//!   crate never measures process memory; MAX_ITEMS and
//!   MAX_TRAJECTORY_BYTES bound document sizes, not resident memory, and
//!   the bounds below are patterns, not allocations.
//! - Pagination is caller-side slicing with stable index cursors (the
//!   task-455 pattern): the results Vec is the full set in memory, so a
//!   10k run holds ten thousand results at once; there is no streaming
//!   result iterator to page out of.
//! - The scale replay is file-backed only for the page-boundary sample:
//!   ten thousand atomic checkpoint writes measured about 1.6 seconds,
//!   over the fast-gate budget, so the full-corpus replay replays the
//!   captured documents through the real reader in memory and the
//!   file-only replay covers the boundary sample.
//! - No context compaction exists in the batch crate: a 10k-event
//!   trajectory rides the two-mebibyte cap whole (measured well under it);
//!   an event log that outgrows the cap is refused, not compacted.
//! - The scale numbers are floor-proofs at one size (ten thousand), not
//!   curves: nothing here establishes a scaling law, and a batch beyond
//!   the cap is refused, not run.
//! - The dead-letter bound is mirrored caller-side: the production bounded
//!   store lives in the platform crate; the batch caller holds the mirror
//!   until a batch-side store lands.
//! - The 10k-job corpus is generated at test time from the committed
//!   manifest: the committed corpus is the manifest plus the commands
//!   document, and the flat fixture set stays the two pre-existing batch
//!   inputs (`batch.jsonl`, `sample_batch.jsonl`).
//!
//! ## Residual risks (task 658)
//!
//! - The timing ceilings are generous wall-clock assertions on a shared
//!   host: a loaded machine can trip them; they are floors of honesty
//!   measured at tens to hundreds of milliseconds, not latency SLOs.
//! - The corpus is generated from the manifest at test time: a generation
//!   bug would make the corpus self-consistent but wrong; the manifest
//!   pins the counts, the boundary ids and the stride, and the commands
//!   document pins the commands.
//! - The one-slot streaming buffer is a pattern, not a memory measurement:
//!   the type holds at most one document by construction and the test
//!   proves it is drained every step, but no allocator counter observes
//!   the process.
//! - The line-oriented scans can be evaded by split, assembled or encoded
//!   needles until the blanket pins notice the new shape (the wave-six
//!   residual risk, still true).
//! - The fs-channel pins read sibling sources by path: a workspace layout
//!   change breaks them loudly (the scan guards name the missing file),
//!   which is the intended failure mode.
//! - The changelog pin is textual: a reworded heading rots it loudly; the
//!   entry's content claims are re-checked only as far as the file and
//!   fixture names it names.
//!
//! ## Memory caps (task 659) — the notes, made real
//!
//! The brief for task 659 says the memory-cap reality is documented notes,
//! not a runtime enforcer. Verified against the source, that is exactly
//! what exists, and this file pins it as it is:
//!
//! - `MAX_ITEMS` = 10,000: the batch-level document-size bound. Live proof
//!   in task 659: the 10,000th item builds, the 10,001st is refused with
//!   `TooManyItems { got: 10_001 }`.
//! - `MAX_TRAJECTORY_BYTES` = 2 MiB: the per-trajectory document-size
//!   bound. Live proof in task 659: a document one past the cap is
//!   refused by `to_json_capped` with `TooLarge { size, max }` where
//!   `size` is the measured serialization length; the 10k-event document
//!   of task 652 rides under the cap whole.
//! - The task-512 streaming pattern (V50): one document in flight per
//!   step, the cap gate inside the loop, the on-disk count advancing
//!   exactly one per step with no temporaries left behind. Live proof in
//!   task 659 at the scale wave's sample size, with the one-slot buffer
//!   proven drained on every one of the ten thousand steps.
//! - The V57 bounded dead-letter store (platform crate's security
//!   module): one thousand entries, the oldest evicted and counted on
//!   overflow, the drop count observable. Fs-pinned in task 659 and
//!   mirrored caller-side at scale: ten thousand quarantined failures
//!   leave exactly one thousand entries and nine thousand counted drops.
//! - No runtime enforcer: no allocator statistics, no RSS cap, no memory
//!   probe anywhere in the batch crate (pinned absent in task 659). The
//!   caps above are the whole memory story; this section is the note.
//!
//! Task map: Task 651 — one test. Task 652 — one test. Task 653 — one
//! test. Task 654 — one test. Task 655 — one test. Task 656 — one test.
//! Task 657 — one test. Task 658 — one test. Task 659 — one test. Task
//! 660 — one test.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hermes_batch::trajectories::{
    ItemOutcome, Trajectory, TrajectoryError, TrajectoryEvent, MAX_TRAJECTORY_BYTES,
    TRAJECTORY_FORMAT_VERSION,
};
use hermes_batch::{
    run_batch, Batch, BatchError, BatchItem, CancelToken, ItemExecutor, ItemResult, JobId,
    JobState, RunConfig, RunReport, RunnerError, Usage, MAX_ITEMS,
};
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Paths and the source collector (the fs channel)
// ---------------------------------------------------------------------------

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn fixtures_dir() -> PathBuf {
    crate_dir().join("tests").join("fixtures")
}

/// The scale-1 fixtures live in their own subdirectory so the crate's
/// top-level fixtures (and the tests that pin them) stay untouched;
/// `Batch::load_dir` reads a directory non-recursively, so a subdirectory
/// cannot leak into the older pins.
fn wave8_fixtures_dir() -> PathBuf {
    fixtures_dir().join("wave8_scale")
}

/// A sibling workspace crate's directory (the fs channel: these crates are
/// not dev-dependencies of this crate, so their real surfaces are pinned
/// from source, never invented).
fn sibling_dir(name: &str) -> PathBuf {
    crate_dir()
        .parent()
        .expect("the crate lives under the workspace crates/ dir")
        .join(name)
}

/// A file inside a sibling crate, read from disk so the pins cannot rot
/// silently (a moved file fails loudly at the read).
fn sibling_src(crate_name: &str, rel: &str) -> String {
    let path = sibling_dir(crate_name).join(rel);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

/// This file's own source (read at runtime so docs/table pins cannot rot).
fn this_source() -> String {
    let path = crate_dir().join("tests").join("wave8_scale.rs");
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

/// Source with line comments dropped (the `//`, `///` and `//!` heads), so
/// audits judge code, not prose.
fn code_only(text: &str) -> String {
    text.lines()
        .map(|line| line.split("//").next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The batch crate's PRODUCTION sources as (path, code-only text), each cut
/// at its first `#[cfg(test)]` gate so the scans judge the shipped code and
/// not the crate's own test module.
fn production_sources() -> Vec<(PathBuf, String)> {
    let mut files = Vec::new();
    rs_files_under(&crate_dir().join("src"), &mut files);
    assert!(
        !files.is_empty(),
        "scan guard: the source directory must not be empty"
    );
    files
        .into_iter()
        .map(|path| {
            let text = fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
            let code = code_only(&text);
            let production = match code.find("#[cfg(test)]") {
                Some(cut) => code[..cut].to_string(),
                None => code,
            };
            (path, production)
        })
        .collect()
}

/// Every `.rs` file under `dir`, recursively, in sorted order.
fn rs_files_under(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("readable directory {}: {e}", dir.display()))
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            rs_files_under(&path, out);
        } else if path.extension().map(|x| x == "rs").unwrap_or(false) {
            out.push(path);
        }
    }
}

/// Every file under `dir`, recursively, in sorted order (any extension;
/// used for the fixtures walk).
fn files_under(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("readable directory {}: {e}", dir.display()))
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            files_under(&path, out);
        } else {
            out.push(path);
        }
    }
}

/// The body of the `[dependencies]` or `[dev-dependencies]` section of a
/// Cargo.toml (up to the next section header).
fn toml_section<'a>(manifest: &'a str, header: &str) -> &'a str {
    let start = manifest
        .find(header)
        .unwrap_or_else(|| panic!("manifest section {header} missing"));
    let after = &manifest[start..];
    let body_end = after[header.len()..]
        .find("\n[")
        .map_or(after.len(), |rel| header.len() + rel);
    &after[..body_end]
}

/// True when `line` contains `prefix` followed by at least `min_body`
/// alphanumeric (plus underscore and dash) characters: the shape of a real
/// credential body rather than a mention in prose.
fn line_has_key_body(line: &str, prefix: &str, min_body: usize) -> bool {
    let mut from = 0;
    while let Some(rel) = line[from..].find(prefix) {
        let start = from + rel + prefix.len();
        let body = line[start..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .count();
        if body >= min_body {
            return true;
        }
        from = start;
        if from >= line.len() {
            break;
        }
    }
    false
}

/// The line-wise secret scan (task 657): the offending (line number, line)
/// pairs. A private-key hit is the begin marker and the private-key marker
/// on one line; every other hit is a credential-shaped prefix with a real
/// body. The caller decides the allow-marker policy.
fn scan_lines(
    text: &str,
    with_body: &[(&str, usize)],
    pem_begin: &str,
    pem_private: &str,
) -> Vec<(usize, String)> {
    let mut hits = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let mut hit = line.contains(pem_begin) && line.contains(pem_private);
        for (needle, min_body) in with_body {
            hit = hit || line_has_key_body(line, needle, *min_body);
        }
        if hit {
            hits.push((n + 1, line.trim().to_string()));
        }
    }
    hits
}

/// The line-wise surface scan (task 655): the (line number, line) pairs on
/// which any of `needles` appears verbatim. Used for the network and
/// environment-read surfaces over this file's fixtures.
fn scan_hits(text: &str, needles: &[String]) -> Vec<(usize, String)> {
    let mut hits = Vec::new();
    for (n, line) in text.lines().enumerate() {
        if needles.iter().any(|needle| line.contains(needle)) {
            hits.push((n + 1, line.trim().to_string()));
        }
    }
    hits
}

// ---------------------------------------------------------------------------
// The scale-1 corpus: the committed manifest, the generated 10k jobs, the
// deterministic executor and the per-item trajectory (tasks 651-653).
// ---------------------------------------------------------------------------

/// The scale-1 corpus manifest's format version. The reader accepts only
/// this version, like the trajectory format gate.
const SCALE_MANIFEST_VERSION: u32 = 1;

/// The committed scale-1 corpus manifest (`scale1_manifest.json`): the
/// counts and names that determine the 10k-job corpus, generated at test
/// time (the documented decision — a committed 10k-line file adds
/// repository weight with zero information over this manifest).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct ScaleManifest {
    format_version: u32,
    corpus: String,
    item_count: usize,
    page_size: usize,
    id_prefix: String,
    id_pad: usize,
    prompt_prefix: String,
    event_count: usize,
    checkpoint_stride: usize,
}

/// Parse the committed manifest, rejecting anything that is not a valid
/// version-1 record: non-JSON input, a missing or mistyped
/// `format_version`, or an unknown version (the trajectory precedent).
fn load_manifest() -> ScaleManifest {
    let path = wave8_fixtures_dir().join("scale1_manifest.json");
    let raw =
        fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
    let value: serde_json::Value = serde_json::from_str(&raw)
        .unwrap_or_else(|e| panic!("the scale-1 manifest must be real JSON: {e}"));
    let version = value
        .get("format_version")
        .and_then(|v| v.as_u64())
        .unwrap_or_else(|| panic!("the scale-1 manifest carries no format_version"));
    assert_eq!(
        version,
        u64::from(SCALE_MANIFEST_VERSION),
        "unknown scale-1 manifest version {version}, expected {SCALE_MANIFEST_VERSION}"
    );
    serde_json::from_value(value).expect("the scale-1 manifest matches the record shape")
}

/// The corpus job id for position `i`, exactly as the manifest determines
/// it: prefix plus the zero-padded position.
fn scale_id(manifest: &ScaleManifest, i: usize) -> String {
    let padded = format!("{:0width$}", i, width = manifest.id_pad);
    format!("{}{}", manifest.id_prefix, padded)
}

/// One corpus line of the generated 10k-job JSONL.
fn corpus_line(manifest: &ScaleManifest, i: usize) -> String {
    format!(
        "{{\"id\":\"{}\",\"prompt\":\"{}{}\"}}\n",
        scale_id(manifest, i),
        manifest.prompt_prefix,
        i
    )
}

/// The full 10k-job corpus, generated deterministically from the manifest.
fn corpus_jsonl(manifest: &ScaleManifest) -> String {
    let mut out = String::with_capacity(manifest.item_count * 48);
    for i in 0..manifest.item_count {
        out.push_str(&corpus_line(manifest, i));
    }
    out
}

/// The validated corpus batch, built through the real API from the
/// manifest's items (exactly `MAX_ITEMS` of them).
fn scale_batch(manifest: &ScaleManifest) -> Batch {
    let items = (0..manifest.item_count)
        .map(|i| BatchItem {
            id: JobId::try_new(scale_id(manifest, i)).expect("a generated id is a valid job id"),
            prompt: format!("{}{}", manifest.prompt_prefix, i),
        })
        .collect();
    Batch::from_items(items).expect("the generated corpus is a valid batch")
}

/// The numeric position of a corpus id (`scale-00042` -> 42).
fn suffix_of(id: &str) -> usize {
    id.rsplit('-')
        .next()
        .and_then(|digits| digits.parse().ok())
        .unwrap_or(0)
}

/// The deterministic usage for corpus position `i` — cheap synthetic
/// payload arithmetic, no services.
fn usage_for(i: usize) -> Usage {
    Usage {
        input_tokens: 100 + (i % 89) as u64,
        output_tokens: 10 + (i % 17) as u64,
    }
}

/// One recorded step of the 10k-event trajectory, seq-tagged in the
/// payload so replay order is checkable at the extremes.
fn scale_event(i: usize) -> TrajectoryEvent {
    match i % 3 {
        0 => TrajectoryEvent::Message {
            role: "user".into(),
            content: format!("step {i} asks for item {i}"),
        },
        1 => TrajectoryEvent::ToolCall {
            name: format!("tool-{}", i % 7),
            args_json: format!("{{\"seq\":{i},\"note\":\"scale-1\"}}"),
        },
        _ => TrajectoryEvent::ToolResult {
            name: format!("tool-{}", i % 7),
            output_json: format!("{{\"seq\":{i},\"ok\":true}}"),
        },
    }
}

/// The per-item checkpoint trajectory (one event, deterministic payload).
fn trajectory_for(
    manifest: &ScaleManifest,
    item: &BatchItem,
    index: usize,
    result: &ItemResult,
) -> Trajectory {
    Trajectory {
        format_version: TRAJECTORY_FORMAT_VERSION,
        id: item.id.as_str().to_string(),
        prompt: item.prompt.clone(),
        events: vec![TrajectoryEvent::Message {
            role: "user".into(),
            content: format!("{}{}", manifest.prompt_prefix, index),
        }],
        outcome: ItemOutcome::Done,
        usage: result.usage,
    }
}

/// The deterministic local executor over the corpus (no services): usage
/// derived from the job id's position.
struct DeterministicExecutor;

impl ItemExecutor for DeterministicExecutor {
    fn execute(
        &self,
        item: &BatchItem,
        _cancel: &CancelToken,
    ) -> Result<Option<Usage>, RunnerError> {
        Ok(Some(usage_for(suffix_of(item.id.as_str()))))
    }
}

// ---------------------------------------------------------------------------
// Task 651 — 10k-item batch, paginated with the stable index cursors.
// ---------------------------------------------------------------------------

/// Caller-side pagination over the full results Vec (the task-455 pattern,
/// re-pinned at scale). `run_batch` returns every result at once; paging is
/// a slice taken by the caller, and the cursor is the INDEX of the page's
/// first item. Slicing is a pure function of (cursor, size), so a re-slice
/// with the same cursor returns the same page: cursors are stable.
fn paginate(all: &[ItemResult], cursor: usize, size: usize) -> (Vec<ItemResult>, Option<usize>) {
    let start = cursor.min(all.len());
    let end = start.saturating_add(size).min(all.len());
    let page = all[start..end].to_vec();
    let next = if end < all.len() { Some(end) } else { None };
    (page, next)
}

#[test]
fn task_651_batch_with_10k_items_paginated() {
    let manifest = load_manifest();
    // The corpus sits exactly at the crate's cap: the scale-1 pagination
    // surface is defined AT the bound, not beyond it (the 10,001st item is
    // refused — pinned live in task 659).
    assert_eq!(
        manifest.item_count, MAX_ITEMS,
        "the scale-1 corpus must sit exactly at the crate's batch cap"
    );
    assert_eq!(
        manifest.item_count % manifest.page_size,
        0,
        "the manifest's page size must divide the corpus evenly"
    );

    // The full 10k-item batch runs through the real runner once, with the
    // progress callback proving one fire per resolved item.
    let batch = scale_batch(&manifest);
    let fires = Arc::new(AtomicUsize::new(0));
    let last = Arc::new(Mutex::new((0usize, 0usize)));
    let fires_cb = fires.clone();
    let last_cb = last.clone();
    let started = Instant::now();
    let report = run_batch(
        &batch,
        &DeterministicExecutor,
        &RunConfig {
            parallelism: 8,
            ..Default::default()
        },
        &CancelToken::new(),
        &[],
        Some(&move |resolved: usize, total: usize| {
            fires_cb.fetch_add(1, Ordering::SeqCst);
            *last_cb.lock().unwrap() = (resolved, total);
        }),
    );
    let run_elapsed = started.elapsed();
    assert!(
        run_elapsed < Duration::from_secs(5),
        "the 10k run must stay fast: took {run_elapsed:?}"
    );
    assert_eq!(
        fires.load(Ordering::SeqCst),
        manifest.item_count,
        "the progress callback fires exactly once per resolved item"
    );
    assert_eq!(
        *last.lock().unwrap(),
        (manifest.item_count, manifest.item_count)
    );
    assert!(!report.cancelled && !report.budget_exhausted && report.fatal.is_none());

    // The full result set: input order, exact ids, every item Done with its
    // deterministic usage, no duplication.
    let all = report.results.as_slice();
    assert_eq!(all.len(), manifest.item_count);
    for (i, r) in all.iter().enumerate() {
        assert_eq!(r.id.as_str(), scale_id(&manifest, i), "input order at {i}");
        assert_eq!(r.state, JobState::Done, "item {i} must be Done");
        assert_eq!(r.usage, Some(usage_for(i)), "deterministic usage at {i}");
    }
    let unique: HashSet<&str> = all.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(
        unique.len(),
        manifest.item_count,
        "no duplicated result rows across the full set"
    );

    // The pagination walk (the task-455 stable-cursor pattern) at the
    // manifest's page size: twenty pages of five hundred, boundaries exact,
    // re-slices stable, no loss, no duplication.
    let mut cursor = Some(0usize);
    let mut seen: Vec<ItemResult> = Vec::new();
    let mut cursors_used: Vec<usize> = Vec::new();
    let walk_started = Instant::now();
    while let Some(c) = cursor {
        cursors_used.push(c);
        let (page, next) = paginate(all, c, manifest.page_size);
        // Stability: an independent re-slice with the same cursor and size
        // returns the same page and the same next cursor.
        let (repage, next_again) = paginate(all, c, manifest.page_size);
        assert_eq!(
            page, repage,
            "a re-slice with the same cursor must give the same page at {c}"
        );
        assert_eq!(next, next_again);
        // Each page is exactly the corresponding slice of the full set.
        assert_eq!(page.as_slice(), &all[c..c + page.len()]);
        // Page boundaries: the first and last ids are exactly the slice's
        // boundary items.
        assert_eq!(
            page.first().map(|r| r.id.as_str()),
            Some(scale_id(&manifest, c)).as_deref(),
            "page boundary start at {c}"
        );
        let last_index = c + page.len() - 1;
        assert_eq!(
            page.last().map(|r| r.id.as_str()),
            Some(scale_id(&manifest, last_index)).as_deref(),
            "page boundary end at {last_index}"
        );
        assert_eq!(
            page.len(),
            manifest.page_size,
            "every page is exactly one page-size slice (10k divides evenly)"
        );
        seen.extend(page);
        cursor = next;
    }
    let walk_elapsed = walk_started.elapsed();
    assert!(
        walk_elapsed < Duration::from_secs(2),
        "the pagination walk must stay fast: took {walk_elapsed:?}"
    );
    let pages = manifest.item_count / manifest.page_size;
    assert_eq!(cursors_used.len(), pages, "exactly one page per boundary");
    assert_eq!(
        cursors_used,
        (0..pages)
            .map(|k| k * manifest.page_size)
            .collect::<Vec<_>>(),
        "the cursor is the index of the page's first item"
    );
    assert!(cursor.is_none(), "the walk ends after the last page");
    assert_eq!(
        seen.as_slice(),
        all,
        "concatenated pages reproduce the full result set in order: no loss, no duplication"
    );
    let seen_ids: HashSet<&str> = seen.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(
        seen_ids.len(),
        manifest.item_count,
        "the pages cover each of the ten thousand items exactly once"
    );

    // Boundary behaviour at the edges: a cursor at the very end yields an
    // empty final page and no next; a cursor past the end clamps to an
    // empty page, not a panic; a mid-page cursor is honored so a caller may
    // resume mid-corpus.
    let (empty_page, next_at_end) = paginate(all, manifest.item_count, manifest.page_size);
    assert!(empty_page.is_empty() && next_at_end.is_none());
    let (clamped_page, next_past_end) = paginate(all, 999_999, manifest.page_size);
    assert!(clamped_page.is_empty() && next_past_end.is_none());
    let (mid_page, next_mid) = paginate(all, 6_789, manifest.page_size);
    assert_eq!(mid_page.len(), manifest.page_size);
    assert_eq!(next_mid, Some(6_789 + manifest.page_size));
    assert_eq!(mid_page[0].id.as_str(), scale_id(&manifest, 6_789));

    // A second page size (one eighth of the corpus) cross-checks the same
    // properties on a different boundary lattice: eight full pages, the
    // same full set.
    let size2 = manifest.item_count / 8;
    let mut cursor2 = Some(0usize);
    let mut seen2: Vec<ItemResult> = Vec::new();
    let mut pages2 = 0;
    while let Some(c) = cursor2 {
        let (page, next) = paginate(all, c, size2);
        assert_eq!(page.len(), size2);
        seen2.extend(page);
        pages2 += 1;
        cursor2 = next;
    }
    assert_eq!(pages2, 8);
    assert_eq!(seen2.as_slice(), all, "the second lattice loses nothing");
}

// ---------------------------------------------------------------------------
// Task 652 — 10k-event trajectory on the real capped read/write/replay path.
// ---------------------------------------------------------------------------

#[test]
fn task_652_trajectory_with_10k_events_replays_whole_under_the_cap() {
    let manifest = load_manifest();
    assert_eq!(manifest.event_count, 10_000);

    // The gap pin first: the batch crate has no context compaction — the
    // code-only production scan carries no compaction identifier; the only
    // compaction the crate has is serde's compact JSON serialization. The
    // real machinery is the agent crate's compression module (fs-pinned
    // with its public surface; not a dev-dependency of this crate).
    for (path, code) in production_sources() {
        assert!(
            !code.contains("compact"),
            "a compaction surface appeared in batch production source at {}: the task-652 \
             gap test must be re-pinned",
            path.display()
        );
    }
    let compression_src = sibling_src("hermes-agent", "src/compression.rs");
    for anchor in [
        "pub struct CompressionSettings",
        "pub enum CompressionStatus",
        "pub enum CompressionError",
        "pub fn request_compression",
        "pub const COMPRESSION_ENABLED_DEFAULT",
    ] {
        assert!(
            compression_src.contains(anchor),
            "the real compression machinery moved: {anchor}"
        );
    }

    // The 10k-event document: seq-tagged mixed event shapes.
    let events: Vec<TrajectoryEvent> = (0..manifest.event_count).map(scale_event).collect();
    let doc = Trajectory {
        format_version: TRAJECTORY_FORMAT_VERSION,
        id: "scale-traj-10k".into(),
        prompt: "scale-1 trajectory: ten thousand events".into(),
        events,
        outcome: ItemOutcome::Done,
        usage: Some(usage_for(manifest.event_count - 1)),
    };

    // Byte-size assertions: the compact serialization is large but rides
    // the cap whole.
    let ser_started = Instant::now();
    let json = doc
        .to_json_capped()
        .expect("the 10k-event document must ride the two-mebibyte cap whole");
    let ser_elapsed = ser_started.elapsed();
    assert!(
        json.len() >= 400_000,
        "the 10k-event serialization is a scale document: {} bytes",
        json.len()
    );
    assert!(
        json.len() <= MAX_TRAJECTORY_BYTES,
        "the document stays under the cap: {} <= {MAX_TRAJECTORY_BYTES}",
        json.len()
    );
    assert!(
        ser_elapsed < Duration::from_secs(5),
        "serialization must stay fast: took {ser_elapsed:?}"
    );

    // The real atomic write (temp + rename), timed.
    let scratch = tempfile::tempdir().expect("scratch dir");
    let path = scratch.path().join("scale10k.traj.json");
    let write_started = Instant::now();
    doc.write_atomic(&path)
        .expect("the capped write succeeds atomically");
    let write_elapsed = write_started.elapsed();
    assert!(
        write_elapsed < Duration::from_secs(5),
        "the atomic write must stay fast: took {write_elapsed:?}"
    );
    assert_eq!(
        fs::metadata(&path)
            .expect("the trajectory file exists")
            .len() as usize,
        json.len(),
        "the on-disk bytes are exactly the serialized document"
    );

    // The real read path, timed, lossless.
    let read_started = Instant::now();
    let replayed = Trajectory::read(&path).expect("the 10k-event document reads back");
    let read_elapsed = read_started.elapsed();
    assert!(
        read_elapsed < Duration::from_secs(5),
        "the read must stay fast: took {read_elapsed:?}"
    );
    assert_eq!(replayed.events.len(), manifest.event_count);
    assert_eq!(replayed, doc, "the replay is lossless");

    // Order is checkable at the extremes (seq-tagged payloads): the first,
    // second and last two events are exactly the recorded steps.
    assert_eq!(
        replayed.events[0],
        TrajectoryEvent::Message {
            role: "user".into(),
            content: "step 0 asks for item 0".into(),
        }
    );
    assert_eq!(
        replayed.events[1],
        TrajectoryEvent::ToolCall {
            name: "tool-1".into(),
            args_json: "{\"seq\":1,\"note\":\"scale-1\"}".into(),
        }
    );
    assert_eq!(
        replayed.events[manifest.event_count - 2],
        TrajectoryEvent::ToolResult {
            name: "tool-2".into(), // 9998 % 7
            output_json: "{\"seq\":9998,\"ok\":true}".into(),
        }
    );
    assert_eq!(
        replayed.events[manifest.event_count - 1],
        TrajectoryEvent::Message {
            role: "user".into(),
            content: "step 9999 asks for item 9999".into(),
        }
    );

    // The reader path replays from the serialized bytes too, and the
    // serialization is deterministic: same document, same bytes again.
    let reparsed = Trajectory::from_json(&json).expect("the compact JSON reparses");
    assert_eq!(reparsed, doc);
    assert_eq!(reparsed.to_json(), json, "serialization is deterministic");
    assert!(
        !scratch.path().join("scale10k.traj.json.tmp").exists(),
        "the atomic writer left no temporary behind"
    );
}

// ---------------------------------------------------------------------------
// Task 653 — scale-1 fixtures replay without services.
// ---------------------------------------------------------------------------

#[test]
fn task_653_scale1_fixtures_replay_without_services() {
    // The scale-1 fixture set is exactly the two committed files, in their
    // own subdirectory (the batch-6/7 precedent); the flat fixture set
    // stays the two pre-existing batch inputs (the batch_fixtures wave's
    // `batch.jsonl` plus the wave-five `sample_batch.jsonl` — nothing new).
    let mut listed = Vec::new();
    files_under(&wave8_fixtures_dir(), &mut listed);
    let names: Vec<String> = listed
        .iter()
        .map(|p| p.file_name().expect("named").to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        names,
        vec![
            "scale1_commands.md".to_string(),
            "scale1_manifest.json".to_string(),
        ],
        "the scale-1 fixture set moved — re-pin task 653 consciously"
    );
    let mut flat_jsonl: Vec<String> = fs::read_dir(fixtures_dir())
        .expect("readable fixtures dir")
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().map(|x| x == "jsonl").unwrap_or(false))
        .map(|p| p.file_name().expect("named").to_string_lossy().into_owned())
        .collect();
    flat_jsonl.sort();
    assert_eq!(
        flat_jsonl,
        vec!["batch.jsonl".to_string(), "sample_batch.jsonl".to_string()],
        "the flat fixture set moved off the two batch inputs — re-pinned consciously"
    );

    // The manifest drives everything: version-gated parse, a serde
    // round-trip, then the counts the corpus is generated from.
    let manifest = load_manifest();
    assert_eq!(manifest.corpus, "scale-1");
    assert_eq!(manifest.item_count, 10_000);
    assert_eq!(manifest.page_size, 500);
    assert_eq!(manifest.checkpoint_stride, 500);
    let snapshot = serde_json::to_string(&manifest).expect("the manifest serializes");
    assert_eq!(
        serde_json::from_str::<ScaleManifest>(&snapshot).expect("the round-trip parses"),
        manifest,
        "the manifest round-trips through serde verbatim"
    );

    // The 10k-job corpus is generated at test time from the manifest into a
    // scratch directory and loaded through the real loader — by path AND by
    // directory.
    let scratch = tempfile::tempdir().expect("scratch dir");
    let corpus_path = scratch.path().join("scale1_jobs.jsonl");
    fs::write(&corpus_path, corpus_jsonl(&manifest)).expect("the corpus writes");
    let batch = Batch::load(&corpus_path).expect("the generated corpus parses through the loader");
    assert_eq!(batch.len(), manifest.item_count);
    assert_eq!(batch.items()[0].id.as_str(), scale_id(&manifest, 0));
    assert_eq!(
        batch.items().last().expect("non-empty").id.as_str(),
        scale_id(&manifest, manifest.item_count - 1)
    );
    let by_dir = Batch::load_dir(scratch.path()).expect("the scratch dir loads");
    assert_eq!(
        by_dir.items(),
        batch.items(),
        "load_dir over the corpus directory merges exactly this corpus"
    );

    // Record pass: the deterministic local executor over the real runner.
    let started = Instant::now();
    let record = run_batch(
        &batch,
        &DeterministicExecutor,
        &RunConfig {
            parallelism: 8,
            ..Default::default()
        },
        &CancelToken::new(),
        &[],
        None,
    );
    assert!(record.results.iter().all(|r| r.state == JobState::Done));
    for (i, r) in record.results.iter().enumerate() {
        assert_eq!(r.usage, Some(usage_for(i)), "recorded usage at {i}");
    }

    // Capture: one trajectory per item through the real capped serializer
    // (the bound gate runs on every one of the ten thousand documents).
    let captured: Vec<String> = batch
        .items()
        .iter()
        .zip(record.results.iter())
        .enumerate()
        .map(|(i, (item, result))| {
            trajectory_for(&manifest, item, i, result)
                .to_json_capped()
                .expect("every scale document is under the byte cap")
        })
        .collect();
    assert_eq!(captured.len(), manifest.item_count);
    let capture_elapsed = started.elapsed();
    assert!(
        capture_elapsed < Duration::from_secs(10),
        "the record-and-capture pass must stay fast: took {capture_elapsed:?}"
    );

    // Checkpoint the page-boundary sample (the first item of every page,
    // plus the final item) through the real atomic writer.
    let checkpoints = tempfile::tempdir().expect("scratch dir");
    let mut sample: Vec<usize> = Vec::new();
    let mut i = 0;
    while i < manifest.item_count {
        sample.push(i);
        i += manifest.checkpoint_stride;
    }
    if *sample.last().expect("non-empty") != manifest.item_count - 1 {
        sample.push(manifest.item_count - 1);
    }
    for idx in &sample {
        let doc = trajectory_for(&manifest, &batch.items()[*idx], *idx, &record.results[*idx]);
        let path = checkpoints
            .path()
            .join(format!("{}.traj.json", scale_id(&manifest, *idx)));
        doc.write_atomic(&path)
            .expect("the checkpoint write is capped and atomic");
    }
    assert_eq!(
        fs::read_dir(checkpoints.path()).expect("readable").count(),
        sample.len(),
        "one checkpoint per sampled item, no temporaries left behind"
    );

    // Replay pass A, files only: the sampled sub-batch replays from the
    // checkpoint files alone — twice, identically. Problems are recorded,
    // never panicked on inside a worker thread.
    let sample_items: Vec<BatchItem> = sample
        .iter()
        .map(|idx| batch.items()[*idx].clone())
        .collect();
    let sample_batch = Batch::from_items(sample_items).expect("the sampled sub-batch is valid");
    let replay_files = || -> (RunReport, Vec<String>) {
        let problems: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let replayer = CheckpointReplay {
            dir: checkpoints.path().to_path_buf(),
            problems: problems.clone(),
        };
        let report = run_batch(
            &sample_batch,
            &replayer,
            &RunConfig::default(),
            &CancelToken::new(),
            &[],
            None,
        );
        let recorded = problems.lock().unwrap().clone();
        (report, recorded)
    };
    let (replay_a1, problems_a1) = replay_files();
    let (replay_a2, problems_a2) = replay_files();
    assert!(
        problems_a1.is_empty(),
        "file replay problems: {problems_a1:?}"
    );
    assert!(
        problems_a2.is_empty(),
        "second file replay problems: {problems_a2:?}"
    );
    assert_eq!(
        replay_a1.results, replay_a2.results,
        "replaying the checkpoints twice is identical"
    );
    assert!(replay_a1.results.iter().all(|r| r.state == JobState::Done));
    for (k, r) in replay_a1.results.iter().enumerate() {
        assert_eq!(
            r.usage,
            Some(usage_for(sample[k])),
            "checkpoint usage at {k}"
        );
    }

    // The checkpoints are byte-identical to the captured documents.
    for idx in &sample {
        let path = checkpoints
            .path()
            .join(format!("{}.traj.json", scale_id(&manifest, *idx)));
        let doc = Trajectory::read(&path).expect("the checkpoint reads");
        assert_eq!(
            doc.to_json(),
            captured[*idx],
            "checkpoint {} is byte-identical to the captured document",
            scale_id(&manifest, *idx)
        );
    }

    // Replay pass B, full corpus: every one of the ten thousand items
    // replays through the real `from_json` reader from the captured
    // documents, and the report is exactly the record report.
    let documents: HashMap<String, String> = batch
        .items()
        .iter()
        .map(|item| item.id.as_str().to_string())
        .zip(captured.iter().cloned())
        .collect();
    let problems: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let replayer = DocumentReplay {
        documents: Arc::new(documents),
        problems: problems.clone(),
    };
    let replay_b = run_batch(
        &batch,
        &replayer,
        &RunConfig {
            parallelism: 8,
            ..Default::default()
        },
        &CancelToken::new(),
        &[],
        None,
    );
    let replay_problems = problems.lock().unwrap().clone();
    assert!(
        replay_problems.is_empty(),
        "corpus replay problems: {replay_problems:?}"
    );
    assert_eq!(
        replay_b.results, record.results,
        "the full-corpus replay reproduces the record report exactly"
    );
    let total_elapsed = started.elapsed();
    assert!(
        total_elapsed < Duration::from_secs(15),
        "the whole replay flow must stay fast: took {total_elapsed:?}"
    );

    // The fixture's own commands doc pins the offline command set: plain
    // cargo test, no service, no credential words, no fetched inputs.
    let doc =
        fs::read_to_string(wave8_fixtures_dir().join("scale1_commands.md")).expect("commands doc");
    assert!(
        doc.contains("cargo test -p hermes-batch --test wave8_scale"),
        "the documented command must be the offline cargo test"
    );
    assert!(
        doc.contains("generated at test time"),
        "the commands doc must document the generated-corpus decision"
    );
    let lower = doc.to_ascii_lowercase();
    assert!(
        !lower.contains(concat!("api_", "key")),
        "the commands doc must not carry credential material"
    );
    assert!(
        !lower.contains(concat!("pass", "word")),
        "the commands doc must not carry credential words"
    );
}

/// The file-only replay double: reads the checkpoint for the item from disk
/// (the real `Trajectory::read` path), checks the checkpoint against the
/// item, and returns the checkpointed usage.
struct CheckpointReplay {
    dir: PathBuf,
    problems: Arc<Mutex<Vec<String>>>,
}

impl ItemExecutor for CheckpointReplay {
    fn execute(
        &self,
        item: &BatchItem,
        _cancel: &CancelToken,
    ) -> Result<Option<Usage>, RunnerError> {
        let path = self.dir.join(format!("{}.traj.json", item.id));
        match Trajectory::read(&path) {
            Ok(doc) => {
                let mut issues = self.problems.lock().unwrap();
                if doc.id != item.id.as_str() {
                    issues.push(format!("{}: checkpoint id mismatch", item.id));
                }
                if doc.prompt != item.prompt {
                    issues.push(format!("{}: checkpoint prompt mismatch", item.id));
                }
                if doc.outcome != ItemOutcome::Done {
                    issues.push(format!("{}: checkpoint outcome not Done", item.id));
                }
                Ok(doc.usage)
            }
            Err(e) => {
                self.problems
                    .lock()
                    .unwrap()
                    .push(format!("{}: checkpoint unreadable: {e}", item.id));
                Ok(None)
            }
        }
    }
}

/// The full-corpus replay double: parses the captured document for the item
/// through the real `Trajectory::from_json` reader and returns its usage.
struct DocumentReplay {
    documents: Arc<HashMap<String, String>>,
    problems: Arc<Mutex<Vec<String>>>,
}

impl ItemExecutor for DocumentReplay {
    fn execute(
        &self,
        item: &BatchItem,
        _cancel: &CancelToken,
    ) -> Result<Option<Usage>, RunnerError> {
        match self.documents.get(item.id.as_str()) {
            Some(json) => match Trajectory::from_json(json) {
                Ok(doc) => {
                    if doc.id != item.id.as_str() || doc.prompt != item.prompt {
                        self.problems
                            .lock()
                            .unwrap()
                            .push(format!("{}: document mismatch", item.id));
                    }
                    Ok(doc.usage)
                }
                Err(e) => {
                    self.problems
                        .lock()
                        .unwrap()
                        .push(format!("{}: document unreadable: {e}", item.id));
                    Ok(None)
                }
            },
            None => {
                self.problems
                    .lock()
                    .unwrap()
                    .push(format!("{}: no captured document", item.id));
                Ok(None)
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Task 654 — the scale-1 decision table (machine-readable half; the prose
// table lives in the module docs above).
// ---------------------------------------------------------------------------

/// One row of the decision table: the task, the decision it settles, the
/// answer THIS tree gives, and the tests that pin the row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct DecisionRow {
    task: u16,
    decision: String,
    answer: String,
    pinned_by: Vec<String>,
}

/// The machine-readable half of the docs table (task 654). The pinning test
/// asserts every named pinning test exists in this file and re-checks the
/// rows against the real seams.
fn decision_table() -> Vec<DecisionRow> {
    vec![
        DecisionRow {
            task: 651,
            decision: "10k-item batch paginated".into(),
            answer: "the full 10k-item batch — exactly the crate's MAX_ITEMS cap — runs \
                     through the real runner once and the full result Vec pages with the \
                     stable index cursors (the task-455 caller-side pattern): twenty pages \
                     of five hundred, every page boundary exact, a re-slice reproduces its \
                     page, the concatenated pages reproduce the full set in order with no \
                     loss and no duplication, off-lattice and past-the-end cursors clamp to \
                     empty pages without panic, and the run plus the walk finish far inside \
                     the generous wall-clock ceiling"
                .into(),
            pinned_by: vec!["task_651_batch_with_10k_items_paginated".into()],
        },
        DecisionRow {
            task: 652,
            decision: "10k-event trajectory compacted".into(),
            answer: "the batch crate has no context compaction (pinned absent; the real \
                     machinery is the agent crate's compression module, fs-pinned); the real \
                     capped write/read/replay path carries a 10k-event document whole under \
                     the two-mebibyte cap with byte-size and timing assertions, the replay \
                     is byte-identical through the real reader, and the serialization is \
                     deterministic"
                .into(),
            pinned_by: vec![
                "task_652_trajectory_with_10k_events_replays_whole_under_the_cap".into(),
            ],
        },
        DecisionRow {
            task: 653,
            decision: "scale-1 fixtures replay without services".into(),
            answer: "the committed scale-1 corpus is the manifest and the commands document \
                     in their own fixtures subdirectory; the 10k-job corpus is generated at \
                     test time from the manifest, loaded through the real loader by path and \
                     by dir, recorded once with a deterministic local executor, capped per \
                     document, checkpointed at the page boundaries through the real atomic \
                     writer, and replayed twice identically — the sample from the checkpoint \
                     files alone, the full corpus through the real reader from the captured \
                     documents; the flat fixture set stays the two pre-existing batch \
                     inputs (batch.jsonl, sample_batch.jsonl)"
                .into(),
            pinned_by: vec!["task_653_scale1_fixtures_replay_without_services".into()],
        },
        DecisionRow {
            task: 654,
            decision: "snapshot the scale-1 decision table".into(),
            answer: "this table: published in the module docs, mirrored in the \
                     machine-readable half, serde-pinned, every named pinning test present \
                     in this file, and the rows re-checked against the real seams"
                .into(),
            pinned_by: vec!["task_654_scale1_decision_table_pinned".into()],
        },
        DecisionRow {
            task: 655,
            decision: "no scale test touches the live network".into(),
            answer: "this file and the scale-1 fixtures are scanned for socket, connection, \
                     vendor-URL and environment-read surfaces (needles assembled at build \
                     time so this file stays clean); the scan is proven live on a \
                     runtime-assembled positive and a clean negative; the batch manifest's \
                     dependency table carries no network client; and the workspace's only \
                     documented test-side environment reads remain the resilience proxy \
                     guard, pinned in place, not added to"
                .into(),
            pinned_by: vec!["task_655_no_scale_test_touches_the_live_network".into()],
        },
        DecisionRow {
            task: 656,
            decision: "no-marker audit for scale-1 code".into(),
            answer: "every batch production source (comment lines dropped) is still free of \
                     placeholder, dummy and deferred-work markers, and the scale wave added \
                     no production file to the census; a hit is allowed only on a line \
                     carrying the audit's allow marker; the executor census is exactly one \
                     impl, behind the cfg(test) gate; and the scale doubles live in this \
                     file only"
                .into(),
            pinned_by: vec!["task_656_no_marker_audit_for_scale1_code".into()],
        },
        DecisionRow {
            task: 657,
            decision: "secret scan for scale-1 fixtures".into(),
            answer: "every Rust file in the crate and every fixture file (the scale-1 corpus \
                     included) is scanned for the vendor token shapes and private-key \
                     blocks; a hit is allowed only on a line carrying the scan's allow \
                     marker; the scanner is proven live on runtime-assembled positives and \
                     marker-spared negatives; committed .json fixtures must parse as JSON; \
                     the generated 10k-job corpus scans clean line by line; no environment \
                     reads"
                .into(),
            pinned_by: vec!["task_657_secret_scan_for_scale1_fixtures".into()],
        },
        DecisionRow {
            task: 658,
            decision: "scale-1 limits and residual risks documented".into(),
            answer: "documented in this file's header (Limits / Residual risks) and \
                     re-checked against the real constants, the live scans and the fs pins \
                     by the pinning test"
                .into(),
            pinned_by: vec!["task_658_scale1_limits_and_residual_risks_pinned".into()],
        },
        DecisionRow {
            task: 659,
            decision: "memory caps hold under load".into(),
            answer: "the memory-cap reality is documented notes, not a runtime enforcer \
                     (pinned absent); what exists is pinned live: MAX_ITEMS refuses the \
                     10,001st item, MAX_TRAJECTORY_BYTES refuses a document one past the cap \
                     reporting its measured size, the task-512 streaming pattern's one-slot \
                     buffer holds at most one in-flight document per step with the cap gate \
                     inside the loop and the on-disk count advancing exactly one per step, \
                     and the platform crate's bounded dead-letter store (V57: one thousand \
                     entries, oldest evicted and counted) is fs-pinned and mirrored \
                     caller-side at scale with exact overflow accounting"
                .into(),
            pinned_by: vec!["task_659_memory_caps_hold_under_load_notes_pinned".into()],
        },
        DecisionRow {
            task: 660,
            decision: "changelog entry pinned newest-first".into(),
            answer: "the repo-root changelog carries the scale-1 entry as the FIRST entry \
                     under [Unreleased], ahead of the ninth-rollup entry, naming this \
                     wave's test file and fixture directory"
                .into(),
            pinned_by: vec!["task_660_changelog_entry_pinned_newest_first".into()],
        },
    ]
}

#[test]
fn task_654_scale1_decision_table_pinned() {
    let table = decision_table();
    let this = include_str!("wave8_scale.rs");

    // Shape: ten rows, ids exactly 651..=660, in order.
    assert_eq!(table.len(), 10, "scale-1 covers exactly tasks 651-660");
    let ids: Vec<u16> = table.iter().map(|row| row.task).collect();
    let expected: Vec<u16> = (651..=660).collect();
    assert_eq!(ids, expected, "the table must cover 651-660 in order");

    // Every row: non-empty cells, and every named pinning test really exists
    // in this file (the docs table and the executable pin cannot drift).
    for row in &table {
        assert!(!row.decision.is_empty(), "row {}: empty decision", row.task);
        assert!(!row.answer.is_empty(), "row {}: empty answer", row.task);
        assert!(
            !row.pinned_by.is_empty(),
            "row {}: no pinning test named",
            row.task
        );
        for test in &row.pinned_by {
            assert!(
                test.starts_with(&format!("task_{}_", row.task)),
                "row {}: pinned test {test} does not name its task",
                row.task
            );
            assert!(
                this.contains(&format!("fn {test}()")),
                "row {}: pinned test {test} is missing from this file",
                row.task
            );
        }
    }

    // The module docs carry the same table (everything before the first
    // `use`): the section header and one row per task, with the decision
    // cell matching the machine half.
    let docs = this.split("\nuse ").next().unwrap_or("");
    assert!(
        docs.contains("## The scale-1 decision table (task 654)"),
        "the module docs must carry the decision table"
    );
    for row in &table {
        assert!(
            docs.contains(&format!("| {} | {} |", row.task, row.decision)),
            "the docs table is missing or drifting on the row for task {}",
            row.task
        );
    }

    // Publish: the table round-trips through serde verbatim.
    let snapshot = serde_json::to_string(&table).expect("the table serializes");
    let restored: Vec<DecisionRow> = serde_json::from_str(&snapshot).expect("the table restores");
    assert_eq!(table, restored);

    // Reality pins, row by row:
    //
    // - the 651 row: the pagination surface the row names is the caller-side
    //   task-455 pattern, present in this file;
    assert!(
        this.contains("fn paginate(all: &["),
        "the 651 row rotted: the stable-cursor pagination moved"
    );
    //
    // - the 652 row: the trajectory gate and cap the row names are real;
    assert_eq!(
        TRAJECTORY_FORMAT_VERSION, 1,
        "the 652 row's format gate moved"
    );
    assert_eq!(
        MAX_TRAJECTORY_BYTES,
        2 * 1024 * 1024,
        "the 652 row's two-mebibyte cap moved"
    );
    //
    // - the 653/657 rows: the committed replay inputs exist;
    let mut listed = Vec::new();
    files_under(&wave8_fixtures_dir(), &mut listed);
    assert_eq!(
        listed.len(),
        2,
        "the 653/657 rows' committed replay inputs moved"
    );
    //
    // - the 655 row: the surface scanner the row names is real;
    assert!(
        this.contains("fn scan_hits("),
        "the 655 row rotted: the surface scanner moved"
    );
    //
    // - the 656 row: the source census is unchanged (the scale wave added
    //   no production file);
    let mut sources = Vec::new();
    rs_files_under(&crate_dir().join("src"), &mut sources);
    assert_eq!(sources.len(), 3, "the 656 row's source census moved");
    //
    // - the 659 row: the caps the row names are the real constants, and the
    //   platform crate's bounded store the row names is real;
    assert_eq!(MAX_ITEMS, 10_000, "the 659 row's batch cap moved");
    let platform_src = sibling_src("hermes-platforms", "src/security.rs");
    assert!(
        platform_src.contains("pub struct DeadLetter<T>")
            && platform_src.contains("const DEAD_LETTER_MAX: usize = 1000"),
        "the 659 row rotted: the bounded dead-letter store moved"
    );
    //
    // - the 660 row: the changelog pin exists (the full pin is task 660).
    assert!(
        this.contains("fn task_660_changelog_entry_pinned_newest_first"),
        "the 660 row's pinning test moved"
    );
}

// ---------------------------------------------------------------------------
// Task 655 — verify no scale test touches the live network.
// ---------------------------------------------------------------------------

#[test]
fn task_655_no_scale_test_touches_the_live_network() {
    // Scope: THIS file and the scale-1 fixtures. The needles are assembled
    // with concat! so this file never contains one verbatim and the
    // cross-file audits can never flag the scanner itself.
    let network_needles: Vec<String> = vec![
        concat!("Tcp", "Stream").to_string(),
        concat!("Tcp", "Listener").to_string(),
        concat!("Udp", "Socket").to_string(),
        concat!("::conn", "ect(").to_string(),
        concat!("http", "://").to_string(),
        concat!("https", "://").to_string(),
    ];
    let env_needle = concat!("env::", "var(").to_string();

    // Static half, this file: zero hits — sockets, connections, vendor URLs
    // and environment reads alike.
    let this = include_str!("wave8_scale.rs");
    for needle in network_needles.iter().chain(std::iter::once(&env_needle)) {
        assert!(
            !this.contains(needle),
            "a network or environment surface appears in the scale file itself: {needle}"
        );
    }

    // Static half, the scale-1 fixtures: every committed fixture line is
    // scanned; a hit fails the audit.
    let mut fixture_files = Vec::new();
    files_under(&wave8_fixtures_dir(), &mut fixture_files);
    assert!(
        !fixture_files.is_empty(),
        "scan guard: the scale-1 fixture directory must not be empty"
    );
    for file in &fixture_files {
        let text = fs::read_to_string(file).expect("readable scanned fixture");
        let net_hits = scan_hits(&text, &network_needles);
        assert!(
            net_hits.is_empty(),
            "a network surface in a scale-1 fixture at {}: {net_hits:?}",
            file.display()
        );
        let env_hits = scan_hits(&text, std::slice::from_ref(&env_needle));
        assert!(
            env_hits.is_empty(),
            "an environment read in a scale-1 fixture at {}: {env_hits:?}",
            file.display()
        );
    }

    // The scan is live: runtime-assembled socket, URL and environment-read
    // shapes ARE detected, and clean prose stays clean. The assembled
    // shapes never appear in this source, so the cross-file audits stay
    // green.
    let planted_socket = format!(
        "let s = {}::{}(\"127.0.0.1:0\");",
        concat!("Tcp", "Stream"),
        concat!("conn", "ect")
    ); // secret-scan: allow (planted synthetic, loopback only)
    assert!(
        !scan_hits(&planted_socket, &network_needles).is_empty(),
        "the scanner must detect the assembled socket shape"
    );
    let planted_url = format!("see {}vendor.example/api", concat!("http", "s", "://"));
    assert!(
        !scan_hits(&planted_url, &network_needles).is_empty(),
        "the scanner must detect the assembled vendor-URL shape"
    );
    let planted_env = format!(
        "let v = std::{}{}_HOME);",
        concat!("env", "::var("),
        "(\"SCALE"
    );
    assert!(
        !scan_hits(&planted_env, std::slice::from_ref(&env_needle)).is_empty(),
        "the scanner must detect the assembled environment read"
    );
    let clean_line = "the scale-1 fixtures carry counts, ids, prompts and a stride only";
    assert!(
        scan_hits(clean_line, &network_needles).is_empty()
            && scan_hits(clean_line, std::slice::from_ref(&env_needle)).is_empty(),
        "the negative control must stay clean"
    );

    // The crate cannot reach the network at all: the production dependency
    // table carries no network client (the real dependency table is the
    // serde stack, asserted as the parse guard).
    let manifest = fs::read_to_string(crate_dir().join("Cargo.toml")).expect("manifest");
    let deps = toml_section(&manifest, "[dependencies]");
    assert!(
        deps.contains("serde"),
        "parse guard: the scanned section must be the real [dependencies] table"
    );
    for client in [
        "reqwest",
        "hyper",
        "tokio",
        "ureq",
        "curl",
        "attohttpc",
        "surf",
    ] {
        assert!(
            !deps.contains(client),
            "a network client appeared in the batch manifest: {client}"
        );
    }

    // The workspace's only documented test-side environment reads remain
    // the resilience proxy guard (pinned in place, not added to): the
    // guard file still exists with its documented reads, and this scale
    // file adds none (the static zero-hit check above).
    let guard_src = sibling_src("hermes-platforms", "tests/hardening_resilience_ext.rs");
    assert!(
        guard_src.contains(&env_needle),
        "the documented proxy-guard exception moved — re-pin task 655 consciously"
    );
}

// ---------------------------------------------------------------------------
// Task 656 — no-marker audit for scale-1 code, with skip comments.
// ---------------------------------------------------------------------------

#[test]
fn task_656_no_marker_audit_for_scale1_code() {
    // Audit of the batch production source (the scale wave added none —
    // the census is re-pinned below): no placeholder, dummy, or
    // deferred-work markers. Comment lines are dropped first, so prose
    // about the audit is not evidence. A marker is allowed only when its
    // line carries the audit's allow marker, which is the skip-comment
    // mechanism; today the audit expects none. Test doubles are a test
    // concern and live in test files only, so only src is audited here.
    let mut files = Vec::new();
    rs_files_under(&crate_dir().join("src"), &mut files);
    assert!(
        !files.is_empty(),
        "scan guard: the source directory must not be empty"
    );
    let names: Vec<String> = files
        .iter()
        .map(|f| f.file_name().expect("named").to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        names,
        vec![
            "lib.rs".to_string(),
            "runner.rs".to_string(),
            "trajectories.rs".to_string(),
        ],
        "the batch crate's source census moved — re-pin task 656 consciously"
    );

    let markers = [
        concat!("mo", "ck"),
        concat!("stand", "-in"),
        concat!("stand", "in"),
        concat!("stu", "b"),
        concat!("du", "mmy"),
        concat!("to", "do!"),
        concat!("unimple", "mented!"),
        concat!("pla", "ceholder"),
        concat!("fi", "xme"),
    ];
    let skip = concat!("no-mo", "ck: allow");

    for file in &files {
        let text = fs::read_to_string(file).expect("readable source file");
        for (n, line) in text.lines().enumerate() {
            if line.trim_start().starts_with("//") {
                continue;
            }
            let lower = line.to_ascii_lowercase();
            for marker in markers {
                if lower.contains(marker) {
                    assert!(
                        line.contains(skip),
                        "unaudited marker ({marker}) at {}:{}: {}",
                        file.display(),
                        n + 1,
                        line.trim()
                    );
                }
            }
        }
    }

    // Policy pin: the crate's only ItemExecutor impl is the cfg(test)
    // double in runner.rs. A production impl added to src must update this
    // audit and justify itself, so the count is pinned at exactly one.
    let runner = fs::read_to_string(crate_dir().join("src").join("runner.rs"))
        .expect("readable runner source");
    let gate = runner
        .find("#[cfg(test)]")
        .expect("the test gate must exist in runner.rs");
    let mut total_impls = 0;
    for file in &files {
        let text = fs::read_to_string(file).expect("readable source file");
        let count = text.matches("ItemExecutor for").count();
        if count > 0 {
            total_impls += count;
            assert!(
                file.ends_with("runner.rs"),
                "an executor impl appeared outside runner.rs: {}",
                file.display()
            );
        }
    }
    assert_eq!(
        total_impls, 1,
        "exactly one executor impl is expected; update the audit when this surface changes"
    );
    assert!(
        runner.rfind("ItemExecutor for").unwrap_or(0) > gate,
        "the executor impl must sit behind the cfg(test) gate: no production doubles"
    );

    // The scale doubles live in this file only: their definitions appear
    // here and in no production source (the crate's own cfg(test) double
    // is excluded by the production cut).
    let this = this_source();
    let sources = production_sources();
    for double in [
        "struct DeterministicExecutor",
        "struct CheckpointReplay",
        "struct DocumentReplay",
        "struct BoundedDeadLetters",
        "struct ScaleManifest",
    ] {
        assert!(
            this.contains(double),
            "the scale double moved out of this file: {double}"
        );
        for (path, code) in &sources {
            assert!(
                !code.contains(double),
                "a scale double leaked into production source at {}: {double}",
                path.display()
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Task 657 — secret scan for scale-1 fixtures, with skip comments.
// ---------------------------------------------------------------------------

#[test]
fn task_657_secret_scan_for_scale1_fixtures() {
    // Static scan: every Rust file in the crate (src and tests, this file
    // included) and every file under the fixtures directory is checked for
    // secret-shaped needles: the vendor token families and private-key
    // blocks. A hit is allowed only on a line carrying the scan's allow
    // marker, which is how the crate's planted fake secrets are
    // documented. The needles are assembled with concat! so this file
    // contains none verbatim.
    let mut files = Vec::new();
    rs_files_under(&crate_dir().join("src"), &mut files);
    rs_files_under(&crate_dir().join("tests"), &mut files);
    let mut fixture_files = Vec::new();
    files_under(&fixtures_dir(), &mut fixture_files);

    let names: Vec<String> = files
        .iter()
        .chain(fixture_files.iter())
        .map(|f| f.to_string_lossy().to_string())
        .collect();
    assert!(
        names.iter().any(|f| f.ends_with("runner.rs")),
        "scan guard: the crate sources must be covered"
    );
    assert!(
        names.iter().any(|f| f.ends_with("wave8_scale.rs")),
        "scan guard: this file must be covered too; its needles are assembled so it is clean"
    );
    assert!(
        names.iter().any(|f| f.ends_with("scale1_manifest.json")),
        "scan guard: the scale-1 manifest must be covered"
    );
    assert!(
        names.iter().any(|f| f.ends_with("scale1_commands.md")),
        "scan guard: the scale-1 commands doc must be covered"
    );

    let sk = concat!("sk", "-");
    let aws = concat!("AK", "IA");
    let google = concat!("AI", "za");
    let npm = concat!("np", "m_");
    let with_body: [(&str, usize); 11] = [
        (sk, 16),
        (aws, 16),
        (google, 16),
        (npm, 16),
        (concat!("gh", "p_"), 16),
        (concat!("gh", "o_"), 16),
        (concat!("gh", "s_"), 16),
        (concat!("gh", "u_"), 16),
        (concat!("xo", "xa-"), 10),
        (concat!("xo", "xb-"), 10),
        (concat!("xo", "xp-"), 10),
    ];
    let pem_begin = concat!("-----", "BEGIN");
    let pem_private = concat!("PRIVATE", " KEY");
    let skip = concat!("secret-sc", "an: allow");

    for file in files.iter().chain(fixture_files.iter()) {
        let text = fs::read_to_string(file).expect("readable scanned file");
        for (n, line) in scan_lines(&text, &with_body, pem_begin, pem_private) {
            assert!(
                line.contains(skip),
                "undocumented secret-shaped hit at {}:{}: {}",
                file.display(),
                n,
                line
            );
        }
    }

    // The scanner is live on this file's own shapes: runtime-assembled
    // synthetics are detected (positive controls) while clean prose stays
    // clean (negative control), and the allow marker spares a marked line;
    // the assembled needles never appear in this source, so the cross-file
    // audit stays green.
    let planted = format!("{}{}", sk, "abcd1234abcd1234abcd"); // secret-scan: allow (planted synthetic)
    assert!(
        !scan_lines(&planted, &with_body, pem_begin, pem_private).is_empty(),
        "the scanner must detect the assembled key shape"
    );
    let planted_cloud = format!("{}{}", aws, "ABCD1234ABCD1234"); // secret-scan: allow (planted synthetic)
    assert!(
        !scan_lines(&planted_cloud, &with_body, pem_begin, pem_private).is_empty(),
        "the scanner must detect the assembled cloud-key shape"
    );
    let planted_chat = format!("{}{}", concat!("xo", "xb-"), "0123456789abcdef"); // secret-scan: allow (planted synthetic)
    assert!(
        !scan_lines(&planted_chat, &with_body, pem_begin, pem_private).is_empty(),
        "the scanner must detect the assembled chat-token shape"
    );
    let control_line = format!("set the {planted} in the harness config");
    assert!(
        !scan_lines(&control_line, &with_body, pem_begin, pem_private).is_empty(),
        "the scanner must detect the shape inside a sentence"
    );
    let clean_line = "the scale-1 fixtures carry counts, ids, prompts and a stride only";
    assert!(
        scan_lines(clean_line, &with_body, pem_begin, pem_private).is_empty(),
        "the negative control must stay clean"
    );
    let marked_line = format!("{planted} {skip}");
    let marked_hits = scan_lines(&marked_line, &with_body, pem_begin, pem_private);
    assert_eq!(
        marked_hits.len(),
        1,
        "the marked line is still detected by the scanner"
    );
    assert!(
        marked_hits[0].1.contains(skip),
        "a line carrying the allow marker is spared by the per-hit rule"
    );

    // The .json-scoped parse rule: committed .json fixtures must be real
    // JSON (the audit scans parse .json files only; the generated .jsonl
    // corpus is the batch input format, exercised by the real loader in
    // task 653).
    for path in &fixture_files {
        if path.extension().and_then(|e| e.to_str()) == Some("json") {
            let text = fs::read_to_string(path).expect("readable fixture");
            serde_json::from_str::<serde_json::Value>(&text).unwrap_or_else(|e| {
                panic!(
                    "{} must be real JSON for the audit scans: {e}",
                    path.display()
                )
            });
        }
    }

    // This file's own source must scan clean: no live-shaped literal
    // exists in it (the positives above are assembled at run time).
    let this = include_str!("wave8_scale.rs");
    assert!(
        scan_lines(this, &with_body, pem_begin, pem_private).is_empty(),
        "this test file must not embed live credentials (task 657)"
    );

    // Functional complement: the GENERATED 10k-job corpus — every line —
    // is secret-clean by the same needles, so replaying it leaks nothing.
    let manifest = load_manifest();
    let corpus = corpus_jsonl(&manifest);
    assert_eq!(
        corpus.lines().count(),
        manifest.item_count,
        "the generated corpus is exactly the manifest's ten thousand lines"
    );
    assert!(
        scan_lines(&corpus, &with_body, pem_begin, pem_private).is_empty(),
        "the generated scale-1 corpus must be secret-clean line by line"
    );
    for line in corpus.lines().take(3) {
        let row: serde_json::Value =
            serde_json::from_str(line).expect("every corpus line is valid batch JSONL");
        assert!(row.get("id").is_some() && row.get("prompt").is_some());
    }
}

// ---------------------------------------------------------------------------
// Task 658 — scale-1 limits and residual risks: the prose lives in the
// module docs above; this test pins it against the constants, the live
// scans and the fs pins.
// ---------------------------------------------------------------------------

#[test]
fn task_658_scale1_limits_and_residual_risks_pinned() {
    let source = this_source();
    let docs = source.split("\nuse ").next().unwrap_or("");

    // The sections exist.
    assert!(
        docs.contains("## Limits (task 658)"),
        "docs must carry the limits section"
    );
    assert!(
        docs.contains("## Residual risks (task 658)"),
        "docs must carry the residual-risks section"
    );
    assert!(
        docs.contains("## Memory caps (task 659)"),
        "docs must carry the memory-caps notes the task-659 brief asks for"
    );

    // Documented limits are the pinned ones (each anchor names a decision
    // an active test above really pins). The docs are stripped of their
    // comment markers and whitespace-normalized first, so an anchor is not
    // broken by the prose's line wrapping.
    let docs_flat = docs
        .replace("//!", " ")
        .replace("//", " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    for anchor in [
        "The memory caps are documented notes, not a runtime enforcer",
        "Pagination is caller-side slicing with stable index cursors",
        "The scale replay is file-backed only for the page-boundary sample",
        "No context compaction exists in the batch crate",
        "The scale numbers are floor-proofs at one size",
        "The dead-letter bound is mirrored caller-side",
        "The 10k-job corpus is generated at test time from the committed",
    ] {
        assert!(docs_flat.contains(anchor), "limits text missing: {anchor}");
    }
    // Documented residual risks are the pinned ones (case-insensitive: the
    // docs prose capitalizes list items).
    for anchor in [
        "The timing ceilings are generous wall-clock assertions",
        "a generation bug would make the corpus self-consistent but wrong",
        "The one-slot streaming buffer is a pattern, not a memory measurement",
        "The line-oriented scans can be evaded",
        "The fs-channel pins read sibling sources by path",
        "The changelog pin is textual",
    ] {
        assert!(
            docs_flat.to_lowercase().contains(&anchor.to_lowercase()),
            "residual-risk text missing: {anchor}"
        );
    }

    // Documented constants match what the tests use.
    assert_eq!(
        MAX_ITEMS, 10_000,
        "the documented batch cap is the crate's cap"
    );
    assert_eq!(
        TRAJECTORY_FORMAT_VERSION, 1,
        "the checkpoint format the replay trusts"
    );
    assert_eq!(
        MAX_TRAJECTORY_BYTES,
        2 * 1024 * 1024,
        "the documented per-document cap"
    );
    assert_eq!(
        SCALE_MANIFEST_VERSION, 1,
        "the documented scale-1 manifest version"
    );
    let manifest = load_manifest();
    assert_eq!(
        manifest.item_count % manifest.page_size,
        0,
        "the documented page lattice divides the corpus evenly"
    );
    let defaults = RunConfig::default();
    assert_eq!(defaults.parallelism, 1);
    assert_eq!(defaults.item_timeout, None);
    assert_eq!(defaults.budget, None);

    // The documented absence of compaction and of a runtime memory
    // enforcer, re-checked live against the code-only production sources.
    for needle in ["compact", "allocator", "getrusage"] {
        for (path, code) in production_sources() {
            assert!(
                !code.contains(needle),
                "documented absence rotted: {needle:?} appeared in {}",
                path.display()
            );
        }
    }

    // The documented fixture state: two scale-1 files in their own
    // subdirectory, and the flat set stays the two pre-existing batch
    // inputs (the batch_fixtures wave's batch.jsonl plus the wave-five
    // sample_batch.jsonl).
    let mut listed = Vec::new();
    files_under(&wave8_fixtures_dir(), &mut listed);
    assert_eq!(
        listed.len(),
        2,
        "the docs say the scale-1 fixture set is two files; it moved — re-pin task 658"
    );
    let flat_jsonl = fs::read_dir(fixtures_dir())
        .expect("readable fixtures dir")
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().map(|x| x == "jsonl").unwrap_or(false))
        .count();
    assert_eq!(
        flat_jsonl, 2,
        "the docs say the flat fixture set is the two batch inputs; it moved — re-pin task 658"
    );
}

// ---------------------------------------------------------------------------
// Task 659 — memory caps hold under load: the notes, made real.
// ---------------------------------------------------------------------------

/// The caller-side mirror of the platform crate's bounded dead-letter store
/// (V57, fs-pinned in the test below): at the capacity bound the oldest
/// entry is evicted and counted, so the overflow stays observable. The
/// capacity is the fs-pinned production constant, not a new number.
struct BoundedDeadLetters {
    items: VecDeque<(String, String)>,
    dropped: u64,
    capacity: usize,
}

impl BoundedDeadLetters {
    /// Queue a failed item with its reason; at the bound the oldest entry
    /// is evicted and counted as dropped.
    fn push(&mut self, id: String, reason: String) {
        if self.items.len() >= self.capacity {
            self.items.pop_front();
            self.dropped += 1;
        }
        self.items.push_back((id, reason));
    }

    fn len(&self) -> usize {
        self.items.len()
    }

    fn dropped_count(&self) -> u64 {
        self.dropped
    }

    fn oldest(&self) -> Option<&(String, String)> {
        self.items.front()
    }

    fn newest(&self) -> Option<&(String, String)> {
        self.items.back()
    }

    fn drain_oldest_first(&mut self) -> Vec<(String, String)> {
        self.items.drain(..).collect()
    }
}

#[test]
fn task_659_memory_caps_hold_under_load_notes_pinned() {
    // ---- 1. The enforcer is absent: the memory-cap reality is documented
    //         notes (the task-659 brief), pinned by a code-only scan — no
    //         allocator statistics, no RSS cap, no memory probe anywhere in
    //         the batch crate's production source.
    for needle in [
        concat!("alloc", "ator"),
        concat!("getr", "usage"),
        concat!("mem", "ory_cap"),
        concat!("jem", "alloc"),
        concat!("cap_", "rss"),
    ] {
        for (path, code) in production_sources() {
            assert!(
                !code.contains(needle),
                "a runtime memory enforcer appeared in batch production source at {}: the \
                 task-659 note must be re-pinned",
                path.display()
            );
        }
    }

    // ---- 2. MAX_ITEMS holds at its boundary: the 10,000th item builds
    //         (task 651 runs it), the 10,001st is refused with the exact
    //         got count.
    let manifest = load_manifest();
    let full: Vec<BatchItem> = (0..MAX_ITEMS)
        .map(|i| BatchItem {
            id: JobId::try_new(scale_id(&manifest, i)).expect("valid job id"),
            prompt: "cap probe".into(),
        })
        .collect();
    assert_eq!(
        Batch::from_items(full).expect("at the cap").len(),
        MAX_ITEMS
    );
    let over: Vec<BatchItem> = (0..=MAX_ITEMS)
        .map(|i| BatchItem {
            id: JobId::try_new(format!("over-{i}")).expect("valid job id"),
            prompt: "cap probe".into(),
        })
        .collect();
    match Batch::from_items(over) {
        Err(BatchError::TooManyItems { max, got }) => {
            assert_eq!(max, MAX_ITEMS);
            assert_eq!(got, MAX_ITEMS + 1);
        }
        other => panic!("expected TooManyItems for the 10,001st item, got {other:?}"),
    }

    // ---- 3. MAX_TRAJECTORY_BYTES holds at its boundary: a document one
    //         past the cap is refused by the real capped serializer,
    //         reporting its MEASURED size; a document under the cap passes
    //         the same gate.
    let filler_body = "x".repeat(64);
    let small = Trajectory {
        format_version: TRAJECTORY_FORMAT_VERSION,
        id: "cap-small".into(),
        prompt: "under the cap".into(),
        events: (0..1_000)
            .map(|i| TrajectoryEvent::ToolCall {
                name: "filler".into(),
                args_json: format!("{{\"seq\":{i},\"pad\":\"{filler_body}\"}}"),
            })
            .collect(),
        outcome: ItemOutcome::Done,
        usage: None,
    };
    assert!(
        small.to_json_capped().is_ok(),
        "the under-cap document passes the gate"
    );
    let big = Trajectory {
        format_version: TRAJECTORY_FORMAT_VERSION,
        id: "cap-over".into(),
        prompt: "one past the cap".into(),
        events: (0..34_000)
            .map(|i| TrajectoryEvent::ToolCall {
                name: "filler".into(),
                args_json: format!("{{\"seq\":{i},\"pad\":\"{filler_body}\"}}"),
            })
            .collect(),
        outcome: ItemOutcome::Done,
        usage: None,
    };
    let measured = big.to_json().len();
    assert!(
        measured > MAX_TRAJECTORY_BYTES,
        "the probe document must exceed the cap: {measured}"
    );
    match big.to_json_capped() {
        Err(TrajectoryError::TooLarge { size, max }) => {
            assert_eq!(size, measured, "the refusal reports the measured size");
            assert_eq!(max, MAX_TRAJECTORY_BYTES);
        }
        other => panic!("expected TooLarge for the over-cap document, got {other:?}"),
    }

    // ---- 4. The task-512 streaming pattern (V50), re-proven at scale:
    //         the fs pin first — the established bounded-buffer tests are
    //         still in the wave-five file — then the live proof: a one-slot
    //         buffer holds at most one in-flight document per step, the cap
    //         gate runs inside the loop, the sink records (id, size) only,
    //         and the buffer is drained on every one of the ten thousand
    //         steps.
    let wave5 = fs::read_to_string(crate_dir().join("tests").join("wave5_trajectory.rs"))
        .expect("readable wave-five trajectory tests");
    for anchor in [
        "fn task_512_streaming_run_writes_files_one_at_a_time",
        "fn task_512_direct_stream_keeps_the_on_disk_count_at_one_per_step",
    ] {
        assert!(
            wave5.contains(anchor),
            "the established bounded-buffer precedent moved: {anchor}"
        );
    }
    let pad = "d".repeat(1024);
    let mut slot: Option<Trajectory> = None;
    let mut sink: Vec<(String, usize)> = Vec::with_capacity(manifest.item_count);
    for i in 0..manifest.item_count {
        assert!(
            slot.is_none(),
            "the one-slot buffer must be drained before the next capture (step {i})"
        );
        slot = Some(Trajectory {
            format_version: TRAJECTORY_FORMAT_VERSION,
            id: scale_id(&manifest, i),
            prompt: format!("{}{}", manifest.prompt_prefix, i),
            events: vec![TrajectoryEvent::Message {
                role: "user".into(),
                content: format!("streamed step {i} {pad}"),
            }],
            outcome: ItemOutcome::Done,
            usage: Some(usage_for(i)),
        });
        let doc = slot.take().expect("exactly one document in flight");
        let json = doc
            .to_json_capped()
            .expect("the cap gate runs inside the streaming loop");
        sink.push((doc.id.clone(), json.len()));
        // `doc` drops at the end of this step; the slot is already empty,
        // asserted at the top of the next step.
    }
    assert_eq!(sink.len(), manifest.item_count);
    assert_eq!(sink[0].0, scale_id(&manifest, 0));
    assert_eq!(
        sink[sink.len() - 1].0,
        scale_id(&manifest, manifest.item_count - 1)
    );
    assert!(sink.iter().all(|(_, size)| *size <= MAX_TRAJECTORY_BYTES));
    // The streamed payload is kilobyte-scale: ten megabytes streamed through
    // one slot, while the sink retains metadata only — its footprint is the
    // per-entry record size, orders of magnitude below the stream.
    let streamed_bytes: usize = sink.iter().map(|(_, size)| size).sum();
    assert!(
        streamed_bytes > 9_000_000,
        "ten thousand kilobyte-scale documents streamed: {streamed_bytes} bytes"
    );
    let sink_footprint = sink.capacity() * std::mem::size_of::<(String, usize)>();
    assert!(
        sink_footprint < streamed_bytes / 8,
        "the sink retains metadata only: {sink_footprint} bytes of bookkeeping for \
         {streamed_bytes} streamed bytes"
    );

    // The disk half of the pattern, at the scale wave's sample size: the
    // boundary checkpoints stream one at a time and the on-disk count
    // advances exactly one per step, with no temporaries left behind.
    let checkpoints = tempfile::tempdir().expect("scratch dir");
    let mut on_disk = 0;
    for idx in (0..manifest.item_count).step_by(manifest.checkpoint_stride) {
        let doc = Trajectory {
            format_version: TRAJECTORY_FORMAT_VERSION,
            id: scale_id(&manifest, idx),
            prompt: format!("{}{}", manifest.prompt_prefix, idx),
            events: vec![TrajectoryEvent::Message {
                role: "user".into(),
                content: format!("checkpointed step {idx}"),
            }],
            outcome: ItemOutcome::Done,
            usage: Some(usage_for(idx)),
        };
        let path = checkpoints
            .path()
            .join(format!("{}.traj.json", scale_id(&manifest, idx)));
        doc.write_atomic(&path).expect("the streamed write");
        on_disk += 1;
        assert_eq!(
            fs::read_dir(checkpoints.path()).expect("readable").count(),
            on_disk,
            "the on-disk count advances exactly one per streamed write"
        );
        let leftover = format!("{}.tmp", path.to_string_lossy());
        assert!(
            !Path::new(&leftover).exists(),
            "no temporary survives a streamed write"
        );
    }
    assert_eq!(
        on_disk,
        manifest.item_count / manifest.checkpoint_stride,
        "twenty streamed checkpoints for the twenty page boundaries"
    );

    // ---- 5. The V57 bounded dead-letter store: the fs pin — the real
    //         production contract in the platform crate's security module —
    //         then the caller-side mirror driven at scale: ten thousand
    //         quarantined failures leave exactly one thousand entries and
    //         nine thousand counted drops, the survivors are the newest
    //         thousand in order, and the drain yields them oldest first.
    let security_src = sibling_src("hermes-platforms", "src/security.rs");
    for anchor in [
        "pub struct DeadLetter<T>",
        "const DEAD_LETTER_MAX: usize = 1000",
        "pub fn push",
        "pub fn dropped_count",
        "oldest entry is evicted and counted as dropped",
    ] {
        assert!(
            security_src.contains(anchor),
            "the real bounded dead-letter store moved: {anchor}"
        );
    }
    let wave3 = fs::read_to_string(crate_dir().join("tests").join("wave3_batch.rs"))
        .expect("readable wave-three batch tests");
    assert!(
        wave3.contains("fn task_404_dead_letter_quarantine_flow"),
        "the caller-side dead-letter precedent moved — re-pin task 659 consciously"
    );
    let capacity = 1_000; // the fs-pinned DEAD_LETTER_MAX
    let mut dead = BoundedDeadLetters {
        items: VecDeque::new(),
        dropped: 0,
        capacity,
    };
    for i in 0..manifest.item_count {
        dead.push(
            scale_id(&manifest, i),
            "quarantined after the give-up bound".into(),
        );
    }
    assert_eq!(
        dead.len(),
        capacity,
        "the mirror holds exactly the bound, not one more"
    );
    assert_eq!(
        dead.dropped_count(),
        (manifest.item_count - capacity) as u64,
        "every evicted entry is counted: 10k in, 1k kept, 9k dropped"
    );
    assert_eq!(
        dead.oldest().expect("non-empty").0,
        scale_id(&manifest, manifest.item_count - capacity),
        "the oldest survivor is the first entry the bound could keep"
    );
    assert_eq!(
        dead.newest().expect("non-empty").0,
        scale_id(&manifest, manifest.item_count - 1),
        "the newest survivor is the last quarantined item"
    );
    let drained = dead.drain_oldest_first();
    assert_eq!(drained.len(), capacity);
    assert_eq!(dead.len(), 0);
    assert_eq!(
        dead.dropped_count(),
        (manifest.item_count - capacity) as u64,
        "the drop count survives the drain"
    );
    assert_eq!(
        drained[0].0,
        scale_id(&manifest, manifest.item_count - capacity),
        "the drain yields the survivors oldest first"
    );
}

// ---------------------------------------------------------------------------
// Task 660 — the changelog entry for the scale-1 edges, pinned in place.
// ---------------------------------------------------------------------------

#[test]
fn task_660_changelog_entry_pinned_newest_first() {
    // The repo-root changelog carries the scale-1 entry under [Unreleased],
    // newest-first: later entries (the docs and reliability waves) may
    // legitimately sit above it, but the ninth-rollup entry stays below,
    // and the entry names this wave's files.
    let manifest_dir = crate_dir();
    let repo_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .expect("the repo root");
    let path = repo_root.join("CHANGELOG.md");
    let changelog = fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("readable changelog {}: {e}", path.display()));
    let start = changelog
        .find("## [Unreleased]")
        .expect("the changelog must carry an unreleased section");
    let rest = &changelog[start..];
    let end = rest[1..]
        .find("\n## ")
        .map(|rel| rel + 1)
        .unwrap_or(rest.len());
    let unreleased = &rest[..end];

    let heading = "### Added — 2026-12-06 Vibe scale hardening 1 (V65, tasks 651–660)";
    assert!(
        unreleased.contains(heading),
        "the scale-1 changelog entry is missing from [Unreleased]"
    );
    let ninth = "Vibe wave-six hardening (V60–V63) and the ninth rollup (641–650)";
    let here = unreleased.find(heading).expect("checked above");
    let there = unreleased
        .find(ninth)
        .expect("the ninth-rollup entry must stay recorded below");
    assert!(
        here < there,
        "the scale-1 entry must sit above the ninth-rollup entry (newest-first)"
    );
    for fragment in [
        "crates/hermes-batch/tests/wave8_scale.rs",
        "tests/fixtures/wave8_scale/",
        "651",
        "660",
    ] {
        assert!(
            unreleased.contains(fragment),
            "the scale-1 entry must name {fragment}"
        );
    }
    let older = "Vibe wave-six hardening (V60–V63) and the ninth rollup (641–650)";
    let here = unreleased.find(heading).expect("checked above");
    let there = unreleased
        .find(older)
        .expect("the prior newest entry must still be present");
    assert!(
        here < there,
        "the scale-1 entry must sit above the ninth-rollup entry (newest-first)"
    );
}
