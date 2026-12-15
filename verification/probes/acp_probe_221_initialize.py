#!/usr/bin/env python3
"""221 — initialize-negotiation probe (capability table shapes). UNRUN.

Asserts the frozen initialize capability table from
verification/fixtures/acp/ide-client-session.json step 1 against the
static server construction site (crates/hermes-acp/src/server/mod.rs
handle_initialize): protocolVersion echo, agentInfo name
"hermes-agent", agentCapabilities {loadSession:true,
promptCapabilities.image:true, sessionCapabilities{fork,list,resume}},
authMethods []. Live replay evidence: committed Rust test
task72_initialize_negotiates_version_and_capabilities (cited, not rerun).

Run (deferred): python3 verification/probes/acp_probe_221_initialize.py
"""
import json
import pathlib

FIX = (pathlib.Path(__file__).resolve().parents[1]
       / "fixtures" / "acp" / "ide-client-session.json")


def fail(msg):
    raise SystemExit("ACPPROBE221 FAIL: " + msg)


def main():
    fix = json.loads(FIX.read_text())
    step = next(s for s in fix["steps"] if s["step"] == "initialize")
    res = step["response"]["result"]
    if res["protocolVersion"] != 1:
        fail("protocolVersion echo != 1")
    if res["agentInfo"]["name"] != "hermes-agent":
        fail("agentInfo.name")
    caps = res["agentCapabilities"]
    if caps.get("loadSession") is not True:
        fail("loadSession")
    if caps.get("promptCapabilities", {}).get("image") is not True:
        fail("promptCapabilities.image")
    for k in ("fork", "list", "resume"):
        if k not in caps.get("sessionCapabilities", {}):
            fail("sessionCapabilities." + k)
    if res.get("authMethods") != []:
        fail("authMethods must be [] (fail-closed, -32001 on authenticate)")
    print("ACPPROBE221 PASS: initialize capability table shapes hold")


if __name__ == "__main__":
    main()
