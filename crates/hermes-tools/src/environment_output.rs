//! Process-handle plumbing for `terminal_backends.environment`.
//!
//! PARITY: `terminal_backends.environment_output` @ a6d60ed (682 LOC).
//! Ported surface: the bounded 40/60 head-tail collector (including disk
//! spill, control-line extraction, raw pre-mask signal watch, and chunked
//! exact-value masking), wait-result assembly, the SDK `_ThreadedProcessHandle`
//! adapter, stdin piping, and the bounded stdout drain used by
//! `BaseEnvironment._wait_for_process`.
//!
//! SEAMS / DIVERGENCES (all observable contracts are kept):
//! - `ExactValueStreamScrubber` is a [`SecretScrubber`] supplied by the caller
//!   with the profile's registered `(value, placeholder)` pairs; the upstream
//!   registry imports are profile state owned elsewhere, not by this module.
//!   The provided [`ExactValueScrubber`] is a real implementation: it holds back
//!   a partial value across chunks and masks whole matches before any cut.
//! - [`CollectorEnv`] carries the capture limit, hosted flag, spill directory,
//!   and process tag upstream reads from config/`get_hermes_home()`/PID. The
//!   caller resolves those; this module never reads ambient config.
//! - Upstream counts Python characters; Rust uses `char` counts end to end so
//!   budgets and truncation notices stay character-exact on UTF-8 output.
//! - The threaded adapter uses an in-memory byte pipe rather than `os.pipe()`:
//!   readers still see the worker's bytes then EOF, and `kill()` still invokes
//!   the backend cancel function. Drain readiness uses `poll()` on POSIX;
//!   `drain_fd_windows` takes an injected availability probe (the Win32 call
//!   belongs to the caller). `start_drain_thread` returns a `JoinHandle`
//!   instead of a daemon thread.
//! - `_popen_bash` lives in `terminal.rs`, which owns real argv spawning; the
//!   Unix helper here only wires stdout/stderr into one pipe for callers that
//!   drive the collector directly.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use regex::Regex;
use serde_json::{Map, Value};

/// Sentinel capacity for full-fidelity capture: large enough that the
/// collector never evicts, so bounded and unbounded modes share one path.
pub const UNBOUNDED_CAPTURE_CHARS: usize = i64::MAX as usize;

/// Spill files older than this are pruned opportunistically.
pub const SPILL_MAX_AGE_S: u64 = 7 * 86400;

/// Hard ceiling on spill file size; protects disk from runaway output.
pub const SPILL_CAP_CHARS: usize = 5_000_000;

/// Longest control line held back (a path); past it the prefix is plain output.
pub const CONTROL_SCAN_CHARS: usize = 4096;

/// Longest open raw line kept for the watch.
pub const WATCH_LINE_CHARS: usize = 4096;

/// Messages looked for line by line in the raw stream before masking.
/// `pattern` is searched in whole lines (`^` anchors at a real line start);
/// every match holds one of `cues` in lower, upper or capitalized case.
#[derive(Clone)]
pub struct RawTextWatch {
    pub pattern: Regex,
    pub cues: Vec<String>,
}

impl RawTextWatch {
    pub fn new(pattern: &str, cues: &[&str]) -> Self {
        Self {
            pattern: Regex::new(pattern).expect("valid raw-text watch pattern"),
            cues: cues.iter().map(|cue| (*cue).to_string()).collect(),
        }
    }

    fn case_variants(&self) -> Vec<String> {
        let mut variants = Vec::new();
        for cue in &self.cues {
            variants.push(cue.to_lowercase());
            variants.push(cue.to_uppercase());
            variants.push(capitalize(cue));
        }
        variants
    }
}

/// A stream of registered secrets: whole values are masked, even across chunk
/// boundaries, before the bounded collector can cut the text.
pub trait SecretScrubber: Send {
    /// The scrubbed prefix that no later chunk can still complete a value in.
    fn feed(&mut self, text: &str) -> String;
    /// Raw partial value held back by the last `feed`.
    fn held_back(&self) -> String;
    /// Release everything still held at end of stream.
    fn flush(&mut self) -> String;
}

/// Real exact-value stream scrubber over `(value, placeholder)` pairs.
/// Pairs are longest-first so a value never shadows a longer one containing it.
pub struct ExactValueScrubber {
    values: Vec<(String, String)>,
    carry: String,
}

impl ExactValueScrubber {
    pub fn new(mut values: Vec<(String, String)>) -> Self {
        values.sort_by(|a, b| b.0.chars().count().cmp(&a.0.chars().count()));
        Self {
            values,
            carry: String::new(),
        }
    }

    fn mask(&self, text: &str) -> String {
        let mut out = text.to_string();
        for (value, placeholder) in &self.values {
            if !value.is_empty() && out.contains(value) {
                out = out.replace(value, placeholder);
            }
        }
        out
    }

    /// Where raw `text` can be cut so no later chunk can complete a value:
    /// before its longest end that is a proper prefix of a registered value,
    /// then back past any whole value straddling that cut.
    fn release_point(&self, text: &str) -> usize {
        let chars: Vec<char> = text.chars().collect();
        let mut held = 0usize;
        for (value, _) in &self.values {
            let value_chars: Vec<char> = value.chars().collect();
            if value_chars.is_empty() {
                continue;
            }
            let max = value_chars.len().saturating_sub(1).min(chars.len());
            for size in (held + 1..=max).rev() {
                if chars[chars.len() - size..] == value_chars[..size] {
                    held = size;
                    break;
                }
            }
        }
        let mut cut = chars.len().saturating_sub(held);
        for (value, _) in &self.values {
            let value_chars: Vec<char> = value.chars().collect();
            if value_chars.is_empty() {
                continue;
            }
            let stop = cut.saturating_add(value_chars.len().saturating_sub(1));
            let mut at = find_sub(&chars, &value_chars, 0);
            while let Some(start) = at {
                let end = start.saturating_add(value_chars.len());
                if start < cut && cut < end {
                    cut = start;
                    break;
                }
                if end >= stop {
                    break;
                }
                at = find_sub(&chars, &value_chars, end);
            }
        }
        cut
    }
}

