//! Cost and limits hardening tests for `hermes-batch` (vibe.md V28, tasks
//! 281–290).
//!
//! The crate has NO cost API. What it really has is the raw material cost
//! accounting needs — [`Usage`] per item, carried on `ItemResult::usage`
//! inside a [`RunReport`] — and one crate-enforced limit, [`MAX_ITEMS`]
//! (the runner adds two TIME-only knobs, `RunConfig::budget` and
//! `RunConfig::item_timeout`). Everything cost-shaped here is therefore
//! test-side and measured against real `run_batch` runs; nothing pretends
//! to be production code. No mocks of the code under test, no network, no
//! credentials. Test doubles (the executor, the cap/alert/spend helpers)
//! live in THIS file only; the crate's own doubles live under its
//! `#[cfg(test)]` modules.
//!
//! ## The cost and limits matrix (task 290)
//!
//! | Limit                 | Where it lives today       | Typed error / signal           | Status |
//! |-----------------------|----------------------------|--------------------------------|--------|
//! | Batch size ≤ 10 000   | `Batch::from_items`        | `BatchError::TooManyItems`     | ENFORCED (crate) |
//! | Wall-clock budget     | `RunConfig::budget`        | `RunReport::budget_exhausted`  | ENFORCED (runner, time only) |
//! | Per-item timeout      | `RunConfig::item_timeout`  | item `Failed` ("timed out")    | ENFORCED (runner, time only) |
//! | Per-batch cost cap    | — (test-side check only)   | test-side `CostCapExceeded`    | GAP — belongs in the runner (task 281, ignored test) |
//! | Per-platform spend    | — (test-side map only)     | none                           | GAP — needs a spend ledger (task 282, ignored test) |
//! | Cost alert threshold  | — (test-side latch only)   | test-side event push           | GAP — needs a runner-side cost hook (task 283) |
//!
//! ## Cost policy per platform (task 285)
//!
//! Platform identity does not exist in the batch contract — `BatchItem`
//! carries exactly `id` and `prompt` (pinned exhaustively by
//! `task_285_documented_per_platform_policy_matches_the_checks_that_use_it`),
//! so a per-platform policy cannot attach to a run today. The policy this
//! suite applies is synthetic and test-side (`PLATFORM_POLICY`):
//!
//! - platform `alpha`: batch cost cap 500 units, alert threshold 50 units;
//! - platform `beta`: batch cost cap 10 000 units, alert threshold 100 units.
//!
//! Pricing is synthetic too ([`PRICE_PER_INPUT_TOKEN`],
//! [`PRICE_PER_OUTPUT_TOKEN`]). Production pricing, caps and thresholds
//! belong with the runner-side ledger named in the task-281/282 gaps.
//!
//! ## Named gaps (documented, ignored — never faked)
//!
//! - Task 281: the production per-batch cost cap belongs in the runner
//!   (`run_batch` must stop scheduling when the summed item cost crosses a
//!   configured cap and report a typed error). Pinned by the ignored
//!   `task_281_named_gap_runner_side_cost_cap_with_typed_error`, which fails
//!   loudly with the build order if un-ignored early.
//! - Task 282: `crates/hermes-platforms/src/metrics.rs` — the planned
//!   `DeliveryMetrics` spend-tracking analog — does not exist in this tree,
//!   and `hermes-batch` has no dependency on `hermes-platforms` either, so
//!   per-platform spend can only be tracked test-side. Pinned by the ignored
//!   `task_282_named_gap_production_per_platform_spend_ledger`.
//!
//! ## Audits
//!
//! - Task 286: the cost summary (this file's [`CostSummary`], the Debug a
//!   log line would carry) aggregates usage numbers only — proven by running
//!   a batch whose prompts carry a planted FAKE credential and asserting the
//!   summary and the `RunReport` Debug carry no token-shaped strings.
//! - Task 287: the crate reads no environment variables (source audit) and
//!   every usage number in this suite is a synthetic constant.
//! - Task 288: no-mock audit — comment-stripped crate source carries no
//!   `todo!`/`unimplemented!`/mock/fake/stub markers, and both error enums
//!   are exactly their real variants (exhaustive matches break on additions).
//! - Task 289: secret scan for the cost fixtures. There is no
//!   `tests/fixtures/` directory yet (fixtures are inline constants here);
//!   the scan wires the directory in for when real fixture files land and
//!   proves the scanner on real files today. The workspace-wide fixture
//!   sweep is task 295's job, not this one.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use hermes_batch::{
    run_batch, Batch, BatchError, BatchItem, CancelToken, ItemExecutor, ItemResult, JobId,
    JobState, RunConfig, RunReport, RunnerError, Usage, MAX_ITEMS,
};

// ---------------------------------------------------------------------------
// Synthetic pricing and per-platform policy (test-side; see module docs).
// ---------------------------------------------------------------------------

/// Synthetic pricing (this file only): one cost unit per input token.
const PRICE_PER_INPUT_TOKEN: u64 = 1;

/// Synthetic pricing (this file only): three cost units per output token.
/// Output is priced higher on purpose so the cap and alert checks below
/// cannot pass by accidental symmetry with the input sums.
const PRICE_PER_OUTPUT_TOKEN: u64 = 3;

/// vibe.md V28 task 281 — the per-batch cost model over [`Usage`], a pure
/// function IN THE TEST because the crate has no cost API. Production
/// pricing belongs with the runner-side ledger (tasks 281/282 gaps).
fn cost_of(usage: Usage) -> u64 {
    usage.input_tokens * PRICE_PER_INPUT_TOKEN + usage.output_tokens * PRICE_PER_OUTPUT_TOKEN
}

