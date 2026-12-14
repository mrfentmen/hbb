//! Open a URL, dev server, or file in the Hermes desktop GUI's preview
//! pane.
//!
//! PARITY: `tools/open_preview_tool.py` @ a6d60ed (whole module:
//! `_normalize_target`, `_local_fs_path`, `_is_existing_directory`,
//! `open_preview_tool`). Registration stays as the standalone `open_preview`
//! entry this crate already exposes.
//!
//! Lives in the `desktop_ui` toolset, which the GUI gateway enables only for
//! a session whose source is the desktop app — so the schema never reaches a
//! CLI, messaging, or cron agent, and it DOES reach a desktop client on a
//! remote/cloud backend. Emits `preview.open` through the shared
//! `desktop_ui` bridge; the renderer opens the pane beside the chat for the
//! window that asked and never steals focus for a background session.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};

use regex::Regex;
use serde_json::{json, Value};

use crate::desktop_ui;
use crate::registry::{registry, tool_error, ToolHandler, ToolResult};

/// PARITY: `_normalize_target` host regex (upstream line 23) —
/// `^(localhost|127\.0\.0\.1|0\.0\.0\.0|\[::1\])(:\d+)?(/|$)` with re.I.
static LOCALHOST_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(localhost|127\.0\.0\.1|0\.0\.0\.0|\[::1\])(:\d+)?(/|$)")
        .expect("localhost re")
});

/// PARITY: `_normalize_target` domain regex (upstream line 26) —
/// `^[\w.-]+\.[a-z]{2,}(:\d+)?(/.*)?$` with re.I (`\w` is unicode-aware
/// exactly like Python's default).
static DOMAIN_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^[\w.-]+\.[a-z]{2,}(:\d+)?(/.*)?$").expect("domain re"));

/// Coax a bare host/domain into a fetchable URL; leave paths + schemes
/// alone.
///
/// `www.cnn.com` → `https://www.cnn.com`; `localhost:3000` →
/// `http://localhost:3000`. File paths and explicit schemes pass through
/// for the renderer's preview normalizer to classify.
///
/// PARITY: `_normalize_target` (upstream lines 19-29). The Python
/// `raw.strip().strip("`").strip()` chain strips whitespace, then
/// backticks, then whitespace again.
pub fn normalize_target(raw: &str) -> String {
    let v = raw.trim().trim_matches('`').trim();
    if v.is_empty()
        || v.contains("://")
        || v.starts_with('/')
        || v.starts_with("./")
        || v.starts_with("../")
        || v.starts_with('~')
        || v.starts_with("file:")
    {
        return v.to_string();
    }
    if LOCALHOST_RE.is_match(v) {
        return format!("http://{v}");
    }
    if DOMAIN_RE.is_match(v) {
        return format!("https://{v}");
    }
    v.to_string()
}