impl SecretScrubber for ExactValueScrubber {
    fn feed(&mut self, text: &str) -> String {
        let mut raw = std::mem::take(&mut self.carry);
        raw.push_str(text);
        let byte_cut = byte_at(&raw, self.release_point(&raw));
        self.carry = raw[byte_cut..].to_string();
        self.mask(&raw[..byte_cut])
    }

    fn held_back(&self) -> String {
        self.carry.clone()
    }

    fn flush(&mut self) -> String {
        let raw = std::mem::take(&mut self.carry);
        self.mask(&raw)
    }
}

/// Per-call scope for [`new_output_collector`]. Upstream reads these from
/// config, `hosted_scope()`, `get_hermes_home()` and the process identity;
/// passing them explicitly keeps profile scope out of ambient globals.
pub struct CollectorEnv {
    pub capture_limit: usize,
    pub hosted: bool,
    pub spill_dir: PathBuf,
    pub registered_values: Vec<(String, String)>,
    /// Low bits of the upstream `id(proc)`, used to name a spill file.
    pub process_tag: u64,
}

struct CollectorInner {
    max_chars: usize,
    head_limit: usize,
    tail_limit: usize,
    head: Vec<char>,
    tail: VecDeque<char>,
    total_chars: usize,
    scrubber: Option<Box<dyn SecretScrubber>>,
    control_marker: Vec<char>,
    pending: Option<Vec<char>>,
    control_value: Option<String>,
    control_lines: BTreeMap<String, Option<String>>,
    openers: Vec<Vec<char>>,
    trail: Vec<char>,
    watch: Option<RawTextWatch>,
    watch_cues: Vec<String>,
    watch_line: Option<Vec<char>>,
    watch_hits: HashMap<String, (usize, usize)>,
    seen: BTreeSet<String>,
    raw_chars: usize,
    fed_chars: usize,
    spill_path: Option<PathBuf>,
    spill_handle: Option<File>,
    spill_chars: usize,
    spill_capped: bool,
}

/// Retain a bounded 40/60 head-tail window of streamed text. With `spill_path`
/// set, the full stream is also teed to that file once eviction begins, so a
/// truncated result is recoverable without re-running the command.
pub struct OutputCollector {
    inner: Mutex<CollectorInner>,
}

impl OutputCollector {
    pub fn new(
        max_chars: usize,
        spill_path: Option<PathBuf>,
        control_marker: &str,
        scrubber: Option<Box<dyn SecretScrubber>>,
        trailing_markers: &[&str],
        watch: Option<RawTextWatch>,
    ) -> Self {
        let max_chars = max_chars.max(1);
        let head_limit = (max_chars as f64 * 0.4) as usize;
        let masked = scrubber.is_some();
        let openers = if masked {
            trailing_markers
                .iter()
                .filter(|marker| !marker.is_empty())
                .map(|marker| {
                    let mut opener = vec!['\n'];
                    opener.extend(marker.chars());
                    opener
                })
                .collect()
        } else {
            Vec::new()
        };
        let watch_cues = match (&scrubber, &watch) {
            (Some(_), Some(watch)) => watch.case_variants(),
            _ => Vec::new(),
        };
        let watch = match (&scrubber, watch) {
            (Some(_), Some(watch)) => Some(watch),
            _ => None,
        };
        Self {
            inner: Mutex::new(CollectorInner {
                max_chars,
                head_limit,
                tail_limit: max_chars - head_limit,
                head: Vec::new(),
                tail: VecDeque::new(),
                total_chars: 0,
                scrubber,
                control_marker: control_marker.chars().collect(),
                pending: if control_marker.is_empty() {
                    None
                } else {
                    Some(Vec::new())
                },
                control_value: None,
                control_lines: BTreeMap::new(),
                openers,
                trail: Vec::new(),
                watch,
                watch_cues,
                watch_line: Some(Vec::new()),
                watch_hits: HashMap::new(),
                seen: BTreeSet::new(),
                raw_chars: 0,
                fed_chars: 0,
                spill_path,
                spill_handle: None,
                spill_chars: 0,
                spill_capped: false,
            }),
        }
    }

    /// Unbounded collector: no scrubbing, masking, control lines or watch.
    pub fn unbounded(control_marker: &str) -> Self {
        Self::new(
            UNBOUNDED_CAPTURE_CHARS,
            None,
            control_marker,
            None,
            &[],
            None,
        )
    }

    pub fn append(&self, text: &str) {
        if text.is_empty() {
            return;
        }
        let mut inner = self.inner.lock();
        if inner.pending.is_some() {
            inner.pending.as_mut().unwrap().extend(text.chars());
            inner.release_pending(false);
            return;
        }
        inner.append_locked(&text.chars().collect::<Vec<_>>());
    }

