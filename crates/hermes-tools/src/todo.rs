//! Session-scoped todo list with atomic JSON persistence.
//!
//! The store lives at one sandbox-approved file. Every mutation rewrites
//! the file atomically (via [`crate::write`]), so a reloaded store sees the
//! same stable ids in insertion order.

use std::fmt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::guard::{ApprovalMeta, GuardError, Risk, Sandbox};

/// One todo item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Todo {
    /// Stable id, never reused within a store file.
    pub id: u64,
    /// Task text.
    pub text: String,
    /// Completion flag.
    pub done: bool,
}

#[derive(Debug, Serialize, Deserialize)]
struct Record {
    next_id: u64,
    todos: Vec<Todo>,
}

/// Typed todo failures.
#[derive(Debug)]
pub enum TodoError {
    /// Store path failed sandbox resolution.
    Guard(GuardError),
    /// Empty task text.
    EmptyText,
    /// Unknown id.
    UnknownId(u64),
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
                match serde_json::from_slice::<Record>(&bytes) {
                    Ok(r) => (r.next_id, r.todos),
                    Err(e) => return Err(TodoError::Corrupt(e.to_string())),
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

    /// Items in insertion order.
    pub fn list(&self) -> &[Todo] {
        &self.todos
    }

    /// Append a task. Empty text is rejected.
    pub fn create(&mut self, text: &str) -> Result<Todo, TodoError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(TodoError::EmptyText);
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

    /// Replace the text of `id`. Empty text is rejected.
    pub fn update(&mut self, id: u64, text: &str) -> Result<Todo, TodoError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(TodoError::EmptyText);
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

    fn find_mut(&mut self, id: u64) -> Result<&mut Todo, TodoError> {
        self.todos
            .iter_mut()
            .find(|t| t.id == id)
            .ok_or(TodoError::UnknownId(id))
    }

    fn save(&self) -> Result<(), TodoError> {
        let record = Record {
            next_id: self.next_id,
            todos: self.todos.clone(),
        };
        let bytes = serde_json::to_vec_pretty(&record).expect("todo serializes");
        crate::write::write(&self.sandbox, &self.path, &bytes).map_err(TodoError::Write)?;
        Ok(())
    }
}

/// Approval summary for a todo mutation: what changes, risk class.
pub fn approval(summary: &str) -> ApprovalMeta {
    ApprovalMeta {
        summary: format!("todo: {summary}"),
        risk: Risk::Write,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn sandbox() -> (PathBuf, Sandbox) {
        let dir = std::env::temp_dir().join(format!(
            "hermes-todo-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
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
}
