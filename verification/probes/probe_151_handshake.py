#!/usr/bin/env python3
"""Probe 151 — handshake: ping → gateway.capabilities → client.capabilities.

Contract §41 (handshake.json): capability exchange over one real TCP
connection; every wire line recorded verbatim. Failure-order case: a method
from step 2 of the frozen order before step 1 (capabilities before ping).
Wrong-token case: the reference transport's fail-closed
{"code":-32001,"message":"unauthorized"} (tcp.rs:63-67).
"""
import json

import gw_probe_server as G


def main():
    hs = G.load_fixture("handshake.json")
    cases = {cs["name"]: cs for cs in hs["cases"]}

    srv = G.FixtureServer()
    lsock, port = G.serve_ephemeral(srv)

    # --- wrong token: fail-closed before any exchange ---
    bad = G.Client(port, timeout=3)
    bad.send_raw("Bearer wrong-token")
    rej = bad.recv_line()
    expected_rej = {"jsonrpc": "2.0", "id": None,
                    "error": {"code": -32001, "message": "unauthorized"}}
    if rej != expected_rej:
        G.G_fail("wrong token", "%r != %r" % (rej, expected_rej))
    print("--- wrong token (fail-closed) ---")
    print(json.dumps(rej, sort_keys=True))
    bad.close()

    # --- the real handshake, fixture requests verbatim ---
    c = G.Client(port, timeout=5)
    c.send_raw("Bearer fixture-token")
    hello = c.recv_line()
    assert hello["params"]["type"] == "gateway.ready"
    print("--- connection hello (server -> client, unsequenced) ---")
    print(json.dumps(hello, sort_keys=True))

    for name in ("ping", "gateway.capabilities", "client.capabilities"):
        case = cases[name]
        c.send_line(case["request"])
        resp = c.recv_line()
        if resp.get("id") != case["request"]["id"]:
            G.G_fail(name, "id %r != %r" % (resp.get("id"), case["request"]["id"]))
        if "result" not in resp:
            G.G_fail(name, json.dumps(resp))
        # Exact fixture result (values, not just shape: these are constants).
        if resp["result"] != case["result"]:
            G.G_fail(name, "%r != fixture %r" % (resp["result"], case["result"]))
        print("--- %s ---" % name)
        print("req :", json.dumps(case["request"], sort_keys=True))
        print("resp:", json.dumps(resp, sort_keys=True))

    # Failure-order: gateway.capabilities BEFORE ping still answers (§41
    # order is the client convention; the contract does not make the server
    # refuse out-of-order capability calls).
    c2 = G.Client(port, timeout=3)
    c2.send_raw("Bearer fixture-token")
    c2.recv_line()
    c2.send_line(cases["gateway.capabilities"]["request"])
    early = c2.recv_line()
    ok = early.get("result") == cases["gateway.capabilities"]["result"]
    print("--- out-of-order gateway.capabilities before ping: %s ---" %
          ("answered (contract has no refusal rule)" if ok else json.dumps(early)))
    c2.close()

    c.close()
    G.stop_server(lsock, srv)
    print("PROBE 151 PASS")


if __name__ == "__main__":
    main()