    /// Render within `max_chars`, preserving a required status suffix.
    /// `final = false` leaves a partial secret prefix held back, so a value
    /// completing in a later chunk is still masked whole.
    pub fn render(&self, suffix: &str, final_: bool) -> String {
        let mut inner = self.inner.lock();
        inner.release_pending(true);
        if inner.scrubber.is_some() && final_ {
            if inner.watch.is_some() && inner.watch_line.is_some() {
                inner.watch_raw(&[], true);
            }
            inner.release_trail();
            let flushed = inner.scrubber.as_mut().unwrap().flush();
            inner.store_locked(&flushed.chars().collect::<Vec<_>>());
        }
        let suffix_len = suffix.chars().count();
        if suffix_len >= inner.max_chars {
            if final_ {
                inner.settle_seen(0, inner.total_chars + 1);
            }
            return suffix.chars().skip(suffix_len - inner.max_chars).collect();
        }
        let head: String = inner.head.iter().collect();
        let tail: String = inner.tail.iter().collect();
        let available = inner.max_chars - suffix_len;
        if inner.total_chars <= available {
            if final_ {
                inner.settle_seen(inner.total_chars, 0);
            }
            return format!("{head}{tail}{suffix}");
        }
        let mut notice = String::new();
        for _ in 0..4 {
            let notice_len = notice.chars().count();
            let budget = available.saturating_sub(notice_len);
            let omitted = inner.total_chars.saturating_sub(budget);
            let updated = truncation_notice(omitted, inner.total_chars);
            if updated == notice {
                break;
            }
            notice = updated;
        }
        let content_budget = available.saturating_sub(notice.chars().count());
        let (head_chars, tail_chars) = head_tail_split(content_budget);
        let tail_len = tail.chars().count();
        let rendered_tail: String = if tail_chars == 0 {
            String::new()
        } else {
            tail.chars().skip(tail_len.saturating_sub(tail_chars)).collect()
        };
        if final_ {
            inner.settle_seen(
                head_chars,
                inner.total_chars.saturating_sub(tail_chars.min(tail_len)),
            );
        }
        let clipped_notice: String = notice
            .chars()
            .take(available.min(notice.chars().count()))
            .collect();
        let head_piece: String = head.chars().take(head_chars).collect();
        format!("{head_piece}{clipped_notice}{rendered_tail}{suffix}")
    }

    /// The partial secret prefix a non-final render left out.
    pub fn held_back(&self) -> String {
        let inner = self.inner.lock();
        match &inner.scrubber {
            Some(scrubber) => {
                let mut held = scrubber.held_back();
                held.extend(inner.trail.iter());
                held
            }
            None => String::new(),
        }
    }

    pub fn buffered_chars(&self) -> usize {
        let inner = self.inner.lock();
        inner.head.len() + inner.tail.len()
    }

    pub fn total_chars(&self) -> usize {
        self.inner.lock().total_chars
    }

    pub fn control_lines(&self) -> BTreeMap<String, Option<String>> {
        self.inner.lock().control_lines.clone()
    }

    pub fn control_value(&self) -> Option<String> {
        self.inner.lock().control_value.clone()
    }

    /// Watch phrases whose whole match lies inside the retained window.
    pub fn seen(&self) -> Vec<String> {
        self.inner.lock().seen.iter().cloned().collect()
    }

    /// Close the spill file and return its path if it was used.
    pub fn close_spill(&self) -> Option<String> {
        let mut inner = self.inner.lock();
        let handle = inner.spill_handle.take()?;
        drop(handle);
        inner
            .spill_path
            .as_ref()
            .map(|path| path.to_string_lossy().into_owned())
    }
}

impl CollectorInner {
    /// Cut a leading control line out of the held-back prefix; true once it
    /// may be released into the window.
    fn take_control_line(&mut self, final_: bool) -> bool {
        let pending = self.pending.clone().unwrap_or_default();
        let opener = {
            let mut value = vec!['\n'];
            value.extend(self.control_marker.iter().copied());
            value
        };
        if !pending.starts_with(&opener) {
            return final_ || !opener.starts_with(&pending);
        }
        let close = find_sub(&pending, &self.control_marker, opener.len());
        let line_end =
            close.and_then(|at| find_sub(&pending, &['\n'], at + self.control_marker.len()));
        let Some(line_end) = line_end else {
            return final_ || pending.len() > CONTROL_SCAN_CHARS;
        };
        let value: String = pending[opener.len()..close.unwrap()].iter().collect();
        self.control_value = if value.is_empty() { None } else { Some(value) };
        self.pending = Some(pending[line_end + 1..].to_vec());
        true
    }

    fn release_pending(&mut self, final_: bool) {
        if self.pending.is_none() || !self.take_control_line(final_) {
            return;
        }
        let held = self.pending.take().unwrap_or_default();
        self.append_locked(&held);
    }

    fn append_locked(&mut self, text: &[char]) {
        if self.scrubber.is_none() || text.is_empty() {
            self.store_locked(text);
            return;
        }
        if self.watch.is_some() {
            self.watch_raw(text, false);
        }
        let mut raw = std::mem::take(&mut self.trail);
        raw.extend_from_slice(text);
        let cut = self.trailer_start(&raw);
        self.trail = raw[cut..].to_vec();
        if cut == 0 {
            return;
        }
        self.fed_chars += cut;
        let released: String = raw[..cut].iter().collect();
        let scrubbed = self.scrubber.as_mut().unwrap().feed(&released);
        self.store_locked(&scrubbed.chars().collect::<Vec<_>>());
    }

