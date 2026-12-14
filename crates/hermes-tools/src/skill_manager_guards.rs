//! Write/delete guards for `skill_manage`.
//!
//! PARITY: `tools/skill_manager_guards.py` @ a6d60ed (288 LOC, whole module).
//!
//! Every guard returns `None` when the operation may proceed, else a refusal.
//! Origin-owned state (`_find_skill`, `_skills_dir`) is reached lazily via
//! `tools.skill_manager_tool` upstream so test patches keep working; the Rust
//! port takes those lookups as explicit inputs (see PORT SEAMS).
//!
//! PORT SEAMS (documented divergences, same names as upstream):
//! - `_is_background_review` fail-closed on lookup failure has no analog:
//!   `crate::skill_provenance::is_background_review` is infallible, so the
//!   `except -> True` arm cannot trigger (same inputs give same verdicts).
//! - `_resolved_roots` / `_containing_skills_root` / `_validate_delete_target`
//!   take `skills_dirs: &[PathBuf]` (the `get_all_skills_dirs()` roots) and,
//!   for containment, `local_dir` (the `_skills_dir()` fallback) instead of
//!   lazy imports. Unresolvable roots are skipped (`suppress(OSError)`).
//! - `_is_path_redirect` covers symlinks only. Windows `is_junction` has no
//!   `std` analog; the refusal text still names symlink/junction.
//! - `_is_pinned` / `_pinned_guard` take `essential: bool` (`hermes-agent`
//!   membership) and `pinned: Option<bool>` (`None` = unreadable sidecar,
//!   fail-open per upstream) instead of lazy imports.
//! - `_background_review_delete_guard` takes [`DeleteGuardInputs`] (pinned,
//!   external, protected/hub/bundled, usage record) instead of lazy
//!   `skill_usage` / `skill_utils` imports. `is_external: None` (lookup
//!   failure) is treated as non-external per upstream debug-continue.
//!   `usage: Err` maps to the ownership-unverifiable refusal; `Ok(None)`
//!   maps to "no usage record". `created_by` detail uses Python `!r` shape
//!   (`'x'` / `None`).
//! - `_locked_guard` takes `find_skill_dir_name` plus an `is_locked` closure
//!   instead of lazy imports. Lookup failure fails closed for background
//!   reviews and open for foreground turns, per upstream. [`skill_refusal`]
//!   text is ported 1:1 from `tools/skill_lock.py` @ a6d60ed.
//! - `_background_review_preflight` is a pure decision table over a
//!   precomputed `locked` refusal, `existing_skill_dir` presence, and
//!   [`DeleteGuardInputs`]; `_find_skill` wiring belongs to the unported
//!   `skill_manager_tool`.
//! - Read marks use a thread-local set (crate convention, see
//!   `skill_provenance`) instead of `ContextVar`. `reset` installs a fresh
//!   empty set; copied-context sharing across threads requires same-thread
//!   sequencing (the guard contract — same-context mark authorizes
//!   same-context write — is preserved).
//! - [`GuardRefusal::to_json`] mirrors the upstream dict shape
//!   (`success: false`, `error`, plus only-true `_read_before_write_required`
//!   / `_locked` / `_fail_closed`).

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Skills that can never be deleted (the agent's own operating manual).
///
/// PARITY: `agent.skill_utils.ESSENTIAL_SKILLS` (`frozenset({"hermes-agent"})`)
/// as consumed by `_pinned_guard`.
pub const ESSENTIAL_SKILLS: &[&str] = &["hermes-agent"];

/// True when `name` is an essential skill.
pub fn is_essential(name: &str) -> bool {
    ESSENTIAL_SKILLS.contains(&name)
}

/// Refusal for a blocked `skill_manage` guard.
///
/// PARITY: `_refusal(message, **extra)` — always `success: false` plus the
/// message and only-true extra flags.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuardRefusal {
    /// Human/model-facing refusal text.
    pub error: String,
    /// Upstream `_read_before_write_required` extra.
    pub read_before_write_required: bool,
    /// Upstream `_locked` extra.
    pub locked: bool,
    /// Upstream `_fail_closed` extra.
    pub fail_closed: bool,
}

