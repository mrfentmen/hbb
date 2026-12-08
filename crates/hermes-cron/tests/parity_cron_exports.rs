//! Source-derived parity oracle for `cron/__init__.py` @ a6d60ed.
//!
//! The upstream `tests/cron/test_completion_tail_imports.py` runs a full job
//! through the job store and scheduler (later ledger rows); the static facade
//! contract that test depends on is pinned here. Tier: unit.

use hermes_cron::exports::{
    all_exports, completion_tail_imports, is_completion_tail, resolve, Export, UnknownAttribute,
    COMPLETION_TAIL_IMPORTS, EXPORTS,
};

const UPSTREAM_EXPORTS: [(&str, &str); 11] = [
    ("JOBS_FILE", "cron.jobs"),
    ("create_job", "cron.jobs"),
    ("get_job", "cron.jobs"),
    ("list_jobs", "cron.jobs"),
    ("pause_job", "cron.jobs"),
    ("rearm_oneshot", "cron.jobs"),
    ("remove_job", "cron.jobs"),
    ("resume_job", "cron.jobs"),
    ("tick", "cron.scheduler"),
    ("trigger_job", "cron.jobs"),
    ("update_job", "cron.jobs"),
];

const UPSTREAM_TAIL: [&str; 16] = [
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

#[test]
fn export_table_and_all_match_upstream_order() {
    assert_eq!(EXPORTS.len(), UPSTREAM_EXPORTS.len());
    for (index, (name, module)) in UPSTREAM_EXPORTS.iter().enumerate() {
        assert_eq!(
            EXPORTS[index],
            Export {
                name: *name,
                module: *module,
            }
        );
    }
    assert_eq!(all_exports(), UPSTREAM_EXPORTS.map(|(name, _)| name));
}

#[test]
fn resolve_returns_declaring_module_for_every_export() {
    for (name, module) in UPSTREAM_EXPORTS {
        let export = resolve(name).expect("published name must resolve");
        assert_eq!(export.name, name);
        assert_eq!(export.module, module);
    }
}

#[test]
fn unpublished_names_mirror_attribute_error() {
    for name in ["", "missing", "worker_bootstrap", "create_execution", "run_one_job"] {
        let error = resolve(name).unwrap_err();
        assert_eq!(
            error,
            UnknownAttribute {
                name: name.to_owned(),
            }
        );
        assert_eq!(
            error.to_string(),
            format!("module 'cron' has no attribute '{name}'")
        );
    }
}

#[test]
fn completion_tail_imports_are_pinned() {
    assert_eq!(COMPLETION_TAIL_IMPORTS, UPSTREAM_TAIL);
    assert_eq!(completion_tail_imports(), UPSTREAM_TAIL.to_vec());
    for path in UPSTREAM_TAIL {
        assert!(is_completion_tail(path), "{path}");
    }
    assert!(!is_completion_tail("cron.jobs"));
    assert!(!is_completion_tail("cron.not_a_module"));
}