    /// Search the lines `text` completes (all of it when `final`) for the
    /// watch pattern, recording match offsets in the stored (masked) text.
    fn watch_raw(&mut self, text: &[char], final_: bool) {
        let watch_line_len = self.watch_line.as_ref().map_or(0, Vec::len);
        let mut start = self.raw_chars.saturating_sub(watch_line_len);
        self.raw_chars += text.len();
        let mut slice = text;
        if self.watch_line.is_none() {
            let Some(skip_at) = find_sub(text, &['\n'], 0) else {
                return;
            };
            let skip = skip_at + 1;
            start += skip;
            slice = &text[skip..];
            self.watch_line = Some(Vec::new());
        }
        let mut window = self.watch_line.clone().unwrap_or_default();
        window.extend_from_slice(slice);
        let end = if final_ {
            window.len()
        } else {
            find_sub(&window, &['\n'], 0).map_or(0, |at| at + 1)
        };
        let rest = window[end..].to_vec();
        self.watch_line = if rest.len() <= WATCH_LINE_CHARS {
            Some(rest)
        } else {
            None
        };
        let lines: String = window[..end].iter().collect();
        if !self.watch_cues.iter().any(|cue| lines.contains(cue)) {
            return;
        }
        let held = self
            .scrubber
            .as_ref()
            .map_or(0, |scrubber| scrubber.held_back().chars().count());
        let stored = start
            .saturating_add(self.total_chars)
            .saturating_sub(self.fed_chars.saturating_sub(held));
        let pattern = self.watch.as_ref().unwrap().pattern.clone();
        for matched in pattern.find_iter(&lines) {
            let at = stored + lines[..matched.start()].chars().count();
            let phrase = matched.as_str().to_string();
            let hit = self.watch_hits.entry(phrase.clone()).or_insert((at, at));
            hit.0 = hit.0.min(at);
            hit.1 = hit.1.max(at);
        }
    }

    /// Keep watch hits wholly inside the retained `[0, head_end)` or
    /// `[tail_start, total)` window.
    fn settle_seen(&mut self, head_end: usize, tail_start: usize) {
        self.seen = self
            .watch_hits
            .iter()
            .filter(|(phrase, (first, last))| {
                first.saturating_add(phrase.chars().count()) <= head_end || *last >= tail_start
            })
            .map(|(phrase, _)| phrase.clone())
            .collect();
    }

    fn next_opener(&self, text: &[char], start: usize) -> Option<usize> {
        self.openers
            .iter()
            .filter_map(|opener| find_sub(text, opener, start))
            .min()
    }

    /// Where closing control lines may begin in `raw`: an opener (past the
    /// bound it was the command's own output), else the longest end that is a
    /// proper prefix of one.
    fn trailer_start(&self, raw: &[char]) -> usize {
        if self.openers.is_empty() {
            return raw.len();
        }
        let longest = self.openers.iter().map(Vec::len).max().unwrap_or(0);
        let bound = 2 * (CONTROL_SCAN_CHARS + 2 * longest);
        let mut start = self.next_opener(raw, 0);
        while let Some(at) = start {
            if raw.len().saturating_sub(at) <= bound {
                break;
            }
            start = self.next_opener(raw, at + 1);
        }
        if let Some(at) = start {
            return at;
        }
        let mut held = 0usize;
        for opener in &self.openers {
            if opener.len() <= 1 {
                continue;
            }
            let tail = &raw[raw.len().saturating_sub(opener.len() - 1)..];
            let mut at = find_sub(tail, &['\n'], 0);
            while let Some(position) = at {
                if opener.as_slice().starts_with(&tail[position..]) {
                    held = held.max(tail.len() - position);
                    break;
                }
                at = find_sub(tail, &['\n'], position + 1);
            }
        }
        raw.len().saturating_sub(held)
    }

    /// Stream ended: cut each marker's control line out of the held text,
    /// then scrub the rest. Only a whole `\n<marker>value<marker>` line counts.
    fn release_trail(&mut self) {
        let mut segments = vec![std::mem::take(&mut self.trail)];
        for opener in self.openers.clone() {
            segments = self.cut_control_line(segments, &opener);
        }
        let last = segments.len().saturating_sub(1);
        for (index, segment) in segments.into_iter().enumerate() {
            let text: String = segment.iter().collect();
            let mut scrubbed = self.scrubber.as_mut().unwrap().feed(&text);
            if index < last {
                scrubbed.push_str(&self.scrubber.as_mut().unwrap().flush());
            }
            self.store_locked(&scrubbed.chars().collect::<Vec<_>>());
        }
    }

    fn cut_control_line(
        &mut self,
        segments: Vec<Vec<char>>,
        opener: &[char],
    ) -> Vec<Vec<char>> {
        let marker = &opener[1..];
        for index in (0..segments.len()).rev() {
            let text = segments[index].clone();
            let mut at = rfind_sub(&text, opener);
            while let Some(start) = at {
                let value_at = start + opener.len();
                let line_end = find_sub(&text, &['\n'], value_at).unwrap_or(text.len());
                let line = &text[value_at..line_end];
                let marker_at = if line.len() >= marker.len() {
                    find_sub(line, marker, 0)
                } else {
                    None
                };
                let ending = if line.len() >= marker.len() {
                    Some(line.len() - marker.len())
                } else {
                    None
                };
                if marker_at == ending {
                    let value: String = line[..line.len() - marker.len()].iter().collect();
                    let marker_name: String = marker.iter().collect();
                    self.control_lines.insert(
                        marker_name,
                        if value.is_empty() { None } else { Some(value) },
                    );
                    let after = if line_end < text.len() {
                        text[line_end + 1..].to_vec()
                    } else {
                        Vec::new()
                    };
                    let mut out = Vec::with_capacity(segments.len() + 1);
                    out.extend(segments[..index].iter().cloned());
                    out.push(text[..start].to_vec());
                    out.push(after);
                    out.extend(segments[index + 1..].iter().cloned());
                    return out;
                }
                at = rfind_sub_before(&text, opener, start);
            }
        }
        segments
    }