impl GuardRefusal {
    /// Plain refusal with no extras.
    pub fn new(error: String) -> Self {
        Self {
            error,
            read_before_write_required: false,
            locked: false,
            fail_closed: false,
        }
    }

    /// Upstream dict shape: `{"success": false, "error": ..., ...flags}`.
    /// Flags appear only when true, matching `**extra` in `_refusal`.
    pub fn to_json(&self) -> serde_json::Value {
        let mut map = serde_json::Map::new();
        map.insert(
            "success".to_string(),
            serde_json::Value::Bool(false),
        );
        map.insert(
            "error".to_string(),
            serde_json::Value::String(self.error.clone()),
        );
        if self.read_before_write_required {
            map.insert(
                "_read_before_write_required".to_string(),
                serde_json::Value::Bool(true),
            );
        }
        if self.locked {
            map.insert("_locked".to_string(), serde_json::Value::Bool(true));
        }
        if self.fail_closed {
            map.insert(
                "_fail_closed".to_string(),
                serde_json::Value::Bool(true),
            );
        }
        serde_json::Value::Object(map)
    }
}

/// Build a plain refusal.
///
/// PARITY: `_refusal(message)`.
pub fn refusal(message: &str) -> GuardRefusal {
    GuardRefusal::new(message.to_string())
}

/// `str(path.resolve())`, falling back to `str(path)`.
///
/// PARITY: `_resolved_str`.
pub fn resolved_str(path: &Path) -> String {
    std::fs::canonicalize(path)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| path.to_string_lossy().into_owned())
}

thread_local! {
    static READ_MARKS: RefCell<Option<HashSet<String>>> = const { RefCell::new(None) };
}

/// Record that the active background-review fork has read a skill file.
///
/// No-op outside the background review.
/// PARITY: `mark_background_review_skill_read`.
pub fn mark_background_review_skill_read(path: &Path) {
    if !crate::skill_provenance::is_background_review() {
        return;
    }
    READ_MARKS.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.is_none() {
            *slot = Some(HashSet::new());
        }
        if let Some(set) = slot.as_mut() {
            set.insert(resolved_str(path));
        }
    });
}

/// True when the current review context has marked `path` as read.
///
/// PARITY: `_background_review_has_read`.
pub fn background_review_has_read(path: &Path) -> bool {
    READ_MARKS.with(|slot| {
        slot.borrow()
            .as_ref()
            .map(|set| set.contains(&resolved_str(path)))
            .unwrap_or(false)
    })
}

/// Start a fresh, isolated read set for the current review context.
///
/// PARITY: `_reset_background_review_read_marks`.
pub fn reset_background_review_read_marks() {
    READ_MARKS.with(|slot| {
        *slot.borrow_mut() = Some(HashSet::new());
    });
}

/// `(resolved skill_path, [(root, resolved_root), ...])` over resolvable roots.
///
/// PARITY: `_resolved_roots(skill_path)` with `skills_dirs` standing in for
/// `get_all_skills_dirs()`. Unresolvable roots are skipped.
pub fn resolved_roots(
    skill_path: &Path,
    skills_dirs: &[PathBuf],
) -> (PathBuf, Vec<(PathBuf, PathBuf)>) {
    let resolved =
        std::fs::canonicalize(skill_path).unwrap_or_else(|_| skill_path.to_path_buf());
    let mut roots = Vec::new();
    for root in skills_dirs {
        if let Ok(r) = std::fs::canonicalize(root) {
            roots.push((root.clone(), r));
        }
    }
    (resolved, roots)
}

