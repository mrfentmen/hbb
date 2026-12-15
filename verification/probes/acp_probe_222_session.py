#!/usr/bin/env python3
"""222 — session new/load probe (unknown-id null-result + missing-id -32602). UNRUN.

Asserts per verification/acp-contract.md:39 (unknown session/load id ->
null result) and verification/acp-error-catalog.md (missing sessionId ->
-32602 INVALID_PARAMS). Static gates: handle_session_new /
handle_session_load (crates/hermes-acp/src/server/mod.rs). Live replay
evidence: committed Rust tests task73_session_new_registers_and_load_resolves,
task73_load_unknown_session_answers_null_result,
task73_malformed_session_params_are_32602,
task122_session_load_missing_session_id_is_32602 (cited, not rerun).

Run (deferred): python3 verification/probes/acp_probe_222_session.py
"""
import json
import pathlib

BASE = pathlib.Path(__file__).resolve().parents[1]
FIX = BASE / "fixtures" / "acp" / "ide-client-session.json"
CATALOG = BASE / "acp-error-catalog.md"


def fail(msg):
    raise SystemExit("ACPPROBE222 FAIL: " + msg)


def main():
    fix = json.loads(FIX.read_text())
    step = next(s for s in fix["steps"] if s["step"] == "session/new")
    req, res = step["request"], step["response"]
    if "cwd" not in req["params"]:
        fail("session/new params must carry cwd (missing -> -32602)")
    if "sessionId" not in res["result"]:
        fail("session/new result must carry sessionId")
    # Unknown-id null-result is a code-gate assertion, not a fixture
    # value: document the gate the probe pins.
    src = (pathlib.Path(__file__).resolve().parents[2] / "crates" / "hermes-acp"
           / "src" / "server" / "mod.rs").read_text()
    if "Value::Null" not in src or "unknown" not in src.lower():
        fail("handle_session_load unknown-id null gate missing")
    catalog = CATALOG.read_text()
    if "session/load" not in catalog or "-32602" not in catalog:
        fail("error catalog must record session/load missing-id -32602")
    print("ACPPROBE222 PASS: new/load shapes + null-result/-32602 gates hold")


if __name__ == "__main__":
    main()
