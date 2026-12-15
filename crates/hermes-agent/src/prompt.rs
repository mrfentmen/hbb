//! System prompt assembly: ordered slots, file discovery, capped loads.
//!
//! PARITY: prompt contract frozen in `research/option-b/contracts.md`
//! ("Slot order (prompt)") and SPEC.md §11. The builder emits the upstream
//! order and nothing invented:
//!
//! 1. base/system identity
//! 2. `SOUL.md`
//! 3. `MEMORY.md`
//! 4. `USER.md`
//! 5. scoped `AGENTS.md` / `.hermes.md`
//! 6. toolset descriptions and real tool schemas (LA7, `context`)
//! 7. conversation history with tool-call/result pairing (LA7, `context`)
//! 8. current input, then budget/truncation metadata (LA7/LA8)
//!
//! [`build_system_prompt`] covers slots 1–5, the system prompt proper.
//! Slots 6–8 are context assembly: LA7 landed them in
//! [`crate::context`]; LA8 adds budget/truncation there. They are named
//! in [`SLOT_ORDER`] so the full frozen order exists in exactly one
//! place.
//!
//! Discovery scope and precedence (delegated to this lane by contracts.md,
//! "Discovery scope and precedence are Lapis's"):
//!
//! - `SOUL.md` loads from the Hermes home root only (upstream seeds it into
//!   `HERMES_HOME`; see `hermes-cli/src/default_soul.rs`). No other location
//!   is consulted.
//! - `MEMORY.md` and `USER.md` load from `<home>/memories/` (the sandbox
//!   parity tests in `hermes-tools` pin `memories/MEMORY.md` as the inner
//!   path; `USER.md` sits beside it).
//! - Project files: walk from the working directory upward. Each directory
//!   contributes at most one file: `AGENTS.md` wins over `.hermes.md` in the
//!   same directory. Files are emitted outermost first, so the nearest
//!   directory's rules come last. The walk stops after a directory
//!   containing `.git` (project boundary) or at the filesystem root.
//!
//! Caps are character counts supplied by the caller: `memory_char_limit` and
//! `user_char_limit` are the upstream config keys
//! (`memory.memory_char_limit`, `memory.user_char_limit`); the repo names no
//! config key for the remaining files, so they share `file_char_limit`.
//! No cap value is invented here. A file that exceeds its cap is truncated
//! on a character boundary and the slot record reports it. A missing or
//! invalid-UTF-8 file never fails the build; its slot is omitted and the
//! slot record says why.
//!
//! Safety (LA6): before capping, lines that look like secrets are dropped
//! and counted in the slot record (see [`filter_secret_lines`]); a file
//! whose bytes contain a NUL is treated as binary and skipped the same
//! way as invalid UTF-8. Skips are also logged as warnings (path and
//! reason only, never content).

use std::fs;
use std::path::{Path, PathBuf};

/// One slot in the frozen prompt order (`research/option-b/contracts.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptSlotKind {
    /// Slot 1: base/system identity text, supplied by the caller.
    BaseIdentity,
    /// Slot 2: `<home>/SOUL.md`.
    Soul,
    /// Slot 3: `<home>/memories/MEMORY.md`.
    Memory,
    /// Slot 4: `<home>/memories/USER.md`.
    User,
    /// Slot 5: scoped `AGENTS.md` / `.hermes.md`, outermost first.
    ProjectRules,
    /// Slot 6: toolset descriptions and real tool schemas. LA7.
    ToolSchemas,
    /// Slot 7: conversation history with tool-call/result pairing. LA7.
    History,
    /// Slot 8: current input, then budget/truncation metadata. LA7/LA8.
    CurrentInput,
}

/// The frozen slot order. `build_system_prompt` emits slots 1–5.
pub const SLOT_ORDER: [PromptSlotKind; 8] = [
    PromptSlotKind::BaseIdentity,
    PromptSlotKind::Soul,
    PromptSlotKind::Memory,
    PromptSlotKind::User,
    PromptSlotKind::ProjectRules,
    PromptSlotKind::ToolSchemas,
    PromptSlotKind::History,
    PromptSlotKind::CurrentInput,
];

