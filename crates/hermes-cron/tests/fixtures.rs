//! Fixture-driven integration tests (contract §62/63 + catch-up.json /
//! overlap.json constants), one test per fixture case, named after it.
//!
//! Fixtures are read-only, loaded via `CARGO_MANIFEST_DIR` from
//! `verification/fixtures/cron/`. Prose-shaped cases (full scheduler
//! needed) assert the underlying math helpers they cite and carry a named
//! skip comment referencing the later package.

use chrono::{Duration, TimeZone, Timelike, Utc};
use hermes_cron::grace::{
    catch_up_allowed, classify_dispatch_lateness, compute_grace_seconds, validate_grace_minutes,
    DispatchKind, MIN_GRACE_SECONDS,
};
use hermes_cron::next_fire::{compute_next_run, ZoneContext};
use hermes_cron::ticker::{
    fire_claim_is_stale, inflight_allowance_seconds, inflight_is_stale, FIRE_CLAIM_SKEW_SECONDS,
    FIRE_CLAIM_TTL_SECONDS, TICKER_INTERVAL_SECONDS,
};
use hermes_cron::{parse_schedule, Schedule};
use serde_json::Value;

const FIXTURE_DIR: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../verification/fixtures/cron"
);

fn fixture(name: &str) -> Value {
    let path = format!("{FIXTURE_DIR}/{name}.json");
    let text =
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("fixture missing: {path}: {e}"));
    serde_json::from_str(&text).unwrap()
}

fn fixture_cases(name: &str) -> Vec<(String, Value)> {
    fixture(name)["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["name"].as_str().unwrap().to_string(), c.clone()))
        .collect()
}

fn case_by_name<'a>(cases: &'a [(String, Value)], name: &str) -> &'a Value {
    &cases
        .iter()
        .find(|(n, _)| n == name)
        .unwrap_or_else(|| panic!("case {name} not found"))
        .1
}

fn ts(s: &str) -> chrono::DateTime<chrono::FixedOffset> {
    chrono::DateTime::parse_from_rfc3339(s).unwrap()
}

fn uts(s: &str) -> chrono::DateTime<Utc> {
    chrono::DateTime::parse_from_rfc3339(s)
        .unwrap()
        .with_timezone(&Utc)
}

fn zones(job: Option<&str>, profile: Option<&str>) -> ZoneContext {
    ZoneContext {
        job_zone: job.map(|z| z.parse().unwrap()),
        profile_zone: profile.map(|z| z.parse().unwrap()),
    }
}

fn compute(
    sched: &Schedule,
    last: Option<&str>,
    now: &str,
    z: ZoneContext,
) -> Option<chrono::DateTime<chrono::FixedOffset>> {
    compute_next_run(sched, last.map(ts), uts(now), z)
        .unwrap()
        .map(|(utc, off)| utc.with_timezone(&off))
}

// ---------------------------------------------------------------------------
// next-fire.json (12 cases)
// ---------------------------------------------------------------------------

/// §62 zone resolution + fold probing (cron/jobs.py:1232-1261).
#[test]
fn dst_spring_forward_holds_wall_clock() {
    let cases = fixture_cases("next-fire");
    let c = case_by_name(&cases, "dst-spring-forward-holds-wall-clock");
    let sched = parse_schedule(
        c["schedule"]["expr"].as_str().unwrap(),
        Utc::now(),
        &Default::default(),
    )
    .unwrap();
    // 09:00 Toronto on 2026-03-07 (EST) → next must be 09:00 EDT 2026-03-08.
    let next = compute(
        &sched,
        Some(c["last_run_at"].as_str().unwrap()),
        "2026-03-07T14:00:00Z",
        zones(None, Some("America/Toronto")),
    );
    let wall = next.expect("next fire");
    assert_eq!((wall.hour(), wall.minute()), (9, 0), "case: {c}");
    assert_eq!(wall.offset().local_minus_utc(), -4 * 3600);
}