/// vibe.md V28 task 281 — the per-batch cost-cap check, as a small pure fn
/// IN THE TEST (the crate has no cost API). The cap is inclusive: a total
/// exactly at `cap` is allowed, one unit over is not.
fn cost_limit_exceeded(total: u64, cap: u64) -> bool {
    total > cap
}

/// The typed rejection the cap check reports (task 281). This is the
/// test-side SPEC of the typed error the runner must grow — see the ignored
/// `task_281_named_gap_runner_side_cost_cap_with_typed_error`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct CostCapExceeded {
    total: u64,
    cap: u64,
}

impl std::fmt::Display for CostCapExceeded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "cost cap exceeded: total {} > cap {}",
            self.total, self.cap
        )
    }
}

/// Enforce the cap: `Ok(())` at or under, typed rejection over (task 281).
fn enforce_cost_cap(total: u64, cap: u64) -> Result<(), CostCapExceeded> {
    if cost_limit_exceeded(total, cap) {
        Err(CostCapExceeded { total, cap })
    } else {
        Ok(())
    }
}

/// Sum the usage across a run report (task 281 helper): items without
/// usage (failed / cancelled / queued) contribute nothing.
fn sum_usage(report: &RunReport) -> Usage {
    report
        .results
        .iter()
        .fold(Usage::default(), |acc, r| match r.usage {
            Some(u) => Usage {
                input_tokens: acc.input_tokens + u.input_tokens,
                output_tokens: acc.output_tokens + u.output_tokens,
            },
            None => acc,
        })
}

/// Platform label, alpha (task 285). Platforms are SIMULATED here: the
/// batch contract has no platform identity, so each platform is a label
/// over a whole run whose executor reports that platform's usage profile.
const PLATFORM_ALPHA: &str = "alpha";

/// Platform label, beta (task 285).
const PLATFORM_BETA: &str = "beta";

/// Test-side per-platform cost policy (task 285): the numbers documented in
/// the module docs are pinned against these constants by
/// `task_285_documented_per_platform_policy_matches_the_checks_that_use_it`,
/// and tasks 281/283 draw their cap and threshold from this one table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PlatformPolicy {
    batch_cost_cap: u64,
    alert_threshold: u64,
}

/// The documented policy table (module docs, task 285) — single source for
/// the cap and alert checks in this file.
const PLATFORM_POLICY: &[(&str, PlatformPolicy)] = &[
    (
        PLATFORM_ALPHA,
        PlatformPolicy {
            batch_cost_cap: 500,
            alert_threshold: 50,
        },
    ),
    (
        PLATFORM_BETA,
        PlatformPolicy {
            batch_cost_cap: 10_000,
            alert_threshold: 100,
        },
    ),
];

/// The policy for one platform label; unknown labels are a test bug.
fn platform_policy(name: &str) -> PlatformPolicy {
    PLATFORM_POLICY
        .iter()
        .find(|(platform, _)| *platform == name)
        .map(|(_, policy)| *policy)
        .unwrap_or_else(|| panic!("no documented policy for platform {name:?}"))
}

// ---------------------------------------------------------------------------
// Test doubles for the runner's executor seam (this file only).
// ---------------------------------------------------------------------------

/// Test double for [`ItemExecutor`]: reports a fixed synthetic [`Usage`]
/// per executed item and counts executions. Lives in THIS file only.
struct UsageExecutor {
    usage: Usage,
    executions: AtomicUsize,
}

impl UsageExecutor {
    fn new(usage: Usage) -> Self {
        Self {
            usage,
            executions: AtomicUsize::new(0),
        }
    }

    fn executions(&self) -> usize {
        self.executions.load(Ordering::SeqCst)
    }
}

impl ItemExecutor for UsageExecutor {
    fn execute(
        &self,
        _item: &BatchItem,
        _cancel: &CancelToken,
    ) -> Result<Option<Usage>, RunnerError> {
        self.executions.fetch_add(1, Ordering::SeqCst);
        Ok(Some(self.usage))
    }
}

/// Run `n` items through the REAL runner, each executing to completion with
/// a fixed synthetic [`Usage`]. Returns the real [`RunReport`].
fn run_with_usage(n: usize, per_item: Usage) -> RunReport {
    let items: Vec<BatchItem> = (0..n)
        .map(|i| BatchItem {
            id: JobId::try_new(format!("cost-{i}")).unwrap(),
            prompt: format!("synthetic prompt {i}"),
        })
        .collect();
    let batch = Batch::from_items(items).unwrap();
    run_batch(
        &batch,
        &UsageExecutor::new(per_item),
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    )
}

// ---------------------------------------------------------------------------
// Task 281 — per-batch cost cap with a typed error (test-side check).
// ---------------------------------------------------------------------------

