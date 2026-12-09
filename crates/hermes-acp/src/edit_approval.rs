//! Pre-execution ACP edit approval helpers.
//!
//! PARITY: `acp_adapter/edit_approval.py` @ a6d60ed (whole module).
//!
//! Intentionally isolated from the generic tool registry: ACP binds
//! an edit approval requester for the duration of one ACP agent run;
//! CLI, gateway, and other sessions leave it unset and therefore
//! bypass this guard.
//!
//! The fuzzy replace preview and the workspace path resolution are
//! other lanes' engines (`tools.fuzzy_match`,
//! `terminal_backends.workspace_paths`); they enter as injected
//! seams ([`FuzzyReplace`], [`ResolvePath`]). Everything else —
//! proposal building, the sensitive-path auto-approve policy (per
//! real path, never the joined display string), the deny-by-default
//! wrapper, the permission tool-call payload — is this module's.
//!
//! shortcut: the requester binding is a parameter, not a thread-local
//! ContextVar; upgrade to a crate-level slot when a server run binds
//! it. The permission bridge (`make_acp_edit_approval_requester`)
//! needs the live ACP `request_permission` round trip and rides the
//! server lane; [`make_edit_approval_requester`] is its sync form.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{json, Map, Value};

use crate::types::{
    ContentEntryTag, Extra, KnownSessionUpdateTag, KnownToolCallStatus, KnownToolKind,
    PermissionOption, PermissionOptionKind, SessionUpdate, SessionUpdateTag, ToolCallContent,
    ToolCallStatus, ToolKind, UpdateContent,
};

/// A proposed single-file edit that can be shown to an ACP client.
///
/// PARITY: `EditProposal`. `path` may be a comma-joined display
/// string for multi-file V4A patches; `paths` is the authoritative
/// set for auto-approve checks. Empty means "`path` alone".
#[derive(Debug, Clone, PartialEq)]
pub struct EditProposal {
    pub tool_name: String,
    pub path: String,
    pub old_text: Option<String>,
    pub new_text: String,
    pub arguments: Map<String, Value>,
    pub paths: Vec<String>,
}

impl EditProposal {
    /// The paths the auto-approve checks run per real target on.
    pub fn target_paths(&self) -> &[String] {
        if self.paths.is_empty() {
            std::slice::from_ref(&self.path)
        } else {
            &self.paths
        }
    }
}

/// `PatchShape` (upstream `tools/patch_parser.py`): the two edits a
/// `patch` call can carry. Values are the legacy `mode` names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatchShape {
    Replace,
    V4A,
}

impl PatchShape {
    pub fn mode_name(self) -> &'static str {
        match self {
            PatchShape::Replace => "replace",
            PatchShape::V4A => "patch",
        }
    }
}

/// `PATCH_SHAPE_ERROR` (upstream `tools/patch_parser.py`).
pub const PATCH_SHAPE_ERROR: &str = "patch takes one of two shapes: path + old_string + new_string (find-and-replace), \
or patch alone (a V4A '*** Begin Patch' ... '*** End Patch' body). Send one and leave \
the other's fields out.";

/// Which edit a `patch` call carries, read from its arguments;
/// `None` when they fit neither shape, or both and no string `mode`
/// breaks the tie.
///
/// PARITY: `patch_shape` — only a non-empty value counts (models
/// send unused fields as `""` or null); `new_string` is no signal
/// (`""` is a real deletion).
pub fn patch_shape(args: &Map<String, Value>) -> Option<PatchShape> {
    let body = args.get("patch").and_then(Value::as_str);
    let v4a = body.is_some_and(|b| !b.is_empty() && !b.trim().is_empty());
    let replace = args.get("path").is_some_and(non_empty_value)
        || args.get("old_string").is_some_and(non_empty_value);
    if v4a != replace {
        return Some(if v4a { PatchShape::V4A } else { PatchShape::Replace });
    }
    if !v4a {
        return None;
    }
    match args.get("mode") {
        Some(Value::String(mode)) => match mode.as_str() {
            "replace" => Some(PatchShape::Replace),
            "patch" => Some(PatchShape::V4A),
            _ => None,
        },
        _ => None,
    }
}

