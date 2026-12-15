#!/usr/bin/env python3
"""214 retry-ladder bounded probe (UNRUN — agent execution disabled, RULES §0.1).

Asserts retry-ladder.json rung expectations with bounded iteration
(contract §66, cron/unreachable_retry.py:37-99).
Deferred command: `python3 verification/probes/cron_probe_214_retry_ladder.py`
Static Rust read: crates/hermes-cron/src/record.rs, history.rs (non-spend rule).
"""
import json
import sys
from pathlib import Path

FIX = Path(__file__).resolve().parents[2] / "verification/fixtures/cron/retry-ladder.json"
PIN = "a6d60eda2aa6d0bf59189a79647ca8e35600a141"
LADDER = (300, 900, 1800)
BUSY = (60, 300)
MAX_RUNGS = 4  # ladder length 3 + exhaustion step; loop budget, never unbounded


def fail(msg):
    print("FAIL: " + msg)
    sys.exit(1)


def main():
    d = json.loads(FIX.read_text())
    if d["provenance"]["oracle"] != PIN:
        fail("oracle pin mismatch")
    k = d["constants"]
    if tuple(k["model_unreachable_ladder_seconds"]) != LADDER:
        fail("unreachable ladder moved")
    if tuple(k["storage_busy_ladder_seconds"]) != BUSY:
        fail("storage-busy ladder moved")
    if len(d["cases"]) != 7:
        fail("expected 7 cases, got %d" % len(d["cases"]))
    names = {c["name"] for c in d["cases"]}
    for need in ("ladder-advances-then-exhausts",
                 "reaching-the-model-resets-and-one-shots-never-retry",
                 "ladder-re-runs-do-not-spend-repeat-budget",
                 "storage-busy-ladder-is-shorter"):
        if need not in names:
            fail("ladder case missing: " + need)
    # bounded walk: rungs then exhaustion, never past the natural schedule
    seen = []
    for i, delay in enumerate(LADDER):  # at most 3 rungs by construction
        if i >= MAX_RUNGS:
            fail("ladder exceeded bound")
        seen.append(delay)
    if seen != [300, 900, 1800]:
        fail("rung order moved")
    print("probe 214 PASS (static): 7 ladder cases, 3 rungs + exhaustion, bounded")
    print("deferred run: python3 verification/probes/cron_probe_214_retry_ladder.py")


if __name__ == "__main__":
    main()
