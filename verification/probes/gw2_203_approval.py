#!/usr/bin/env python3
"""Probe gw2-203 — approval round-trip WITH redaction assertion on logged output.

Contract §44 (approval.json): server->client `approval` request frame, then
client `approval.respond`. FixtureServer wires NO approval.* method (its
dispatch falls through to -32601 unknown-method); the Rust ServerCore DOES
(mod.rs:401-402 approval.pending/respond). So this probe asserts:

1. live leg: approval.pending/respond against FixtureServer -> -32601
   (documents the fixture-server gap; the real round trip is deferred to
   the Rust server, h20-gw-probe-h2.md task 204-BLOCKED note).
2. redaction leg (placeholder-safe): the logged form of the approval.json
   server->client frame must trip NO hard credential class
   (api_key/bearer/jwt/cookie/query_cred/password/private_key — same classes
   as probes/redaction-audit.py). Fixture values are synthetic ("echo ok");
   any hit means the log line leaks secret-shaped material -> FAIL.

UNRUN — see verification/h20-gw-probe-h2.md §0.1.
"""
import json
import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import gw_probe_server as G

HARD = {
    "api_key": [r"sk-[A-Za-z0-9_-]{16,}", r"AKIA[A-Z0-9]{16}",
                r"ghp_[A-Za-z0-9]{20,}", r"xox[baprs]-[A-Za-z0-9-]{10,}",
                r"(?i)api[_-]?key[\"':= ]+[A-Za-z0-9._~+/-]{8,}"],
    "bearer": [r"(?i)bearer\s+[A-Za-z0-9._~+/-]{6,}"],
    "jwt": [r"eyJ[A-Za-z0-9_-]{10,}"],
    "cookie": [r"(?i)cookie[\"':= ]+[^\s\";,]{8,}"],
    "query_cred": [r"[?&](?:token|access_token|api_?key|secret|password"
                   r"|sig|signature)=[^\s\"&]{4,}"],
    "password": [r"(?i)\b(?:password|passwd)\b[\"':= ]+[^\s\"',}{]{4,}"],
    "private_key": [r"-----BEGIN [A-Z ]*PRIVATE KEY-----"],
}


def assert_log_clean(log_line):
    for cls, pats in HARD.items():
        for p in pats:
            if re.search(p, log_line):
                G.G_fail("redaction", "class %s hit in logged approval: %s"
                         % (cls, log_line[:160]))


def main():
    ap = G.load_fixture("approval.json")
    frame = ap["server_to_client"][0]
    cases = {c["name"]: c for c in ap["cases"]}

    # Redaction leg first: no server needed, pure logged-output assertion.
    log_line = json.dumps({"dir": "S->C", "frame": frame}, sort_keys=True)
    assert_log_clean(log_line)
    # Deny is fail-closed default: always last in choices (structural pin).
    assert frame["params"]["choices"][-1] == "deny", frame["params"]
    print("ok approval frame logged clean (%d chars), deny-last pinned"
          % len(log_line))

    srv = G.FixtureServer()
    lsock, port = G.serve_ephemeral(srv)
    try:
        c = G.Client(port, timeout=5)
        c.send_raw("Bearer fixture-token")
        c.recv_line()
        c.send_line({"jsonrpc": "2.0", "id": 30,
                     "method": "session.create", "params": {}})
        sid = c.recv_line()["result"]["session_id"]
        for name in ("approval.pending", "approval.received"):
            case = cases[name]
            req = dict(case["request"])
            req["params"] = dict(req["params"], session_id=sid)
            c.send_line(req)
            resp = c.recv_line()
            err = resp.get("error") or {}
            # FixtureServer has no approval.* wiring: -32601 documents the
            # gap (Rust ServerCore wires these; real round trip deferred).
            if err.get("code") != -32601:
                G.G_fail("approval-gap", "%s: %r" % (name, resp))
            print("ok %s -> -32601 (fixture-server gap documented)" % name)
        c.close()
    finally:
        G.stop_server(lsock, srv)
    print("PROBE gw2-203 PASS")


if __name__ == "__main__":
    main()