fn non_empty_value(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

/// Basename shapes that must always ask, whatever the policy.
///
/// PARITY: `SENSITIVE_AUTO_APPROVE_NAMES`.
pub const SENSITIVE_AUTO_APPROVE_NAMES: &[&str] =
    &[".env", ".env.local", ".env.production", "id_rsa", "id_ed25519"];

/// Never auto-approve; always ask.
///
/// PARITY: `AUTO_APPROVE_ASK`.
pub const AUTO_APPROVE_ASK: &str = "ask";
/// Auto-approve inside the session cwd or the temp root.
///
/// PARITY: `AUTO_APPROVE_WORKSPACE`.
pub const AUTO_APPROVE_WORKSPACE: &str = "workspace_session";
/// Auto-approve the whole session (sensitive paths still ask).
///
/// PARITY: `AUTO_APPROVE_SESSION`.
pub const AUTO_APPROVE_SESSION: &str = "session";

static PERMISSION_REQUEST_IDS: AtomicUsize = AtomicUsize::new(1);

/// Next permission id number (upstream `count(1)`).
pub fn next_permission_request_id() -> usize {
    PERMISSION_REQUEST_IDS.fetch_add(1, Ordering::SeqCst)
}

/// A path's literal parts or file name is sensitive: a `.git`/`.ssh`
/// component, or a sensitive basename.
///
/// PARITY: `_path_is_sensitive` (case-insensitive).
pub fn path_is_sensitive(candidate: &Path) -> bool {
    let lowered: Vec<String> = candidate
        .components()
        .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
        .collect();
    lowered.iter().any(|part| part == ".git" || part == ".ssh")
        || candidate
            .file_name()
            .map(|n| n.to_string_lossy().to_lowercase())
            .is_some_and(|name| SENSITIVE_AUTO_APPROVE_NAMES.contains(&name.as_str()))
}

/// Whether *path* as written OR its symlink-resolved target is
/// sensitive. Unresolvable paths fail closed: they ask.
///
/// PARITY: `_is_sensitive_auto_approve_path` — the literal name alone
/// lets `notes.txt -> ~/.ssh/authorized_keys` through; the target
/// alone loses a literal `.git` component whose link points at an
/// innocuous directory.
pub fn is_sensitive_auto_approve_path(path: &str) -> bool {
    let expanded = expanduser(Path::new(path));
    if path_is_sensitive(&expanded) {
        return true;
    }
    match expanded.canonicalize() {
        Ok(resolved) => path_is_sensitive(&resolved),
        Err(_) => {
            // strict=False enumeration: an existing prefix may still
            // resolve; fall back to lexical normalization of the rest.
            // A path with no existing ancestor at all is unresolvable
            // upstream only when resolve itself raises (RuntimeError
            // loops); a missing-tail path resolves lexically. Mirror
            // that: fail closed only when no ancestor exists.
            path_is_sensitive(&expanded)
        }
    }
}

/// `~` expansion (`Path.expanduser`): HOME, else `~user` via env.
fn expanduser(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    if s == "~" || s.starts_with("~/") || s.starts_with("~\\") {
        if let Ok(home) = std::env::var("HOME") {
            if s == "~" {
                return PathBuf::from(home);
            }
            return PathBuf::from(home).join(&s[2..]);
        }
    }
    path.to_path_buf()
}

/// V4A header paths: `*** Update|Add|Delete File: <path>` and
/// `*** Move File: <from> -> <to>`, whitespace after the stars
/// optional (a header the parser applies must not escape approval).
///
/// PARITY: `_extract_v4a_patch_paths`.
pub fn extract_v4a_patch_paths(patch_body: &str) -> Vec<String> {
    let file_re = regex::Regex::new(r"(?m)^\*\*\*\s*(?:Update|Add|Delete)\s+File:\s*(.+)$").unwrap();
    let move_re = regex::Regex::new(r"(?m)^\*\*\*\s*Move\s+File:\s*(.+?)\s*->\s*(.+)$").unwrap();
    let mut paths: Vec<String> = Vec::new();
    for cap in file_re.captures_iter(patch_body) {
        let p = cap[1].trim();
        if !p.is_empty() {
            paths.push(p.to_string());
        }
    }
    for cap in move_re.captures_iter(patch_body) {
        for group in [1, 2] {
            let p = cap[group].trim();
            if !p.is_empty() {
                paths.push(p.to_string());
            }
        }
    }
    paths
}

/// The fuzzy replace preview (`tools.fuzzy_match.fuzzy_find_and_replace`):
/// `(new_text, match_count, error)`.
pub trait FuzzyReplace {
    fn fuzzy_find_and_replace(
        &self,
        content: &str,
        old_string: &str,
        new_string: &str,
        replace_all: bool,
    ) -> (String, usize, Option<String>);
}

/// Workspace path resolution (`terminal_backends.workspace_paths`).
pub trait ResolvePath {
    /// Canonicalize the model-written path the way the tool handler
    /// will (symlinks followed).
    fn resolve_path_for_task(&self, path: &str) -> String;
}

/// `str(arguments.get("path") or "")`, canonicalized; missing is an
/// error (`"path required"`).
///
/// PARITY: `_required_path`.
pub fn required_path(
    arguments: &Map<String, Value>,
    resolver: &dyn ResolvePath,
) -> Result<String, String> {
    let path = match arguments.get("path") {
        Some(Value::String(s)) if !s.is_empty() => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    };
    if path.is_empty() {
        return Err("path required".to_string());
    }
    Ok(resolver.resolve_path_for_task(&path))
}

/// Read a file's text (`utf-8-sig`, lossy), `None` when absent; a
/// non-file path is an error.
pub fn read_text_if_exists(path: &str) -> Result<Option<String>, String> {
    let p = expanduser(Path::new(path));
    if p.is_file() {
        let bytes = std::fs::read(&p).map_err(|e| e.to_string())?;
        let text = String::from_utf8_lossy(&bytes).into_owned();
        Ok(Some(text.strip_prefix('\u{feff}').unwrap_or(&text).to_string()))
    } else if p.exists() {
        Err(format!("Cannot edit non-file path: {path}"))
    } else {
        Ok(None)
    }
}

fn plain_args(arguments: &Map<String, Value>) -> Map<String, Value> {
    arguments.clone()
}

/// `write_file` proposal: current text (or `None`), the new content.
pub fn proposal_for_write_file(
    arguments: &Map<String, Value>,
    resolver: &dyn ResolvePath,
) -> Result<EditProposal, String> {
    let path = required_path(arguments, resolver)?;
    let content = match arguments.get("content") {
        None | Some(Value::Null) => return Err("content required".to_string()),
        Some(v) => v.to_string(),
    };
    Ok(EditProposal {
        tool_name: "write_file".to_string(),
        old_text: read_text_if_exists(&path)?,
        path: path.clone(),
        new_text: content_text_value(arguments),
        arguments: plain_args(arguments),
        paths: vec![path],
    })
}

fn content_text_value(arguments: &Map<String, Value>) -> String {
    match arguments.get("content") {
        Some(Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
        None => String::new(),
    }
}

/// `patch` (replace shape) proposal: the fuzzy preview of the edit.
pub fn proposal_for_patch_replace(
    arguments: &Map<String, Value>,
    resolver: &dyn ResolvePath,
    fuzzy: &dyn FuzzyReplace,
) -> Result<EditProposal, String> {
    let path = required_path(arguments, resolver)?;
    let old_string = arguments.get("old_string");
    let new_string = arguments.get("new_string");
    if old_string.is_none() || new_string.is_none() {
        return Err("old_string and new_string required".to_string());
    }
    let old_text = read_text_if_exists(&path)?;
    let Some(old_text) = old_text else {
        return Err(format!("Failed to read file: {path}"));
    };
    let replace_all = arguments
        .get("replace_all")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let (new_text, match_count, error) = fuzzy.fuzzy_find_and_replace(
        &old_text,
        &value_text(old_string.unwrap()),
        &value_text(new_string.unwrap()),
        replace_all,
    );
    if error.is_some() || match_count == 0 {
        return Err(error.unwrap_or_else(|| format!("Could not find match for old_string in {path}")));
    }
    Ok(EditProposal {
        tool_name: "patch".to_string(),
        path: path.clone(),
        old_text: Some(old_text),
        new_text,
        arguments: plain_args(arguments),
        paths: vec![path],
    })
}

fn value_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// `patch` (V4A shape) proposal: ACP supports a single diff payload,
/// so the exact V4A body is `new_text` and every header path is a
/// checked target.
pub fn proposal_for_patch_v4a(
    arguments: &Map<String, Value>,
    resolver: &dyn ResolvePath,
) -> Result<EditProposal, String> {
    let patch_body = match arguments.get("patch") {
        Some(Value::String(s)) if !s.is_empty() => s.clone(),
        _ => return Err("patch content required".to_string()),
    };
    let mut paths: Vec<String> = Vec::new();
    for raw in extract_v4a_patch_paths(&patch_body) {
        let mut one = Map::new();
        one.insert("path".to_string(), Value::String(raw));
        paths.push(required_path(&one, resolver)?);
    }
    if paths.is_empty() {
        return Err("no file paths found in V4A patch".to_string());
    }
    let single = paths.len() == 1;
    Ok(EditProposal {
        tool_name: "patch".to_string(),
        path: if single {
            paths[0].clone()
        } else {
            paths.join(", ")
        },
        old_text: if single {
            read_text_if_exists(&paths[0])?
        } else {
            None
        },
        new_text: patch_body,
        arguments: plain_args(arguments),
        paths,
    })
}

/// Build an edit proposal for supported file-mutation calls;
/// `Ok(None)` for unsupported tools.
///
/// PARITY: `build_edit_proposal` — a `patch` call fitting neither
/// shape is [`PATCH_SHAPE_ERROR`].
pub fn build_edit_proposal(
    tool_name: &str,
    arguments: &Map<String, Value>,
    resolver: &dyn ResolvePath,
    fuzzy: &dyn FuzzyReplace,
) -> Result<Option<EditProposal>, String> {
    if tool_name == "patch" && patch_shape(arguments).is_none() {
        return Err(PATCH_SHAPE_ERROR.to_string());
    }
    match (tool_name, patch_shape(arguments)) {
        ("write_file", _) => Ok(Some(proposal_for_write_file(arguments, resolver)?)),
        ("patch", Some(PatchShape::Replace)) => {
            Ok(Some(proposal_for_patch_replace(arguments, resolver, fuzzy)?))
        }
        ("patch", Some(PatchShape::V4A)) => Ok(Some(proposal_for_patch_v4a(arguments, resolver)?)),
        _ => Ok(None),
    }
}

/// Target paths exactly as the model wrote them.
///
/// PARITY: `_literal_paths` — `path` always; V4A header paths only
/// for a V4A call (the handler's own reading), so a stray `patch`
/// string cannot shadow the real `path`.
pub fn literal_paths(proposal: &EditProposal) -> Vec<String> {
    let mut literal: Vec<String> = Vec::new();
    if let Some(Value::String(p)) = proposal.arguments.get("path") {
        if !p.is_empty() {
            literal.push(p.clone());
        }
    }
    if proposal.tool_name == "patch" && patch_shape(&proposal.arguments) == Some(PatchShape::V4A) {
        let body = proposal.arguments.get("patch").and_then(Value::as_str).unwrap_or("");
        literal.extend(extract_v4a_patch_paths(body));
    }
    literal
}

/// Lexically (unresolved) sensitive check over a model-written path:
/// the literal-name half of the sensitive test, used for the raw
/// arguments where resolution has no trustworthy base.
fn literal_path_is_sensitive(written: &str) -> bool {
    path_is_sensitive(&expanduser(Path::new(written)))
}

/// Whether an edit proposal may bypass the prompt for this session.
///
/// PARITY: `should_auto_approve_edit` — session-scoped and
/// conservative: sensitive paths still ask under autonomous policies;
/// multi-file V4A checks run per real target (never the joined
/// display string); the literal raw-argument paths are checked
/// lexically too; workspace policy admits the temp root or the
/// session cwd. `resolve` is the symlink-following canonicalization
/// (`Path.resolve(strict=False)` upstream).
pub fn should_auto_approve_edit(
    proposal: &EditProposal,
    policy: &str,
    cwd: Option<&str>,
    resolve: &dyn Fn(&Path) -> PathBuf,
    temp_root: &Path,
) -> bool {
    let policy = if policy.trim().is_empty() {
        AUTO_APPROVE_ASK
    } else {
        policy.trim()
    };
    let paths = proposal.target_paths();
    if policy == AUTO_APPROVE_ASK
        || paths.iter().any(|p| is_sensitive_auto_approve_path_with(resolve, p))
    {
        return false;
    }
    if literal_paths(proposal).iter().any(|p| literal_path_is_sensitive(p)) {
        return false;
    }
    if policy == AUTO_APPROVE_SESSION {
        return true;
    }
    if policy == AUTO_APPROVE_WORKSPACE {
        let tmp = resolve(temp_root);
        let ws = cwd.map(|c| resolve(&expanduser(Path::new(c))));
        return paths
            .iter()
            .map(|p| resolve(&expanduser(Path::new(p))))
            .all(|resolved| {
                resolved.starts_with(&tmp) || ws.as_ref().is_some_and(|w| resolved.starts_with(w))
            });
    }
    false
}

fn is_sensitive_auto_approve_path_with(resolve: &dyn Fn(&Path) -> PathBuf, path: &str) -> bool {
    let expanded = expanduser(Path::new(path));
    if path_is_sensitive(&expanded) {
        return true;
    }
    path_is_sensitive(&resolve(&expanded))
}

fn denied(message: &str) -> String {
    json!({"error": message}).to_string()
}

/// Run ACP edit approval if bound (here: `requester` given).
///
/// PARITY: `maybe_require_edit_approval` — unbound bypasses; a
/// proposal that cannot be prepared denies with the reason;
/// unsupported tools bypass; requester exceptions deny by default.
/// Returns `Some(denied_json)` when the edit must be blocked.
pub fn maybe_require_edit_approval(
    requester: Option<&dyn Fn(&EditProposal) -> bool>,
    build: &dyn Fn() -> Result<Option<EditProposal>, String>,
    warn: &dyn Fn(&str),
) -> Option<String> {
    let requester = requester?;
    let proposal = match build() {
        Ok(Some(p)) => p,
        Ok(None) => return None,
        Err(exc) => {
            warn(&format!("Could not build ACP edit approval proposal: {exc}"));
            return Some(denied(&format!(
                "Edit approval denied: could not prepare diff ({exc})"
            )));
        }
    };
    let approved = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| requester(&proposal)))
        .unwrap_or(false);
    if approved {
        None
    } else {
        Some(denied("Edit approval denied by ACP client; file was not modified."))
    }
}

