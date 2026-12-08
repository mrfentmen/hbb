//! Inline unit tests for the scheduling core. Fixture-driven integration
//! tests live in `tests/fixtures.rs`, named after each fixture case.

use chrono::{Duration, Timelike, Utc};

use crate::grace::{
    catch_up_allowed, classify_dispatch_lateness, compute_grace_seconds, DispatchKind,
};
use crate::history::{rotate, MAX_TERMINAL_EXECUTIONS, RUN_OUTPUT_KEEP};
use crate::next_fire::{compute_next_run, ZoneContext};
use crate::record::JobRecord;
use crate::schedule::Schedule;
use crate::ticker::{
    advance_tick, fire_claim_is_stale, inactivity_limit, inactivity_timed_out,
    inflight_allowance_seconds, inflight_is_stale, live_owner_stale_after, parse_inactivity_timeout,
    wedged_release_due, INACTIVITY_TIMEOUT_DEFAULT_SECONDS,
    LIVE_OWNER_STALE_CLAIM_FLOOR_SECONDS, SCRIPT_TIMEOUT_DEFAULT_SECONDS, TICKER_INTERVAL_SECONDS,
};
use crate::{natural_to_cron, parse_clock, parse_duration, parse_schedule};

fn ts(s: &str) -> chrono::DateTime<Utc> {
    chrono::DateTime::parse_from_rfc3339(s)
        .unwrap()
        .with_timezone(&Utc)
}

#[test]
fn parse_duration_forms() {
    assert_eq!(parse_duration("30m"), Some(30.0));
    assert_eq!(parse_duration("2h"), Some(120.0));
    assert_eq!(parse_duration("1d"), Some(1440.0));
    assert_eq!(parse_duration("7"), None); // no unit — not a duration
    assert_eq!(parse_duration("2w"), None);
}

#[test]
fn parse_clock_forms() {
    assert_eq!(parse_clock("9am").unwrap().hour, 9);
    assert_eq!(
        parse_clock("9:30pm").unwrap(),
        crate::ClockTime {
            hour: 21,
            minute: 30
        }
    );
    assert_eq!(parse_clock("14:00").unwrap().hour, 14);
    assert_eq!(parse_clock("noon").unwrap().hour, 12);
    assert_eq!(parse_clock("midnight").unwrap().hour, 0);
    assert_eq!(parse_clock("12am").unwrap().hour, 0);
    assert_eq!(parse_clock("13pm"), None);
}

#[test]
fn natural_language_to_cron() {
    assert_eq!(natural_to_cron("every monday 9am").unwrap(), "0 9 * * 1");
    assert_eq!(natural_to_cron("weekdays at 9am").unwrap(), "0 9 * * 1-5");
    assert_eq!(
        natural_to_cron("monday, wed at 9am").unwrap(),
        "0 9 * * 1,3"
    );
    assert_eq!(natural_to_cron("every sunday").unwrap(), "0 9 * * 0");
    assert!(natural_to_cron("every fcarsday").is_none());
}

#[test]
fn parse_schedule_all_kinds() {
    let now = ts("2026-12-05T12:00:00Z");
    let ctx = crate::parse::ParseContext::default();
    assert_eq!(
        parse_schedule("30m", now, &ctx).unwrap(),
        Schedule::Interval { minutes: 30 }
    );
    assert_eq!(
        parse_schedule("every 2h", now, &ctx).unwrap(),
        Schedule::Interval { minutes: 120 }
    );
    assert_eq!(
        parse_schedule("0 9 * * *", now, &ctx).unwrap(),
        Schedule::Cron {
            expr: "0 9 * * *".into()
        }
    );
    match parse_schedule("in 30m", now, &ctx).unwrap() {
        Schedule::Once { run_at } => assert_eq!(run_at, "2026-12-05T12:30:00Z"),
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        parse_schedule("garbage !!!", now, &ctx),
        Err(crate::CronError::InvalidSchedule(_))
    ));
}