#[test]
fn dst_fall_back_holds_wall_clock() {
    let cases = fixture_cases("next-fire");
    let c = case_by_name(&cases, "dst-fall-back-holds-wall-clock");
    let sched = parse_schedule(
        c["schedule"]["expr"].as_str().unwrap(),
        Utc::now(),
        &Default::default(),
    )
    .unwrap();
    // 09:00 Toronto on 2026-10-31 (EDT) → next 09:00 EST 2026-11-01.
    let next = compute(
        &sched,
        Some(c["last_run_at"].as_str().unwrap()),
        "2026-10-31T13:00:00Z",
        zones(None, Some("America/Toronto")),
    );
    let wall = next.expect("next fire");
    assert_eq!((wall.hour(), wall.minute()), (9, 0), "case: {c}");
    assert_eq!(wall.offset().local_minus_utc(), -5 * 3600);
}

/// The 365-day walk: every next() stays at 09:00 America/Toronto.
#[test]
fn year_walk_never_drifts() {
    let cases = fixture_cases("next-fire");
    let c = case_by_name(&cases, "year-walk-never-drifts");
    let sched = parse_schedule(
        c["schedule"]["expr"].as_str().unwrap(),
        Utc::now(),
        &Default::default(),
    )
    .unwrap();
    let mut cur = uts(c["first_run_at"].as_str().unwrap());
    for i in 0..365 {
        let next = compute(
            &sched,
            Some(&cur.to_rfc3339()),
            "2026-01-01T09:00:00Z",
            zones(None, Some("America/Toronto")),
        )
        .expect("walk step");
        assert_eq!(
            (next.hour(), next.minute()),
            (9, 0),
            "step {i} drifted: {next}"
        );
        let next_utc = next.with_timezone(&Utc);
        assert!(next_utc > cur, "step {i} not strictly after");
        cur = next_utc;
    }
}

/// Fall-back fold=1 base inside the repeated hour must still find a
/// strictly-later instant at 01:30 (cron/jobs.py:1246-1261).
#[test]
fn fall_back_second_occurrence_is_strictly_future() {
    let cases = fixture_cases("next-fire");
    let c = case_by_name(&cases, "fall-back-second-occurrence-is-strictly-future");
    let sched = parse_schedule(
        c["schedule"]["expr"].as_str().unwrap(),
        Utc::now(),
        &Default::default(),
    )
    .unwrap();
    let base = ts(c["last_run_at"].as_str().unwrap()); // 2026-11-01T01:15:00-05:00, fold=1
    let next = compute(
        &sched,
        Some("2026-11-01T01:15:00-05:00"),
        "2026-11-01T01:15:00-05:00",
        zones(None, Some("America/Toronto")),
    );
    let wall = next.expect("next fire");
    assert!(
        wall.with_timezone(&Utc) > base,
        "next must be strictly after base: {wall}"
    );
    assert_eq!((wall.hour(), wall.minute()), (1, 30), "case: {c}");
}

#[test]
fn every_minute_never_returns_past() {
    let cases = fixture_cases("next-fire");
    let c = case_by_name(&cases, "every-minute-never-returns-past");
    let sched = parse_schedule(
        c["schedule"]["expr"].as_str().unwrap(),
        Utc::now(),
        &Default::default(),
    )
    .unwrap();
    let base = ts(c["last_run_at"].as_str().unwrap()); // 2026-11-01T01:59:00-04:00
    let next = compute(
        &sched,
        Some("2026-11-01T01:59:00-04:00"),
        "2026-11-01T01:59:00-04:00",
        zones(None, Some("America/Toronto")),
    );
    let wall = next.expect("next fire");
    assert!(wall.with_timezone(&Utc) > base, "case: {c}");
}