/// vibe.md V28 task 281: a per-batch cost cap rejects an over-budget run
/// with a typed error. The runs are real `run_batch` calls; the cap check
/// is this file's pure [`cost_limit_exceeded`] applied to usage summed from
/// the real report ([`sum_usage`]), and the typed rejection is
/// [`CostCapExceeded`]. The PRODUCTION cap belongs in the runner — the
/// ignored `task_281_named_gap_runner_side_cost_cap_with_typed_error` pins
/// that gap and names exactly what must be built.
#[test]
fn task_281_cost_cap_rejects_an_over_budget_run_with_a_typed_error() {
    let policy = platform_policy(PLATFORM_ALPHA); // batch_cost_cap: 500
                                                  // 10 in / 2 out per item = 10*1 + 2*3 = 16 units per item.
    let per_item = Usage {
        input_tokens: 10,
        output_tokens: 2,
    };

    // Under the cap: 31 items x 16 = 496 <= 500 — accepted.
    let under = run_with_usage(31, per_item);
    assert!(under.results.iter().all(|r| r.state == JobState::Done));
    let under_total = cost_of(sum_usage(&under));
    assert_eq!(under_total, 496);
    assert!(!cost_limit_exceeded(under_total, policy.batch_cost_cap));
    assert_eq!(enforce_cost_cap(under_total, policy.batch_cost_cap), Ok(()));

    // Over the cap: 32 items x 16 = 512 > 500 — typed rejection carrying
    // the exact total and cap.
    let over = run_with_usage(32, per_item);
    assert!(over.results.iter().all(|r| r.state == JobState::Done));
    let over_total = cost_of(sum_usage(&over));
    assert_eq!(over_total, 512);
    assert!(cost_limit_exceeded(over_total, policy.batch_cost_cap));
    assert_eq!(
        enforce_cost_cap(over_total, policy.batch_cost_cap),
        Err(CostCapExceeded {
            total: 512,
            cap: 500
        })
    );

    // The boundary is inclusive at the cap, rejected one unit over.
    assert!(!cost_limit_exceeded(500, 500));
    assert!(cost_limit_exceeded(501, 500));

    // The rejection renders like a real error, naming both numbers.
    assert_eq!(
        CostCapExceeded {
            total: 512,
            cap: 500
        }
        .to_string(),
        "cost cap exceeded: total 512 > cap 500"
    );
}

/// vibe.md V28 task 281 — the NAMED GAP: the production per-batch cost cap
/// belongs in the runner, not in a test-side check over a finished report.
/// Exactly what must be built:
/// 1. `RunConfig::cost_cap: Option<u64>` (or an equivalent cost budget
///    alongside the existing time `budget`);
/// 2. a typed `RunnerError::CostCapExceeded { total, cap }` (or a
///    `RunReport::cost_cap_exceeded` flag with the numbers attached);
/// 3. `run_batch` summing item usage as it resolves and stopping
///    scheduling when the cap crosses, marking the rest like the
///    time-budget path does.
///
/// Un-ignoring this test before that lands fails on the panic below.
#[test]
#[ignore = "gap (task 281): the runner has no per-batch cost cap — build RunConfig::cost_cap + a typed RunnerError::CostCapExceeded { total, cap } that stops scheduling; until then the only cap is this file's test-side cost_limit_exceeded over a finished RunReport"]
fn task_281_named_gap_runner_side_cost_cap_with_typed_error() {
    // Today's honest state, probed for the flip: an over-cap run completes
    // in full — the runner has no cost awareness at all.
    let over = run_with_usage(
        32,
        Usage {
            input_tokens: 10,
            output_tokens: 2,
        },
    );
    let total = cost_of(sum_usage(&over));
    assert_eq!(total, 512);
    assert!(cost_limit_exceeded(
        total,
        platform_policy(PLATFORM_ALPHA).batch_cost_cap
    ));
    assert!(
        over.results.iter().all(|r| r.state == JobState::Done),
        "today the runner runs the whole over-cap batch"
    );

    panic!(
        "task 281 gap: no runner-side per-batch cost cap with a typed error exists — \
         see the #[ignore] reason for exactly what must be built"
    );
}

// ---------------------------------------------------------------------------
// Task 282 — per-platform spend tracking (test-side map over real runs).
// ---------------------------------------------------------------------------

/// Platform-alpha spend fixture (task 282): two jobs; the alpha executor
/// profile bills 10 input / 2 output tokens per item.
const FIXTURE_ALPHA_JSONL: &str = "{\"id\": \"spend-a1\", \"prompt\": \"alpha job one\"}\n\
                                   {\"id\": \"spend-a2\", \"prompt\": \"alpha job two\"}\n";

/// Platform-beta spend fixture (task 282): three jobs; the beta executor
/// profile bills 7 input / 3 output tokens per item.
const FIXTURE_BETA_JSONL: &str = "{\"id\": \"spend-b1\", \"prompt\": \"beta job one\"}\n\
                                  {\"id\": \"spend-b2\", \"prompt\": \"beta job two\"}\n\
                                  {\"id\": \"spend-b3\", \"prompt\": \"beta job three\"}\n";

/// Test-side per-platform spend map (task 282): platform label -> usage
/// summed across that platform's real runs. Production tracking is the
/// ignored `task_282_named_gap_production_per_platform_spend_ledger` gap.
#[derive(Debug, Default)]
struct PlatformSpend {
    totals: HashMap<String, Usage>,
}

impl PlatformSpend {
    /// Fold one real run report into a platform's running totals.
    fn record(&mut self, platform: &str, report: &RunReport) {
        let usage = sum_usage(report);
        let entry = self.totals.entry(platform.to_string()).or_default();
        entry.input_tokens += usage.input_tokens;
        entry.output_tokens += usage.output_tokens;
    }

    /// The platform's spend in synthetic cost units.
    fn cost(&self, platform: &str) -> u64 {
        self.totals.get(platform).map(|u| cost_of(*u)).unwrap_or(0)
    }

    /// The usage across every tracked platform.
    fn total_usage(&self) -> Usage {
        self.totals.values().fold(Usage::default(), |acc, u| Usage {
            input_tokens: acc.input_tokens + u.input_tokens,
            output_tokens: acc.output_tokens + u.output_tokens,
        })
    }
}

