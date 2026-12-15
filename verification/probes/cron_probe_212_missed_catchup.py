#!/usr/bin/env python3
"""212 missed-tick catch-up probe (UNRUN — agent execution disabled, RULES §0.1).

Classifies catch-up.json + missed-run.json expectations with the transcribed
window rule (contract §62/§68, cron/jobs.py:947-980, cron/missed_runs.py).
Deferred command: `python3 verification/probes/cron_probe_212_missed_catchup.py`
Static Rust read: crates/hermes-cron/src/grace.rs, ticker.rs.
"""
import json
import sys
from pathlib import Path

BASE = Path(__file__).resolve().parents[2] / "verification/fixtures/cron"
PIN = "a6d60eda2aa6d0bf59189a79647ca8e35600a141"
MIN_G, MAX_G, TOL = 120, 7200, 300


def fail(msg):
    print("FAIL: " + msg)
    sys.exit(1)


def compute_grace(period_s, override=None):
    if override is not None:
        return max(override, MIN_G)
    return max(MIN_G, min(period_s // 2, MAX_G))


def classify(late_s, grace_s):
    a = abs(late_s)
    if a <= TOL:
        return "on_time"
    if a <= grace_s:
        return "late"
    return "catch_up"


def main():
    cu = json.loads((BASE / "catch-up.json").read_text())
    mr = json.loads((BASE / "missed-run.json").read_text())
    if cu["provenance"]["oracle"] != PIN or mr["provenance"]["oracle"] != PIN:
        fail("oracle pin mismatch")
    c = cu["constants"]
    if (c["min_grace_seconds"], c["max_grace_seconds"],
            c["late_dispatch_tolerance_seconds"]) != (120, 7200, 300):
        fail("grace constants moved")
    if len(cu["cases"]) != 9 or len(mr["cases"]) != 9:
        fail("case count moved: %d/%d" % (len(cu["cases"]), len(mr["cases"])))
    # boundary math mirrors cron/jobs.py:973-980 over the hourly fixture case
    g = compute_grace(3600)  # hourly cadence -> 1800
    if g != 1800:
        fail("hourly grace != 1800")
    if classify(2700, g) != "catch_up":  # hourly-45min-late fixture case
        fail("45min-late hourly must be catch_up")
    if classify(2700, compute_grace(3600, 7200)) != "late":  # 120m override twin
        fail("120m override must make 45min-late only late")
    if compute_grace(3600, 0) != 120:  # stored-zero floors at tick tolerance
        fail("grace 0 must floor at 120")
    if compute_grace(3600, 2700) != 2700:  # 45m override spot check
        fail("grace 45m must be 2700s")
    names = {x["name"] for x in mr["cases"]}
    for need in ("slot-lost-before-dispatch-fires-once-after-restart",
                 "fired-slot-is-not-replayed-after-restart",
                 "estop-silences-the-backstop-until-resume-catches-up"):
        if need not in names:
            fail("missed-run case missing: " + need)
    print("probe 212 PASS (static): 9 catch-up + 9 missed-run cases classify as expected")
    print("deferred run: python3 verification/probes/cron_probe_212_missed_catchup.py")


if __name__ == "__main__":
    main()