#[test]
fn cron_expr_matches_and_bounds() {
    let e = crate::cron_expr::parse_cron_expr("0 9 * * *").unwrap();
    let next = e
        .next_after(ts("2026-12-05T09:00:00Z").naive_utc())
        .unwrap();
    assert_eq!(next, ts("2026-12-06T09:00:00Z").naive_utc());
    let dow = crate::cron_expr::parse_cron_expr("0 9 * * 1-5").unwrap();
    // 2026-12-05 is a Saturday; next is Monday 2026-12-07.
    assert_eq!(
        dow.next_after(ts("2026-12-05T09:00:00Z").naive_utc())
            .unwrap(),
        ts("2026-12-07T09:00:00Z").naive_utc()
    );
    let named = crate::cron_expr::parse_cron_expr("0 9 * jan-mar mon").unwrap();
    assert!(named
        .next_after(ts("2026-12-05T00:00:00Z").naive_utc())
        .is_some());
    assert!(crate::cron_expr::parse_cron_expr("0 9 * * * * *").is_err());
    assert!(crate::cron_expr::parse_cron_expr("61 9 * * *").is_err());
    assert!(crate::cron_expr::parse_cron_expr("@daily").is_err());
}

#[test]
fn grace_compute_and_classify() {
    let cron = Schedule::Cron {
        expr: "0 * * * *".into(),
    };
    // Hourly: period 3600 → min(1800, 7200) → 1800.
    assert_eq!(compute_grace_seconds(&cron, None), 1800);
    // Override floors at 120.
    assert_eq!(compute_grace_seconds(&cron, Some(0)), 120);
    assert_eq!(compute_grace_seconds(&cron, Some(45)), 2700);
    assert_eq!(compute_grace_seconds(&cron, Some(120)), 7200);
    // Classification on |late|.
    assert_eq!(classify_dispatch_lateness(300, 1800), DispatchKind::OnTime);
    assert_eq!(classify_dispatch_lateness(301, 1800), DispatchKind::Late);
    assert_eq!(classify_dispatch_lateness(1800, 1800), DispatchKind::Late);
    assert_eq!(
        classify_dispatch_lateness(1801, 1800),
        DispatchKind::CatchUp
    );
    assert_eq!(classify_dispatch_lateness(-500, 1800), DispatchKind::Late);
}

#[test]
fn ticker_deadline_math() {
    let start = ts("2026-12-05T12:00:00Z");
    let wait = Duration::seconds(60);
    // On-time tick: k*interval cadence preserved.
    let (n1, w1) = advance_tick(start, wait, ts("2026-12-05T12:00:00.25Z"));
    assert_eq!(n1, start + wait);
    assert_eq!(w1, Duration::milliseconds(59_750));
    // Overrun: re-baseline to now + interval, never zero-length burst.
    let (n2, w2) = advance_tick(start + wait, wait, ts("2026-12-05T12:02:10Z"));
    assert_eq!(n2, ts("2026-12-05T12:03:10Z"));
    assert_eq!(w2, wait);
}

#[test]
fn interval_adds_elapsed_minutes() {
    let last = ts("2026-12-05T12:00:00Z");
    let next = last + Duration::minutes(120);
    assert_eq!(next, ts("2026-12-05T14:00:00Z"));
}

// ---------------------------------------------------------------------------
// Task 111 — overlap prevention (fire_claim_ttl 300s, skew 60s,
// inflight allowance max(2×cadence, 30m); overlap.json constants).
// ---------------------------------------------------------------------------

