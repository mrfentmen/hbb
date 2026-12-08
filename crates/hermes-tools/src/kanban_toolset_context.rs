//! Explicit Kanban selection during one model-schema build.
//!
//! PARITY: tools/kanban_toolset_context.py @ a6d60ed (28 LOC). The registry's
//! ordinary availability cache is profile-wide, while a gateway can build
//! schemas for several platforms in the same profile concurrently. Carry only
//! the explicit selection through a scoped slot, never through process env.
//!
//! Divergence: upstream uses a `ContextVar` (task-local, copied into child
//! contexts); this synchronous crate uses a thread-local slot, so a scope
//! lives on one OS thread. Nested scopes restore the previous value on drop,
//! matching `ContextVar.reset(token)` and the upstream `finally`.

use std::cell::Cell;
use std::marker::PhantomData;

thread_local! {
    static REQUESTED: Cell<Option<bool>> = const { Cell::new(None) };
}

/// `None` outside schema assembly; otherwise whether Kanban was named
/// explicitly.
pub fn kanban_toolset_requested() -> Option<bool> {
    REQUESTED.with(Cell::get)
}

/// Restores the previous selection when the schema build ends (or unwinds).
#[must_use = "keep this guard alive for the whole schema build"]
pub struct KanbanToolsetSelection {
    previous: Option<bool>,
    // A ContextVar token cannot be reset from another context; keep the guard
    // on the thread that created it.
    _not_send: PhantomData<*const ()>,
}

impl Drop for KanbanToolsetSelection {
    fn drop(&mut self) {
        REQUESTED.with(|slot| slot.set(self.previous));
    }
}

/// An all/default selection is not an explicit workflow opt-in.
///
/// Pass `None::<&str>` (or an empty iterator) for upstream's `None`/empty
/// toolsets; any exact `"kanban"` entry opts in.
pub fn scoped_kanban_toolset_selection<I, S>(toolsets: I) -> KanbanToolsetSelection
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let previous = kanban_toolset_requested();
    let requested = toolsets
        .into_iter()
        .any(|name| name.as_ref() == "kanban");
    REQUESTED.with(|slot| slot.set(Some(requested)));
    KanbanToolsetSelection {
        previous,
        _not_send: PhantomData,
    }
}
