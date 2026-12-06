//! Session-scoped todo list with atomic JSON persistence.
//!
//! The store lives at one sandbox-approved file. Every mutation rewrites
//! the file atomically (via [`crate::write`]), so a reloaded store sees the
//! same stable ids in listing order (insertion order, as rearranged by
//! [`Store::reposition`]). Bulk adds go through [`Store::import`], which
//! validates the whole batch before storing anything.
//!
//! ## Store format version 1
//!
//! Plain JSON written and read by this module only (no serde dependency):
//! `{"v":1,"next_id":N,"todos":[{"id":I,"text":"…","done":B},…]}`.
//! Files without a `v` field read as version 1 for backward compatibility;
//! anything newer is rejected rather than guessed at. Unknown shapes,
//! duplicate ids, and trailing data are corrupt, never repaired.

use std::fmt;
use std::path::{Path, PathBuf};

use crate::guard::{ApprovalMeta, GuardError, Risk, Sandbox};

/// One todo item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Todo {
    /// Stable id, never reused within a store file.
    pub id: u64,
    /// Task text.
    pub text: String,
    /// Completion flag.
    pub done: bool,
}

/// Maximum items in one session store. Bounds memory and keeps the
/// approval summary readable.
pub const MAX_TODOS: usize = 500;

/// Maximum bytes for one todo's text. Bounds session files; longer text
/// is rejected instead of truncated so nothing is silently lost.
pub const MAX_TEXT_LEN: usize = 10_000;

/// Typed todo failures.
#[derive(Debug)]
pub enum TodoError {
    /// Store path failed sandbox resolution.
    Guard(GuardError),
    /// Empty task text.
    EmptyText,
    /// Unknown id.
    UnknownId(u64),
    /// Store already holds [`MAX_TODOS`] items.
    Limit { max: usize },
    /// Task text exceeds [`MAX_TEXT_LEN`] bytes.
    TextTooLong { max: usize },
    /// Existing file is not a valid store.
    Corrupt(String),
    /// Underlying write failure.
    Write(crate::write::WriteError),
}

impl fmt::Display for TodoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TodoError::Guard(e) => write!(f, "todo: denied: {e}"),
            TodoError::EmptyText => write!(f, "todo: empty text"),
            TodoError::UnknownId(id) => write!(f, "todo: unknown id {id}"),
            TodoError::Limit { max } => write!(f, "todo: store full ({max} items)"),
            TodoError::TextTooLong { max } => {
                write!(f, "todo: text too long ({max} bytes max)")
            }
            TodoError::Corrupt(e) => write!(f, "todo: store corrupt: {e}"),
            TodoError::Write(e) => write!(f, "todo: {e}"),
        }
    }
}

impl std::error::Error for TodoError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            TodoError::Guard(e) => Some(e),
            TodoError::Write(e) => Some(e),
            _ => None,
        }
    }
}

/// A todo store bound to one file.
#[derive(Debug)]
pub struct Store {
    sandbox: Sandbox,
    path: PathBuf,
    next_id: u64,
    todos: Vec<Todo>,
}