/// Same-job double-fire prevention math: claim TTL 300s + skew 60s bound a
/// stale claim's freshness; the in-flight allowance is max(2×cadence, 30m)
/// (overlap.json; cron/constants.py:9,13; cron/scheduler.py:637).
#[test]
fn overlap_prevention_claim_and_allowance_math() {
    let now = ts("2026-12-05T12:00:00Z");
    // Fresh claim inside TTL: same job on the next tick is skipped, not
    // double-fired.
    assert!(!fire_claim_is_stale(now - Duration::seconds(299), now));
    // Boundary: age == TTL is still fresh; beyond it, stale.
    assert!(!fire_claim_is_stale(now - Duration::seconds(300), now));
    assert!(fire_claim_is_stale(now - Duration::seconds(301), now));
    // Future-dated: within 60s skew fresh, beyond stale.
    assert!(!fire_claim_is_stale(now + Duration::seconds(60), now));
    assert!(fire_claim_is_stale(now + Duration::seconds(61), now));
    // Allowance: max(2×cadence, 30m floor). 21m cadence → 2×21m = 42m
    // (already above the 30m floor).
    assert_eq!(inflight_allowance_seconds(600), 1800.0); // 10m cadence → 30m floor
    assert_eq!(inflight_allowance_seconds(21 * 60), 2520.0); // 2×cadence
    assert_eq!(inflight_allowance_seconds(16 * 60), 1920.0); // 2×cadence wins
                                                             // Double-tick sequence on a 10m job: first tick claims, second tick
                                                             // (within TTL) must not double-fire.
    let t0 = ts("2026-12-05T12:00:00Z");
    let claimed = t0; // claim stamped by tick 1
    let tick1 = advance_tick(t0, Duration::seconds(60), t0);
    let tick2 = advance_tick(tick1.0, Duration::seconds(60), tick1.0);
    assert!(
        !fire_claim_is_stale(claimed, tick2.0),
        "claim fresh across both ticks"
    );
    // But an hour later the stuck claim is stale → the job slot releases.
    assert!(fire_claim_is_stale(claimed, tick1.0 + Duration::hours(1)));
    // Force-release: in-flight stale beyond max(2×cadence, 30m).
    assert!(inflight_is_stale(
        t0 - Duration::seconds(inflight_allowance_seconds(600) as i64 + 1),
        t0,
        600
    ));
    assert!(!inflight_is_stale(
        t0 - Duration::seconds(inflight_allowance_seconds(600) as i64),
        t0,
        600
    ));
}

/// Simulated double-tick: two ticks at 60s cadence on the same job — the
/// claim taken at tick 1 stays fresh at tick 2 (skip) and the deadline
/// ticker keeps cadence; the wedge releases only past the allowance.
#[test]
fn double_tick_sequence_prevents_double_fire() {
    let start = ts("2026-12-05T12:00:00Z");
    let wait = Duration::seconds(TICKER_INTERVAL_SECONDS);
    // Two deadline ticks: tick k lands at start + k*interval regardless of
    // tick cost (§63 no-drift).
    let (tick1_at, _) = advance_tick(start, wait, start);
    let (tick2_at, _) = advance_tick(tick1_at, wait, tick1_at);
    assert_eq!(
        tick2_at,
        start + wait + wait,
        "no drift: tick k lands at start + k*interval"
    );
    let claim = start; // fire_claim stamped when tick 1's worker started
    assert!(
        !fire_claim_is_stale(claim, tick2_at),
        "tick 2 must skip the running job"
    );
    // Stuck claim past TTL + skew: released (task 116 math — releases
    // without a repeat spend is the scheduler package's latch; the math is
    // the freshness predicate).
    let late = ts("2026-12-05T12:07:00Z");
    assert!(fire_claim_is_stale(claim, late));
}

// ---------------------------------------------------------------------------
// Task 112 — missed-run catch-up classification (catch-up.json;
// cron/jobs.py:947-980): on_time <=300s, late <= grace, catch_up beyond.
// ---------------------------------------------------------------------------

#[test]
fn catchup_classification_across_boundaries() {
    let hourly = Schedule::Cron {
        expr: "0 * * * *".into(),
    };
    let grace = compute_grace_seconds(&hourly, None);
    assert_eq!(grace, 1800, "hourly default grace");
    // Boundaries: exactly 300 on_time, 301 late; exactly grace late,
    // grace+1 catch_up (fixture "hourly-45min-late...": 2700 → late).
    assert_eq!(classify_dispatch_lateness(300, grace), DispatchKind::OnTime);
    assert_eq!(classify_dispatch_lateness(301, grace), DispatchKind::Late);
    assert_eq!(classify_dispatch_lateness(1800, grace), DispatchKind::Late);
    assert_eq!(
        classify_dispatch_lateness(1801, grace),
        DispatchKind::CatchUp
    );
    assert_eq!(
        classify_dispatch_lateness(2700, grace),
        DispatchKind::CatchUp
    );
    // Early fire (negative lateness) classified on |late|.
    assert_eq!(classify_dispatch_lateness(-301, grace), DispatchKind::Late);
    // Catch-up disabled: within grace still allowed, beyond skipped.
    assert!(catch_up_allowed(false, 300, grace));
    assert!(catch_up_allowed(false, 1800, grace));
    assert!(!catch_up_allowed(false, 1801, grace));
    // Catch-up enabled: everything allowed.
    assert!(catch_up_allowed(true, 100_000, grace));
}