/// vibe.md V28 task 282: per-platform spend tracking. Platforms are
/// simulated by DISTINCT usage profiles (the batch contract has no platform
/// identity); the two runs are real `run_batch` calls over real parsed
/// fixtures, and the accumulation is a test-side [`PlatformSpend`] map.
#[test]
fn task_282_per_platform_spend_totals_sum_across_real_runs() {
    let alpha_batch = Batch::from_jsonl(FIXTURE_ALPHA_JSONL).unwrap();
    let beta_batch = Batch::from_jsonl(FIXTURE_BETA_JSONL).unwrap();

    // Platform alpha's profile: 10 in / 2 out per item.
    let alpha_report = run_batch(
        &alpha_batch,
        &UsageExecutor::new(Usage {
            input_tokens: 10,
            output_tokens: 2,
        }),
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );
    // Platform beta's profile: 7 in / 3 out per item.
    let beta_report = run_batch(
        &beta_batch,
        &UsageExecutor::new(Usage {
            input_tokens: 7,
            output_tokens: 3,
        }),
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );

    let mut spend = PlatformSpend::default();
    spend.record(PLATFORM_ALPHA, &alpha_report);
    spend.record(PLATFORM_BETA, &beta_report);
    // A second alpha run must ACCUMULATE, not replace: spend is per
    // platform across runs.
    spend.record(PLATFORM_ALPHA, &alpha_report);

    // alpha: two runs x (2 items x 10 in / 2 out) = 40 in / 8 out.
    assert_eq!(
        spend.totals[PLATFORM_ALPHA],
        Usage {
            input_tokens: 40,
            output_tokens: 8
        }
    );
    // beta: one run x (3 items x 7 in / 3 out) = 21 in / 9 out.
    assert_eq!(
        spend.totals[PLATFORM_BETA],
        Usage {
            input_tokens: 21,
            output_tokens: 9
        }
    );
    assert_eq!(
        spend.cost(PLATFORM_ALPHA),
        40 * PRICE_PER_INPUT_TOKEN + 8 * PRICE_PER_OUTPUT_TOKEN
    );
    assert_eq!(
        spend.cost(PLATFORM_BETA),
        21 * PRICE_PER_INPUT_TOKEN + 9 * PRICE_PER_OUTPUT_TOKEN
    );

    // Conservation: the per-platform sums equal the global sum.
    let global = spend.total_usage();
    assert_eq!(
        global,
        Usage {
            input_tokens: 61,
            output_tokens: 17
        }
    );
    assert_eq!(
        cost_of(global),
        spend.cost(PLATFORM_ALPHA) + spend.cost(PLATFORM_BETA)
    );

    // A platform never run costs nothing.
    assert_eq!(spend.cost("untracked"), 0);
}

/// vibe.md V28 task 282 — the NAMED GAP: per-platform spend tracking has no
/// production home. Exactly what must be built:
/// 1. `crates/hermes-platforms/src/metrics.rs` exposing the planned
///    `DeliveryMetrics` spend-tracking analog (per-platform totals over
///    `hermes_batch::Usage`, with a record-per-run entry point);
/// 2. a place where `run_batch` completes are folded into that ledger per
///    platform (either a runner-side hook or a host-level wrapper — the
///    batch contract itself carries no platform identity);
/// 3. or, if the ledger belongs to the batch crate instead, a
///    `PlatformSpend`-shaped type in the runner API so callers stop
///    re-implementing accumulation.
///
/// Un-ignoring this test before that lands fails on the panic below.
#[test]
#[ignore = "gap (task 282): per-platform spend tracking has no production home — crates/hermes-platforms/src/metrics.rs (the planned DeliveryMetrics spend-tracking analog) does not exist and hermes-batch does not depend on hermes-platforms; build the ledger where runs are recorded and fold per-item Usage into per-platform totals there"]
fn task_282_named_gap_production_per_platform_spend_ledger() {
    // The test-side map works today (the active task-282 test pins it);
    // what does not exist is anything production-side to assert against.
    // Probe the state the ledger must replace, then fail loudly.
    let report = run_with_usage(
        2,
        Usage {
            input_tokens: 10,
            output_tokens: 2,
        },
    );
    let mut spend = PlatformSpend::default();
    spend.record(PLATFORM_ALPHA, &report);
    assert_eq!(
        spend.totals[PLATFORM_ALPHA],
        Usage {
            input_tokens: 20,
            output_tokens: 4
        }
    );

    panic!(
        "task 282 gap: no DeliveryMetrics / metrics.rs in hermes-platforms and no \
         per-platform ledger in hermes-batch — only this file's test-side \
         PlatformSpend map tracks spend"
    );
}

// ---------------------------------------------------------------------------
// Task 283 — cost-alert threshold fires exactly once (recorded event).
// ---------------------------------------------------------------------------

/// A recorded cost-alert event (task 283): the cumulative cost at the
/// moment the threshold was first reached, plus the threshold itself.
#[derive(Debug, PartialEq, Eq)]
struct CostAlertEvent {
    cumulative_cost: u64,
    threshold: u64,
}

/// Test-side edge-triggered cost alert (task 283): the recorded event is a
/// [`Vec`] push, and the latch fires EXACTLY ONCE when the cumulative cost
/// first reaches `threshold` — never again while it stays crossed.
#[derive(Debug)]
struct CostAlert {
    threshold: u64,
    fired: bool,
    events: Vec<CostAlertEvent>,
}

impl CostAlert {
    fn new(threshold: u64) -> Self {
        Self {
            threshold,
            fired: false,
            events: Vec::new(),
        }
    }

    /// Observe one new cumulative total; push an event only on the first
    /// crossing (`>=` semantics: reaching the threshold counts as crossed).
    fn observe(&mut self, cumulative_cost: u64) {
        if !self.fired && cumulative_cost >= self.threshold {
            self.fired = true;
            self.events.push(CostAlertEvent {
                cumulative_cost,
                threshold: self.threshold,
            });
        }
    }
}