impl Store {
    /// Open the store at `path`. A missing file starts empty; an existing
    /// file must parse or [`TodoError::Corrupt`] is returned.
    pub fn open(sandbox: &Sandbox, path: &Path) -> Result<Self, TodoError> {
        let resolved = sandbox.resolve(path).map_err(TodoError::Guard)?;
        let (next_id, todos) = match std::fs::read(&resolved) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (1, Vec::new()),
            Err(e) => {
                return Err(TodoError::Write(crate::write::WriteError::Io(format!(
                    "{:?}",
                    e.kind()
                ))));
            }
            Ok(bytes) => {
                // `resolve` allows missing leaves; only files parse.
                if resolved.is_dir() {
                    return Err(TodoError::Corrupt("is a directory".to_owned()));
                }
                let text = std::str::from_utf8(&bytes)
                    .map_err(|_| TodoError::Corrupt("store is not UTF-8".to_owned()))?;
                match decode_store(text) {
                    Ok((next_id, todos)) => (next_id, todos),
                    Err(e) => return Err(TodoError::Corrupt(e)),
                }
            }
        };
        Ok(Store {
            sandbox: sandbox.clone(),
            path: resolved,
            next_id,
            todos,
        })
    }

    /// Canonical store path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Items in insertion order, as rearranged by [`Store::reposition`].
    pub fn list(&self) -> &[Todo] {
        &self.todos
    }

    /// Serialize the whole store to the same JSON [`Store::open`] reads
    /// back: `next_id` plus every todo in listing order. Stable across
    /// calls as long as the store is untouched; reorder first to export
    /// a priority order.
    pub fn export(&self) -> String {
        encode_store(self.next_id, &self.todos)
    }

    /// Append a task. Empty text is rejected, as is a full store.
    pub fn create(&mut self, text: &str) -> Result<Todo, TodoError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(TodoError::EmptyText);
        }
        if text.len() > MAX_TEXT_LEN {
            return Err(TodoError::TextTooLong { max: MAX_TEXT_LEN });
        }
        if self.todos.len() >= MAX_TODOS {
            return Err(TodoError::Limit { max: MAX_TODOS });
        }
        let todo = Todo {
            id: self.next_id,
            text: text.to_owned(),
            done: false,
        };
        self.next_id += 1;
        self.todos.push(todo.clone());
        self.save()?;
        Ok(todo)
    }

    /// Add many tasks at once, all-or-nothing. Every text is validated
    /// and the cap is checked before anything is stored, so a failure
    /// leaves the store untouched. Reports the same typed errors as
    /// [`Store::create`]: [`TodoError::EmptyText`],
    /// [`TodoError::TextTooLong`], [`TodoError::Limit`].
    pub fn import(&mut self, texts: &[&str]) -> Result<Vec<Todo>, TodoError> {
        let mut clean = Vec::with_capacity(texts.len());
        for text in texts {
            let text = text.trim();
            if text.is_empty() {
                return Err(TodoError::EmptyText);
            }
            if text.len() > MAX_TEXT_LEN {
                return Err(TodoError::TextTooLong { max: MAX_TEXT_LEN });
            }
            clean.push(text.to_owned());
        }
        if self.todos.len() + clean.len() > MAX_TODOS {
            return Err(TodoError::Limit { max: MAX_TODOS });
        }
        let mut out = Vec::with_capacity(clean.len());
        for text in clean {
            let todo = Todo {
                id: self.next_id,
                text,
                done: false,
            };
            self.next_id += 1;
            self.todos.push(todo.clone());
            out.push(todo);
        }
        self.save()?;
        Ok(out)
    }

    /// Replace the text of `id`. Empty text is rejected.
    pub fn update(&mut self, id: u64, text: &str) -> Result<Todo, TodoError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(TodoError::EmptyText);
        }
        if text.len() > MAX_TEXT_LEN {
            return Err(TodoError::TextTooLong { max: MAX_TEXT_LEN });
        }
        let item = self.find_mut(id)?;
        item.text = text.to_owned();
        let out = item.clone();
        self.save()?;
        Ok(out)
    }

    /// Mark `id` done.
    pub fn complete(&mut self, id: u64) -> Result<Todo, TodoError> {
        let item = self.find_mut(id)?;
        item.done = true;
        let out = item.clone();
        self.save()?;
        Ok(out)
    }

    /// Reopen `id`.
    pub fn reopen(&mut self, id: u64) -> Result<Todo, TodoError> {
        let item = self.find_mut(id)?;
        item.done = false;
        let out = item.clone();
        self.save()?;
        Ok(out)
    }

    /// Delete `id`. Ids are never reused.
    pub fn delete(&mut self, id: u64) -> Result<(), TodoError> {
        let pos = self
            .todos
            .iter()
            .position(|t| t.id == id)
            .ok_or(TodoError::UnknownId(id))?;
        self.todos.remove(pos);
        self.save()
    }

    /// Move `id` to `index`, shifting the rest. Ids, text, and flags are
    /// untouched: only the listing order changes. An `index` past the end
    /// clamps to the last position, so the call cannot fail on bounds;
    /// an unknown `id` is [`TodoError::UnknownId`]. The new order persists
    /// like every other mutation.
    pub fn reposition(&mut self, id: u64, index: usize) -> Result<(), TodoError> {
        let from = self
            .todos
            .iter()
            .position(|t| t.id == id)
            .ok_or(TodoError::UnknownId(id))?;
        let item = self.todos.remove(from);
        let at = index.min(self.todos.len());
        self.todos.insert(at, item);
        self.save()
    }

    fn find_mut(&mut self, id: u64) -> Result<&mut Todo, TodoError> {
        self.todos
            .iter_mut()
            .find(|t| t.id == id)
            .ok_or(TodoError::UnknownId(id))
    }

    fn save(&self) -> Result<(), TodoError> {
        let bytes = encode_store(self.next_id, &self.todos).into_bytes();
        crate::write::write(&self.sandbox, &self.path, &bytes).map_err(TodoError::Write)?;
        Ok(())
    }
}

/// Encode the store as JSON. Only this module writes the format, and only
/// [`decode_store`] reads it back. Format version 1.
fn encode_store(next_id: u64, todos: &[Todo]) -> String {
    let mut out = String::from("{\"v\":1,\"next_id\":");
    out.push_str(&next_id.to_string());
    out.push_str(",\"todos\":[");
    for (i, t) in todos.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("{\"id\":");
        out.push_str(&t.id.to_string());
        out.push_str(",\"text\":");
        push_json_string(&mut out, &t.text);
        out.push_str(",\"done\":");
        out.push_str(if t.done { "true" } else { "false" });
        out.push('}');
    }
    out.push_str("]}");
    out
}

