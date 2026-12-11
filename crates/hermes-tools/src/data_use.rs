//! Data-use requirements collected while one tool call dispatches, ported
//! from `tools/connectors/data_use.py` @ a6d60ed (30 LOC).
//!
//! Upstream binds a sink around each dispatch with a `ContextVar`; connector
//! dispatch adds to it and the executor freezes the sink onto the tool message
//! as metadata, so the requirement never rides the model-visible result.
//!
//! The ContextVar becomes a thread-local slot (crate convention:
//! `skill_provenance`, `thread_context`). [`DataUseCollector`] is the RAII
//! equivalent of the contextmanager's `try/finally`: a nested collector has a
//! fresh sink and restores the previous one on drop, including on unwind.
//! `BTreeSet` keeps upstream's set semantics with a deterministic order.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

thread_local! {
    static SINK: RefCell<Option<Rc<RefCell<BTreeSet<String>>>>> = const { RefCell::new(None) };
}

/// Sink bound by [`collect_data_use`]; dropping it restores the parent sink.
pub struct DataUseCollector {
    sink: Rc<RefCell<BTreeSet<String>>>,
    previous: Option<Rc<RefCell<BTreeSet<String>>>>,
}

impl DataUseCollector {
    /// Requirements recorded so far (upstream `frozenset(data_use)`).
    pub fn requirements(&self) -> BTreeSet<String> {
        self.sink.borrow().clone()
    }
}

impl Drop for DataUseCollector {
    fn drop(&mut self) {
        SINK.with(|slot| *slot.borrow_mut() = self.previous.take());
    }
}

/// Bind a fresh sink to this thread until the returned guard is dropped.
pub fn collect_data_use() -> DataUseCollector {
    let sink = Rc::new(RefCell::new(BTreeSet::new()));
    let previous = SINK.with(|slot| slot.replace(Some(Rc::clone(&sink))));
    DataUseCollector { sink, previous }
}

/// Add requirements to the active sink. No-op outside a dispatch: upstream
/// uses the same path for execute_code RPC and MCP serve, where no tool
/// message is built.
pub fn record_data_use<I, S>(requires: I)
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    SINK.with(|slot| {
        if let Some(sink) = slot.borrow().as_ref() {
            sink.borrow_mut()
                .extend(requires.into_iter().map(|item| item.as_ref().to_owned()));
        }
    });
}