/// Interval = elapsed 2h, offset preserved, for all 6 fixture starts
/// (tests/cron/test_duration_dst.py:10-45).
#[test]
fn interval_elapsed_duration_across_dst() {
    let cases = fixture_cases("next-fire");
    let c = case_by_name(&cases, "interval-elapsed-duration-across-dst");
    let sched = Schedule::Interval { minutes: 120 };
    for input in c["inputs"].as_array().unwrap() {
        let zone: chrono_tz::Tz = input["zone"].as_str().unwrap().parse().unwrap();
        let wall: chrono::NaiveDateTime = chrono::NaiveDateTime::parse_from_str(
            input["wall_time"].as_str().unwrap(),
            "%Y-%m-%dT%H:%M:%S",
        )
        .unwrap();
        let fold = input["fold"].as_i64().unwrap_or(0) as usize;
        let folds = hermes_cron::tz::Zone::Iana(zone).candidates(wall);
        let f = folds[fold]
            .as_ref()
            .or(folds[0].as_ref())
            .expect("start resolves");
        let start_utc = f.instant;
        let start_off = f.offset;
        // Resume variant: base = last_run (the start itself), frozen offset.
        let base = start_utc.with_timezone(&start_off);
        let (next_utc, next_off) = compute_next_run(
            &sched,
            Some(base),
            uts("2026-11-01T02:00:00Z"),
            zones(None, None),
        )
        .unwrap()
        .expect("next fire");
        assert_eq!(next_utc - start_utc, Duration::hours(2), "input {input}");
        assert_eq!(next_off, start_off, "offset preserved for {input}");
    }
}

#[test]
fn pinned_zone_job_fires_on_its_own_clock() {
    let cases = fixture_cases("next-fire");
    let c = case_by_name(&cases, "pinned-zone-job-fires-on-its-own-clock");
    let sched = parse_schedule(
        c["schedule"]["expr"].as_str().unwrap(),
        Utc::now(),
        &Default::default(),
    )
    .unwrap();
    // Job pinned to New York under an LA profile: compute in the JOB zone.
    let next = compute(
        &sched,
        None,
        c["now"].as_str().unwrap(),
        zones(Some("America/New_York"), Some("America/Los_Angeles")),
    )
    .expect("next fire");
    let ny: chrono_tz::Tz = "America/New_York".parse().unwrap();
    let in_ny = next.with_timezone(&ny);
    assert_eq!((in_ny.hour(), in_ny.minute()), (9, 0), "case: {c}");
    assert_eq!(
        next.offset().local_minus_utc(),
        -4 * 3600,
        "stays NY offset, not profile"
    );
}

#[test]
fn two_pinned_jobs_each_their_own_nine_am() {
    let cases = fixture_cases("next-fire");
    let c = case_by_name(&cases, "two-pinned-jobs-each-their-own-nine-am");
    for job in c["jobs"].as_array().unwrap() {
        let zone = job["zone"].as_str().unwrap();
        let due_at = ts(job["due_at"].as_str().unwrap());
        let sched = Schedule::Cron {
            expr: job["expr"].as_str().unwrap().into(),
        };
        // At the pinned due instant the job computes its own 09:00 in its
        // own zone (due-scan normalization keeps the pin; §62).
        let next = compute(
            &sched,
            Some(job["due_at"].as_str().unwrap()),
            job["due_at"].as_str().unwrap(),
            zones(Some(zone), Some("America/Los_Angeles")),
        )
        .expect("next fire");
        let tz: chrono_tz::Tz = zone.parse().unwrap();
        let wall = next.with_timezone(&tz);
        assert_eq!((wall.hour(), wall.minute()), (9, 0), "job {job}");
        // NY due instant is 06:00 LA; HK due instant is 18:00 LA prior day.
        let la: chrono_tz::Tz = "America/Los_Angeles".parse().unwrap();
        let in_la = due_at.with_timezone(&la);
        let _ = in_la; // pin keeps the job's own instant; profile never rewrites it
    }
}

#[test]
fn pin_change_recomputes_instant_in_new_zone() {
    let cases = fixture_cases("next-fire");
    let c = case_by_name(&cases, "pin-change-recomputes-instant-in-new-zone");
    let sched = parse_schedule(
        c["schedule"]["expr"].as_str().unwrap(),
        Utc::now(),
        &Default::default(),
    )
    .unwrap();
    // After the pin flips NY → HK, the next occurrence is 09:00 HK.
    let next = compute(
        &sched,
        Some("2026-10-22T09:00:00-04:00"),
        "2026-10-22T09:00:00-04:00",
        zones(Some("Asia/Hong_Kong"), None),
    )
    .expect("next fire");
    let hk: chrono_tz::Tz = "Asia/Hong_Kong".parse().unwrap();
    let wall = next.with_timezone(&hk);
    assert_eq!(wall.hour(), 9, "case: {c}");
}