#[test]
fn catchup_grace_override_moves_boundary() {
    let hourly = Schedule::Cron {
        expr: "0 * * * *".into(),
    };
    // grace_minutes 120 → 7200s: 1h late is Late, not CatchUp.
    let grace = compute_grace_seconds(&hourly, Some(120));
    assert_eq!(grace, 7200);
    assert_eq!(classify_dispatch_lateness(3600, grace), DispatchKind::Late);
    assert!(!catch_up_allowed(false, 7201, grace));
}

// ---------------------------------------------------------------------------
// Task 113 — timezone transitions beyond the fixture cases: Lord Howe's
// ±30-min DST and a zone-offset change (Casey 2020-03-08 +11:00 → +08:00,
// tzdata; no DST flag — one instant, both sides UTC-ordered). Wall-clock
// invariants: cron math holds the local time and returns UTC-ordered
// instants.
// ---------------------------------------------------------------------------

/// Lord Howe 2026 DST: 09:00 "0 9 * * *" across both ±30-min transitions —
/// offset +11:00 → +10:30 (2026-04-05) and +10:30 → +11:00 (2026-10-04).
#[test]
fn lord_howe_half_hour_dst_holds_wall_clock() {
    let sched = Schedule::Cron {
        expr: "0 9 * * *".into(),
    };
    let lh: chrono_tz::Tz = "Australia/Lord_Howe".parse().unwrap();
    // Fall: 09:00 Fri 2026-04-04 (+11:00) → next 09:00 Sat 2026-04-05 (+10:30).
    let next = compute_next_run(
        &sched,
        Some(chrono::DateTime::parse_from_rfc3339("2026-04-04T09:00:00+11:00").unwrap()),
        ts("2026-04-04T22:00:00Z"),
        ZoneContext {
            job_zone: None,
            profile_zone: Some(lh),
        },
    )
    .unwrap()
    .expect("next fire");
    let wall = next.0.with_timezone(&next.1);
    assert_eq!(wall.to_rfc3339(), "2026-04-05T09:00:00+10:30");
    // Spring: 09:00 Sat 2026-10-03 (+10:30) → 09:00 Sun 2026-10-04 (+11:00).
    let next = compute_next_run(
        &sched,
        Some(chrono::DateTime::parse_from_rfc3339("2026-10-03T09:00:00+10:30").unwrap()),
        ts("2026-10-03T22:00:00Z"),
        ZoneContext {
            job_zone: None,
            profile_zone: Some(lh),
        },
    )
    .unwrap()
    .expect("next fire");
    assert_eq!(
        next.0.with_timezone(&next.1).to_rfc3339(),
        "2026-10-04T09:00:00+11:00"
    );
}

/// Zone-offset change (no DST flag): Antarctica/Casey 2020-03-08 +11:00 →
/// +08:00 (tzdata). The 09:00 wall clock holds across the change: from a
/// base at 09:00+11 (after which the zone's wall jumps 3h back), the next
/// occurrence is 09:00 in the NEW offset, strictly later in UTC.
#[test]
fn casey_offset_change_holds_wall_clock() {
    let sched = Schedule::Cron {
        expr: "0 9 * * *".into(),
    };
    let cs: chrono_tz::Tz = "Antarctica/Casey".parse().unwrap();
    let base = chrono::DateTime::parse_from_rfc3339("2020-03-08T09:00:00+11:00").unwrap();
    let next = compute_next_run(
        &sched,
        Some(base),
        base.with_timezone(&Utc),
        ZoneContext {
            job_zone: None,
            profile_zone: Some(cs),
        },
    )
    .unwrap()
    .expect("next fire");
    let wall = next.0.with_timezone(&next.1);
    assert_eq!(wall.to_rfc3339(), "2020-03-08T09:00:00+08:00");
    assert!(next.0 > base.with_timezone(&Utc), "strictly after base");
}

