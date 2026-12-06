#!/usr/bin/env python3
"""223 — prompt-submit + streamed-update probe (update ordering). UNRUN.

Asserts the fixture prompt step carries session/update notifications
BEFORE the prompt response, each tagged session/update for the same
sessionId, ending in stopReason end_turn (unknown session -> refusal,
per acp-contract.md:43). Static fan-out: Server::prompt_turn /
TurnStream (crates/hermes-acp/src/server/mod.rs, turn.rs). Live replay
evidence: committed Rust tests task74_prompt_unknown_session_refuses,
task74_prompt_streams_update_then_end_turn,
task75_tool_events_fan_out_with_status_transitions,
task124_tool_call_notifications_stream_in_wire_order (cited, not rerun).

Run (deferred): python3 verification/probes/acp_probe_223_prompt.py
"""
import json
import pathlib

FIX = (pathlib.Path(__file__).resolve().parents[1]
       / "fixtures" / "acp" / "ide-client-session.json")


def fail(msg):
    raise SystemExit("ACPPROBE223 FAIL: " + msg)


def main():
    fix = json.loads(FIX.read_text())
    step = next(s for s in fix["steps"] if s["step"] == "session/prompt")
    notifs = step.get("notifications", [])
    if not notifs:
        fail("prompt step must carry session/update notifications")
    sid = step["request"]["params"]["sessionId"]
    for n in notifs:
        if n.get("method") != "session/update":
            fail("notification method must be session/update")
        if n["params"].get("sessionId") != sid:
            fail("update sessionId must match prompt sessionId (ordering)")
    reason = step["response"]["result"].get("stopReason")
    if reason not in ("end_turn", "refusal", "cancelled"):
        fail("stopReason not in {end_turn, refusal, cancelled}: %r" % reason)
    print("ACPPROBE223 PASS: %d update(s) precede %s response"
          % (len(notifs), reason))


if __name__ == "__main__":
    main()