    fn store_locked(&mut self, text: &[char]) {
        if text.is_empty() {
            return;
        }
        let text_len = text.len();
        if self.spill_path.is_some()
            && (self.spill_handle.is_some()
                || self.total_chars.saturating_add(text_len) > self.max_chars)
        {
            self.maybe_spill(text);
        }
        self.total_chars += text_len;
        let mut start = 0;
        if self.head.len() < self.head_limit {
            let take = (self.head_limit - self.head.len()).min(text_len);
            if take > 0 {
                self.head.extend_from_slice(&text[..take]);
                start = take;
            }
        }
        let remaining = text_len - start;
        if remaining == 0 || self.tail_limit == 0 {
            return;
        }
        if remaining >= self.tail_limit {
            self.tail.clear();
            self.tail.extend(text[text_len - self.tail_limit..].iter().copied());
            return;
        }
        self.tail.extend(text[start..].iter().copied());
        while self.tail.len() > self.tail_limit {
            self.tail.pop_front();
        }
    }

    /// Tee `text` to the spill file, opened lazily on first overflow. Raw
    /// pre-redaction output gets private perms and an exclusive create: a
    /// planted symlink must fail, never redirect the write.
    fn maybe_spill(&mut self, text: &[char]) {
        if self.spill_capped {
            return;
        }
        let Some(path) = self.spill_path.clone() else {
            return;
        };
        if self.spill_handle.is_none() {
            if let Some(parent) = path.parent() {
                if std::fs::create_dir_all(parent).is_err() {
                    self.spill_capped = true;
                    return;
                }
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ =
                        std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
                }
            }
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let file = match options.open(&path) {
                Ok(file) => file,
                Err(_) => {
                    self.spill_capped = true;
                    return;
                }
            };
            let backlog: String = self.head.iter().chain(self.tail.iter()).collect();
            let mut file = file;
            if file.write_all(backlog.as_bytes()).is_err() {
                self.spill_capped = true;
                return;
            }
            self.spill_chars = backlog.chars().count();
            self.spill_handle = Some(file);
        }
        let rendered: String = text.iter().collect();
        let budget = SPILL_CAP_CHARS.saturating_sub(self.spill_chars);
        let Some(file) = self.spill_handle.as_mut() else {
            return;
        };
        if budget == 0 || rendered.chars().count() > budget {
            let cut = byte_at(&rendered, budget);
            let _ = file.write_all(rendered[..cut].as_bytes());
            let _ = file.write_all(b"\n... [spill capped at 5,000,000 chars] ...\n");
            self.spill_capped = true;
        } else {
            let _ = file.write_all(rendered.as_bytes());
        }
        self.spill_chars += rendered.chars().count();
    }
}

/// Build the collector for one wait. `bounded_capture` caps retention at
/// `capture_limit` and tees overflow into `$HERMES_HOME/cache/terminal-output`;
/// otherwise retention is effectively unbounded. Markers and watch only affect
/// the bounded (masking) collector.
pub fn new_output_collector(
    bounded_capture: bool,
    control_marker: &str,
    trailing_markers: &[&str],
    watch: Option<RawTextWatch>,
    env: CollectorEnv,
) -> OutputCollector {
    if !bounded_capture {
        return OutputCollector::unbounded(control_marker);
    }
    let scrubber = Some(Box::new(ExactValueScrubber::new(env.registered_values))
        as Box<dyn SecretScrubber>);
    if env.hosted {
        return OutputCollector::new(
            env.capture_limit,
            None,
            control_marker,
            scrubber,
            trailing_markers,
            watch,
        );
    }
    let spill_path = spill_path_for(&env.spill_dir, env.process_tag);
    if env.spill_dir.is_dir() {
        prune_old_spills(&env.spill_dir);
    }
    OutputCollector::new(
        env.capture_limit,
        spill_path,
        control_marker,
        scrubber,
        trailing_markers,
        watch,
    )
}

fn spill_path_for(dir: &Path, process_tag: u64) -> Option<PathBuf> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|age| age.as_secs())
        .unwrap_or(0);
    Some(dir.join(format!(
        "out-{now}-{}-{:x}.log",
        std::process::id(),
        process_tag & 0xffff
    )))
}