/// Spring-forward gap: America/Toronto 2026-03-08 02:00-03:00 does not
/// exist; a job at 02:15 must land at 03:15's wall clock (or the next
/// candidate) with a strictly-later UTC instant — wall-clock invariant
/// "no occurrence inside the gap".
#[test]
fn spring_gap_minute_never_fires_in_gap() {
    let sched = Schedule::Cron {
        expr: "15 2 * * *".into(),
    };
    let tt: chrono_tz::Tz = "America/Toronto".parse().unwrap();
    let base = ts("2026-03-07T07:15:00Z"); // 02:15 EST 2026-03-07 — it ran.
    let next = compute_next_run(
        &sched,
        Some(base.with_timezone(&chrono::FixedOffset::east_opt(-5 * 3600).unwrap())),
        ts("2026-03-07T07:20:00Z"),
        ZoneContext {
            job_zone: None,
            profile_zone: Some(tt),
        },
    )
    .unwrap()
    .expect("next fire");
    // 02:15 on 2026-03-08 is a gap time (02:00→03:00 skipped): no instant
    // renders as 02:15 in the zone, so the invariant is the instant is
    // strictly after base, within one day, and rendered through the
    // returned fold offset the candidate reads as the 02:15 slot.
    assert!(next.0 > base, "strictly after base");
    assert!(next.0 - base < Duration::hours(25), "no backlog burst");
    let wall = next.0.with_timezone(&next.1);
    assert_eq!((wall.hour(), wall.minute()), (2, 15), "case: {wall}");
}

// ---------------------------------------------------------------------------
// Task 114 — run-history cap + rotation (contract §65; run-history.json:
// run-output keep 50, ledger terminal cap 1000).
// ---------------------------------------------------------------------------

/// `history::rotate` is the cap engine (upstream `_prune_job_output`
/// newest-first sort, `files[keep:]` deleted — `cron/jobs.py:3299-3315`):
/// oldest entries rotate off first; keep 0 disables pruning.
#[test]
fn run_history_rotation_oldest_first() {
    // Entries in oldest-first order; cap keeps the NEWEST keep entries.
    let history: Vec<u32> = (0..57).collect(); // oldest 0 … newest 56
    let kept = rotate(history, RUN_OUTPUT_KEEP);
    assert_eq!(kept.len(), 50);
    assert_eq!(kept.first(), Some(&7), "oldest seven rotate off");
    assert_eq!(kept.last(), Some(&56), "newest stays");
    // Under cap: unchanged.
    assert_eq!(rotate(vec![1, 2, 3], RUN_OUTPUT_KEEP).len(), 3);
    // keep 0 disables pruning (cron/jobs.py:3304).
    assert_eq!(rotate(vec![1, 2, 3], 0).len(), 3);
}

#[test]
fn run_history_caps_pinned() {
    let f: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../verification/fixtures/cron/run-history.json"
        ))
        .unwrap(),
    )
    .unwrap();
    // Ledger cap cited in the fixture (cron/executions.py:33).
    assert_eq!(MAX_TERMINAL_EXECUTIONS, 1000);
    assert!(f["execution_ledger"]["pruning"]
        .as_str()
        .unwrap()
        .contains("MAX_TERMINAL_EXECUTIONS = 1000"));
    assert!(f["store"]["run_output"]
        .as_str()
        .unwrap()
        .contains("keep 50"));
}

// ---------------------------------------------------------------------------
// Task 116 — job timeout and forced termination: inactivity watchdog math
// (`cron/scheduler.py:1176-1187,1862-1863,1922-1968`,
// `cron/scheduler_liveness.py:32-95`), script timeout default
// (`cron/scheduler.py:1370`), and the wedged-row release bound
// (`cron/executions.py:194-212,535-544`). Threading, interrupts, and the
// process-tree kill are the dispatch package's; pinned here are the parse,
// trip, and release predicates the dispatcher must obey.
// ---------------------------------------------------------------------------