/// vibe.md V28 task 283: a cost-alert threshold fires exactly once when
/// crossed, recorded as a pushed event. The alert is a test-side
/// edge-triggered latch fed by a REAL report's cumulative cost in input
/// order; production alerting would hook the runner's cost path (the
/// task-281/282 gaps — no runner-side cost hook exists yet).
#[test]
fn task_283_cost_alert_fires_exactly_once_when_the_threshold_is_crossed() {
    // 5 items x (5 in / 5 out) = 5*1 + 5*3 = 20 units each: cumulative
    // 20, 40, 60, 80, 100.
    let report = run_with_usage(
        5,
        Usage {
            input_tokens: 5,
            output_tokens: 5,
        },
    );
    assert!(report.results.iter().all(|r| r.state == JobState::Done));

    let mut cumulative = 0u64;
    let mut alert = CostAlert::new(platform_policy(PLATFORM_ALPHA).alert_threshold); // 50
    for result in &report.results {
        if let Some(usage) = result.usage {
            cumulative += cost_of(usage);
            alert.observe(cumulative);
        }
    }
    // Crossed once (60 >= 50), never again (80, 100 stay silent).
    assert_eq!(
        alert.events,
        vec![CostAlertEvent {
            cumulative_cost: 60,
            threshold: 50
        }]
    );
    assert!(alert.fired);

    // Boundary: reaching the threshold exactly counts as crossed.
    let mut cumulative = 0u64;
    let mut exact = CostAlert::new(100);
    for result in &report.results {
        if let Some(usage) = result.usage {
            cumulative += cost_of(usage);
            exact.observe(cumulative);
        }
    }
    assert_eq!(
        exact.events,
        vec![CostAlertEvent {
            cumulative_cost: 100,
            threshold: 100
        }]
    );

    // A threshold never reached stays silent — no spurious event.
    let mut cumulative = 0u64;
    let mut quiet = CostAlert::new(1_000);
    for result in &report.results {
        if let Some(usage) = result.usage {
            cumulative += cost_of(usage);
            quiet.observe(cumulative);
        }
    }
    assert!(quiet.events.is_empty());
    assert!(!quiet.fired);
}

// ---------------------------------------------------------------------------
// Task 284 — oversized batch rejected BEFORE execution.
// ---------------------------------------------------------------------------

/// vibe.md V28 task 284: an oversized batch is rejected by
/// `Batch::from_items` with the typed `BatchError::TooManyItems` BEFORE any
/// run starts. The gate is structural: the rejection leaves no `Batch`
/// value, and `run_batch` takes `&Batch`, so the run below is unreachable
/// for oversized input — there is no code path that executes an unvalidated
/// batch. The executor is the run that never starts.
#[test]
fn task_284_oversized_batch_rejected_with_too_many_items_before_any_execution() {
    let mut items = Vec::with_capacity(MAX_ITEMS + 1);
    for i in 0..=MAX_ITEMS {
        items.push(BatchItem {
            id: JobId::try_new(format!("over-{i}")).unwrap(),
            prompt: "p".into(),
        });
    }
    let executor = UsageExecutor::new(Usage {
        input_tokens: 1,
        output_tokens: 1,
    });

    // Rejection first, at construction time, with the exact typed fields.
    match Batch::from_items(items) {
        Err(err @ BatchError::TooManyItems { max, got }) => {
            assert_eq!(max, MAX_ITEMS);
            assert_eq!(got, MAX_ITEMS + 1);
            assert_eq!(
                err.to_string(),
                format!(
                    "batch exceeds the maximum of {MAX_ITEMS} items (got {})",
                    MAX_ITEMS + 1
                )
            );
        }
        Ok(_) => panic!("an oversized batch must never validate"),
        Err(other) => panic!("expected TooManyItems, got {other:?}"),
    }

    // `run_batch(&batch, &executor, ...)` is never reached: no `Batch`
    // value exists to pass it. The executor was built for this run and
    // executed nothing. (Trivially true by construction — that IS the
    // guarantee, validation structurally precedes execution. The count
    // makes the invariant explicit and would catch a future refactor that
    // fabricates a Batch around the failure.)
    assert_eq!(
        executor.executions(),
        0,
        "task 284: no execution before validation"
    );
}

// ---------------------------------------------------------------------------
// Task 285 — per-platform cost policy (module docs + pinning test).
// ---------------------------------------------------------------------------

/// vibe.md V28 task 285: the per-platform cost policy, documented in this
/// file's module docs and pinned here against the constants the test-side
/// checks actually use — plus the crate-side reality that keeps the policy
/// honest: the batch contract carries no platform identity, so per-platform
/// policy can only live outside the crate today.
#[test]
fn task_285_documented_per_platform_policy_matches_the_checks_that_use_it() {
    // The documented numbers (module docs, task 285) are exactly the
    // constants tasks 281 and 283 apply.
    assert_eq!(
        platform_policy(PLATFORM_ALPHA),
        PlatformPolicy {
            batch_cost_cap: 500,
            alert_threshold: 50
        }
    );
    assert_eq!(
        platform_policy(PLATFORM_BETA),
        PlatformPolicy {
            batch_cost_cap: 10_000,
            alert_threshold: 100
        }
    );

    // Crate-side reality: `BatchItem` has exactly `id` and `prompt` — this
    // exhaustive destructuring (no `..rest`) breaks compilation if a
    // platform field is ever added, which would make a per-platform policy
    // attachable for real and demand a docs update.
    let item = BatchItem {
        id: JobId::try_new("policy-285").unwrap(),
        prompt: "policy probe".into(),
    };
    let BatchItem { id: _, prompt: _ } = item;

    // And the only crate-enforced limit remains the item cap.
    assert_eq!(MAX_ITEMS, 10_000);
}

// ---------------------------------------------------------------------------
// Task 286 — the cost summary never carries credentials.
// ---------------------------------------------------------------------------

/// A planted FAKE credential for the task-286 prompt fixture. Not a secret;
/// marked per the crate's `secret-scan: allow` convention so any future
/// repo-wide scan skips this line.
const PLANTED_FAKE_TOKEN: &str = "sk-plantedabcdefgh88"; // secret-scan: allow (planted fake, single-purpose test value)