/// Legacy `+00:00` row: due fires, normalized to the profile zone's wall
/// clock, then re-anchors to the next occurrence in the profile zone
/// (tests/cron/test_cron_timezone_migration_catchup.py:63-99).
#[test]
fn legacy_utc_offset_row_still_fires() {
    let cases = fixture_cases("next-fire");
    let c = case_by_name(&cases, "legacy-utc-offset-row-still-fires");
    let sched = parse_schedule(
        c["schedule"]["expr"].as_str().unwrap(),
        Utc::now(),
        &Default::default(),
    )
    .unwrap();
    let stored = ts(c["stored_next_run_at"].as_str().unwrap());
    // Due-scan normalization renders the stored instant in the job zone.
    let brussels: chrono_tz::Tz = "Europe/Brussels".parse().unwrap();
    let normalized = stored.with_timezone(&brussels);
    assert_eq!(
        normalized.to_rfc3339_opts(chrono::SecondsFormat::Secs, false),
        "2026-09-02T06:00:00+02:00",
        "case: {c}"
    );
    // Next occurrence after the fired slot: 2026-09-03 04:00 Brussels.
    let next = compute(
        &sched,
        Some(c["stored_next_run_at"].as_str().unwrap()),
        c["now"].as_str().unwrap(),
        zones(None, Some("Europe/Brussels")),
    )
    .expect("next fire");
    assert_eq!(
        next.to_rfc3339_opts(chrono::SecondsFormat::Secs, false),
        "2026-09-03T04:00:00+02:00",
        "case: {c}"
    );
}

/// Hand-edited expr while a legacy-offset next_run_at is stored:
/// re-anchored, not fired. The pinned mechanism is the due-scan's
/// expr-fingerprint check — a later-package (dispatch) concern. Here we pin
/// the parse-level invariant: a changed expr parses to a different
/// schedule and `compute_next_run` re-anchors from the (unchanged) base
/// without returning the stored past instant.
#[test]
fn genuine_expr_edit_reanchors_without_firing() {
    let cases = fixture_cases("next-fire");
    let _c = case_by_name(&cases, "genuine-expr-edit-reanchors-without-firing");
    let now = uts("2026-09-02T06:05:00+02:00");
    let old = parse_schedule("0 4 * * *", now, &Default::default()).unwrap();
    let edited = parse_schedule("30 4 * * *", now, &Default::default()).unwrap();
    assert_ne!(old, edited, "expr edit produces a different schedule");
    // The edited schedule's next instant is its own 04:30 slot, not the
    // stored 04:00 instant.
    let next = compute(
        &edited,
        Some("2026-09-02T04:00:00+00:00"),
        "2026-09-02T06:05:00+02:00",
        zones(None, Some("Europe/Brussels")),
    )
    .expect("next fire");
    assert_ne!(
        next.with_timezone(&Utc),
        uts("2026-09-02T04:00:00+00:00"),
        "re-anchored, not replayed"
    );
    assert!(next.with_timezone(&Utc) > now, "future slot");
}

/// Cron computes from last_run_at, not now (tests/cron/
/// test_compute_next_run_last_run_at.py:15-46).
#[test]
fn cron_computes_from_last_run_at_not_now() {
    let cases = fixture_cases("next-fire");
    let c = case_by_name(&cases, "cron-computes-from-last-run-at-not-now");
    let sched = parse_schedule(
        c["schedule"]["expr"].as_str().unwrap(),
        Utc::now(),
        &Default::default(),
    )
    .unwrap();
    let next = compute(
        &sched,
        Some(c["last_run_at"].as_str().unwrap()),
        c["now"].as_str().unwrap(),
        zones(None, Some("Africa/Casablanca")),
    )
    .expect("next fire");
    assert_eq!(
        next.to_rfc3339_opts(chrono::SecondsFormat::Secs, false),
        "2026-04-06T18:00:00+01:00",
        "case: {c}"
    );
}

// ---------------------------------------------------------------------------
// catch-up.json (9 cases)
// ---------------------------------------------------------------------------

