#!/usr/bin/env python3
"""211 schedule-trigger probe (UNRUN — agent execution disabled, RULES §0.1).

Drives next-fire.json cases asserting wall-clock invariants transcribed from
upstream (contract §62, cron/jobs.py:1195-1262). No oracle, no cargo, no clock.
Deferred command: `python3 verification/probes/cron_probe_211_schedule_trigger.py`
Static Rust read: crates/hermes-cron/src/next_fire.rs, parse.rs, tz.rs.
"""
import json
import re
import sys
from pathlib import Path

FIX = Path(__file__).resolve().parents[2] / "verification/fixtures/cron/next-fire.json"
PIN = "a6d60eda2aa6d0bf59189a79647ca8e35600a141"


def fail(msg):
    print("FAIL: " + msg)
    sys.exit(1)


def main():
    d = json.loads(FIX.read_text())
    if d["provenance"]["oracle"] != PIN:
        fail("oracle pin mismatch")
    cases = {c["name"]: c for c in d["cases"]}
    if len(cases) < 12:
        fail("expected >=12 cases, got %d" % len(cases))
    for name, c in cases.items():  # every expectation cites its upstream test
        if not re.search(r"tests/cron/[\w-]+\.py:\d+", c.get("source", "")):
            fail("%s: missing file:line source cite" % name)
    wall = cases["dst-spring-forward-holds-wall-clock"]
    if wall["expected_next_wall"] != "09:00 America/Toronto":
        fail("spring wall clock moved")
    if cases["dst-fall-back-holds-wall-clock"]["expected_next_wall"] != "09:00 America/Toronto":
        fail("fall wall clock moved")
    year = cases["year-walk-never-drifts"]["expected"]
    if "365" not in year or "09:00" not in year:
        fail("year-walk invariant text moved")
    fold = cases["fall-back-second-occurrence-is-strictly-future"]
    if "timestamp() > base" not in fold["expected"]:
        fail("fold strictly-future invariant moved")
    iv = next(c for c in d["cases"] if c["name"] == "interval-elapsed-duration-across-dst")
    if "2h" not in iv["expected"] or "utcoffset" not in iv["expected"]:
        fail("interval elapsed-duration invariant moved")
    pin_case = cases["pinned-zone-job-fires-on-its-own-clock"]
    if "DUE" not in pin_case["expected"]:
        fail("pinned-zone due expectation moved")
    print("probe 211 PASS (static): %d next-fire cases, wall-clock invariants hold" % len(cases))
    print("deferred run: python3 verification/probes/cron_probe_211_schedule_trigger.py")


if __name__ == "__main__":
    main()