fn prune_old_spills(dir: &Path) {
    let cutoff = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|age| age.as_secs())
        .unwrap_or(0)
        .saturating_sub(SPILL_MAX_AGE_S);
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !(name.starts_with("out-") && name.ends_with(".log")) {
            continue;
        }
        let age = entry
            .metadata()
            .ok()
            .and_then(|meta| meta.modified().ok())
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map_or(cutoff, |age| age.as_secs());
        if age < cutoff {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Assemble a wait result, attaching spill metadata only on overflow.
pub fn finalize_wait_result(
    collector: &OutputCollector,
    rendered: &str,
    returncode: Option<i32>,
) -> Value {
    let mut result = Map::new();
    result.insert("output".to_string(), Value::String(rendered.to_string()));
    result.insert(
        "returncode".to_string(),
        returncode.map_or(Value::Null, |code| Value::from(code)),
    );
    let seen = collector.seen();
    if !seen.is_empty() {
        result.insert(
            "raw_signals".to_string(),
            Value::Array(seen.into_iter().map(Value::String).collect()),
        );
    }
    let controls = collector.control_lines();
    if !controls.is_empty() {
        result.insert(
            "control_lines".to_string(),
            Value::Object(
                controls
                    .into_iter()
                    .map(|(key, value)| {
                        (
                            key,
                            value.map_or(Value::Null, |val| Value::String(val)),
                        )
                    })
                    .collect(),
            ),
        );
    }
    if let Some(spill) = collector.close_spill() {
        result.insert(
            "output_total_chars".to_string(),
            Value::from(collector.total_chars() as u64),
        );
        result.insert("full_output_path".to_string(), Value::String(spill));
    }
    Value::Object(result)
}

/// Duck type every backend's process handle satisfies.
pub trait ProcessHandle: Send + Sync {
    fn poll(&self) -> Option<i32>;
    fn kill(&self);
    fn wait(&self, timeout: Option<Duration>) -> Option<i32>;
    fn returncode(&self) -> Option<i32>;
}

#[derive(Clone)]
struct DoneEvent {
    inner: Arc<(Mutex<bool>, Condvar)>,
}

impl DoneEvent {
    fn new() -> Self {
        Self {
            inner: Arc::new((Mutex::new(false), Condvar::new())),
        }
    }

    fn set(&self) {
        let (lock, cv) = &*self.inner;
        *lock.lock().unwrap_or_else(|err| err.into_inner()) = true;
        cv.notify_all();
    }

    fn is_set(&self) -> bool {
        let (lock, _) = &*self.inner;
        *lock.lock().unwrap_or_else(|err| err.into_inner())
    }

    fn wait_timeout(&self, timeout: Duration) -> bool {
        let (lock, cv) = &*self.inner;
        let mut done = lock.lock().unwrap_or_else(|err| err.into_inner());
        let deadline = Instant::now() + timeout;
        while !*done {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return false;
            }
            done = cv
                .wait_timeout(done, remaining)
                .unwrap_or_else(|err| err.into_inner())
                .0;
        }
        true
    }
}

struct BytePipe {
    queue: Arc<(Mutex<VecDeque<u8>>, Condvar)>,
    closed: Arc<AtomicBool>,
}

impl BytePipe {
    fn new() -> (PipeReader, PipeWriter) {
        let pipe = Arc::new((Mutex::new(VecDeque::<u8>::new()), Condvar::new()));
        let closed = Arc::new(AtomicBool::new(false));
        (
            PipeReader {
                queue: Arc::clone(&pipe),
                closed: Arc::clone(&closed),
            },
            PipeWriter {
                queue: pipe,
                closed,
            },
        )
    }
}

#[derive(Clone)]
struct PipeReader {
    queue: Arc<(Mutex<VecDeque<u8>>, Condvar)>,
    closed: Arc<AtomicBool>,
}

impl Read for PipeReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let (lock, cv) = &*self.queue;
        let mut queue = lock.lock().unwrap_or_else(|err| err.into_inner());
        loop {
            if !queue.is_empty() {
                let count = buf.len().min(queue.len());
                for slot in buf[..count].iter_mut() {
                    *slot = queue.pop_front().unwrap_or(0);
                }
                return Ok(count);
            }
            if self.closed.load(Ordering::SeqCst) {
                return Ok(0);
            }
            queue = cv.wait(queue).unwrap_or_else(|err| err.into_inner());
        }
    }
}

struct PipeWriter {
    queue: Arc<(Mutex<VecDeque<u8>>, Condvar)>,
    closed: Arc<AtomicBool>,
}

impl Write for PipeWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let (lock, cv) = &*self.queue;
        lock.lock()
            .unwrap_or_else(|err| err.into_inner())
            .extend(buf.iter().copied());
        cv.notify_all();
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for PipeWriter {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::SeqCst);
        let (_, cv) = &*self.queue;
        cv.notify_all();
    }
}

/// Adapter for SDK backends (Modal, Daytona) with no real subprocess: runs a
/// blocking `exec_fn() -> (output, exit_code)` on a background thread behind a
/// process-handle interface. `cancel_fn` runs on `kill()` and cannot fail the
/// caller even if the backend's cancellation raises.
pub struct ThreadedProcessHandle {
    done: DoneEvent,
    code: Arc<Mutex<Option<i32>>>,
    reader: PipeReader,
    cancel: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl ThreadedProcessHandle {
    pub fn new<F>(exec_fn: F, cancel_fn: Option<Arc<dyn Fn() + Send + Sync>>) -> Self
    where
        F: FnOnce() -> (String, i32) + Send + 'static,
    {
        let done = DoneEvent::new();
        let code = Arc::new(Mutex::new(None));
        let (reader, mut writer) = BytePipe::new();
        let worker_done = done.clone();
        let worker_code = Arc::clone(&code);
        std::thread::spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(exec_fn));
            let (output, exit_code) = result.unwrap_or_else(|_| (String::new(), 1));
            *worker_code.lock().unwrap_or_else(|err| err.into_inner()) = Some(exit_code);
            let _ = writer.write_all(output.as_bytes());
            drop(writer);
            worker_done.set();
        });
        Self {
            done,
            code,
            reader,
            cancel: cancel_fn,
        }
    }

    pub fn stdout(&self) -> Box<dyn Read + Send> {
        Box::new(self.reader.clone())
    }
}

impl ProcessHandle for ThreadedProcessHandle {
    fn poll(&self) -> Option<i32> {
        if self.done.is_set() {
            self.returncode()
        } else {
            None
        }
    }

