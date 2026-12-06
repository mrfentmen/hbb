#!/usr/bin/env python3
"""Probe gw2-201 — per-family gateway probes reusing FixtureServer shapes.

One real 127.0.0.1 TCP connection per family; every expected value read from
verification/fixtures/gateway/*.json (contract §47: ids/timestamps synthetic).
UNRUN — see verification/h20-gw-probe-h2.md §0.1 for the exact run command.

Families: §41 handshake, §42 session, §43 prompt/stream, §45 reconnect,
§49 unknown-method. Approval/clarify (§44) live here only as advertised
capability strings; the round trip is gw2_203_approval.py.
"""
import json
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import gw_probe_server as G


def check(label, actual, expected):
    G.assert_shape(actual, expected, label)
    print("ok %s: %s" % (label, json.dumps(actual, sort_keys=True)))


def main():
    hs = G.load_fixture("handshake.json")
    hcases = {c["name"]: c for c in hs["cases"]}
    se = G.load_fixture("session.json")
    secases = {c["name"]: c for c in se["cases"]}
    pr = G.load_fixture("prompt.json")
    prcases = {c["name"]: c for c in pr["cases"]}
    er = G.load_fixture("error.json")
    un = G.load_fixture("unknown_method.json")

    srv = G.FixtureServer()
    lsock, port = G.serve_ephemeral(srv)
    try:
        c = G.Client(port, timeout=5)
        c.send_raw("Bearer fixture-token")
        hello = c.recv_line()
        assert hello["params"]["type"] == "gateway.ready", hello

        # §41 handshake family
        for name in ("ping", "gateway.capabilities", "client.capabilities"):
            case = hcases[name]
            c.send_line(case["request"])
            resp = c.recv_line()
            assert resp.get("id") == case["request"]["id"], resp
            check("handshake." + name, resp["result"], case["result"])

        # §42 session family
        c.send_line(secases["session.create"]["request"])
        created = c.recv_line()
        check("session.create", created["result"],
              secases["session.create"]["result"])
        sid = created["result"]["session_id"]
        c.send_line({"jsonrpc": "2.0", "id": 12, "method": "session.list",
                     "params": {}})
        lst = c.recv_line()
        assert any(r["id"] == sid for r in lst["result"]["sessions"]), lst
        print("ok session.list contains %s" % sid)

        # §43 prompt family (receipt shape; stream frames covered by 153)
        sub = dict(prcases["prompt.submit admitted"]["request"])
        sub["params"] = dict(sub["params"], session_id=sid)
        sub["id"] = 13
        c.send_line(sub)
        receipt = c.recv_line()
        check("prompt.submit receipt", receipt["result"],
              prcases["prompt.submit admitted"]["result"])

        # §45 reconnect shape (keys, not values: epoch/seqs are live)
        c.send_line({"jsonrpc": "2.0", "id": 14,
                     "method": "session.events.since",
                     "params": {"session_id": sid, "last_seen": 0}})
        ev = c.recv_line()
        check("session.events.since", ev["result"],
              er["reconnect"]["result"])

        # §49 unknown method: exact contract text
        c.send_line(un["request"])
        rej = c.recv_line()
        if rej != un["response"]:
            G.G_fail("unknown-method", "%r != fixture %r"
                     % (rej, un["response"]))
        print("ok unknown-method: %s" % json.dumps(rej, sort_keys=True))
        c.close()
    finally:
        G.stop_server(lsock, srv)
    print("PROBE gw2-201 PASS")


if __name__ == "__main__":
    main()