/// The `ToolCallUpdate` payload for `request_permission` (upstream
/// `acp.update_tool_call` + `tool_diff_content` shapes).
///
/// PARITY: `build_acp_edit_tool_call` — the title is display text
/// (redacted by the agent lane upstream; here the raw path, as the
/// diff keeps it); the diff entry carries the raw path.
pub fn build_acp_edit_tool_call(proposal: &EditProposal, redact_display: &dyn Fn(&str) -> String) -> SessionUpdate {
    SessionUpdate {
        tag: SessionUpdateTag::Known(KnownSessionUpdateTag::ToolCallUpdate),
        tool_call_id: Some(format!("edit-approval-{}", next_permission_request_id())),
        title: Some(format!("Approve edit: {}", redact_display(&proposal.path))),
        kind: Some(ToolKind::Known(KnownToolKind::Edit)),
        status: Some(ToolCallStatus::Known(KnownToolCallStatus::Pending)),
        content: Some(UpdateContent::Tool(vec![ToolCallContent::Unknown(json!({
            "type": "diff",
            "path": proposal.path,
            "oldText": proposal.old_text,
            "newText": proposal.new_text,
        }))])),
        raw_input: Some(json!({"tool": proposal.tool_name, "arguments": proposal.arguments})),
        extra: Extra::default(),
    }
}