    fn kill(&self) {
        if let Some(cancel) = &self.cancel {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| cancel()));
        }
    }

    fn wait(&self, timeout: Option<Duration>) -> Option<i32> {
        let timeout = timeout.unwrap_or(Duration::from_secs(100 * 365 * 24 * 3600));
        if self.done.wait_timeout(timeout) {
            self.returncode()
        } else {
            None
        }
    }

    fn returncode(&self) -> Option<i32> {
        *self.code.lock().unwrap_or_else(|err| err.into_inner())
    }
}

/// Write `data` to stdin on a worker thread: a large payload otherwise
/// deadlocks the child on a full pipe buffer. The writer is closed in all
/// cases so the child sees EOF, and encode/short-write failures are recorded
/// on the returned handle instead of hanging the child.
pub struct StdinWriter {
    errors: Arc<Mutex<Vec<String>>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl StdinWriter {
    pub fn new<W>(mut target: W, data: Vec<u8>) -> Self
    where
        W: Write + Send + 'static,
    {
        let errors = Arc::new(Mutex::new(Vec::new()));
        let worker_errors = Arc::clone(&errors);
        let thread = std::thread::spawn(move || {
            match target.write(&data) {
                Ok(written) if written == data.len() => {}
                Ok(written) => worker_errors
                    .lock()
                    .unwrap_or_else(|err| err.into_inner())
                    .push(format!(
                        "short stdin write: {written} of {} bytes",
                        data.len()
                    )),
                Err(err) => worker_errors
                    .lock()
                    .unwrap_or_else(|err| err.into_inner())
                    .push(err.to_string()),
            }
            let _ = target.flush();
        });
        Self {
            errors,
            thread: Some(thread),
        }
    }

    pub fn errors(&self) -> Vec<String> {
        self.errors
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .clone()
    }

    pub fn join(&mut self) {
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for StdinWriter {
    fn drop(&mut self) {
        self.join();
    }
}

/// Readiness plus read, so the drain works on a real fd or a test source.
pub trait DrainSource: Send {
    fn wait_readable(&self, timeout: Duration) -> bool;
    fn read_chunk(&mut self, buf: &mut [u8]) -> io::Result<usize>;
}

/// POSIX readiness via `poll()` (no FD_SETSIZE ceiling), then a raw `read`.
pub struct FdDrainSource {
    file: File,
}

impl FdDrainSource {
    pub fn new(file: File) -> Self {
        Self { file }
    }
}

impl DrainSource for FdDrainSource {
    fn wait_readable(&self, timeout: Duration) -> bool {
        #[cfg(unix)]
        {
            use std::os::unix::io::AsRawFd;
            let millis = timeout.as_millis().min(i32::MAX as u128) as i32;
            poll_fd_readable(self.file.as_raw_fd(), millis)
        }
        #[cfg(not(unix))]
        {
            let _ = timeout;
            true
        }
    }

    fn read_chunk(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.file.read(buf)
    }
}

/// True when the fd is readable, hung up, or errored; all three end a read.
#[cfg(unix)]
pub fn poll_fd_readable(fd: i32, timeout_ms: i32) -> bool {
    let mut entry = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: `entry` is a valid single-entry pollfd array for the call.
    let ready = unsafe { libc::poll(&mut entry, 1, timeout_ms) };
    ready > 0
        && (entry.revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR | libc::POLLNVAL)) != 0
}

/// Incremental UTF-8 decode: split multibyte sequences buffer across reads,
/// invalid bytes become U+FFFD like the upstream `errors="replace"` stream.
fn decode_utf8(pending: &mut Vec<u8>, final_: bool) -> String {
    let mut out = String::new();
    loop {
        if pending.is_empty() {
            break;
        }
        match std::str::from_utf8(pending) {
            Ok(text) => {
                out.push_str(text);
                pending.clear();
                break;
            }
            Err(error) => {
                let valid = error.valid_up_to();
                out.push_str(std::str::from_utf8(&pending[..valid]).unwrap_or(""));
                match error.error_len() {
                    Some(size) => {
                        out.push('\u{fffd}');
                        let _ = pending.drain(..valid + size);
                    }
                    None => {
                        if final_ {
                            out.push('\u{fffd}');
                            pending.clear();
                        } else {
                            let _ = pending.drain(..valid);
                        }
                        break;
                    }
                }
            }
        }
    }
    out
}

/// Drain `source` into `output` until EOF, an early `stop`, or ~300ms after
/// the process exits with the pipe idle (a backgrounded grandchild may still
/// hold the write end).
pub fn drain_stdout(
    proc: &impl ProcessHandle,
    source: &mut dyn DrainSource,
    output: &OutputCollector,
    stop: Option<&AtomicBool>,
) {
    let mut pending = Vec::new();
    let mut buf = [0u8; 4096];
    let mut idle_after_exit = 0;
    loop {
        if stop.is_some_and(|stop| stop.load(Ordering::SeqCst)) {
            return;
        }
        if source.wait_readable(Duration::from_millis(100)) {
            match source.read_chunk(&mut buf) {
                Ok(0) => break,
                Ok(count) => {
                    pending.extend_from_slice(&buf[..count]);
                    let text = decode_utf8(&mut pending, false);
                    if !text.is_empty() {
                        output.append(&text);
                    }
                    idle_after_exit = 0;
                }
                Err(_) => break,
            }
        } else if proc.poll().is_some() {
            idle_after_exit += 1;
            if idle_after_exit >= 3 {
                break;
            }
        }
    }
    let tail = decode_utf8(&mut pending, true);
    if !tail.is_empty() {
        output.append(&tail);
    }
}

/// Availability probe for the Windows drain (`PeekNamedPipe` on the real
/// handle, a queue length in tests). `select` cannot poll Windows pipes.
pub trait NamedPipeSource: Send {
    fn available(&self) -> io::Result<usize>;
    fn read_chunk(&mut self, buf: &mut [u8]) -> io::Result<usize>;
}

/// Windows drain: poll availability, read at most 4096 bytes, and apply the
/// same post-exit idle bound as the POSIX drain.
pub fn drain_fd_windows(
    proc: &impl ProcessHandle,
    source: &mut dyn NamedPipeSource,
    output: &OutputCollector,
    stop: Option<&AtomicBool>,
) {
    let mut pending = Vec::new();
    let mut buf = [0u8; 4096];
    let mut idle_after_exit = 0;
    loop {
        if stop.is_some_and(|stop| stop.load(Ordering::SeqCst)) {
            return;
        }
        match source.available() {
            Ok(available) if available > 0 => {
                let count = available.min(buf.len());
                match source.read_chunk(&mut buf[..count]) {
                    Ok(0) => return,
                    Ok(read) => {
                        pending.extend_from_slice(&buf[..read]);
                        let text = decode_utf8(&mut pending, false);
                        if !text.is_empty() {
                            output.append(&text);
                        }
                        idle_after_exit = 0;
                    }
                    Err(_) => return,
                }
                continue;
            }
            Ok(_) => {}
            Err(_) => return,
        }
        if proc.poll().is_some() {
            idle_after_exit += 1;
            if idle_after_exit >= 3 {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let tail = decode_utf8(&mut pending, true);
    if !tail.is_empty() {
        output.append(&tail);
    }
}

/// Start the daemon-equivalent worker running [`drain_stdout`]; `stop` ends
/// it early when the pipe is handed to another reader.
pub fn start_drain_thread(
    proc: Arc<dyn ProcessHandle>,
    mut source: Box<dyn DrainSource>,
    output: Arc<OutputCollector>,
    stop: Arc<AtomicBool>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        drain_stdout(proc.as_ref(), source.as_mut(), &output, Some(&stop));
    })
}

/// Unix spawn helper: stdout and stderr share one pipe; `stdin_data` is
/// piped through [`StdinWriter`]. Callers that already own a `Child` can pass
/// its stdin to [`StdinWriter::new`] directly.
#[cfg(unix)]
pub struct SpawnedProcess {
    pub child: std::process::Child,
    pub output: FdDrainSource,
    pub stdin_writer: Option<StdinWriter>,
}

#[cfg(unix)]
pub fn spawn_merged(
    program: &str,
    args: &[&str],
    stdin_data: Option<&[u8]>,
) -> io::Result<SpawnedProcess> {
    use std::os::fd::{FromRawFd, OwnedFd};
    use std::process::{Command, Stdio};

    let mut fds = [0i32; 2];
    // SAFETY: `pipe` writes exactly two owned descriptors into `fds`.
    if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: both descriptors came from the pipe above and are owned here.
    let read_fd = unsafe { OwnedFd::from_raw_fd(fds[0]) };
    // SAFETY: both descriptors came from the pipe above and are owned here.
    let write_fd = unsafe { OwnedFd::from_raw_fd(fds[1]) };
    let write_file = File::from(write_fd);
    let mut command = Command::new(program);
    command
        .args(args)
        .stdout(Stdio::from(write_file.try_clone()?))
        .stderr(Stdio::from(write_file.try_clone()?))
        .stdin(if stdin_data.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        });
    let mut child = command.spawn()?;
    drop(write_file);
    let stdin_writer = match stdin_data {
        Some(data) => child.stdin.take().map(|stdin| StdinWriter::new(stdin, data.to_vec())),
        None => None,
    };
    Ok(SpawnedProcess {
        child,
        output: FdDrainSource::new(File::from(read_fd)),
        stdin_writer,
    })
}

/// Python `f"{n:,}"` thousands grouping.
fn commas(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, byte) in digits.bytes().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(byte as char);
    }
    out
}

