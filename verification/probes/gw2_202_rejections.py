#!/usr/bin/env python3
"""Probe gw2-202 — unknown/malformed rejection probes.

Expected shapes from verification/fixtures/gateway/error.json
(error_frames + reconnect notes) and unknown_method.json. Covers the typed
codes in tui_gateway/rpc_dispatch.py via contract §45: -32601 unknown method,
-32700 parse error, -32001 fail-closed auth (reference tcp.rs:63-67), 4000
params contract violation shape, 4001 unknown session, 5035 retiring shape.
UNRUN — see verification/h20-gw-probe-h2.md §0.1.
"""
import json
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import gw_probe_server as G


def expect_error(label, resp, rid, code):
    err = resp.get("error")
    if resp.get("id") != rid or not err or err.get("code") != code:
        G.G_fail(label, json.dumps(resp))
    print("ok %s: %s" % (label, json.dumps(err, sort_keys=True)))


def main():
    er = G.load_fixture("error.json")
    frames = er["error_frames"]
    by_code = {}
    for f in frames:
        e = f.get("error")
        if e:
            by_code[e["code"]] = e["message"]
    un = G.load_fixture("unknown_method.json")

    srv = G.FixtureServer()
    lsock, port = G.serve_ephemeral(srv)
    try:
        # -32001 fail-closed before any exchange
        bad = G.Client(port, timeout=3)
        bad.send_raw("Bearer wrong-token")
        rej = bad.recv_line()
        expect_error("wrong-token", rej, None, -32001)
        bad.close()

        c = G.Client(port, timeout=5)
        c.send_raw("Bearer fixture-token")
        c.recv_line()  # gateway.ready hello

        # -32601 exact contract text (unknown_method.json)
        c.send_line(un["request"])
        rej = c.recv_line()
        if rej != un["response"]:
            G.G_fail("unknown-method", "%r != fixture %r"
                     % (rej, un["response"]))
        print("ok unknown-method exact text")

        # -32700 malformed JSON (bytes, not a JSON line)
        c.sock.sendall(b"{not json\n")
        rej = c.recv_line()
        expect_error("malformed-json", rej, 0, -32700)

        # 4001 unknown session on resume + events.since (error.json note:
        # ErrorSurface aside, unknown ids are typed 4001 in FixtureServer)
        c.send_line({"jsonrpc": "2.0", "id": 61, "method": "session.resume",
                     "params": {"session_id": "sess_nope0000"}})
        expect_error("resume-unknown-session", c.recv_line(), 61, 4001)
        c.send_line({"jsonrpc": "2.0", "id": 62,
                     "method": "session.events.since",
                     "params": {"session_id": "sess_nope0000",
                                "last_seen": 0}})
        expect_error("events-since-unknown-session",
                     c.recv_line(), 62, 4001)

        # Documented shapes asserted present in error.json (not server-sent
        # here: 4000/4064/5035 need backend states the fixture server has no
        # path to; the probe pins their fixture text instead).
        for code in (4000, 4064, 5035):
            assert code in by_code, "error.json missing code %d" % code
            print("ok error.json pins %d: %r" % (code, by_code[code]))
        c.close()
    finally:
        G.stop_server(lsock, srv)
    print("PROBE gw2-202 PASS")


if __name__ == "__main__":
    main()