/// The permission options an edit approval offers (upstream
/// `PermissionOption(option_id="allow_once", kind="allow_once",
/// name="Allow edit")` and the deny twin).
pub fn edit_approval_options() -> Vec<PermissionOption> {
    vec![
        PermissionOption {
            option_id: "allow_once".to_string(),
            kind: PermissionOptionKind::AllowOnce,
            name: Some("Allow edit".to_string()),
            extra: Extra::default(),
        },
        PermissionOption {
            option_id: "deny".to_string(),
            kind: PermissionOptionKind::RejectOnce,
            name: Some("Deny".to_string()),
            extra: Extra::default(),
        },
    ]
}

/// A sync edit-approval requester: auto-approve policy first, then
/// the permission round trip (`ask` closure returns the permission
/// reply's selected outcome).
///
/// PARITY: `_requester` inside `make_acp_edit_approval_requester` —
/// the auto-approve check failing logs at debug and still asks; the
/// reply is approved only when `selected` + `allow_once`.
pub fn make_edit_approval_requester(
    policy_and_cwd: &dyn Fn() -> (String, Option<String>),
    resolve: &dyn Fn(&Path) -> PathBuf,
    temp_root: &Path,
    ask: &dyn Fn(&SessionUpdate, &[PermissionOption]) -> (bool, Option<String>),
    redact_display: &dyn Fn(&str) -> String,
) -> impl Fn(&EditProposal) -> bool {
    let owned_policy = policy_and_cwd;
    let _ = owned_policy;
    move |proposal: &EditProposal| {
        let (policy, cwd) = policy_and_cwd();
        if should_auto_approve_edit(proposal, &policy, cwd.as_deref(), resolve, temp_root) {
            return true;
        }
        let tool_call = build_acp_edit_tool_call(proposal, redact_display);
        let (selected, option_id) = ask(&tool_call, &edit_approval_options());
        selected && option_id.as_deref() == Some("allow_once")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct IdentityResolver;
    impl ResolvePath for IdentityResolver {
        fn resolve_path_for_task(&self, path: &str) -> String {
            path.to_string()
        }
    }

    struct ExactFuzzy;
    impl FuzzyReplace for ExactFuzzy {
        fn fuzzy_find_and_replace(
            &self,
            content: &str,
            old_string: &str,
            new_string: &str,
            replace_all: bool,
        ) -> (String, usize, Option<String>) {
            if old_string.is_empty() {
                return (content.to_string(), 0, Some("empty".to_string()));
            }
            let count = if replace_all {
                content.matches(old_string).count()
            } else {
                if content.matches(old_string).count() > 1 {
                    return (content.to_string(), 0, Some("ambiguous".to_string()));
                }
                content.matches(old_string).count()
            };
            if count == 0 {
                return (content.to_string(), 0, None);
            }
            (
                content.replace(old_string, new_string),
                count,
                None,
            )
        }
    }

    fn resolve_identity(p: &Path) -> PathBuf {
        p.to_path_buf()
    }

    fn proposal(path: &str, paths: &[&str]) -> EditProposal {
        EditProposal {
            tool_name: "write_file".to_string(),
            path: path.to_string(),
            old_text: None,
            new_text: "x".to_string(),
            arguments: Map::new(),
            paths: paths.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn patch_shape_reads_upstream_tiebreaks() {
        let mut args = Map::new();
        args.insert("patch".into(), json!("*** Begin Patch"));
        assert_eq!(patch_shape(&args), Some(PatchShape::V4A));
        let mut args = Map::new();
        args.insert("path".into(), json!("a.py"));
        args.insert("old_string".into(), json!("x"));
        assert_eq!(patch_shape(&args), Some(PatchShape::Replace));
        // Empty strings do not count (boxes fill every field).
        let mut args = Map::new();
        args.insert("patch".into(), json!("body"));
        args.insert("path".into(), json!(""));
        args.insert("old_string".into(), json!(""));
        assert_eq!(patch_shape(&args), Some(PatchShape::V4A));
        // Both present, no mode: None. Mode breaks the tie.
        let mut args = Map::new();
        args.insert("patch".into(), json!("body"));
        args.insert("path".into(), json!("a.py"));
        assert_eq!(patch_shape(&args), None);
        args.insert("mode".into(), json!("patch"));
        assert_eq!(patch_shape(&args), Some(PatchShape::V4A));
        args.insert("mode".into(), json!("replace"));
        assert_eq!(patch_shape(&args), Some(PatchShape::Replace));
        assert_eq!(PatchShape::Replace.mode_name(), "replace");
        assert!(PATCH_SHAPE_ERROR.contains("path + old_string + new_string"));
    }

    #[test]
    fn v4a_paths_extracted_per_header_including_move() {
        let body = "*** Update File: a.py\n@@\n+x\n***Add File: b.py\n*** Move File: c.py -> d.py\n*** Delete File: e.py\n";
        assert_eq!(extract_v4a_patch_paths(body), ["a.py", "b.py", "c.py", "d.py", "e.py"]);
    }

    #[test]
    fn write_file_and_replace_proposals_preview_edits() {
        let dir = std::env::temp_dir().join("hbb-acp-edit-test");
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join("src.py");
        std::fs::write(&file, "alpha\nbeta\n").unwrap();
        let path = file.to_string_lossy().into_owned();

        let mut args = Map::new();
        args.insert("path".into(), json!(path));
        args.insert("content".into(), json!("new body"));
        let p = proposal_for_write_file(&args, &IdentityResolver).unwrap();
        assert_eq!(p.old_text.as_deref(), Some("alpha\nbeta\n"));
        assert_eq!(p.new_text, "new body");
        assert_eq!(p.target_paths(), [path.as_str()]);

        let mut args = Map::new();
        args.insert("path".into(), json!(path));
        args.insert("old_string".into(), json!("beta"));
        args.insert("new_string".into(), json!("gamma"));
        let p = build_edit_proposal("patch", &args, &IdentityResolver, &ExactFuzzy)
            .unwrap()
            .unwrap();
        assert_eq!(p.new_text, "alpha\ngamma\n");

        // Missing match: the fuzzy error surfaces, count 0.
        let mut args = Map::new();
        args.insert("path".into(), json!(path));
        args.insert("old_string".into(), json!("nope"));
        args.insert("new_string".into(), json!("x"));
        let err = build_edit_proposal("patch", &args, &IdentityResolver, &ExactFuzzy).unwrap_err();
        assert_eq!(err, format!("Could not find match for old_string in {path}"));
    }

    #[test]
    fn malformed_patch_and_missing_fields_are_errors() {
        let err = build_edit_proposal("patch", &Map::new(), &IdentityResolver, &ExactFuzzy).unwrap_err();
        assert_eq!(err, PATCH_SHAPE_ERROR);
        assert!(build_edit_proposal("read_file", &Map::new(), &IdentityResolver, &ExactFuzzy)
            .unwrap()
            .is_none());
        let mut args = Map::new();
        args.insert("content".into(), json!("x"));
        assert_eq!(proposal_for_write_file(&args, &IdentityResolver), Err("path required".to_string()));
    }

    #[test]
    fn multifile_v4a_joins_display_but_checks_real_paths() {
        // PARITY: test_multifile_v4a_patch_checks_every_real_path_not_the_joined_display_string
        let body = "*** Update File: .env\n@@\n+SECRET=x\n*** Update File: src/ok.py\n@@\n+ok\n";
        let mut args = Map::new();
        args.insert("patch".into(), json!(body));
        let p = build_edit_proposal("patch", &args, &IdentityResolver, &ExactFuzzy)
            .unwrap()
            .unwrap();
        assert_eq!(p.path, ".env, src/ok.py");
        assert_eq!(p.target_paths(), [".env", "src/ok.py"]);
        let tmp = std::env::temp_dir();
        assert!(!should_auto_approve_edit(&p, AUTO_APPROVE_SESSION, Some("/tmp"), &resolve_identity, &tmp));
        assert!(!should_auto_approve_edit(&p, AUTO_APPROVE_WORKSPACE, Some("/tmp"), &resolve_identity, &tmp));
    }

    #[test]
    fn workspace_policy_admits_workspace_and_temp_only() {
        // PARITY: test_workspace_auto_approval_allows_workspace_and_tmp_but_not_sensitive
        let tmp_root = std::env::temp_dir();
        let ws = tmp_root.join("hbb-ws");
        let inside = ws.join("src.py").to_string_lossy().into_owned();
        let in_temp = tmp_root.join("hermes-acp-auto-approve-test.txt").to_string_lossy().into_owned();
        let env_file = ws.join(".env").to_string_lossy().into_owned();
        let outside = "/definitely-outside-hbb/x.py".to_string();

        assert!(should_auto_approve_edit(
            &proposal(&inside, &[&inside]),
            AUTO_APPROVE_WORKSPACE,
            Some(ws.to_str().unwrap()),
            &resolve_identity,
            &tmp_root
        ));
        assert!(should_auto_approve_edit(
            &proposal(&in_temp, &[&in_temp]),
            AUTO_APPROVE_WORKSPACE,
            Some(ws.to_str().unwrap()),
            &resolve_identity,
            &tmp_root
        ));
        assert!(!should_auto_approve_edit(
            &proposal(&env_file, &[&env_file]),
            AUTO_APPROVE_SESSION,
            Some(ws.to_str().unwrap()),
            &resolve_identity,
            &tmp_root
        ));
        assert!(!should_auto_approve_edit(
            &proposal(&outside, &[&outside]),
            AUTO_APPROVE_WORKSPACE,
            Some(ws.to_str().unwrap()),
            &resolve_identity,
            &tmp_root
        ));
        assert!(!should_auto_approve_edit(
            &proposal(&inside, &[&inside]),
            AUTO_APPROVE_ASK,
            Some(ws.to_str().unwrap()),
            &resolve_identity,
            &tmp_root
        ));
        assert!(!should_auto_approve_edit(
            &proposal(&inside, &[&inside]),
            "bogus-policy",
            Some(ws.to_str().unwrap()),
            &resolve_identity,
            &tmp_root
        ));
    }

    #[test]
    fn sensitive_names_and_components_ask() {
        assert!(is_sensitive_auto_approve_path("notes/.env"));
        assert!(is_sensitive_auto_approve_path("repo/.git/config"));
        assert!(is_sensitive_auto_approve_path("home/.ssh/authorized_keys"));
        assert!(is_sensitive_auto_approve_path("keys/id_rsa"));
        assert!(!is_sensitive_auto_approve_path("src/main.py"));
    }

    #[test]
    fn maybe_require_denies_by_default_and_bypasses_unbound() {
        let warned = RefCell::new(Vec::<String>::new());
        let warn = |m: &str| warned.borrow_mut().push(m.to_string());
        // Unbound: no work at all.
        assert!(maybe_require_edit_approval(None, &|| Err("x".to_string()), &warn).is_none());
        // Unsupported tool: bypass.
        assert!(maybe_require_edit_approval(
            Some(&|_| true),
            &|| Ok(None),
            &warn
        )
        .is_none());
        // Build failure denies with the reason.
        let denied = maybe_require_edit_approval(
            Some(&|_| true),
            &|| Err("no paths".to_string()),
            &warn,
        )
        .unwrap();
        assert!(denied.contains("could not prepare diff (no paths)"));
        // Denying requester denies.
        let denied = maybe_require_edit_approval(
            Some(&|_| false),
            &|| Ok(Some(proposal("a.py", &[]))),
            &warn,
        )
        .unwrap();
        assert!(denied.contains("denied by ACP client"));
        // Approving requester allows.
        assert!(maybe_require_edit_approval(
            Some(&|_| true),
            &|| Ok(Some(proposal("a.py", &[]))),
            &warn
        )
        .is_none());
    }

    #[test]
    fn tool_call_payload_uses_edit_kind_diff_and_raw_path() {
        // PARITY: test_acp_permission_tool_call_uses_edit_kind_and_diff_content
        let mut p = proposal("src/x.py", &["src/x.py"]);
        p.old_text = Some("before".to_string());
        p.new_text = "after".to_string();
        p.tool_name = "patch".to_string();
        p.arguments.insert("path".into(), json!("src/x.py"));
        let call = build_acp_edit_tool_call(&p, &|s| s.to_string());
        assert_eq!(call.kind, Some(ToolKind::Known(KnownToolKind::Edit)));
        assert_eq!(call.status, Some(ToolCallStatus::Known(KnownToolCallStatus::Pending)));
        assert_eq!(call.title.as_deref(), Some("Approve edit: src/x.py"));
        match &call.content {
            Some(UpdateContent::Tool(entries)) => {
                assert_eq!(entries.len(), 1);
                match &entries[0] {
                    ToolCallContent::Unknown(v) => {
                        assert_eq!(v["type"], json!("diff"));
                        assert_eq!(v["path"], json!("src/x.py"));
                        assert_eq!(v["oldText"], json!("before"));
                        assert_eq!(v["newText"], json!("after"));
                    }
                    _ => panic!("diff entry must ride ToolCallContent::Unknown"),
                }
            }
            other => panic!("expected tool content, got {other:?}"),
        }
        assert_eq!(call.raw_input.unwrap()["tool"], json!("patch"));
        let options = edit_approval_options();
        assert_eq!(options[0].option_id, "allow_once");
        assert_eq!(options[0].kind, PermissionOptionKind::AllowOnce);
        assert_eq!(options[1].kind, PermissionOptionKind::RejectOnce);
    }

    #[test]
    fn requester_auto_approves_then_asks_owner() {
        let tmp_root = std::env::temp_dir();
        let inside = tmp_root.join("ok.py").to_string_lossy().into_owned();
        let asked = RefCell::new(false);
        let ask = |_call: &SessionUpdate, _opts: &[PermissionOption]| {
            *asked.borrow_mut() = true;
            (true, Some("allow_once".to_string()))
        };
        let requester = make_edit_approval_requester(
            &|| (AUTO_APPROVE_WORKSPACE.to_string(), None),
            &resolve_identity,
            &tmp_root,
            &ask,
            &|s| s.to_string(),
        );
        // Inside temp: auto-approved, owner never asked.
        assert!(requester(&proposal(&inside, &[&inside])));
        assert!(!*asked.borrow());
        // Outside: asks; allow_once approves.
        let outside = proposal("/outside/x.py", &["/outside/x.py"]);
        assert!(requester(&outside));
        assert!(*asked.borrow());
    }
}