/// Skills root containing `skill_path`; `local_dir` when none matches.
///
/// PARITY: `_containing_skills_root`.
pub fn containing_skills_root(
    skill_path: &Path,
    skills_dirs: &[PathBuf],
    local_dir: &Path,
) -> PathBuf {
    let (resolved, roots) = resolved_roots(skill_path, skills_dirs);
    for (root, resolved_root) in &roots {
        if resolved.starts_with(resolved_root) {
            return root.clone();
        }
    }
    local_dir.to_path_buf()
}

/// Symlink (or junction) check — either lets a poisoned tree redirect rmtree.
///
/// PARITY: `_is_path_redirect`. Junction detection has no `std` analog;
/// symlinks are refused with the same symlink/junction text.
pub fn is_path_redirect(path: &Path) -> bool {
    path.symlink_metadata()
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
}

/// Last-line guard before rmtree.
///
/// PARITY: `_validate_delete_target`. Returns the refusal message, or `None`
/// when `skill_dir` resolves strictly inside one of `skills_dirs` without
/// resolving to a root itself.
pub fn validate_delete_target(skill_dir: &Path, skills_dirs: &[PathBuf]) -> Option<String> {
    if is_path_redirect(skill_dir) {
        return Some(format!(
            "Refusing to delete '{}': the skill directory is a symlink/junction. Remove the link target manually if intended.",
            skill_dir.display()
        ));
    }
    if let Err(err) = std::fs::canonicalize(skill_dir) {
        return Some(format!(
            "Refusing to delete '{}': could not resolve path ({}).",
            skill_dir.display(),
            err
        ));
    }
    let (resolved, roots) = resolved_roots(skill_dir, skills_dirs);
    for (_, resolved_root) in &roots {
        if resolved == *resolved_root {
            return Some(format!(
                "Refusing to delete '{}': resolves to the skills root itself, which would remove every installed skill.",
                skill_dir.display()
            ));
        }
        if resolved.starts_with(resolved_root) {
            return None;
        }
    }
    Some(format!(
        "Refusing to delete '{}': path does not resolve inside any known skills root.",
        skill_dir.display()
    ))
}

/// Refusal message when `name` is pinned or essential, else `None`.
///
/// `essential` is `ESSENTIAL_SKILLS` membership; `pinned` is the
/// `_is_pinned` verdict (`None` = unreadable sidecar, fail-open).
/// PARITY: `_pinned_guard`.
pub fn pinned_guard(name: &str, essential: bool, pinned: Option<bool>) -> Option<String> {
    if essential {
        return Some(format!(
            "Skill '{name}' is essential to Hermes (the agent's own operating manual referenced by the system prompt) and cannot be deleted. Patches and edits are still allowed."
        ));
    }
    if pinned == Some(true) {
        return Some(format!(
            "Skill '{name}' is pinned and cannot be deleted by skill_manage. Ask the user to run `hermes curator unpin {name}` if they want to delete it. Patches and edits are allowed on pinned skills; only deletion is blocked."
        ));
    }
    None
}

/// Minimal usage record for the curator-management check.
///
/// PARITY: the `created_by` / `agent_created` fields consumed by
/// `skill_usage._is_curator_managed_record`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageRecord {
    /// `created_by` marker (`None` = missing/null).
    pub created_by: Option<String>,
    /// Legacy `agent_created: true` opt-in.
    pub agent_created: bool,
}

/// Inputs for [`background_review_delete_guard`] (lazy upstream imports
/// resolved by the caller).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeleteGuardInputs {
    /// `_is_pinned` verdict (`None` = unreadable, treated as unpinned).
    pub pinned: Option<bool>,
    /// `is_external_skill_path(skill_dir)` (`None` = lookup failure,
    /// treated as non-external per upstream debug-continue).
    pub is_external: Option<bool>,
    /// `is_protected_builtin(name)`.
    pub protected_builtin: bool,
    /// `is_hub_installed(name)`.
    pub hub_installed: bool,
    /// `is_bundled(name)`.
    pub bundled: bool,
    /// `load_usage().get(name)`: `Err` = unreadable sidecar (fail-closed),
    /// `Ok(None)` = no usage record, `Ok(Some(_))` = stored record.
    pub usage: Result<Option<UsageRecord>, ()>,
}

