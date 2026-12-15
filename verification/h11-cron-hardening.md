# H11 cron hardening — tasks 111–120 (Hermes lane, taken by Buffy 2026-12-07)

Static map only: every "pinned by" row names a committed test on `main`
(`f91e0b9`). Checks are deferred to CI (RULES §0.1). `hermes-cron` is scheduling math only — no threads, no process spawning,
no I/O (`src/lib.rs` scope note) — so the timeout predicates are pinned
here while the threads, interrupts, and kills that enforce them stay the
dispatch package's, not stubbed.

| Task | Verdict | Evidence |
|---|---|---|
| 111 overlapping run prevention | PINNED | `overlap_prevention_claim_and_allowance_math`, `double_tick_sequence_prevents_double_fire` (`src/tests.rs`); `overlap_constants_pinned`, `fire_claim_ttl_and_skew_rules`, `inflight_allowance_at_least_two_intervals`, `inflight_stale_beyond_allowance` (`tests/fixtures.rs`); `overlap_policies_are_fixture_bounded` (`tests/h26_probe_edges.rs`) |
| 112 missed-run catch-up | PINNED | `hourly_45min_late_computed_window_is_catch_up`, `override_widens_window_same_run_only_late`, `zero_grace_plus_catch_up_disabled_skips`, `explicit_grace_zero_skips_real_miss_even_with_default_catch_up`, `global_catch_up_missed_off_skips_stale_keeps_grace_and_manual` (`tests/fixtures.rs`); `catchup_classification_across_boundaries`, `catchup_grace_override_moves_boundary` (`src/tests.rs`) |
| 113 timezone transitions | PINNED | `dst_spring_forward_holds_wall_clock`, `dst_fall_back_holds_wall_clock`, `fall_back_second_occurrence_is_strictly_future`, `pinned_zone_job_fires_on_its_own_clock`, `two_pinned_jobs_each_their_own_nine_am`, `pin_change_recomputes_instant_in_new_zone` (`tests/fixtures.rs`); `lord_howe_half_hour_dst_holds_wall_clock`, `casey_offset_change_holds_wall_clock`, `spring_gap_minute_never_fires_in_gap` (`src/tests.rs`) |
| 114 run-history rotation and caps | PINNED | `run_history_rotation_oldest_first`, `run_history_caps_pinned` (`src/tests.rs`); `run_history_caps_and_page_boundary_are_fixture_bounded` (`tests/h26_probe_edges.rs`); constants in `src/history.rs` |
| 115 cron log secret audit | AUDITED | No logging, env, or credential surface in `crates/hermes-cron/src/*.rs`: grep for `log::`, `println!`, `eprintln!`, `env::var`, `api_key`, `token`, `secret` returns only one comment in `parse.rs` (the word "clock token"). Nothing to leak. |
| 116 job timeout / forced termination | PINNED | `inactivity_timeout_parse_and_limit`, `watchdog_trip_is_inactivity_not_wall_clock`, `wedged_release_bound_derives_from_timeouts`, `forced_release_terminalizes_only_past_bound` (`src/tests.rs`); parse/limit/trip/bound/release predicates in `src/ticker.rs` pinned to `cron/scheduler.py:1176-1187,1862-1863`, `cron/scheduler_liveness.py:32-95`, `cron/scheduler.py:1370`, `cron/executions.py:194-212,535-544`. Threads, interrupts, and the process-tree kill stay the dispatch package's; the math it must obey is pinned here. |
| 117 scheduler restart with persisted jobs | PINNED | `job_record_persistence_round_trip` (`src/tests.rs`, task-117 block: serialize → temp file → load → next-run recomputed, no double-fire); `job_record_round_trip`, `legacy_skill_promoted`, `schedule_legacy_string_field`, `from_str_roundtrip` (`tests/fixtures.rs`) |
| 118 disabled-job semantics | PINNED | `disabled_job_record_skips_scheduling_gate` (`src/tests.rs`) |
| 119 status/history schema snapshot | PINNED | `JobRecord` persisted-shape round-trip (`tests/fixtures.rs`, `job_record_round_trip`) and run-history fixture `fixtures/cron/run-history.json` exercised by `run_history_caps_and_page_boundary_are_fixture_bounded` |
| 120 publish hardening evidence | DONE | This file: rows 111–114, 116–119 PINNED (H117–H119 cite merged `main` evidence, not re-done); row 115 AUDITED. |

Boxes stay unticked in `agents/hermes.md` until this PR merges; a merged
wave does not tick boxes it did not individually satisfy.

Not run (agent execution disabled): `cargo test -p hermes-cron`.
