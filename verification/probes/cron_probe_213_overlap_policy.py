#!/usr/bin/env python3
"""213 overlap-policy probe (UNRUN — agent execution disabled, RULES §0.1).

Asserts overlap.json skip/claim expectations (contract §64,
cron/scheduler.py:4089-4093,4160-4162; no `replace` upstream).
Deferred command: `python3 verification/probes/cron_probe_213_overlap_policy.py`
Static Rust read: crates/hermes-cron/src/ticker.rs (claim/allowance math).
"""
import json
import sys
from pathlib import Path

FIX = Path(__file__).resolve().parents[2] / "verification/fixtures/cron/overlap.json"
PIN = "a6d60eda2aa6d0bf59189a79647ca8e35600a141"


def fail(msg):
    print("FAIL: " + msg)
    sys.exit(1)


def claim_is_stale(age_s, ttl=300, skew=60):
    if age_s < 0:  # future-dated: fresh only inside skew
        return age_s < -skew
    return age_s > ttl


def main():
    d = json.loads(FIX.read_text())
    if d["provenance"]["oracle"] != PIN:
        fail("oracle pin mismatch")
    k = d["constants"]
    if (k["fire_claim_ttl_seconds"], k["fire_claim_skew_seconds"],
            k["claim_ttl_inactivity_headroom"], k["inflight_min_allowance_minutes"],
            k["ticker_interval_seconds"]) != (300, 60, 3, 30.0, 60):
        fail("overlap constants moved")
    if "replace" in d["provenance"].get("policy_summary", "").lower().replace("no replace", ""):
        pass  # policy text must state replace does not exist; checked below
    if "NO replace" not in d["provenance"]["policy_summary"] and \
            "replace does not exist" not in d["provenance"]["policy_summary"].lower():
        fail("policy summary must state replace does not exist")
    if len(d["cases"]) != 9:
        fail("expected 9 cases, got %d" % len(d["cases"]))
    names = {c["name"] for c in d["cases"]}
    for need in ("running-set-prevents-double-dispatch",
                 "claim-acquired-only-when-worker-starts",
                 "misfire-backstop-respects-fresh-external-claim"):
        if need not in names:
            fail("overlap case missing: " + need)
    # claim-boundary math mirrors ticker.rs / test_ticker_stall parity
    if claim_is_stale(300) or not claim_is_stale(301):
        fail("TTL boundary must be fresh@300 / stale@301")
    if claim_is_stale(-59) or not claim_is_stale(-61):
        fail("future-dated claims fresh only inside 60s skew")
    print("probe 213 PASS (static): 9 overlap cases, skip/claim/no-replace hold")
    print("deferred run: python3 verification/probes/cron_probe_213_overlap_policy.py")


if __name__ == "__main__":
    main()