/// Append a JSON string literal with escaping.
fn push_json_string(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Decode what [`encode_store`] wrote. Anything else is `Corrupt`.
fn decode_store(text: &str) -> Result<(u64, Vec<Todo>), String> {
    let mut p = Parser {
        chars: text.as_bytes(),
        pos: 0,
    };
    p.parse_store()
}

/// Minimal JSON reader for the exact store shape. Rejects trailing data.
struct Parser<'a> {
    chars: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn parse_store(&mut self) -> Result<(u64, Vec<Todo>), String> {
        self.expect(b'{')?;
        // Format version: files written before versioning lack `v` and read
        // as version 1. Anything newer is rejected, never guessed at.
        // Peek at the upcoming key without consuming it on mismatch.
        let start = self.pos;
        let mut has_version = false;
        if self.expect_key("v").is_ok() {
            self.expect(b':')?;
            let v = self.number()?;
            if v != 1 {
                return Err(format!("unsupported todo format version {v}"));
            }
            self.expect(b',')?;
            has_version = true;
        }
        if !has_version {
            self.pos = start;
        }
        self.expect_key("next_id")?;
        self.expect(b':')?;
        let next_id = self.number()?;
        self.expect(b',')?;
        self.expect_key("todos")?;
        self.expect(b':')?;
        let todos = self.array()?;
        let mut seen = std::collections::HashSet::new();
        for t in &todos {
            if !seen.insert(t.id) {
                return Err(format!("duplicate todo id {}", t.id));
            }
        }
        self.expect(b'}')?;
        self.ws();
        if self.pos != self.chars.len() {
            return Err("trailing data".to_owned());
        }
        Ok((next_id, todos))
    }

    fn array(&mut self) -> Result<Vec<Todo>, String> {
        self.expect(b'[')?;
        let mut todos = Vec::new();
        self.ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(todos);
        }
        loop {
            todos.push(self.object()?);
            self.ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b']') => {
                    self.pos += 1;
                    return Ok(todos);
                }
                _ => return Err("expected , or ]".to_owned()),
            }
        }
    }

    fn object(&mut self) -> Result<Todo, String> {
        self.expect(b'{')?;
        self.expect_key("id")?;
        self.expect(b':')?;
        let id = self.number()?;
        self.expect(b',')?;
        self.expect_key("text")?;
        self.expect(b':')?;
        let text = self.string()?;
        self.expect(b',')?;
        self.expect_key("done")?;
        self.expect(b':')?;
        let done = self.boolean()?;
        self.expect(b'}')?;
        Ok(Todo { id, text, done })
    }

    fn expect_key(&mut self, key: &str) -> Result<(), String> {
        self.ws();
        let got = self.string()?;
        if got == key {
            Ok(())
        } else {
            Err(format!("expected key {key:?}"))
        }
    }

    fn expect(&mut self, c: u8) -> Result<(), String> {
        self.ws();
        if self.peek() == Some(c) {
            self.pos += 1;
            Ok(())
        } else {
            Err(format!("expected {}", c as char))
        }
    }

    fn peek(&self) -> Option<u8> {
        self.chars.get(self.pos).copied()
    }

    fn ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\n' | b'\r' | b'\t')) {
            self.pos += 1;
        }
    }

    fn number(&mut self) -> Result<u64, String> {
        self.ws();
        let start = self.pos;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.pos += 1;
        }
        text_number(&self.chars[start..self.pos])
    }

    fn boolean(&mut self) -> Result<bool, String> {
        self.ws();
        if self.chars[self.pos..].starts_with(b"true") {
            self.pos += 4;
            Ok(true)
        } else if self.chars[self.pos..].starts_with(b"false") {
            self.pos += 5;
            Ok(false)
        } else {
            Err("expected boolean".to_owned())
        }
    }

    fn string(&mut self) -> Result<String, String> {
        self.ws();
        if self.peek() != Some(b'"') {
            return Err("expected string".to_owned());
        }
        self.pos += 1;
        let mut out = String::new();
        loop {
            match self.peek() {
                None => return Err("unterminated string".to_owned()),
                Some(b'"') => {
                    self.pos += 1;
                    return Ok(out);
                }
                Some(b'\\') => {
                    self.pos += 1;
                    match self.peek() {
                        Some(b'"') => out.push('"'),
                        Some(b'\\') => out.push('\\'),
                        Some(b'n') => out.push('\n'),
                        Some(b'r') => out.push('\r'),
                        Some(b't') => out.push('\t'),
                        Some(b'u') => {
                            if self.pos + 5 > self.chars.len() {
                                return Err("bad unicode escape".to_owned());
                            }
                            let hex = std::str::from_utf8(&self.chars[self.pos + 1..self.pos + 5])
                                .map_err(|_| "bad unicode escape".to_owned())?;
                            let code = u32::from_str_radix(hex, 16)
                                .map_err(|_| "bad unicode escape".to_owned())?;
                            out.push(char::from_u32(code).ok_or("bad unicode escape".to_owned())?);
                            self.pos += 5;
                            continue;
                        }
                        _ => return Err("bad escape".to_owned()),
                    }
                    self.pos += 1;
                }
                Some(_) => {
                    // Raw bytes must form valid UTF-8 with no control chars.
                    let rest = std::str::from_utf8(&self.chars[self.pos..])
                        .map_err(|_| "bad UTF-8".to_owned())?;
                    let ch = rest.chars().next().ok_or("bad UTF-8".to_owned())?;
                    if (ch as u32) < 0x20 {
                        return Err("unescaped control character".to_owned());
                    }
                    out.push(ch);
                    self.pos += ch.len_utf8();
                }
            }
        }
    }
}

