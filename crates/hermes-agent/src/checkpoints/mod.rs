//! Checkpoint store surfaces shared across agent entry points.
//!
//! PARITY: `agent/checkpoints/` package @ a6d60ed. Only `refs` is ported
//! here; `manager`, `maintenance`, `pruning`, and `undo_hint` remain
//! unported inventory rows in this crate's future work.

pub mod refs;

pub use refs::{resolve_checkpoint_ref, CheckpointRefError, MIN_HASH_LEN};