/// Inputs for [`build_system_prompt`]. Paths and caps come from the caller
/// (config/profile resolution is Lyra's contract); this module owns only
/// placement, discovery, and capped loading.
#[derive(Debug, Clone)]
pub struct PromptInput {
    /// Hermes profile home: `SOUL.md` at its root, `memories/` below it.
    pub home: PathBuf,
    /// Working directory: project-file discovery starts here and walks up.
    pub cwd: PathBuf,
    /// Slot 1 text. The repo freezes the slot's position, not its text;
    /// the caller (CLI/loop) owns the identity string.
    pub base_identity: String,
    /// Cap for `MEMORY.md` (`memory.memory_char_limit`).
    pub memory_char_limit: usize,
    /// Cap for `USER.md` (`memory.user_char_limit`).
    pub user_char_limit: usize,
    /// Cap for `SOUL.md` and each project file. The repo names no config
    /// key for these; the caller supplies the value.
    pub file_char_limit: usize,
}

/// Why a slot produced no text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotStatus {
    /// Content loaded (possibly truncated; see the slot record).
    Loaded,
    /// File does not exist.
    Missing,
    /// File exists but is empty or all whitespace.
    Empty,
    /// File is not valid UTF-8; content skipped.
    InvalidUtf8,
    /// File decodes as UTF-8 but contains a NUL byte; treated as binary
    /// and skipped.
    Binary,
    /// File exists but could not be read.
    Unreadable,
}

/// Per-slot build record: source, outcome, and truncation accounting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptSlot {
    pub kind: PromptSlotKind,
    /// File the content came from; `None` for the base identity slot.
    pub source: Option<PathBuf>,
    pub status: SlotStatus,
    /// Characters in the file before capping and trimming.
    pub original_chars: usize,
    /// Characters included in the prompt from this slot.
    pub included_chars: usize,
    /// True when the cap cut content.
    pub truncated: bool,
    /// Lines dropped by the secret filter before capping.
    pub filtered_lines: usize,
}

/// The built system prompt plus the record of every slot slot 1–5
/// considered, in slot order (project files outermost first).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemPrompt {
    pub text: String,
    pub slots: Vec<PromptSlot>,
}

struct LoadedFile {
    status: SlotStatus,
    original_chars: usize,
    text: String,
    truncated: bool,
    filtered_lines: usize,
}

/// Drop lines that look like secrets; returns the kept text and the
/// number of dropped lines.
///
/// A line is secret-like when the workspace's single redaction pattern
/// source (`hermes_logging::redact_sensitive_text`) would change it:
/// known token prefixes, `key = value` assignments with secret-shaped
/// names, bearer headers, and the like. No second pattern set is
/// invented here. The full pattern set applies (not code-file mode,
/// which skips the ENV/JSON assignment patterns): included prompt files
/// are prose and config text, not source code. A private-key block is
/// dropped whole: the redactor's block pattern only matches a complete
/// block in one string, so the BEGIN line starts the drop and the END
/// line finishes it, using the same markers.
fn filter_secret_lines(text: &str) -> (String, usize) {
    let mut kept: Vec<&str> = Vec::new();
    let mut dropped = 0usize;
    let mut in_key_block = false;
    for line in text.lines() {
        if in_key_block {
            dropped += 1;
            if line.contains("-----END") && line.contains("PRIVATE KEY-----") {
                in_key_block = false;
            }
            continue;
        }
        if line.contains("-----BEGIN") && line.contains("PRIVATE KEY-----") {
            in_key_block = true;
            dropped += 1;
            continue;
        }
        if hermes_logging::redact_sensitive_text(line, true, false, false, false) != line {
            dropped += 1;
            continue;
        }
        kept.push(line);
    }
    (kept.join("\n"), dropped)
}