/// The credential-bearing prompt fixture for task 286, built so the planted
/// token exists on exactly one marked source line ([`PLANTED_FAKE_TOKEN`]'s).
fn credential_prompt_fixture() -> String {
    format!(
        "{{\"id\": \"cred-a\", \"prompt\": \"call {PLANTED_FAKE_TOKEN} now\"}}\n\
         {{\"id\": \"cred-b\", \"prompt\": \"second job\"}}\n"
    )
}

/// Test-side cost summary (task 286): aggregated numbers and a platform
/// label only. THIS Debug is what the task-286 test audits — it is built
/// from `ItemResult.usage` alone, so prompt text and credentials have no
/// path into it.
#[derive(Debug)]
struct CostSummary {
    #[allow(dead_code)]
    // the platform key is the map key; the field keeps the record self-describing
    platform: String,
    items: usize,
    total_usage: Usage,
    total_cost: u64,
}

impl CostSummary {
    fn from_report(platform: &str, report: &RunReport) -> Self {
        let total_usage = sum_usage(report);
        Self {
            platform: platform.to_string(),
            items: report.results.len(),
            total_usage,
            total_cost: cost_of(total_usage),
        }
    }
}

/// vibe.md V28 task 286: the cost code (this file's summary helpers) never
/// logs credentials. A real run is fed prompts carrying a planted FAKE
/// credential; both the runner's own `RunReport` Debug and the test-side
/// summary Debug must carry no token-shaped strings — the cost path
/// aggregates numbers, never text.
#[test]
fn task_286_cost_summary_debug_never_carries_token_shaped_strings() {
    let batch = Batch::from_jsonl(&credential_prompt_fixture()).unwrap();
    // Fixture sanity: the inputs really carried the planted fake credential.
    assert!(
        batch.items()[0].prompt.contains(PLANTED_FAKE_TOKEN),
        "the fixture must carry the planted fake credential for this audit to be real"
    );

    let report = run_batch(
        &batch,
        &UsageExecutor::new(Usage {
            input_tokens: 4,
            output_tokens: 1,
        }),
        &RunConfig::default(),
        &CancelToken::new(),
        &[],
        None,
    );

    // The runner's own report Debug carries ids/states/usage — never prompts.
    let report_dump = format!("{report:?}");
    assert!(
        !report_dump.contains(PLANTED_FAKE_TOKEN),
        "RunReport Debug must not carry prompt text"
    );

    // The cost summary Debug carries the label and numbers only.
    let summary = CostSummary::from_report(PLATFORM_ALPHA, &report);
    let dump = format!("{summary:?}");
    assert!(
        !dump.contains(PLANTED_FAKE_TOKEN),
        "the cost summary must not carry the planted credential"
    );
    assert!(
        !contains_prefixed_secret(&dump, "sk-", 16),
        "no sk- shaped token in the cost summary"
    );
    assert!(
        !contains_prefixed_secret(&dump, "AKIA", 16),
        "no AKIA-shaped token in the cost summary"
    );

    // Non-vacuity: the summary really aggregated the run (2 items x 4/1).
    assert!(dump.contains(PLATFORM_ALPHA));
    assert_eq!(summary.items, 2);
    assert_eq!(
        summary.total_usage,
        Usage {
            input_tokens: 8,
            output_tokens: 2
        }
    );
    assert_eq!(
        summary.total_cost,
        8 * PRICE_PER_INPUT_TOKEN + 2 * PRICE_PER_OUTPUT_TOKEN
    );
}

// ---------------------------------------------------------------------------
// Tasks 287 / 288 / 289 — source audits (std::fs over CARGO_MANIFEST_DIR).
// ---------------------------------------------------------------------------

/// Recursively collect files under `dir`; when `rs_only`, keep only `.rs`.
fn collect_files(dir: &Path, rs_only: bool, out: &mut Vec<PathBuf>) {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_files(&path, rs_only, out);
        } else if !rs_only || path.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