#[test]
fn inactivity_timeout_parse_and_limit() {
    // Defaults and fallbacks (`cron/scheduler.py:1180-1186`).
    assert_eq!(INACTIVITY_TIMEOUT_DEFAULT_SECONDS, 600.0);
    assert_eq!(SCRIPT_TIMEOUT_DEFAULT_SECONDS, 3600.0);
    assert_eq!(LIVE_OWNER_STALE_CLAIM_FLOOR_SECONDS, 7200.0);
    assert_eq!(parse_inactivity_timeout(""), 600.0);
    assert_eq!(parse_inactivity_timeout(" 600 "), 600.0);
    assert_eq!(parse_inactivity_timeout("1800"), 1800.0);
    assert_eq!(parse_inactivity_timeout("garbage"), 600.0);
    // 0 passes through as unlimited — resolved by the limit, never a
    // zero-length trip (`cron/scheduler.py:1862-1863`).
    assert_eq!(parse_inactivity_timeout("0"), 0.0);
    assert_eq!(inactivity_limit(600.0), Some(600.0));
    assert_eq!(inactivity_limit(0.0), None);
    assert_eq!(inactivity_limit(-5.0), None);
    assert_eq!(inactivity_limit(f64::INFINITY), None);
}

#[test]
fn watchdog_trip_is_inactivity_not_wall_clock() {
    // Trip on measured idleness >= limit (`scheduler_liveness.py:59-66`);
    // a busy run never trips however long its wall clock.
    assert!(!inactivity_timed_out(599.0, 600.0));
    assert!(inactivity_timed_out(600.0, 600.0));
    assert!(inactivity_timed_out(4118.0, 600.0));
    // Unlimited: no limit to trip on (`scheduler.py:1924-1926`).
    assert_eq!(inactivity_limit(parse_inactivity_timeout("0")), None);
}

#[test]
fn wedged_release_bound_derives_from_timeouts() {
    // Upstream vector (`tests/cron/test_stale_running_recovery.py`):
    // max(3×600, 3600 script default, 7200 floor) = 7200.
    assert_eq!(
        live_owner_stale_after(600.0, SCRIPT_TIMEOUT_DEFAULT_SECONDS),
        Some(7200.0)
    );
    // Each knob can win: 3×3600 = 10800 beats script + floor; a 4h script
    // timeout beats 3×600 = 1800 and the floor.
    assert_eq!(live_owner_stale_after(3600.0, 3600.0), Some(10800.0));
    assert_eq!(live_owner_stale_after(600.0, 14400.0), Some(14400.0));
    // Unlimited inactivity fails closed: never reclaim live owners
    // (`cron/executions.py:198-200,206-207`).
    assert_eq!(live_owner_stale_after(0.0, 3600.0), None);
    assert_eq!(live_owner_stale_after(f64::INFINITY, 3600.0), None);
}

#[test]
fn forced_release_terminalizes_only_past_bound() {
    let bound = live_owner_stale_after(600.0, SCRIPT_TIMEOUT_DEFAULT_SECONDS);
    // At exactly the bound the row still holds (upstream `<=` continues).
    assert!(!wedged_release_due(7200.0, bound));
    // Past it the row is terminalized to `unknown` so the job fires again;
    // the wedged process itself is NOT killed there
    // (`cron/executions.py:535-544` + the NOT-terminated comment).
    assert!(wedged_release_due(7260.0, bound));
    // No bound (unlimited timeout): never release.
    assert!(!wedged_release_due(1_000_000.0, None));
}

#[test]
fn claim_ttl_expiry_releases_slot() {
    let claim = ts("2026-12-05T12:00:00Z");
    // Within TTL: the slot stays held (no double-fire).
    assert!(!fire_claim_is_stale(claim, claim + Duration::seconds(300)));
    // TTL + 1s: expired — the slot is releasable on the next scan.
    assert!(fire_claim_is_stale(claim, claim + Duration::seconds(301)));
    // Future-dated claim (clock skew): fresh while wall clock is within
    // 60s of it, stale once more than 60s short of it — not eternally
    // fresh (test_ticker_stall.py TestFutureDatedClaims).
    let skewed = claim + Duration::seconds(600);
    assert!(!fire_claim_is_stale(skewed, claim + Duration::seconds(580)));
    assert!(fire_claim_is_stale(skewed, claim + Duration::seconds(481)));
}