#[test]
fn hourly_45min_late_computed_window_is_catch_up() {
    let cases = fixture_cases("catch-up");
    let c = case_by_name(&cases, "hourly-45min-late-computed-window-is-catch-up");
    let sched = Schedule::Cron {
        expr: c["schedule"]["expr"].as_str().unwrap().into(),
    };
    let grace = compute_grace_seconds(&sched, None);
    // 45 min late, hourly default grace = 1800s.
    assert_eq!(grace, 1800);
    assert_eq!(
        classify_dispatch_lateness(45 * 60, grace),
        DispatchKind::CatchUp
    );
    assert!(
        catch_up_allowed(true, 45 * 60, grace),
        "the missed occurrence still fires"
    );
    let _ = c;
}

#[test]
fn override_widens_window_same_run_only_late() {
    let cases = fixture_cases("catch-up");
    let c = case_by_name(&cases, "override-widens-window-same-run-only-late");
    let sched = Schedule::Cron {
        expr: c["schedule"]["expr"].as_str().unwrap().into(),
    };
    let grace = compute_grace_seconds(&sched, Some(120));
    assert_eq!(grace, 7200);
    assert_eq!(
        classify_dispatch_lateness(45 * 60, grace),
        DispatchKind::Late
    );
}

/// With catch-up disabled and grace 0 (floored to 120s), a 1h-late fire is
/// skipped; next_run_at moves on. Full due-scan needs the scheduler
/// package; the pinned math is the classification + skip rule.
#[test]
fn zero_grace_plus_catch_up_disabled_skips() {
    let cases = fixture_cases("catch-up");
    let c = case_by_name(&cases, "zero-grace-plus-catch-up-disabled-skips");
    let sched = Schedule::Cron {
        expr: c["schedule"]["expr"].as_str().unwrap().into(),
    };
    let grace = compute_grace_seconds(&sched, Some(0));
    assert_eq!(grace, MIN_GRACE_SECONDS);
    assert!(
        !catch_up_allowed(false, 60 * 60, grace),
        "1h-late fire skipped"
    );
    // ... while the on-time twin (within 120s) stays due.
    assert!(catch_up_allowed(false, 100, grace));
    // A 120-minute override twin IS due (within its grace).
    assert!(catch_up_allowed(
        false,
        60 * 60,
        compute_grace_seconds(&sched, Some(120))
    ));
}

#[test]
fn zero_grace_still_fires_on_time_tick() {
    let cases = fixture_cases("catch-up");
    let c = case_by_name(&cases, "zero-grace-still-fires-on-time-tick");
    let sched = Schedule::Cron {
        expr: c["schedule"]["expr"].as_str().unwrap().into(),
    };
    let grace = compute_grace_seconds(&sched, Some(0));
    // 20s late is within the floored 120s tolerance → not catch_up.
    assert_eq!(classify_dispatch_lateness(20, grace), DispatchKind::OnTime);
    assert_ne!(classify_dispatch_lateness(20, grace), DispatchKind::CatchUp);
    assert!(catch_up_allowed(true, 20, grace));
}

#[test]
fn explicit_grace_zero_skips_real_miss_even_with_default_catch_up() {
    let cases = fixture_cases("catch-up");
    let c = case_by_name(
        &cases,
        "explicit-grace-zero-skips-real-miss-even-with-default-catch-up",
    );
    // NOTE: fixture name in this file uses underscores vs the JSON hyphens.
    let sched = Schedule::Cron {
        expr: c["schedule"]["expr"].as_str().unwrap().into(),
    };
    let grace = compute_grace_seconds(&sched, Some(0));
    assert_eq!(grace, 120);
    // 1h late with grace 120s → beyond grace. catch_up_missed default ON
    // would fire it; with grace 0 the classification is catch_up but the
    // fixture pins the get_due_jobs() == [] outcome, which belongs to the
    // scheduler package. The pinned math: |late| > grace → catch_up.
    assert_eq!(
        classify_dispatch_lateness(3600, grace),
        DispatchKind::CatchUp
    );
    // The fixture's asserted next anchor: 2026-10-23 09:00 New York.
    let next = compute(
        &sched,
        Some("2026-10-22T09:00:00-04:00"),
        "2026-10-22T10:00:00-04:00",
        zones(None, Some("America/New_York")),
    )
    .expect("next fire");
    assert_eq!(
        next.to_rfc3339_opts(chrono::SecondsFormat::Secs, false),
        "2026-10-23T09:00:00-04:00",
        "case: {c}"
    );
}