/// The crate root, for the std::fs audits (tasks 287–289).
fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Scan-ready text: lines that are comments (task 288: skip comment lines)
/// or carry the crate's `secret-scan: allow` planted-fake marker are
/// dropped. Everything else survives verbatim.
fn scan_lines(text: &str) -> String {
    text.lines()
        .filter(|line| {
            let trimmed = line.trim_start();
            !trimmed.starts_with("//") && !line.contains("secret-scan: allow")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Assert none of `needles` survives comment-stripping in any of `files`.
fn assert_absent_in_code(files: &[PathBuf], needles: &[&str], context: &str) {
    for path in files {
        let text = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("{context}: cannot read {}: {e}", path.display()));
        let code = scan_lines(&text).to_lowercase();
        for needle in needles {
            assert!(
                !code.contains(needle),
                "{context}: {} contains {needle:?} — forbidden by this audit",
                path.display()
            );
        }
    }
}

/// True if `text` contains a credential-shaped `prefix` key: the prefix at
/// a token boundary (so prose like "task-289" does not match `sk-`)
/// followed by at least `min_len` token characters (task 289's shape check:
/// `sk-` + 16, `AKIA` + 16).
fn contains_prefixed_secret(text: &str, prefix: &str, min_len: usize) -> bool {
    let bytes = text.as_bytes();
    let mut from = 0;
    while let Some(rel) = text[from..].find(prefix) {
        let idx = from + rel;
        let boundary = idx == 0 || !bytes[idx - 1].is_ascii_alphanumeric();
        if boundary {
            let rest = &text[idx + prefix.len()..];
            let run = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .count();
            if run >= min_len {
                return true;
            }
        }
        from = idx + prefix.len();
    }
    false
}

/// vibe.md V28 task 287: no live credentials anywhere in the cost path.
/// The crate reads no environment variables at all (the audit below), and
/// every usage number in this suite is a synthetic constant — the sums
/// asserted by tasks 281–283 come from the fixtures alone. The one
/// env-adjacent call in the crate, `std::env::temp_dir()`, reads a temp
/// path convention, never a credential, and matches neither needle.
#[test]
fn task_287_batch_crate_reads_no_environment_variables() {
    let mut sources = Vec::new();
    collect_files(&crate_dir().join("src"), true, &mut sources);
    assert!(
        sources.len() >= 3,
        "expected the crate's real sources (lib, runner, trajectories); found {} .rs files",
        sources.len()
    );
    // The needles are built via concat! so this file's own audit list does
    // not contain the literal (the V27 cross-file scan would flag it).
    let env_needle = concat!("env:", ":var");
    let os_needle = concat!("var_", "os");
    assert_absent_in_code(
        &sources,
        &[env_needle, os_needle],
        "task 287: the batch crate must read no environment variables",
    );
}

/// vibe.md V28 task 288 — source half: the batch crate's real source
/// contains no `todo!`/`unimplemented!` placeholders and no
/// mock/fake/stub vocabulary outside comments.
#[test]
fn task_288_batch_crate_source_contains_no_mock_fake_stub_or_todo_markers() {
    let mut sources = Vec::new();
    collect_files(&crate_dir().join("src"), true, &mut sources);
    assert!(
        sources.len() >= 3,
        "expected the crate's real sources; found {} .rs files",
        sources.len()
    );
    assert_absent_in_code(
        &sources,
        &["todo!", "unimplemented!", "mock", "fake", "stub"],
        "task 288: batch crate source must contain no mock/fake/stub/todo markers",
    );
}

/// Exhaustive match over `BatchError` — the compile-time half of the
/// task-288 no-mock audit: the variant set is EXACTLY these five real
/// variants. Adding any variant (e.g. a mock variant) breaks compilation
/// and fails the audit loudly.
fn describe_batch_error(err: &BatchError) -> &'static str {
    match err {
        BatchError::EmptyBatch => "empty",
        BatchError::DuplicateJobId(_) => "duplicate-id",
        BatchError::TooManyItems { .. } => "too-many-items",
        BatchError::InvalidInput { .. } => "invalid-input",
        BatchError::Io(_) => "io",
    }
}

/// Exhaustive match over `RunnerError` — the same compile-time half for the
/// runner's two real variants.
fn describe_runner_error(err: &RunnerError) -> &'static str {
    match err {
        RunnerError::Failed { .. } => "failed",
        RunnerError::Fatal(_) => "fatal",
    }
}

/// vibe.md V28 task 288 — variant half: every error variant is real and
/// constructible, the variant sets are exactly the real ones (no mock
/// variants — enforced by the exhaustive matches above), and the runner
/// error kinds are the two real ones.
#[test]
fn task_288_every_batch_and_runner_error_variant_is_real_and_constructible() {
    let batch_errors = [
        BatchError::EmptyBatch,
        BatchError::DuplicateJobId("d".into()),
        BatchError::TooManyItems {
            max: MAX_ITEMS,
            got: MAX_ITEMS + 1,
        },
        BatchError::InvalidInput {
            location: "line 1".into(),
            reason: "r".into(),
        },
        BatchError::Io(std::io::Error::other("io")),
    ];
    let kinds: Vec<&str> = batch_errors.iter().map(describe_batch_error).collect();
    assert_eq!(
        kinds,
        [
            "empty",
            "duplicate-id",
            "too-many-items",
            "invalid-input",
            "io"
        ],
        "the batch error set must be exactly the five real variants"
    );

    let runner_errors = [
        RunnerError::Failed {
            id: "j0".into(),
            message: "m".into(),
        },
        RunnerError::Fatal("f".into()),
    ];
    let kinds: Vec<&str> = runner_errors.iter().map(describe_runner_error).collect();
    assert_eq!(
        kinds,
        ["failed", "fatal"],
        "the runner error set must be exactly the two real variants"
    );
}

/// Planted FAKE keys for the task-289 scanner self-proof. Not secrets;
/// marked per the crate's `secret-scan: allow` convention so any future
/// repo-wide scan skips these lines.
const SCAN_SELF_PLANTED_SK: &str = "sk-selfproof0123456789abcdef"; // secret-scan: allow (planted fake)
const SCAN_SELF_PLANTED_AKIA: &str = "AKIASELFPROOF01234567"; // secret-scan: allow (planted fake)