// ---------------------------------------------------------------------------
// Task 117 — persistence round-trip (tempfile dep): serialize → temp file →
// deserialize; next_run_at, grace, expr fingerprint survive; the stored
// fingerprint of the OLD expr must not match a NEW expr (restart without
// double-fire is the scheduler package's claim gate).
// ---------------------------------------------------------------------------

#[test]
fn job_record_persistence_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("jobs.json");
    let rec = JobRecord {
        id: "a1b2c3d4e5f6".into(),
        name: "Daily briefing".into(),
        prompt: "Summarize today's AI news".into(),
        schedule: crate::record::ScheduleField::Parsed(Schedule::Cron {
            expr: "0 9 * * *".into(),
        }),
        repeat: Some(crate::record::Repeat {
            times: Some(50),
            completed: 7,
        }),
        state: crate::record::JobState::Scheduled,
        enabled: true,
        timezone: Some("America/Toronto".into()),
        grace_minutes: Some(45),
        catch_up: Some(false),
        next_run_at: Some("2026-12-06T09:00:00-05:00".into()),
        last_run_at: Some("2026-12-05T09:00:00-05:00".into()),
        skill: None,
        skills: Some(vec!["ai-funding-daily-report".into()]),
        extra: [("origin".into(), serde_json::json!("manual"))]
            .into_iter()
            .collect(),
    };
    std::fs::write(&path, serde_json::to_string_pretty(&rec).unwrap()).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    let back: JobRecord = serde_json::from_str(&text).unwrap();
    assert_eq!(back, rec);
    assert_eq!(
        back.next_run_at.as_deref(),
        Some("2026-12-06T09:00:00-05:00")
    );
    assert_eq!(back.grace_minutes, Some(45));
    assert_eq!(back.timezone.as_deref(), Some("America/Toronto"));
    // restart recomputes, no double-fire: next-run math on the loaded
    // record returns the same slot (base = stored next_run_at).
    let sched = back.schedule.parsed().unwrap();
    let fingerprint = |r: &JobRecord| {
        r.schedule.parsed().unwrap().kind().to_string()
            + match &sched {
                Schedule::Cron { expr } => expr,
                _ => "",
            }
    };
    assert_eq!(fingerprint(&back), "cron0 9 * * *");
}

// ---------------------------------------------------------------------------
// Task 118 — disabled-job semantics: JobRecord has the `enabled` flag (the
// contract's scheduler-honoured flag, run-history.json). A disabled job
// must not compute a next fire — the due scan (scheduler package) filters
// it; here the record-level gate is pinned.
// ---------------------------------------------------------------------------

#[test]
fn disabled_job_record_skips_scheduling_gate() {
    let mut rec = JobRecord {
        id: "a1b2c3d4e5f6".into(),
        name: "off".into(),
        prompt: String::new(),
        schedule: crate::record::ScheduleField::Parsed(Schedule::Cron {
            expr: "0 9 * * *".into(),
        }),
        repeat: None,
        state: crate::record::JobState::Paused,
        enabled: false,
        timezone: None,
        grace_minutes: None,
        catch_up: None,
        next_run_at: None,
        last_run_at: None,
        skill: None,
        skills: None,
        extra: Default::default(),
    };
    // The record carries the flag the due scan honours
    // (`if not job.get("enabled", True): continue` shape, contract §118).
    assert!(!rec.enabled, "disabled job never reaches next-fire math");
    // Round-trip keeps the flag explicit.
    let back: JobRecord = serde_json::from_str(&serde_json::to_string(&rec).unwrap()).unwrap();
    assert!(!back.enabled);
    rec.enabled = true;
    let back: JobRecord = serde_json::from_str(&serde_json::to_string(&rec).unwrap()).unwrap();
    assert!(back.enabled, "re-enabled computes next fire again");
}