/// `urllib.parse.unquote` (not `unquote_plus`: `+` stays a plus).
fn percent_unquote(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() + 1 {
            let h = hex_val(*bytes.get(i + 1).unwrap_or(&0));
            let l = hex_val(*bytes.get(i + 2).unwrap_or(&0));
            if let (Some(h), Some(l)) = (h, l) {
                out.push(h * 16 + l);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Return a filesystem path for local targets; None for http(s) URLs.
///
/// PARITY: `_local_fs_path` (upstream lines 34-54). `file:` URLs decode
/// `parsed.path` with `unquote`, keep a remote netloc as a UNC `//host/path`,
/// and strip the leading `/` from `/C:/...` on Windows.
pub fn local_fs_path(target: &str) -> Option<PathBuf> {
    let raw = target.trim();
    if raw.is_empty() {
        return None;
    }
    if let Some(scheme_end) = raw.find("://") {
        if raw[..scheme_end].to_ascii_lowercase() != "file" {
            return None;
        }
        let mut rest = &raw[scheme_end + 3..];
        let cut = match (rest.find('?'), rest.find('#')) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        };
        if let Some(pos) = cut {
            rest = &rest[..pos];
        }
        let (netloc, path_part) = if rest.starts_with('/') {
            ("", rest)
        } else if let Some(slash) = rest.find('/') {
            (&rest[..slash], &rest[slash..])
        } else {
            (rest, "")
        };
        let mut path = percent_unquote(path_part);
        if !netloc.is_empty() && netloc != "localhost" {
            path = format!("//{netloc}{path}");
        } else if cfg!(windows) && path.len() >= 3 && path.as_bytes()[0] == b'/' && path.as_bytes()[2] == b':' {
            path = path[1..].to_string();
        }
        if path.is_empty() {
            return None;
        }
        return Some(PathBuf::from(path));
    }
    Some(PathBuf::from(shellexpand::tilde(raw).into_owned()))
}

/// True only when the target positively resolves to an existing directory.
///
/// PARITY: `_is_existing_directory` (upstream lines 57-67). A stat failure
/// (permissions, broken reparse) is not a directory — `Path::is_dir`
/// already returns false on error, matching the upstream `except OSError`.
pub fn is_existing_directory(target: &str) -> bool {
    match local_fs_path(target) {
        None => false,
        Some(path) => Path::new(&path).is_dir(),
    }
}

/// Ask the desktop GUI to show `url` in the preview pane beside the chat.
///
/// PARITY: `open_preview_tool` (upstream lines 70-89). The except arm
/// around `desktop_ui.emit` is unreachable for error *returns* in Rust (the
/// emitter is infallible) and is reproduced for panics via `catch_unwind` +
/// a str-of-exception-style label, matching `read_preview_tool`; the
/// `if not ok` arm covers the no-emitter ("not the desktop app") case.
pub fn open_preview_tool(url: &str, label: &str) -> String {
    let target = normalize_target(url);
    if target.is_empty() {
        return tool_error(
            "url is required — a web URL (https://…), a localhost dev server, or a \
             file path to show in the preview pane.",
            &[],
        );
    }
    if is_existing_directory(&target) {
        return tool_error(
            format!(
                "directories are not previewable — pass a file path or a URL. {target} is a directory."
            ),
            &[],
        );
    }

    let label = label.trim();
    let payload = json!({ "url": target, "label": label });
    let ok = catch_unwind(AssertUnwindSafe(|| {
        desktop_ui::emit("preview.open", payload)
    }));
    let ok = match ok {
        Ok(ok) => ok,
        Err(panic) => {
            let detail = panic
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_else(|| "emitter panic".to_string());
            return tool_error(format!("Failed to open the preview pane: {detail}"), &[]);
        }
    };
    if !ok {
        return tool_error(
            "The preview pane is only available in the Hermes desktop app.",
            &[],
        );
    }

    // `json.dumps(..., ensure_ascii=False)`.
    serde_json::to_string(&json!({ "success": true, "url": target, "label": label })).expect("json")
}

/// PARITY: `OPEN_PREVIEW_SCHEMA` (upstream lines 50-65).
pub static OPEN_PREVIEW_SCHEMA: LazyLock<Value> = LazyLock::new(|| {
    json!({
        "name": "open_preview",
        "description": (
            "Open something in the preview pane beside the chat in the Hermes desktop \
             app. Use this when the user asks to see a page, dev server, or file in the \
             preview pane — e.g. \"open cnn.com in the preview pane\" or \"preview \
             localhost:3000\". Accepts a web URL (a bare domain like www.cnn.com is fine), \
             a localhost dev-server URL, or a file path (HTML renders live; other files \
             show their contents). The pane opens for the current window only."
        ),
        "parameters": {
            "type": "object",
            "properties": {
                "url": {
                    "type": "string",
                    "description": (
                        "What to preview: a web URL (https://… or a bare domain), a \
                         localhost URL (localhost:3000), or a file path."
                    ),
                },
                "label": {
                    "type": "string",
                    "description": "Optional tab label; defaults to the target's name.",
                },
            },
            "required": ["url"],
        },
    })
});

struct OpenPreviewHandler;

impl ToolHandler for OpenPreviewHandler {
    fn call(&self, args: Value, _: Option<&str>, _: Option<&str>) -> ToolResult {
        // Upstream: `url=args.get("url", ""), label=args.get("label", "")`.
        let url = args.get("url").and_then(Value::as_str).unwrap_or("");
        let label = args.get("label").and_then(Value::as_str).unwrap_or("");
        ToolResult::Text(open_preview_tool(url, label))
    }
}

/// Register the `open_preview` tool into the registry singleton
/// (`desktop_ui` toolset, no check_fn — the GUI gateway gates by toolset).
///
/// PARITY: `tools/open_preview_tool.py` module-level `registry.register`
/// (upstream lines 68-74).
pub fn register_open_preview() {
    registry()
        .register(
            "open_preview",
            "desktop_ui",
            OPEN_PREVIEW_SCHEMA.clone(),
            Arc::new(OpenPreviewHandler),
            None,
            None,
            vec![],
            None,
            Some("🖼️".to_string()),
            None,
            None,
            None,
            false,
        )
        .expect("register open_preview");
}