/// vibe.md V28 task 289: a secret scan for the cost fixtures. This crate
/// has no `tests/fixtures/` directory yet — its cost fixtures are the
/// inline constants of this file — so the scan wires the directory in for
/// when real fixture files land (the walk covers it automatically) and
/// proves the scanner on real files today: it detects `sk-`/`AKIA`-shaped
/// tokens in real files, passes clean content, and honors the crate's
/// `secret-scan: allow` planted-fake convention. (The workspace-wide
/// fixture sweep is task 295, not this task.)
#[test]
fn task_289_secret_scan_covers_the_cost_fixtures_dir() {
    let fixtures = crate_dir().join("tests").join("fixtures");

    if fixtures.is_dir() {
        let mut files = Vec::new();
        collect_files(&fixtures, false, &mut files);
        assert!(
            !files.is_empty(),
            "tests/fixtures/ must be non-empty so this scan cannot pass vacuously"
        );
        for path in &files {
            let text = fs::read_to_string(path)
                .unwrap_or_else(|e| panic!("cannot read fixture {}: {e}", path.display()));
            let scan = scan_lines(&text);
            assert!(
                !contains_prefixed_secret(&scan, "sk-", 16),
                "{}: credential-shaped sk- key found",
                path.display()
            );
            assert!(
                !contains_prefixed_secret(&scan, "AKIA", 16),
                "{}: credential-shaped AKIA key found",
                path.display()
            );
        }
    } else {
        // Honest state, pinned so it cannot rot: today there is no fixtures
        // dir. If one appears without this branch being revisited, this
        // assertion fails and forces the scan to be pointed at it.
        assert!(
            !fixtures.exists(),
            "tests/fixtures/ appeared — point the task-289 scan at it (and un-pin this branch)"
        );

        // Scanner self-proof on real files (a temp dir stands in for the
        // fixtures root; every planted value here is fake).
        let dir = tempfile::tempdir().unwrap();
        let dirty_sk = dir.path().join("dirty-sk.jsonl");
        fs::write(
            &dirty_sk,
            format!("{{\"id\": \"x\", \"token\": \"{SCAN_SELF_PLANTED_SK}\"}}\n"),
        )
        .unwrap();
        let dirty_akia = dir.path().join("dirty-akia.jsonl");
        fs::write(
            &dirty_akia,
            format!("{{\"id\": \"y\", \"token\": \"{SCAN_SELF_PLANTED_AKIA}\"}}\n"),
        )
        .unwrap();
        let clean = dir.path().join("clean.jsonl");
        fs::write(
            &clean,
            "{\"id\": \"z\", \"prompt\": \"no credentials here\"}\n",
        )
        .unwrap();
        let allowed = dir.path().join("allowed.jsonl");
        fs::write(
            &allowed,
            format!(
                "{{\"id\": \"w\", \"token\": \"{SCAN_SELF_PLANTED_SK}\"}} // secret-scan: allow (planted fake)\n"
            ),
        )
        .unwrap();

        let mut files = Vec::new();
        collect_files(dir.path(), false, &mut files);
        assert_eq!(files.len(), 4, "the self-proof must really scan four files");

        let sk_text = scan_lines(&fs::read_to_string(&dirty_sk).unwrap());
        assert!(
            contains_prefixed_secret(&sk_text, "sk-", 16),
            "the scanner must detect a planted sk- key in a real file"
        );
        let akia_text = scan_lines(&fs::read_to_string(&dirty_akia).unwrap());
        assert!(
            contains_prefixed_secret(&akia_text, "AKIA", 16),
            "the scanner must detect a planted AKIA key in a real file"
        );
        let clean_text = scan_lines(&fs::read_to_string(&clean).unwrap());
        assert!(
            !contains_prefixed_secret(&clean_text, "sk-", 16)
                && !contains_prefixed_secret(&clean_text, "AKIA", 16),
            "the scanner must pass clean content"
        );
        let allowed_text = scan_lines(&fs::read_to_string(&allowed).unwrap());
        assert!(
            !contains_prefixed_secret(&allowed_text, "sk-", 16),
            "a `secret-scan: allow` marked planted fake must not trip the scan"
        );
    }
}

// ---------------------------------------------------------------------------
// Task 290 — the cost and limits matrix (module docs + pinning test).
// ---------------------------------------------------------------------------

/// vibe.md V28 task 290: every row of the cost and limits matrix (this
/// file's module docs) re-checked against the real APIs so the documented
/// rows cannot rot.
#[test]
fn task_290_cost_and_limits_matrix_rows_hold_against_the_real_apis() {
    // Row "batch size": enforced by Batch, typed TooManyItems, message
    // pinned verbatim.
    let mut items = Vec::with_capacity(MAX_ITEMS + 1);
    for i in 0..=MAX_ITEMS {
        items.push(BatchItem {
            id: JobId::try_new(format!("matrix-{i}")).unwrap(),
            prompt: "p".into(),
        });
    }
    match Batch::from_items(items) {
        Err(err @ BatchError::TooManyItems { max, got }) => {
            assert_eq!(max, MAX_ITEMS);
            assert_eq!(got, MAX_ITEMS + 1);
            assert_eq!(
                err.to_string(),
                format!(
                    "batch exceeds the maximum of {MAX_ITEMS} items (got {})",
                    MAX_ITEMS + 1
                )
            );
        }
        other => panic!("the matrix row 'batch size' must hold: got {other:?}"),
    }

    // Rows "wall-clock budget" / "per-item timeout": the runner's only
    // limits are TIME-only. This exhaustive literal (no `..Default`) pins
    // RunConfig's field set — NO cost field exists; adding one breaks this
    // literal and demands a matrix update.
    let config = RunConfig {
        parallelism: 1,
        item_timeout: None,
        budget: None,
    };
    assert!(config.item_timeout.is_none());
    assert!(config.budget.is_none());

    // Rows "per-batch cost cap" / "per-platform spend" / "cost alert": NOT
    // enforced by the crate — the caps live in this file's test-side checks
    // only (tasks 281–283, with the runner-side gaps ignored-and-named).
    // The accounting itself is real: usage sums to zero for an empty report.
    let empty = RunReport {
        results: Vec::new(),
        cancelled: false,
        budget_exhausted: false,
        fatal: None,
    };
    assert_eq!(sum_usage(&empty), Usage::default());
    assert_eq!(cost_of(sum_usage(&empty)), 0);

    // Row "usage accounting": Usage is a plain additive counter, zero by
    // default, carried per item on ItemResult.
    assert_eq!(
        Usage::default(),
        Usage {
            input_tokens: 0,
            output_tokens: 0
        }
    );
    let done = ItemResult {
        id: JobId::try_new("matrix-usage").unwrap(),
        state: JobState::Done,
        error: None,
        usage: Some(Usage {
            input_tokens: 2,
            output_tokens: 3,
        }),
    };
    assert_eq!(
        done.usage,
        Some(Usage {
            input_tokens: 2,
            output_tokens: 3
        })
    );
}