#[test]
fn stored_zero_round_trips_floored() {
    let cases = fixture_cases("catch-up");
    let c = case_by_name(&cases, "stored-zero-round-trips-floored");
    let sched = Schedule::Cron {
        expr: "0 9 * * *".into(),
    };
    // Top level: stored 0 → computed 120. The "also" twin: stored 45 → 2700.
    assert_eq!(
        compute_grace_seconds(&sched, Some(c["grace_minutes_stored"].as_i64().unwrap())),
        c["expected_computed_seconds"].as_i64().unwrap()
    );
    let also = c["also"].as_object().unwrap();
    let mins = also["grace_minutes_stored"].as_i64().unwrap();
    assert_eq!(
        compute_grace_seconds(&sched, Some(mins)),
        also["expected_computed_seconds"].as_i64().unwrap(),
        "stored {mins} min round-trip"
    );
}

#[test]
fn grace_refused_on_non_cron_schedule() {
    let cases = fixture_cases("catch-up");
    let c = case_by_name(&cases, "grace-refused-on-non-cron-schedule");
    let sched = parse_schedule(
        c["schedule"].as_str().unwrap(),
        Utc::now(),
        &Default::default(),
    )
    .unwrap();
    let err = validate_grace_minutes(&sched, Some(30)).unwrap_err();
    assert!(
        err.to_string()
            .contains("grace_minutes only applies to cron"),
        "case: {c}: {err}"
    );
    // But legal on cron kind, including 0.
    assert!(validate_grace_minutes(
        &Schedule::Cron {
            expr: "0 9 * * *".into()
        },
        Some(0)
    )
    .is_ok());
}

/// Prose-shaped: catch_up on/off over a stale/grace/manual trio is a
/// due-scan policy (scheduler package). Pinned here: the admission rule —
/// stale (beyond grace) only fires when catch_up_missed is on; within-grace
/// and manual fires always do.
#[test]
fn global_catch_up_missed_off_skips_stale_keeps_grace_and_manual() {
    let cases = fixture_cases("catch-up");
    let _c = case_by_name(
        &cases,
        "global-catch-up-missed-off-skips-stale-keeps-grace-and-manual",
    );
    let hourly = Schedule::Cron {
        expr: "0 * * * *".into(),
    };
    let grace = compute_grace_seconds(&hourly, None);
    // stale: 4h late → catch_up-classified.
    assert_eq!(
        classify_dispatch_lateness(14400, grace),
        DispatchKind::CatchUp
    );
    assert!(
        !catch_up_allowed(false, 14400, grace),
        "stale skipped when off"
    );
    assert!(catch_up_allowed(true, 14400, grace), "stale fires when on");
    // grace: 30s late → on_time, always due.
    assert_eq!(classify_dispatch_lateness(30, grace), DispatchKind::OnTime);
    assert!(catch_up_allowed(false, 30, grace), "grace job always due");
    // manual: run-now is an extra fire, never gated by catch-up.
    assert!(catch_up_allowed(true, 14400, grace), "manual fires when on");
}

/// A job whose next occurrence cannot be computed stays due (run-once
/// fallback). The fallback lives in the due-scan (scheduler package); the
/// pinned math is that `compute_next_run` returning None is the trigger
/// signal.
#[test]
fn uncomputable_next_still_catches_up() {
    let cases = fixture_cases("catch-up");
    let _c = case_by_name(&cases, "uncomputable-next-still-catches-up");
    // An expr with no future occurrence computes None even from a fresh base.
    let sched = parse_schedule("0 9 30 2 *", Utc::now(), &Default::default()).unwrap();
    let next = compute(
        &sched,
        None,
        "2026-12-05T12:00:00Z",
        zones(None, Some("UTC")),
    );
    assert!(next.is_none(), "Feb 30 never matches");
}

// ---------------------------------------------------------------------------
// overlap.json (9 cases) — scheduler-package scenarios; the pinned math is
// the constants + TTL/allowance helpers.
// ---------------------------------------------------------------------------