/// True when the record opts into curator management.
///
/// PARITY: `skill_usage._is_curator_managed_record`.
pub fn is_curator_managed_record(record: Option<&UsageRecord>) -> bool {
    match record {
        Some(r) => r.created_by.as_deref() == Some("agent") || r.agent_created,
        None => false,
    }
}

/// Refuse autonomous deletes of anything but curator-owned sediment.
///
/// PARITY: `_background_review_delete_guard`.
pub fn background_review_delete_guard(
    name: &str,
    inputs: &DeleteGuardInputs,
) -> Option<GuardRefusal> {
    if !crate::skill_provenance::is_background_review() {
        return None;
    }
    let refuse = "Refusing background curator delete for";
    if inputs.pinned == Some(true) {
        return Some(GuardRefusal::new(format!(
            "{refuse} pinned skill '{name}': pinned skills are off-limits to autonomous maintenance. Ask the user to run `hermes curator unpin {name}` if they want it changed."
        )));
    }
    if inputs.is_external == Some(true) {
        return Some(GuardRefusal::new(format!(
            "{refuse} skill '{name}': the skill lives in skills.external_dirs, which are externally owned and read-only to autonomous curation."
        )));
    }
    if inputs.protected_builtin {
        return Some(GuardRefusal::new(format!(
            "{refuse} protected built-in skill '{name}'."
        )));
    }
    if inputs.hub_installed {
        return Some(GuardRefusal::new(format!(
            "{refuse} hub-installed skill '{name}'."
        )));
    }
    if inputs.bundled {
        return Some(GuardRefusal::new(format!(
            "{refuse} bundled skill '{name}'."
        )));
    }
    match &inputs.usage {
        Err(()) => Some(GuardRefusal::new(format!(
            "{refuse} skill '{name}': agent ownership could not be verified because the provenance record is unavailable or unreadable."
        ))),
        Ok(None) => Some(GuardRefusal::new(format!(
            "{refuse} skill '{name}': the skill is not curator-managed (no usage record). Only curator-managed skills may be archived autonomously. Run `hermes curator adopt {name}` to opt it in."
        ))),
        Ok(Some(rec)) if !is_curator_managed_record(Some(rec)) => {
            let detail = match &rec.created_by {
                Some(v) => format!("created_by='{v}'"),
                None => "created_by=None".to_string(),
            };
            Some(GuardRefusal::new(format!(
                "{refuse} skill '{name}': the skill is not curator-managed ({detail}). Only curator-managed skills may be archived autonomously. Run `hermes curator adopt {name}` to opt it in."
            )))
        }
        Ok(Some(_)) => None,
    }
}

/// Require review forks to load the exact target before mutating it.
///
/// PARITY: `_background_review_read_before_write_guard`.
pub fn background_review_read_before_write_guard(
    name: &str,
    target: &Path,
    action: &str,
    file_label: &str,
) -> Option<GuardRefusal> {
    if !crate::skill_provenance::is_background_review() || background_review_has_read(target) {
        return None;
    }
    Some(GuardRefusal {
        error: format!(
            "Refusing background curator {action} for skill '{name}': the current {file_label} content has not been loaded in this review turn. Call skill_view(name) for SKILL.md, or skill_view(name, file_path=...) for a supporting file, then retry the write using the content just returned."
        ),
        read_before_write_required: true,
        locked: false,
        fail_closed: false,
    })
}

/// User lock refusal for `name`.
///
/// PARITY: `tools.skill_lock.skill_refusal` @ a6d60ed.
pub fn skill_refusal(name: &str) -> String {
    format!(
        "Skill '{name}' is locked by the user, so the agent cannot change it: skill_manage, write_file, patch and terminal all refuse. Don't retry or work around it (no copying it under another name); tell the user what you would change. They can unlock it with `hermes curator unlock {name}` or the lock switch in Desktop."
    )
}