/// Read one prompt file under a character cap. Never fails: every outcome
/// is reported in the returned record.
fn load_capped(path: &Path, cap: usize) -> LoadedFile {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return LoadedFile {
                status: SlotStatus::Missing,
                original_chars: 0,
                text: String::new(),
                truncated: false,
                filtered_lines: 0,
            };
        }
        Err(_) => {
            return LoadedFile {
                status: SlotStatus::Unreadable,
                original_chars: 0,
                text: String::new(),
                truncated: false,
                filtered_lines: 0,
            };
        }
    };
    let raw = match String::from_utf8(bytes) {
        Ok(raw) => raw,
        Err(_) => {
            return LoadedFile {
                status: SlotStatus::InvalidUtf8,
                original_chars: 0,
                text: String::new(),
                truncated: false,
                filtered_lines: 0,
            };
        }
    };
    if raw.contains('\0') {
        return LoadedFile {
            status: SlotStatus::Binary,
            original_chars: 0,
            text: String::new(),
            truncated: false,
            filtered_lines: 0,
        };
    }
    let original_chars = raw.chars().count();
    let (filtered, filtered_lines) = filter_secret_lines(&raw);
    let filtered_chars = filtered.chars().count();
    let mut truncated = false;
    let capped = if filtered_chars > cap {
        truncated = true;
        match filtered.char_indices().nth(cap) {
            Some((idx, _)) => &filtered[..idx],
            None => &filtered[..],
        }
    } else {
        &filtered[..]
    };
    let text = capped.trim_end().to_string();
    LoadedFile {
        status: if text.is_empty() {
            SlotStatus::Empty
        } else {
            SlotStatus::Loaded
        },
        original_chars,
        text,
        truncated,
        filtered_lines,
    }
}

/// Discover project rule files for `cwd`, outermost first.
///
/// Each ancestor directory contributes at most one file (`AGENTS.md` wins
/// over `.hermes.md`). The walk stops after a directory containing `.git`,
/// or at the filesystem root.
pub fn discover_project_files(cwd: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<&Path> = Vec::new();
    let mut cur: Option<&Path> = Some(cwd);
    while let Some(dir) = cur {
        dirs.push(dir);
        if dir.join(".git").exists() {
            break;
        }
        cur = dir.parent();
    }
    dirs.reverse();
    let mut files = Vec::new();
    for dir in dirs {
        let agents = dir.join("AGENTS.md");
        if agents.is_file() {
            files.push(agents);
            continue;
        }
        let hermes = dir.join(".hermes.md");
        if hermes.is_file() {
            files.push(hermes);
        }
    }
    files
}

fn file_slot(
    kind: PromptSlotKind,
    path: &Path,
    cap: usize,
    slots: &mut Vec<PromptSlot>,
    parts: &mut Vec<String>,
) {
    let loaded = load_capped(path, cap);
    if matches!(
        loaded.status,
        SlotStatus::InvalidUtf8 | SlotStatus::Binary | SlotStatus::Unreadable
    ) {
        // The warning surface for a skip: the slot record below, plus this
        // log line. Path and reason only; content is never logged.
        log::warn!("prompt: skipped {} ({:?})", path.display(), loaded.status);
    }
    let included_chars = loaded.text.chars().count();
    if loaded.status == SlotStatus::Loaded {
        parts.push(loaded.text);
    }
    slots.push(PromptSlot {
        kind,
        source: Some(path.to_path_buf()),
        status: loaded.status,
        original_chars: loaded.original_chars,
        included_chars,
        truncated: loaded.truncated,
        filtered_lines: loaded.filtered_lines,
    });
}