/// PARITY: `truncation_notice` and `head_tail_split` (tools/results.py).
fn truncation_notice(omitted: usize, total: usize) -> String {
    format!(
        "\n\n... [OUTPUT TRUNCATED - {} chars omitted out of {} total] ...\n\n",
        commas(omitted),
        commas(total)
    )
}

fn head_tail_split(budget: usize) -> (usize, usize) {
    let head = (budget as f64 * 0.4) as usize;
    (head, budget - head)
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        None => String::new(),
        Some(first) => {
            let mut out: String = first.to_uppercase().collect();
            out.push_str(&chars.as_str().to_lowercase());
            out
        }
    }
}

fn byte_at(text: &str, char_index: usize) -> usize {
    if char_index == 0 {
        return 0;
    }
    text.char_indices()
        .nth(char_index)
        .map_or(text.len(), |(byte, _)| byte)
}

fn find_sub(haystack: &[char], needle: &[char], from: usize) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    (from..=haystack.len() - needle.len()).find(|&at| &haystack[at..at + needle.len()] == needle)
}

fn rfind_sub(haystack: &[char], needle: &[char]) -> Option<usize> {
    rfind_sub_before(haystack, needle, haystack.len())
}

fn rfind_sub_before(haystack: &[char], needle: &[char], before: usize) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    let top = before.min(haystack.len() - needle.len() + 1);
    (0..top).rev().find(|&at| &haystack[at..at + needle.len()] == needle)
}