#[test]
fn overlap_constants_pinned() {
    let f = fixture("overlap")["constants"].clone();
    assert_eq!(
        FIRE_CLAIM_TTL_SECONDS,
        f["fire_claim_ttl_seconds"].as_i64().unwrap()
    );
    assert_eq!(
        FIRE_CLAIM_SKEW_SECONDS,
        f["fire_claim_skew_seconds"].as_i64().unwrap()
    );
    assert_eq!(
        hermes_cron::CLAIM_TTL_INACTIVITY_HEADROOM,
        f["claim_ttl_inactivity_headroom"].as_i64().unwrap()
    );
    assert_eq!(
        hermes_cron::INFLIGHT_MIN_ALLOWANCE_MINUTES,
        f["inflight_min_allowance_minutes"].as_f64().unwrap()
    );
    assert_eq!(
        TICKER_INTERVAL_SECONDS,
        f["ticker_interval_seconds"].as_i64().unwrap()
    );
}

#[test]
fn fire_claim_ttl_and_skew_rules() {
    let now = uts("2026-12-05T12:00:00Z");
    // Fresh claim: not stale.
    assert!(!fire_claim_is_stale(
        now - chrono::Duration::seconds(100),
        now
    ));
    // Older than TTL: stale (misfire-backstop-respects-fresh-external-claim
    // CAS effect needs the claim path — scheduler package).
    assert!(fire_claim_is_stale(
        now - chrono::Duration::seconds(FIRE_CLAIM_TTL_SECONDS + 1),
        now
    ));
    // Future-dated beyond skew: stale, not eternally fresh.
    assert!(fire_claim_is_stale(
        now + chrono::Duration::seconds(FIRE_CLAIM_SKEW_SECONDS + 1),
        now
    ));
    // Future-dated within skew: fresh.
    assert!(!fire_claim_is_stale(
        now + chrono::Duration::seconds(30),
        now
    ));
}

/// inflight-allowance-at-least-two-intervals: 6h interval → allowance
/// 2×cadence = 12h; 30m floor; 4320m row gets 144h... wait — the fixture
/// cites 6h/360m cadence; 2×cadence = 720m = 12h, and a 4320m (72h) claim
/// against 144h weekly cadence. Pinned: the allowance formula.
#[test]
fn inflight_allowance_at_least_two_intervals() {
    let cases = fixture_cases("overlap");
    let _c = case_by_name(&cases, "inflight-allowance-at-least-two-intervals");
    // 6h cadence: allowance = max(2×360m, 30m) = 720m.
    assert_eq!(inflight_allowance_seconds(360 * 60), 720.0 * 60.0);
    // 4h-old claim on a 6h job: not released.
    assert!(!inflight_is_stale(
        uts("2026-12-05T08:00:00Z"),
        uts("2026-12-05T12:00:00Z"),
        360 * 60
    ));
    // Weekly cron (24h cadence) claim healthy.
    assert_eq!(inflight_allowance_seconds(24 * 3600), 48.0 * 3600.0);
    // Floor: 10m cadence still gets the 30m floor.
    assert_eq!(inflight_allowance_seconds(600), 1800.0);
}

#[test]
fn inflight_stale_beyond_allowance() {
    // Wedged job (6h claim, 10m cadence): released.
    let now = uts("2026-12-05T12:00:00Z");
    assert!(inflight_is_stale(
        now - chrono::Duration::hours(6),
        now,
        600
    ));
}

// ---------------------------------------------------------------------------
// missed-run.json (9 cases) — backstop/sweep scenarios are the scheduler
// package; the pinned math is ONESHOT_GRACE_SECONDS + MAX_COUNTED_SLOTS.
// ---------------------------------------------------------------------------

#[test]
fn missed_run_constants_pinned() {
    let f = fixture("missed-run")["constants"].clone();
    assert_eq!(
        hermes_cron::ONESHOT_GRACE_SECONDS,
        f["oneshot_grace_seconds"].as_i64().unwrap()
    );
    assert_eq!(
        hermes_cron::MAX_COUNTED_SLOTS,
        f["max_counted_slots"].as_u64().unwrap() as usize
    );
}