/// Build the system prompt (slots 1–5 of the frozen order) from real files.
///
/// Slot texts are joined with one blank line. Missing, empty, unreadable,
/// binary, or invalid-UTF-8 files contribute no text and never fail the
/// build; their slot records say what happened.
pub fn build_system_prompt(input: &PromptInput) -> SystemPrompt {
    let mut slots: Vec<PromptSlot> = Vec::new();
    let mut parts: Vec<String> = Vec::new();

    // Slot 1: base/system identity (caller-supplied text).
    let identity = input.base_identity.trim_end().to_string();
    slots.push(PromptSlot {
        kind: PromptSlotKind::BaseIdentity,
        source: None,
        status: if identity.is_empty() {
            SlotStatus::Empty
        } else {
            SlotStatus::Loaded
        },
        original_chars: input.base_identity.chars().count(),
        included_chars: identity.chars().count(),
        truncated: false,
        filtered_lines: 0,
    });
    if !identity.is_empty() {
        parts.push(identity);
    }

    // Slot 2: SOUL.md from the home root only.
    file_slot(
        PromptSlotKind::Soul,
        &input.home.join("SOUL.md"),
        input.file_char_limit,
        &mut slots,
        &mut parts,
    );

    // Slot 3: MEMORY.md under home/memories/.
    file_slot(
        PromptSlotKind::Memory,
        &input.home.join("memories").join("MEMORY.md"),
        input.memory_char_limit,
        &mut slots,
        &mut parts,
    );

    // Slot 4: USER.md under home/memories/.
    file_slot(
        PromptSlotKind::User,
        &input.home.join("memories").join("USER.md"),
        input.user_char_limit,
        &mut slots,
        &mut parts,
    );

    // Slot 5: scoped project files, outermost first.
    for path in discover_project_files(&input.cwd) {
        file_slot(
            PromptSlotKind::ProjectRules,
            &path,
            input.file_char_limit,
            &mut slots,
            &mut parts,
        );
    }

    SystemPrompt {
        text: parts.join("\n\n"),
        slots,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn input(home: &Path, cwd: &Path) -> PromptInput {
        PromptInput {
            home: home.to_path_buf(),
            cwd: cwd.to_path_buf(),
            base_identity: "You are the test identity.".to_string(),
            memory_char_limit: 1_000,
            user_char_limit: 1_000,
            file_char_limit: 1_000,
        }
    }

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    #[test]
    fn slot_order_matches_the_frozen_contract() {
        assert_eq!(
            SLOT_ORDER,
            [
                PromptSlotKind::BaseIdentity,
                PromptSlotKind::Soul,
                PromptSlotKind::Memory,
                PromptSlotKind::User,
                PromptSlotKind::ProjectRules,
                PromptSlotKind::ToolSchemas,
                PromptSlotKind::History,
                PromptSlotKind::CurrentInput,
            ]
        );
    }

    #[test]
    fn full_fixture_snapshot() {
        let td = tempfile::TempDir::new().unwrap();
        let home = td.path().join("home");
        let proj = td.path().join("proj");
        let nested = proj.join("crates").join("thing");
        write(&home.join("SOUL.md"), "Soul text.\n");
        write(&home.join("memories").join("MEMORY.md"), "Memory text.");
        write(&home.join("memories").join("USER.md"), "User text.");
        write(&proj.join("AGENTS.md"), "Root rules.");
        write(&nested.join(".hermes.md"), "Nested rules.");
        fs::create_dir_all(proj.join(".git")).unwrap();

        let out = build_system_prompt(&input(&home, &nested));
        assert_eq!(
            out.text,
            "You are the test identity.\n\nSoul text.\n\nMemory text.\n\nUser text.\n\nRoot rules.\n\nNested rules."
        );
        let kinds: Vec<PromptSlotKind> = out.slots.iter().map(|s| s.kind).collect();
        assert_eq!(
            kinds,
            [
                PromptSlotKind::BaseIdentity,
                PromptSlotKind::Soul,
                PromptSlotKind::Memory,
                PromptSlotKind::User,
                PromptSlotKind::ProjectRules,
                PromptSlotKind::ProjectRules,
            ]
        );
        assert!(out.slots.iter().all(|s| s.status == SlotStatus::Loaded));
        assert!(out.slots.iter().all(|s| !s.truncated));
    }

    #[test]
    fn missing_files_are_omitted_not_fatal() {
        let td = tempfile::TempDir::new().unwrap();
        let out = build_system_prompt(&input(td.path(), td.path()));
        assert_eq!(out.text, "You are the test identity.");
        assert_eq!(out.slots.len(), 4);
        assert!(out.slots[1..]
            .iter()
            .all(|s| s.status == SlotStatus::Missing));
    }

    #[test]
    fn caps_truncate_on_char_boundaries_and_report() {
        let td = tempfile::TempDir::new().unwrap();
        let home = td.path().join("home");
        // Multi-byte characters: the cap counts characters, not bytes.
        write(&home.join("memories").join("MEMORY.md"), "αααααααααα");
        let mut inp = input(&home, td.path());
        inp.memory_char_limit = 4;
        let out = build_system_prompt(&inp);
        let mem = &out.slots[2];
        assert_eq!(mem.kind, PromptSlotKind::Memory);
        assert!(mem.truncated);
        assert_eq!(mem.original_chars, 10);
        assert_eq!(mem.included_chars, 4);
        assert!(out.text.contains("αααα"));
        assert!(!out.text.contains("ααααα"));
    }

    #[test]
    fn project_discovery_precedence_and_stop_rules() {
        let td = tempfile::TempDir::new().unwrap();
        let above = td.path().join("above");
        let proj = above.join("proj");
        let nested = proj.join("sub");
        // Above the project root: must never be reached (.git stops ascent).
        write(&above.join("AGENTS.md"), "Above rules.");
        write(&proj.join("AGENTS.md"), "Root rules.");
        // Both files in one directory: AGENTS.md wins.
        write(&nested.join("AGENTS.md"), "Nested agents.");
        write(&nested.join(".hermes.md"), "Nested hermes.");
        fs::create_dir_all(proj.join(".git")).unwrap();

        let files = discover_project_files(&nested);
        assert_eq!(files, [proj.join("AGENTS.md"), nested.join("AGENTS.md")]);
    }

    #[test]
    fn project_discovery_falls_back_to_hermes_md() {
        let td = tempfile::TempDir::new().unwrap();
        write(&td.path().join(".hermes.md"), "Only hermes.");
        let files = discover_project_files(td.path());
        assert_eq!(files, [td.path().join(".hermes.md")]);
    }

    #[test]
    fn invalid_utf8_is_skipped_and_reported() {
        let td = tempfile::TempDir::new().unwrap();
        let home = td.path().join("home");
        let mem = home.join("memories").join("MEMORY.md");
        fs::create_dir_all(mem.parent().unwrap()).unwrap();
        fs::write(&mem, [0xff, 0xfe, 0xfd]).unwrap();
        let out = build_system_prompt(&input(&home, td.path()));
        assert_eq!(out.slots[2].status, SlotStatus::InvalidUtf8);
        assert_eq!(out.text, "You are the test identity.");
    }

    #[test]
    fn secret_lines_are_filtered_and_reported() {
        let td = tempfile::TempDir::new().unwrap();
        let proj = td.path().join("proj");
        write(
            &proj.join("AGENTS.md"),
            "Keep changes small.\nOPENAI_API_KEY=sk-fakefakefakefake0000\nRun the tests before pushing.\ndeploy_password = hunter2-is-fake\n", // secret-scan: allow
        );
        fs::create_dir_all(proj.join(".git")).unwrap();
        let out = build_system_prompt(&input(td.path(), &proj));
        assert!(out.text.contains("Keep changes small."));
        assert!(out.text.contains("Run the tests before pushing."));
        assert!(!out.text.contains("sk-fakefakefakefake0000")); // secret-scan: allow
        assert!(!out.text.contains("hunter2-is-fake"));
        let slot = out
            .slots
            .iter()
            .find(|s| s.kind == PromptSlotKind::ProjectRules)
            .unwrap();
        assert_eq!(slot.filtered_lines, 2);
        assert_eq!(slot.status, SlotStatus::Loaded);
    }

    #[test]
    fn private_key_block_is_filtered_whole() {
        let td = tempfile::TempDir::new().unwrap();
        let proj = td.path().join("proj");
        write(
            &proj.join("AGENTS.md"),
            "Before the key.\n-----BEGIN RSA PRIVATE KEY-----\nFAKEBASE64LINEONE\nFAKEBASE64LINETWO\n-----END RSA PRIVATE KEY-----\nAfter the key.\n", // secret-scan: allow
        );
        fs::create_dir_all(proj.join(".git")).unwrap();
        let out = build_system_prompt(&input(td.path(), &proj));
        assert!(out.text.contains("Before the key."));
        assert!(out.text.contains("After the key."));
        assert!(!out.text.contains("FAKEBASE64LINEONE"));
        assert!(!out.text.contains("FAKEBASE64LINETWO"));
        assert!(!out.text.contains("PRIVATE KEY"));
        let slot = out
            .slots
            .iter()
            .find(|s| s.kind == PromptSlotKind::ProjectRules)
            .unwrap();
        assert_eq!(slot.filtered_lines, 4);
    }

    #[test]
    fn binary_project_file_is_skipped_and_reported() {
        let td = tempfile::TempDir::new().unwrap();
        let proj = td.path().join("proj");
        let agents = proj.join("AGENTS.md");
        fs::create_dir_all(&proj).unwrap();
        // Valid UTF-8 bytes with an embedded NUL: a binary payload.
        fs::write(&agents, b"rules\x00more bytes").unwrap();
        fs::create_dir_all(proj.join(".git")).unwrap();
        let out = build_system_prompt(&input(td.path(), &proj));
        let slot = out
            .slots
            .iter()
            .find(|s| s.kind == PromptSlotKind::ProjectRules)
            .unwrap();
        assert_eq!(slot.status, SlotStatus::Binary);
        assert_eq!(out.text, "You are the test identity.");
    }

    #[test]
    fn invalid_utf8_project_file_is_skipped_and_reported() {
        let td = tempfile::TempDir::new().unwrap();
        let proj = td.path().join("proj");
        let agents = proj.join("AGENTS.md");
        fs::create_dir_all(&proj).unwrap();
        fs::write(&agents, [0xff, 0xfe, 0x41, 0x80]).unwrap();
        fs::create_dir_all(proj.join(".git")).unwrap();
        let out = build_system_prompt(&input(td.path(), &proj));
        let slot = out
            .slots
            .iter()
            .find(|s| s.kind == PromptSlotKind::ProjectRules)
            .unwrap();
        assert_eq!(slot.status, SlotStatus::InvalidUtf8);
        assert_eq!(out.text, "You are the test identity.");
    }

    #[test]
    fn oversized_project_file_is_capped_and_reported() {
        let td = tempfile::TempDir::new().unwrap();
        let proj = td.path().join("proj");
        write(&proj.join("AGENTS.md"), &"r".repeat(2_500));
        fs::create_dir_all(proj.join(".git")).unwrap();
        let mut inp = input(td.path(), &proj);
        inp.file_char_limit = 100;
        let out = build_system_prompt(&inp);
        let slot = out
            .slots
            .iter()
            .find(|s| s.kind == PromptSlotKind::ProjectRules)
            .unwrap();
        assert!(slot.truncated);
        assert_eq!(slot.original_chars, 2_500);
        assert_eq!(slot.included_chars, 100);
        assert!(!out.text.contains(&"r".repeat(101)));
    }

    #[test]
    fn missing_optional_files_do_not_fail_the_build() {
        let td = tempfile::TempDir::new().unwrap();
        let home = td.path().join("home");
        let proj = td.path().join("proj");
        // Only one optional file exists anywhere: the project AGENTS.md.
        // SOUL, MEMORY, USER, and .hermes.md are all absent.
        write(&proj.join("AGENTS.md"), "Only rules.");
        fs::create_dir_all(proj.join(".git")).unwrap();
        let out = build_system_prompt(&input(&home, &proj));
        assert_eq!(out.text, "You are the test identity.\n\nOnly rules.");
        let statuses: Vec<SlotStatus> = out.slots.iter().map(|s| s.status).collect();
        assert_eq!(
            statuses,
            [
                SlotStatus::Loaded,
                SlotStatus::Missing,
                SlotStatus::Missing,
                SlotStatus::Missing,
                SlotStatus::Loaded,
            ]
        );
    }

    #[test]
    fn slot_boundaries_are_stable_when_files_go_missing() {
        let td = tempfile::TempDir::new().unwrap();
        let home = td.path().join("home");
        let proj = td.path().join("proj");
        write(&home.join("SOUL.md"), "Soul text.");
        write(&home.join("memories").join("MEMORY.md"), "Memory text.");
        write(&home.join("memories").join("USER.md"), "User text.");
        write(&proj.join("AGENTS.md"), "Root rules.");
        fs::create_dir_all(proj.join(".git")).unwrap();
        let full = build_system_prompt(&input(&home, &proj));

        // Remove two middle files: record order and the one-blank-line
        // join for the surviving slots must not move.
        fs::remove_file(home.join("SOUL.md")).unwrap();
        fs::remove_file(home.join("memories").join("USER.md")).unwrap();
        let partial = build_system_prompt(&input(&home, &proj));

        let kinds = |p: &SystemPrompt| {
            p.slots
                .iter()
                .map(|s| s.kind)
                .collect::<Vec<PromptSlotKind>>()
        };
        assert_eq!(kinds(&full), kinds(&partial));
        assert_eq!(
            partial.text,
            "You are the test identity.\n\nMemory text.\n\nRoot rules."
        );
        assert!(!partial.text.contains("\n\n\n"));
    }

    #[test]
    fn malicious_project_fixture_cannot_inject_or_break_structure() {
        let td = tempfile::TempDir::new().unwrap();
        let home = td.path().join("home");
        let proj = td.path().join("proj");
        let nested = proj.join("sub");
        // Oversized AGENTS.md carrying a planted fake secret past the cap
        // and one before it.
        let mut agents = String::from("Root rules.\nAWS_SECRET_ACCESS_KEY=fakefakefakefake0000\n");
        agents.push_str(&"x".repeat(3_000));
        agents.push_str("\nOPENAI_API_KEY=sk-neverseenneversee0000\n"); // secret-scan: allow
        write(&proj.join("AGENTS.md"), &agents);
        // Nested project file is invalid UTF-8.
        let nested_file = nested.join(".hermes.md");
        fs::create_dir_all(&nested).unwrap();
        fs::write(&nested_file, [0xff, 0xfe, 0xfd]).unwrap();
        fs::create_dir_all(proj.join(".git")).unwrap();
        // USER.md is missing entirely (optional file absent).
        write(&home.join("SOUL.md"), "Soul text.");
        write(&home.join("memories").join("MEMORY.md"), "Memory text.");

        let mut inp = input(&home, &nested);
        inp.file_char_limit = 200;
        let out = build_system_prompt(&inp);

        // No secret reaches the prompt, in either position.
        assert!(!out.text.contains("fakefakefakefake0000"));
        assert!(!out.text.contains("sk-neverseenneversee0000")); // secret-scan: allow
                                                                 // Caps hold on the project slot.
        let root = out
            .slots
            .iter()
            .find(|s| s.source.as_deref() == Some(proj.join("AGENTS.md").as_path()))
            .unwrap();
        assert!(root.truncated);
        assert!(root.included_chars <= 200);
        assert_eq!(root.filtered_lines, 2);
        // The malformed nested file is recorded, not fatal.
        let nested_slot = out
            .slots
            .iter()
            .find(|s| s.source.as_deref() == Some(nested_file.as_path()))
            .unwrap();
        assert_eq!(nested_slot.status, SlotStatus::InvalidUtf8);
        // Structure intact: slot records follow the frozen order and the
        // surviving texts are joined by exactly one blank line.
        let kinds: Vec<PromptSlotKind> = out.slots.iter().map(|s| s.kind).collect();
        assert_eq!(
            kinds,
            [
                PromptSlotKind::BaseIdentity,
                PromptSlotKind::Soul,
                PromptSlotKind::Memory,
                PromptSlotKind::User,
                PromptSlotKind::ProjectRules,
                PromptSlotKind::ProjectRules,
            ]
        );
        assert!(out.text.starts_with(
            "You are the test identity.\n\nSoul text.\n\nMemory text.\n\nRoot rules."
        ));
        assert!(!out.text.contains("\n\n\n"));
    }

    #[test]
    fn soul_file_is_capped_by_the_file_limit() {
        // Task 56: an oversized SOUL.md is cut by file_char_limit and
        // the slot record says so (slot 2's own cap path).
        let td = tempfile::TempDir::new().unwrap();
        let home = td.path().join("home");
        write(&home.join("SOUL.md"), &"s".repeat(50));
        let mut inp = input(&home, td.path());
        inp.file_char_limit = 10;
        let out = build_system_prompt(&inp);
        let soul = &out.slots[1];
        assert_eq!(soul.kind, PromptSlotKind::Soul);
        assert!(soul.truncated);
        assert_eq!(soul.original_chars, 50);
        assert_eq!(soul.included_chars, 10);
    }

    #[test]
    fn user_file_is_capped_by_the_user_limit_not_the_memory_limit() {
        // Tasks 55/56: slot 4 has its own cap (user_char_limit); a
        // generous memory limit must not rescue an oversized USER.md.
        let td = tempfile::TempDir::new().unwrap();
        let home = td.path().join("home");
        write(&home.join("memories").join("USER.md"), &"u".repeat(50));
        write(&home.join("memories").join("MEMORY.md"), &"m".repeat(50));
        let mut inp = input(&home, td.path());
        inp.user_char_limit = 7;
        inp.memory_char_limit = 1_000;
        let out = build_system_prompt(&inp);
        let user = &out.slots[3];
        assert_eq!(user.kind, PromptSlotKind::User);
        assert!(user.truncated);
        assert_eq!(user.included_chars, 7);
        let memory = &out.slots[2];
        assert!(!memory.truncated);
        assert_eq!(memory.included_chars, 50);
    }

    #[test]
    fn nested_agents_three_levels_emit_outermost_first() {
        // Task 56: three directory levels contribute, mixed file
        // kinds, emitted outermost first so the nearest rules land
        // last in the prompt.
        let td = tempfile::TempDir::new().unwrap();
        let root = td.path().join("root");
        let mid = root.join("mid");
        let leaf = mid.join("leaf");
        write(&root.join("AGENTS.md"), "Level root.");
        write(&mid.join(".hermes.md"), "Level mid.");
        write(&leaf.join("AGENTS.md"), "Level leaf.");
        fs::create_dir_all(root.join(".git")).unwrap();
        let out = build_system_prompt(&input(td.path(), &leaf));
        let sources: Vec<PathBuf> = out
            .slots
            .iter()
            .filter(|s| s.kind == PromptSlotKind::ProjectRules)
            .filter_map(|s| s.source.clone())
            .collect();
        assert_eq!(
            sources,
            [
                root.join("AGENTS.md"),
                mid.join(".hermes.md"),
                leaf.join("AGENTS.md"),
            ]
        );
        assert!(out
            .text
            .ends_with("Level root.\n\nLevel mid.\n\nLevel leaf."));
    }

    #[test]
    fn discovery_without_a_git_boundary_keeps_walking_up() {
        // Task 56: with no .git anywhere, discovery does not stop at
        // the first ancestor; every ancestor directory contributes.
        // (Ancestors above the temp tree contribute nothing in this
        // environment, so the assertion filters to the temp tree.)
        let td = tempfile::TempDir::new().unwrap();
        let a = td.path().join("a");
        let b = a.join("b");
        let c = b.join("c");
        write(&a.join("AGENTS.md"), "Outer.");
        write(&b.join("AGENTS.md"), "Inner.");
        fs::create_dir_all(&c).unwrap();
        let files: Vec<PathBuf> = discover_project_files(&c)
            .into_iter()
            .filter(|f| f.starts_with(td.path()))
            .collect();
        assert_eq!(files, [a.join("AGENTS.md"), b.join("AGENTS.md")]);
    }

    #[test]
    fn debug_output_never_contains_filtered_secrets() {
        // Task 57: redaction holds not only in the prompt text but in
        // the Debug rendering of the built prompt and its slot
        // records — the surfaces a log line would print.
        let td = tempfile::TempDir::new().unwrap();
        let home = td.path().join("home");
        let proj = td.path().join("proj");
        write(
            &home.join("SOUL.md"),
            "Soul line.\nservice_password = soulsecretvalue1\n",
        );
        write(
            &home.join("memories").join("MEMORY.md"),
            "Memory line.\nOPENAI_API_KEY=sk-memorysecret00000\n",
        );
        write(
            &home.join("memories").join("USER.md"),
            "User line.\nuser_password = usersecretvalue2\n",
        );
        write(
            &proj.join("AGENTS.md"),
            "Rules line.\nOPENAI_API_KEY=sk-agentssecret00000\n",
        );
        fs::create_dir_all(proj.join(".git")).unwrap();
        let out = build_system_prompt(&input(&home, &proj));
        for surface in [
            out.text.clone(),
            format!("{:?}", out),
            format!("{:?}", out.slots),
        ] {
            assert!(!surface.contains("soulsecretvalue1"), "{surface}");
            assert!(!surface.contains("sk-memorysecret00000"), "{surface}");
            assert!(!surface.contains("usersecretvalue2"), "{surface}");
            assert!(!surface.contains("sk-agentssecret00000"), "{surface}");
        }
        // The benign lines survive on every surface.
        assert!(out.text.contains("Soul line."));
        assert!(out.text.contains("Memory line."));
        assert!(out.text.contains("User line."));
        assert!(out.text.contains("Rules line."));
    }

    #[test]
    fn soul_loads_from_home_only_not_cwd() {
        let td = tempfile::TempDir::new().unwrap();
        let home = td.path().join("home");
        let cwd = td.path().join("work");
        write(&cwd.join("SOUL.md"), "Wrong soul.");
        let out = build_system_prompt(&input(&home, &cwd));
        assert_eq!(out.slots[1].status, SlotStatus::Missing);
        assert!(!out.text.contains("Wrong soul."));
    }
}
