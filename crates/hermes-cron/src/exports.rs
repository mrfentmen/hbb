//! Package-level export facade for `cron`.
//!
//! PARITY: `cron/__init__.py` @ a6d60ed (whole module, 53 lines).
//!
//! Upstream does three things at import: boot the external worker
//! (`cron.worker_bootstrap`, a separate ledger row), publish ten job-store
//! names plus `tick` as `__all__`, and eagerly import the completion-tail
//! modules so a run spanning an in-place `hermes update` resolves the whole
//! tail on one generation (`tests/cron/test_completion_tail_imports.py`).
//! Rust links siblings into one artifact, so generation pinning is structural;
//! this table is the source-as-oracle contract. The job and tick bodies belong
//! to later ledger rows — none are fabricated here.

/// PARITY: one `__all__` name and the sibling module that defines it
/// (`cron/__init__.py:13-25,41-53`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Export {
    pub name: &'static str,
    pub module: &'static str,
}

/// PARITY: `__all__` (`cron/__init__.py:41-53`), in upstream order.
pub const EXPORTS: [Export; 11] = [
    Export {
        name: "JOBS_FILE",
        module: "cron.jobs",
    },
    Export {
        name: "create_job",
        module: "cron.jobs",
    },
    Export {
        name: "get_job",
        module: "cron.jobs",
    },
    Export {
        name: "list_jobs",
        module: "cron.jobs",
    },
    Export {
        name: "pause_job",
        module: "cron.jobs",
    },
    Export {
        name: "rearm_oneshot",
        module: "cron.jobs",
    },
    Export {
        name: "remove_job",
        module: "cron.jobs",
    },
    Export {
        name: "resume_job",
        module: "cron.jobs",
    },
    Export {
        name: "tick",
        module: "cron.scheduler",
    },
    Export {
        name: "trigger_job",
        module: "cron.jobs",
    },
    Export {
        name: "update_job",
        module: "cron.jobs",
    },
];

/// PARITY: `__all__ = [...]` (`cron/__init__.py:41-53`), in order.
pub fn all_exports() -> Vec<&'static str> {
    EXPORTS.iter().map(|export| export.name).collect()
}

/// PARITY: dotted paths imported at package init for completion-tail
/// generation pinning (`cron/__init__.py:33-39`), in upstream order.
pub const COMPLETION_TAIL_IMPORTS: [&str; 16] = [
    "cron.delivery_outcome",
    "cron.delivery_queue",
    "cron.incidents",
    "cron.lifecycle_guard",
    "cron.notepad",
    "cron.occurrences",
    "cron.quota_hold",
    "cron.scheduler_authority",
    "cron.scheduler_failure_copy",
    "cron.scheduler_worker_failure",
    "cron.unreachable_retry",
    "gateway.media_policy",
    "gateway.media_repair",
    "gateway.response_filters",
    "gateway.outbound.send",
    "hermes_cli.sqlite_util",
];

/// PARITY: the completion-tail import manifest, in upstream order.
pub fn completion_tail_imports() -> Vec<&'static str> {
    COMPLETION_TAIL_IMPORTS.to_vec()
}

/// PARITY: the completion-tail test's `sys.modules[path]` presence check.
pub fn is_completion_tail(path: &str) -> bool {
    COMPLETION_TAIL_IMPORTS.contains(&path)
}

/// Error for a name absent from the published package surface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownAttribute {
    pub name: String,
}

impl std::fmt::Display for UnknownAttribute {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "module 'cron' has no attribute '{}'", self.name)
    }
}

impl std::error::Error for UnknownAttribute {}

/// PARITY: attribute lookup on the package facade. Every `__all__` name has
/// a defining module; any other name is an attribute error.
pub fn resolve(name: &str) -> Result<Export, UnknownAttribute> {
    EXPORTS
        .iter()
        .copied()
        .find(|export| export.name == name)
        .ok_or_else(|| UnknownAttribute {
            name: name.to_owned(),
        })
}