/// Refuse every mutating `skill_manage` action on a user-locked skill.
///
/// `find_skill_dir_name` is `_find_skill(name)` mapped to
/// `existing["path"].name` (`Ok(None)` = not found, `Err` = lookup failure);
/// `is_locked` is `skill_usage.is_locked` (may fail on corrupt sidecar).
/// PARITY: `_locked_guard`.
pub fn locked_guard(
    name: &str,
    action: &str,
    find_skill_dir_name: Result<Option<String>, ()>,
    is_locked: &dyn Fn(&str) -> Result<bool, ()>,
) -> Option<GuardRefusal> {
    if action == "create" || name.is_empty() {
        return None;
    }
    let outcome: Result<Option<String>, ()> = (|| {
        let found = find_skill_dir_name?;
        let mut candidates: Vec<String> = Vec::new();
        candidates.push(name.to_string());
        if let Some(base) = Path::new(name)
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
        {
            if !candidates.contains(&base) {
                candidates.push(base);
            }
        }
        if let Some(dir_name) = found {
            if !candidates.contains(&dir_name) {
                candidates.push(dir_name);
            }
        }
        for candidate in &candidates {
            if is_locked(candidate)? {
                return Ok(Some(candidate.clone()));
            }
        }
        Ok(None)
    })();
    match outcome {
        Ok(Some(locked_name)) => {
            let text = skill_refusal(&locked_name);
            Some(GuardRefusal {
                error: format!("Refusing {action}: {text}"),
                read_before_write_required: false,
                locked: true,
                fail_closed: false,
            })
        }
        Ok(None) => None,
        Err(()) => {
            if !crate::skill_provenance::is_background_review() {
                None
            } else {
                Some(GuardRefusal {
                    error: format!(
                        "Refusing {action} for skill '{name}': its lock state could not be verified because the skills/.usage.json sidecar is unreadable. Leave the skill alone and tell the user; they can repair the sidecar or move it aside."
                    ),
                    read_before_write_required: false,
                    locked: true,
                    fail_closed: false,
                })
            }
        }
    }
}

/// Guards on the bare action/name for single-op and batch paths.
///
/// Takes the precomputed `locked` refusal and `existing_skill_dir` presence;
/// the ownership delete guard runs only for `delete` with an existing skill.
/// PARITY: `_background_review_preflight`.
pub fn background_review_preflight(
    action: &str,
    name: &str,
    locked: Option<GuardRefusal>,
    existing_skill_dir: Option<&Path>,
    delete_inputs: &DeleteGuardInputs,
) -> Option<GuardRefusal> {
    if locked.is_some() {
        return locked;
    }
    if action != "delete" {
        return None;
    }
    if existing_skill_dir.is_none() {
        return None;
    }
    background_review_delete_guard(name, delete_inputs)
}

/// Fail closed on unverified deletes during the curator consolidation pass.
///
/// PARITY: `_curator_consolidation_delete_guard`.
pub fn curator_consolidation_delete_guard(
    name: &str,
    absorbed_into: Option<&str>,
) -> Option<GuardRefusal> {
    if !crate::skill_provenance::is_background_review() {
        return None;
    }
    if let Some(target) = absorbed_into {
        if !target.trim().is_empty() {
            return None;
        }
    }
    Some(GuardRefusal {
        error: format!(
            "Refusing background curator delete of skill '{name}': the consolidation pass may only archive a skill it has absorbed into an umbrella. Pass absorbed_into=<umbrella> (the umbrella must already exist) to record a verified consolidation. Pruning a skill with no forwarding target is not permitted here \u{2014} the deterministic inactivity prune handles staleness archival separately. Keeping '{name}' active."
        ),
        read_before_write_required: false,
        locked: false,
        fail_closed: true,
    })
}