fn text_number(digits: &[u8]) -> Result<u64, String> {
    if digits.is_empty() {
        return Err("expected number".to_owned());
    }
    let text = std::str::from_utf8(digits).map_err(|_| "bad number".to_owned())?;
    text.parse::<u64>().map_err(|_| "bad number".to_owned())
}

/// Approval summary for a todo mutation: counts, never contents.
/// The approver sees how many items are open and done, not their text,
/// which may hold sensitive task details.
pub fn approval(open_count: u64, done_count: u64) -> ApprovalMeta {
    ApprovalMeta {
        summary: format!("todo list: {open_count} open, {done_count} done"),
        risk: Risk::Write,
    }
}

/// Session todos bound to a sandbox and a store file.
/// Implements [`crate::registry::ToolHandler`].
pub struct TodoTool {
    /// Sandbox every path resolves against.
    pub sandbox: Sandbox,
    /// Store file (absolute or sandbox-relative).
    pub path: PathBuf,
}

impl TodoTool {
    /// JSON schema for the `todo` tool arguments.
    pub fn arg_schema() -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "required": ["op"],
            "properties": {
                "op": {"type": "string", "enum": ["create", "update", "complete", "reopen", "delete", "list"]},
                "id": {"type": "integer", "minimum": 1},
                "text": {"type": "string"}
            }
        })
    }
}

impl crate::registry::ToolHandler for TodoTool {
    fn call(
        &self,
        args: serde_json::Value,
        _task_id: Option<&str>,
        _user_task: Option<&str>,
    ) -> crate::registry::ToolResult {
        let op = match crate::guard::arg_str(&args, "op") {
            Ok(o) => o,
            Err(e) => return crate::registry::ToolResult::Text(format!("error: {e}")),
        };
        let mut store = match Store::open(&self.sandbox, &self.path) {
            Ok(s) => s,
            Err(e) => return crate::registry::ToolResult::Text(format!("error: {e}")),
        };
        let id = crate::guard::arg_opt_u64(&args, "id").unwrap_or(None);
        let done = |store: &Store| -> crate::registry::ToolResult {
            let (open, done) = counts(store.list());
            crate::registry::ToolResult::Text(format!("todo list: {open} open, {done} done"))
        };
        match op.as_str() {
            "list" => {
                let mut out = String::new();
                for t in store.list() {
                    let mark = if t.done { "x" } else { " " };
                    out.push_str(&format!("[{mark}] {} {}\n", t.id, t.text));
                }
                crate::registry::ToolResult::Text(out)
            }
            "create" => {
                let text = match crate::guard::arg_str(&args, "text") {
                    Ok(t) => t,
                    Err(e) => return crate::registry::ToolResult::Text(format!("error: {e}")),
                };
                match store.create(&text) {
                    Ok(t) => crate::registry::ToolResult::Text(format!("created todo {}", t.id)),
                    Err(e) => crate::registry::ToolResult::Text(format!("error: {e}")),
                }
            }
            "update" => {
                let (id, text) = match (id, crate::guard::arg_str(&args, "text")) {
                    (Some(id), Ok(text)) => (id, text),
                    _ => {
                        return crate::registry::ToolResult::Text(
                            "error: update needs id and text".to_owned(),
                        )
                    }
                };
                match store.update(id, &text) {
                    Ok(_) => done(&store),
                    Err(e) => crate::registry::ToolResult::Text(format!("error: {e}")),
                }
            }
            "complete" => match id {
                Some(id) => match store.complete(id) {
                    Ok(_) => done(&store),
                    Err(e) => crate::registry::ToolResult::Text(format!("error: {e}")),
                },
                None => crate::registry::ToolResult::Text("error: complete needs id".to_owned()),
            },
            "reopen" => match id {
                Some(id) => match store.reopen(id) {
                    Ok(_) => done(&store),
                    Err(e) => crate::registry::ToolResult::Text(format!("error: {e}")),
                },
                None => crate::registry::ToolResult::Text("error: reopen needs id".to_owned()),
            },
            "delete" => match id {
                Some(id) => match store.delete(id) {
                    Ok(()) => done(&store),
                    Err(e) => crate::registry::ToolResult::Text(format!("error: {e}")),
                },
                None => crate::registry::ToolResult::Text("error: delete needs id".to_owned()),
            },
            other => crate::registry::ToolResult::Text(format!("error: unknown op: {other}")),
        }
    }
}