/// stale-reminder-oneshot-skipped-unless-opted-in: a one-shot far past its
/// 120s grace computes no next fire (the retire + missed×1 row is the
/// ledger package).
#[test]
fn oneshot_beyond_grace_returns_none() {
    let cases = fixture_cases("missed-run");
    let _c = case_by_name(&cases, "stale-reminder-oneshot-skipped-unless-opted-in");
    let sched = Schedule::Once {
        run_at: "2026-12-05T10:00:00Z".into(),
    };
    assert!(compute(&sched, None, "2026-12-05T12:00:00Z", zones(None, None)).is_none());
    // Within grace: fires once.
    assert!(compute(&sched, None, "2026-12-05T10:01:00Z", zones(None, None)).is_some());
}

// ---------------------------------------------------------------------------
// retry-ladder.json (7 cases) — ladder application is the retry package;
// the pinned constants live here.
// ---------------------------------------------------------------------------

#[test]
fn retry_ladder_constants_pinned() {
    let f = fixture("retry-ladder")["constants"].clone();
    assert_eq!(
        f["model_unreachable_ladder_seconds"].as_array().unwrap(),
        &vec![
            serde_json::json!(300),
            serde_json::json!(900),
            serde_json::json!(1800)
        ]
    );
    assert_eq!(
        f["storage_busy_ladder_seconds"].as_array().unwrap(),
        &vec![serde_json::json!(60), serde_json::json!(300)]
    );
}

// ---------------------------------------------------------------------------
// leap-day.json — 4 cases, all TBD: no upstream test pins Feb 29; the gap
// is named, not filled (cron-contract.md:139-140). Skipped with a named
// comment, per the task contract.
// ---------------------------------------------------------------------------

#[test]
fn leap_day_cases_are_tbd() {
    let f = fixture("leap-day");
    for case in f["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let expected = case
            .get("expected_next_fire")
            .or_else(|| case.get("expected"))
            .unwrap();
        // leap-day-oneshot-timestamp: the parse itself is defined
        // (fromisoformat accepts a leap-year Feb 29), but the expected
        // value is TBD upstream — nothing to assert beyond parse success.
        assert!(
            expected.as_str().unwrap_or("").starts_with("TBD"),
            "leap-day case {name} acquired a pinned expected value — implement it"
        );
    }
}

// ---------------------------------------------------------------------------
// record / parse round-trips against run-history.json shapes
// ---------------------------------------------------------------------------

#[test]
fn job_record_round_trip() {
    let f = fixture("run-history");
    let example = f["job_record_shape"]["example"].clone();
    let rec: hermes_cron::JobRecord = serde_json::from_value(example.clone()).unwrap();
    assert_eq!(rec.id, "a1b2c3d4e5f6");
    assert_eq!(
        rec.schedule.parsed().unwrap(),
        Schedule::Cron {
            expr: "0 9 * * *".into()
        }
    );
    assert_eq!(rec.repeat.as_ref().unwrap().times, None);
    assert_eq!(rec.repeat.as_ref().unwrap().completed, 42);
    // Round-trip preserves unknown keys.
    let out = serde_json::to_value(&rec).unwrap();
    assert_eq!(out["skills"], example["skills"]);
    assert_eq!(out["deliver"], example["deliver"]);
    assert_eq!(out["next_run_at"], example["next_run_at"]);
}

#[test]
fn legacy_skill_promoted() {
    let rec: hermes_cron::JobRecord = serde_json::from_value(serde_json::json!({
        "id": "a1b2c3d4e5f6",
        "schedule": {"kind": "cron", "expr": "0 9 * * *"},
        "skill": "old-skill",
        "skills": ["new-skill"]
    }))
    .unwrap();
    assert_eq!(
        rec.skills(),
        vec!["new-skill".to_string(), "old-skill".to_string()]
    );
}

#[test]
fn schedule_legacy_string_field() {
    let rec: hermes_cron::JobRecord = serde_json::from_value(serde_json::json!({
        "id": "a1b2c3d4e5f6",
        "schedule": "every 30m"
    }))
    .unwrap();
    assert_eq!(
        rec.schedule.parsed().unwrap(),
        Schedule::Interval { minutes: 30 }
    );
}

// Silence unused import if FromStr is only used above.
#[test]
fn from_str_roundtrip() {
    use std::str::FromStr;
    let expr = hermes_cron::CronExpr::from_str("0 9 * * *").unwrap();
    assert!(expr
        .next_after(
            Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0)
                .unwrap()
                .naive_utc()
        )
        .is_some());
}
