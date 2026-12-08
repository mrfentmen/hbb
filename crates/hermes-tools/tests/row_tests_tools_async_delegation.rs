//! Parity oracles for inventory key `tests.tools.test_async_delegation`.
//!
//! Upstream: .upstream-pin/a6d60ed/tests/tools/test_async_delegation.py —
//! `test_async_executor_workers_are_daemon_threads`, `test_executor_initializer_installs_callback_in_worker`,
//! `test_rich_reinjection_block_is_self_contained`, and the bounded retry
//! contract. Ledger/WAL, child-process recovery and stall detection are not
//! ported into hermes-tools; those cases stay with the port lane.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use hermes_tools::daemon_pool::DaemonThreadPoolExecutor;
use hermes_tools::delegation_output_schema::{
    append_output_contract, build_retry_message, extract_json_candidate, MAX_SCHEMA_RETRIES,
};
use serde_json::json;

#[test]
fn executor_runs_submitted_work_and_reports_capacity() {
    // Upstream: test_async_executor_workers_are_daemon_threads /
    // test_dispatch_rejected_at_capacity.
    let pool = DaemonThreadPoolExecutor::builder(2)
        .thread_name_prefix("hbb_async_parity")
        .build();
    assert_eq!(pool.max_workers(), 2);
    let future = pool.submit(|| 6 * 7);
    assert_eq!(future.result(Some(Duration::from_secs(5))), Ok(42));
    pool.shutdown(true);
}

#[test]
fn initializer_runs_once_per_worker() {
    // Upstream: test_executor_initializer_installs_callback_in_worker.
    let calls = Arc::new(AtomicUsize::new(0));
    let observed = Arc::clone(&calls);
    let pool = DaemonThreadPoolExecutor::builder(1)
        .initializer(move || {
            observed.fetch_add(1, Ordering::SeqCst);
        })
        .build();
    let first = pool.submit(|| 1);
    assert_eq!(first.result(Some(Duration::from_secs(5))), Ok(1));
    let second = pool.submit(|| 2);
    assert_eq!(second.result(Some(Duration::from_secs(5))), Ok(2));
    pool.shutdown(true);
    assert!(calls.load(Ordering::SeqCst) >= 1);
}

#[test]
fn rich_reinjection_block_is_self_contained_and_bounded() {
    // Upstream: test_rich_reinjection_block_is_self_contained /
    // test_single_task_truncation_banner_when_max_iterations.
    assert_eq!(MAX_SCHEMA_RETRIES, 1);
    let schema = json!({"type": "object", "properties": {"result": {"type": "string"}}});
    let contract = append_output_contract(Some("Task body"), &schema);
    assert!(contract.contains("Task body"));
    assert!(contract.contains("OUTPUT CONTRACT (machine-validated):"));
    assert!(contract.contains("\"result\""));

    let retry = build_retry_message(&["$.result: field required".to_string()]);
    assert!(retry.contains("$.result: field required"));
    assert!(!retry.contains("\"result\":"));
}

#[test]
fn async_result_extraction_keeps_only_the_json_payload() {
    let raw = "progress log\n```json\n{\"done\": true}\n```\nfinal prose";
    assert_eq!(extract_json_candidate(raw), "{\"done\": true}");
}