/// Count open and done items in a slice.
pub fn counts(todos: &[Todo]) -> (u64, u64) {
    let done = todos.iter().filter(|t| t.done).count() as u64;
    (todos.len() as u64 - done, done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(0);

    fn sandbox() -> (PathBuf, Sandbox) {
        let dir = std::env::temp_dir().join(format!(
            "hermes-todo-test-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::SeqCst)
        ));
        fs::create_dir_all(&dir).expect("tempdir");
        let sb = Sandbox::new(&dir).expect("sandbox");
        (dir, sb)
    }

    #[test]
    fn create_list_order() {
        let (_dir, sb) = sandbox();
        let mut st = Store::open(&sb, Path::new("todos.json")).unwrap();
        let a = st.create("first").unwrap();
        let b = st.create("second").unwrap();
        assert!(a.id < b.id);
        let ids: Vec<u64> = st.list().iter().map(|t| t.id).collect();
        assert_eq!(ids, vec![a.id, b.id]);
    }

    #[test]
    fn update_complete_reopen_delete() {
        let (_dir, sb) = sandbox();
        let mut st = Store::open(&sb, Path::new("t.json")).unwrap();
        let t = st.create("task").unwrap();
        assert_eq!(st.update(t.id, "renamed").unwrap().text, "renamed");
        assert!(st.complete(t.id).unwrap().done);
        assert!(!st.reopen(t.id).unwrap().done);
        st.delete(t.id).unwrap();
        assert!(st.list().is_empty());
        assert!(matches!(st.complete(t.id), Err(TodoError::UnknownId(_))));
    }

    #[test]
    fn empty_text_rejected() {
        let (_dir, sb) = sandbox();
        let mut st = Store::open(&sb, Path::new("t.json")).unwrap();
        assert!(matches!(st.create("  "), Err(TodoError::EmptyText)));
    }

    #[test]
    fn reload_survives_session() {
        let (_dir, sb) = sandbox();
        let id = {
            let mut st = Store::open(&sb, Path::new("t.json")).unwrap();
            let t = st.create("persist me").unwrap();
            st.complete(t.id).unwrap();
            t.id
        };
        let st2 = Store::open(&sb, Path::new("t.json")).unwrap();
        assert_eq!(st2.list().len(), 1);
        assert_eq!(st2.list()[0].id, id);
        assert!(st2.list()[0].done);
        // Ids keep increasing after reload, never reused.
        let mut st2 = st2;
        let t2 = st2.create("next").unwrap();
        assert!(t2.id > id);
    }

    #[test]
    fn tricky_text_roundtrips() {
        let (_dir, sb) = sandbox();
        let mut st = Store::open(&sb, Path::new("t.json")).unwrap();
        let text = "quote \" backslash \\ newline \n unicode \u{e9} tab \t end";
        let t = st.create(text).unwrap();
        assert_eq!(t.text, text);
        let st2 = Store::open(&sb, Path::new("t.json")).unwrap();
        assert_eq!(st2.list().len(), 1);
        assert_eq!(st2.list()[0].text, text);
    }

    #[test]
    fn corrupt_store_errors() {
        let (dir, sb) = sandbox();
        fs::write(dir.join("t.json"), b"not json{{").unwrap();
        assert!(matches!(
            Store::open(&sb, Path::new("t.json")),
            Err(TodoError::Corrupt(_))
        ));
    }

    #[test]
    fn outside_sandbox_denied() {
        let (_dir, sb) = sandbox();
        assert!(matches!(
            Store::open(&sb, Path::new("/etc/todos.json")),
            Err(TodoError::Guard(_))
        ));
    }

    #[test]
    fn ids_unique_across_reload() {
        use std::collections::HashSet;
        let (_dir, sb) = sandbox();
        let mut ids = HashSet::new();
        {
            let mut st = Store::open(&sb, Path::new("t.json")).unwrap();
            for i in 0..5 {
                let t = st.create(&format!("task {i}")).unwrap();
                assert!(ids.insert(t.id), "duplicate id issued");
            }
            st.complete(*ids.iter().next().unwrap()).unwrap();
        }
        let mut st2 = Store::open(&sb, Path::new("t.json")).unwrap();
        let reloaded: HashSet<u64> = st2.list().iter().map(|t| t.id).collect();
        assert_eq!(reloaded, ids, "reload must preserve the id set");
        // Ids keep increasing; delete plus create never reuses one.
        let victim = st2.list()[0].id;
        st2.delete(victim).unwrap();
        let fresh = st2.create("next").unwrap();
        assert!(!ids.contains(&fresh.id));
    }

    #[test]
    fn limit_enforced() {
        let (_dir, sb) = sandbox();
        let mut st = Store::open(&sb, Path::new("t.json")).unwrap();
        // Fill the store by shrinking the id space is slow; simulate a full
        // store through repeated creates capped at the documented max.
        for i in 0..MAX_TODOS {
            st.create(&format!("task {i}")).unwrap();
        }
        assert_eq!(st.list().len(), MAX_TODOS);
        assert!(matches!(
            st.create("one too many"),
            Err(TodoError::Limit { .. })
        ));
        // The store still works after a delete frees a slot.
        st.delete(st.list()[0].id).unwrap();
        st.create("fits again").unwrap();
    }

    #[test]
    fn approval_carries_counts_not_contents() {
        let meta = approval(3, 2);
        assert_eq!(meta.summary, "todo list: 3 open, 2 done");
        assert_eq!(meta.risk, Risk::Write);
        assert!(!meta.summary.contains("secret"));
        let todos = vec![
            Todo {
                id: 1,
                text: "s3cret task".to_owned(),
                done: false,
            },
            Todo {
                id: 2,
                text: "done".to_owned(),
                done: true,
            },
        ];
        let (open, done) = counts(&todos);
        assert_eq!((open, done), (1, 1));
        let meta = approval(open, done);
        assert!(!meta.summary.contains("s3cret"));
    }

    #[test]
    fn missing_file_is_empty_list() {
        let (_dir, sb) = sandbox();
        let st = Store::open(&sb, Path::new("fresh.json")).unwrap();
        assert!(st.list().is_empty());
    }

    #[test]
    fn concurrent_writers_last_wins() {
        let (_dir, sb) = sandbox();
        let mut a = Store::open(&sb, Path::new("t.json")).unwrap();
        let mut b = Store::open(&sb, Path::new("t.json")).unwrap();
        a.create("from a").unwrap();
        b.create("from b").unwrap();
        // B overwrote the whole file; no torn mix, no error.
        let reloaded = Store::open(&sb, Path::new("t.json")).unwrap();
        assert_eq!(reloaded.list().len(), 1);
        assert_eq!(reloaded.list()[0].text, "from b");
    }

    #[test]
    fn text_cap_enforced() {
        let (_dir, sb) = sandbox();
        let mut st = Store::open(&sb, Path::new("t.json")).unwrap();
        let big = "x".repeat(MAX_TEXT_LEN + 1);
        assert!(matches!(
            st.create(&big),
            Err(TodoError::TextTooLong { .. })
        ));
        let t = st.create("ok").unwrap();
        assert!(matches!(
            st.update(t.id, &big),
            Err(TodoError::TextTooLong { .. })
        ));
        assert_eq!(st.list().len(), 1);
    }

    #[test]
    fn session_files_are_isolated() {
        let (_dir, sb) = sandbox();
        let mut a = Store::open(&sb, Path::new("a.json")).unwrap();
        let mut b = Store::open(&sb, Path::new("b.json")).unwrap();
        a.create("in a").unwrap();
        assert!(b.list().is_empty());
        b.create("in b").unwrap();
        assert_eq!(a.list().len(), 1);
        assert_eq!(b.list().len(), 1);
    }

    #[test]
    fn golden_bytes_match_format_v1() {
        // The on-disk format is versioned; this golden test locks it.
        let todos = vec![Todo {
            id: 1,
            text: "a\"b".to_owned(),
            done: false,
        }];
        assert_eq!(
            encode_store(2, &todos),
            "{\"v\":1,\"next_id\":2,\"todos\":[{\"id\":1,\"text\":\"a\\\"b\",\"done\":false}]}"
        );
    }

    #[test]
    fn newer_version_rejected() {
        assert!(decode_store("{\"v\":2,\"next_id\":1,\"todos\":[]}").is_err());
        // Missing `v` reads as version 1 for backward compatibility.
        let (next, todos) = decode_store("{\"next_id\":7,\"todos\":[]}").unwrap();
        assert_eq!((next, todos.len() as u64), (7, 0));
    }

    #[test]
    fn duplicate_ids_rejected() {
        assert!(decode_store("{\"v\":1,\"next_id\":3,\"todos\":[{\"id\":1,\"text\":\"a\",\"done\":false},{\"id\":1,\"text\":\"b\",\"done\":false}]}").is_err());
    }

    #[test]
    fn transitions_cover_every_state() {
        let (_dir, sb) = sandbox();
        let mut st = Store::open(&sb, Path::new("t.json")).unwrap();
        let t = st.create("task").unwrap();
        // Completing twice is idempotent, not an error.
        assert!(st.complete(t.id).unwrap().done);
        assert!(st.complete(t.id).unwrap().done);
        assert!(!st.reopen(t.id).unwrap().done);
        st.delete(t.id).unwrap();
        // Operating on a deleted id reports unknown, never panics.
        assert!(matches!(st.complete(t.id), Err(TodoError::UnknownId(_))));
        assert!(matches!(st.update(t.id, "x"), Err(TodoError::UnknownId(_))));
        assert!(matches!(st.delete(t.id), Err(TodoError::UnknownId(_))));
    }

    #[test]
    fn reorder_keeps_stable_ids() {
        // Task 284: listing order changes, ids and contents do not.
        let (_dir, sb) = sandbox();
        let mut st = Store::open(&sb, Path::new("t.json")).unwrap();
        let a = st.create("first").unwrap();
        let b = st.create("second").unwrap();
        let c = st.create("third").unwrap();
        st.complete(b.id).unwrap();
        st.reposition(c.id, 0).unwrap();
        st.reposition(a.id, 2).unwrap();
        let ids: Vec<u64> = st.list().iter().map(|t| t.id).collect();
        assert_eq!(ids, vec![c.id, b.id, a.id]);
        // Nothing else moved: texts, flags, and next id are intact.
        assert_eq!(st.list()[0].text, "third");
        assert!(st.list()[1].done);
        assert_eq!(st.create("fourth").unwrap().id, 4);
        // The new order survives a session reload.
        let st2 = Store::open(&sb, Path::new("t.json")).unwrap();
        let ids2: Vec<u64> = st2.list().iter().map(|t| t.id).collect();
        assert_eq!(ids2, vec![c.id, b.id, a.id, 4]);
        // Unknown ids stay typed errors, never panics.
        assert!(matches!(
            st.reposition(999, 0),
            Err(TodoError::UnknownId(999))
        ));
    }

    #[test]
    fn import_roundtrip_and_priority_reorder() {
        // Tasks 301/302: bulk add, state transitions, then priority order
        // with stable ids.
        let (_dir, sb) = sandbox();
        let mut st = Store::open(&sb, Path::new("t.json")).unwrap();
        let added = st.import(&["low", "high", "mid"]).unwrap();
        assert_eq!(added.len(), 3);
        st.complete(added[1].id).unwrap();
        st.reopen(added[1].id).unwrap();
        // Highest priority first: order changes, ids do not.
        st.reposition(added[1].id, 0).unwrap();
        st.reposition(added[2].id, 1).unwrap();
        let ids: Vec<u64> = st.list().iter().map(|t| t.id).collect();
        assert_eq!(ids, vec![added[1].id, added[2].id, added[0].id]);
        assert!(!st.list()[0].done);
        // Order persists across reload.
        let st2 = Store::open(&sb, Path::new("t.json")).unwrap();
        let ids2: Vec<u64> = st2.list().iter().map(|t| t.id).collect();
        assert_eq!(ids2, ids);
    }

    #[test]
    fn import_cap_rejects_batch_untouched() {
        // Task 303: an oversized batch fails all-or-nothing with Limit.
        let (_dir, sb) = sandbox();
        let mut st = Store::open(&sb, Path::new("t.json")).unwrap();
        for i in 0..MAX_TODOS - 1 {
            st.create(&format!("task {i}")).unwrap();
        }
        assert!(matches!(
            st.import(&["one", "too many"]),
            Err(TodoError::Limit { .. })
        ));
        assert_eq!(st.list().len(), MAX_TODOS - 1);
        // Next id did not advance on the failed batch.
        assert_eq!(st.create("fits").unwrap().id, MAX_TODOS as u64);
    }

    #[test]
    fn import_rejects_bad_text_untouched() {
        // Task 303: one bad text rejects the whole batch, store unchanged.
        let (_dir, sb) = sandbox();
        let mut st = Store::open(&sb, Path::new("t.json")).unwrap();
        assert!(matches!(
            st.import(&["ok", "  "]),
            Err(TodoError::EmptyText)
        ));
        assert!(matches!(
            st.import(&["ok", &"x".repeat(MAX_TEXT_LEN + 1)]),
            Err(TodoError::TextTooLong { .. })
        ));
        assert!(st.list().is_empty());
        assert_eq!(st.create("fresh").unwrap().id, 1);
    }

    #[test]
    fn state_table() {
        // Task 305: every outcome class, one row each.
        let (_dir, sb) = sandbox();
        let mut st = Store::open(&sb, Path::new("t.json")).unwrap();
        let t = st.create("alpha").unwrap();
        st.complete(t.id).unwrap();
        let rows: Vec<(&str, &str)> = vec![
            ("create empty", "EmptyText"),
            ("create overlong", "TextTooLong"),
            ("complete unknown", "UnknownId"),
            ("update unknown", "UnknownId"),
            ("delete unknown", "UnknownId"),
            ("reopen unknown", "UnknownId"),
            ("reposition unknown", "UnknownId"),
            ("complete done", "OkDone"),
            ("import empty batch", "OkEmpty"),
        ];
        for (label, want) in rows {
            let got = match label {
                "create empty" => match st.create("  ") {
                    Err(TodoError::EmptyText) => "EmptyText",
                    _ => "OTHER",
                },
                "create overlong" => match st.create(&"y".repeat(MAX_TEXT_LEN + 1)) {
                    Err(TodoError::TextTooLong { .. }) => "TextTooLong",
                    _ => "OTHER",
                },
                "complete unknown" => match st.complete(999) {
                    Err(TodoError::UnknownId(_)) => "UnknownId",
                    _ => "OTHER",
                },
                "update unknown" => match st.update(999, "x") {
                    Err(TodoError::UnknownId(_)) => "UnknownId",
                    _ => "OTHER",
                },
                "delete unknown" => match st.delete(999) {
                    Err(TodoError::UnknownId(_)) => "UnknownId",
                    _ => "OTHER",
                },
                "reopen unknown" => match st.reopen(999) {
                    Err(TodoError::UnknownId(_)) => "UnknownId",
                    _ => "OTHER",
                },
                "reposition unknown" => match st.reposition(999, 0) {
                    Err(TodoError::UnknownId(_)) => "UnknownId",
                    _ => "OTHER",
                },
                "complete done" => match st.complete(t.id) {
                    Ok(done) if done.done => "OkDone",
                    _ => "OTHER",
                },
                _ => match st.import(&[]) {
                    Ok(v) if v.is_empty() => "OkEmpty",
                    _ => "OTHER",
                },
            };
            assert_eq!(got, want, "row {label}");
        }
    }

    #[test]
    fn reorder_clamps_past_the_end() {
        // An index past the end lands last instead of failing: the call
        // cannot lose or duplicate an item on bounds.
        let (_dir, sb) = sandbox();
        let mut st = Store::open(&sb, Path::new("t.json")).unwrap();
        let a = st.create("a").unwrap();
        let b = st.create("b").unwrap();
        st.reposition(a.id, 99).unwrap();
        let ids: Vec<u64> = st.list().iter().map(|t| t.id).collect();
        assert_eq!(ids, vec![b.id, a.id]);
        // Repositioning to the current spot is a no-op success.
        st.reposition(a.id, 1).unwrap();
        let ids: Vec<u64> = st.list().iter().map(|t| t.id).collect();
        assert_eq!(ids, vec![b.id, a.id]);
    }

    #[test]
    fn export_keeps_stable_ordering() {
        // Task 512: the export is the store's JSON with todos in listing
        // order, so a reorder is visible in the export.
        let (_dir, sb) = sandbox();
        let mut st = Store::open(&sb, Path::new("t.json")).unwrap();
        let a = st.create("first").unwrap();
        let b = st.create("second").unwrap();
        st.reposition(b.id, 0).unwrap();
        let v: serde_json::Value = serde_json::from_str(&st.export()).unwrap();
        assert_eq!(v["next_id"], 3);
        let ids: Vec<u64> = v["todos"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["id"].as_u64().unwrap())
            .collect();
        assert_eq!(ids, vec![b.id, a.id]);
        let texts: Vec<&str> = v["todos"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["text"].as_str().unwrap())
            .collect();
        assert_eq!(texts, vec!["second", "first"]);
        // Untouched store, stable export: same bytes twice.
        assert_eq!(st.export(), st.export());
    }

    #[test]
    fn string_id_rejected_as_typed_error() {
        use crate::guard::fixtures;
        use crate::registry::ToolHandler;
        let (_tmp, sb) = fixtures::sandbox("todo-str-id");
        let tool = TodoTool {
            sandbox: sb,
            path: std::path::PathBuf::from("t.json"),
        };
        let out = tool.call(
            serde_json::json!({"op": "complete", "id": "not-a-number"}),
            None,
            None,
        );
        match out {
            crate::registry::ToolResult::Text(t) => assert!(t.starts_with("error:"), "{t}"),
            _ => panic!("expected text error"),
        }
    }
}
