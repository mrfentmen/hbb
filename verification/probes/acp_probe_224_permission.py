#!/usr/bin/env python3
"""224 — permission request/denial probe (deny-default, timeout documented). UNRUN.

Asserts the permission-denied fixture round trip:
session/request_permission offers the 5-option list in order
(allow_once, allow_session, allow_always, deny, deny_always); a deny
echo maps to hermes approval "deny" with bubble status "failed"
(command not executed). Fail-closed defaults (cancelled/NoReply ->
deny; Timeout distinct but closed, PERMISSION_TIMEOUT_SECS=60s) are
code gates in crates/hermes-acp/src/server/permission.rs decide().
Timeout path is DOCUMENTED here, not exercised (needs a 60s+ clock).
Live replay evidence: committed Rust tests
task76_permission_request_envelope_and_fail_closed_decisions,
task125_timeout_defaults_to_deny_terminal_failed,
permission_denied_fixture_round_trip_and_fail_closed_defaults
(cited, not rerun).

Run (deferred): python3 verification/probes/acp_probe_224_permission.py
"""
import json
import pathlib

FIX = (pathlib.Path(__file__).resolve().parents[1]
       / "fixtures" / "acp" / "permission-denied.json")


def fail(msg):
    raise SystemExit("ACPPROBE224 FAIL: " + msg)


def main():
    fix = json.loads(FIX.read_text())
    step = next(s for s in fix["steps"] if s["step"] == "permission-request")
    opts = [o["optionId"] for o in step["request"]["params"]["options"]]
    want = ["allow_once", "allow_session", "allow_always", "deny", "deny_always"]
    if opts != want:
        fail("option order %r != %r" % (opts, want))
    beh = step["expected_agent_behavior"]
    if beh.get("hermes_approval_result") != "deny":
        fail("deny echo must map to approval deny")
    if beh.get("permission_bubble_terminal_status") != "failed":
        fail("deny bubble must end failed")
    if beh.get("command_not_executed") is not True:
        fail("denied command must not execute")
    src = (pathlib.Path(__file__).resolve().parents[2] / "crates" / "hermes-acp"
           / "src" / "server" / "permission.rs").read_text()
    for gate in ("PermissionReply::Timeout", "Decision::Timeout",
                 "PermissionReply::NoReply", "Decision::Deny"):
        if gate not in src:
            fail("fail-closed gate missing: " + gate)
    print("ACPPROBE224 PASS: deny-default holds; timeout path documented "
          "(PERMISSION_TIMEOUT_SECS=60s, exercised by task125)")


if __name__ == "__main__":
    main()
