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
//! Slots 6–8 are context assembly and land with LA7/LA8; they are named in
//! [`SLOT_ORDER`] so the full frozen order exists in exactly one place.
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
            };
        }
        Err(_) => {
            return LoadedFile {
                status: SlotStatus::Unreadable,
                original_chars: 0,
                text: String::new(),
                truncated: false,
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
            };
        }
    };
    let original_chars = raw.chars().count();
    let mut truncated = false;
    let capped = if original_chars > cap {
        truncated = true;
        match raw.char_indices().nth(cap) {
            Some((idx, _)) => &raw[..idx],
            None => &raw[..],
        }
    } else {
        &raw[..]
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
    });
}

/// Build the system prompt (slots 1–5 of the frozen order) from real files.
///
/// Slot texts are joined with one blank line. Missing, empty, unreadable,
/// or invalid-UTF-8 files contribute no text and never fail the build;
/// their slot records say what happened.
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
