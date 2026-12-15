#!/usr/bin/env python3
"""Probe 155 — unknown method → typed -32601 (contract §49).

Sends unknown_method.json's request verbatim (fixture.doesnotexist id 50) and
asserts the full error frame equals the fixture's response frame, byte for
byte (the fixture IS the exact wire shape: code, message text, id echo).
Also proves the text does not leak: an arbitrary garbage method gets the same
shape with only the method name substituted (rpc_dispatch.py:23 +
contracts/registry.py:71-74).
"""
import json

import gw_probe_server as G


def main():
    um = G.load_fixture("unknown_method.json")

    srv = G.FixtureServer()
    lsock, port = G.serve_ephemeral(srv)
    c = G.Client(port, timeout=5)
    c.send_raw("Bearer fixture-token")
    c.recv_line()  # hello

    # 1. Fixture request verbatim → fixture response verbatim.
    c.send_line(um["request"])
    resp = c.recv_line()
    if resp != um["response"]:
        G.G_fail("-32601 fixture case", "%r != %r" % (resp, um["response"]))
    print("--- fixture.doesnotexist (unknown_method.json, exact) ---")
    print("req :", json.dumps(um["request"], sort_keys=True))
    print("resp:", json.dumps(resp, sort_keys=True))

    # 2. Any other garbage method: same typed shape, method name substituted.
    garbage = {"jsonrpc": "2.0", "id": 51, "method": "totally.bogus.meth", "params": {}}
    c.send_line(garbage)
    resp2 = c.recv_line()
    exp = {"jsonrpc": "2.0", "id": 51,
           "error": {"code": -32601,
                     "message": "unknown method: totally.bogus.meth — not available on this Hermes backend"}}
    if resp2 != exp:
        G.G_fail("-32601 garbage case", "%r != %r" % (resp2, exp))
    print("--- totally.bogus.meth (same typed shape) ---")
    print("resp:", json.dumps(resp2, sort_keys=True))

    # 3. Malformed JSON → -32700 parse error (reference dispatch, task 59).
    c.sock.sendall(b'{"jsonrpc": "2.0", "id": 52, "method": oops}\n')
    resp3 = c.recv_line()
    if resp3.get("error", {}).get("code") != -32700:
        G.G_fail("malformed json", json.dumps(resp3))
    print("--- malformed json ---")
    print("resp:", json.dumps(resp3, sort_keys=True))

    c.close()
    G.stop_server(lsock, srv)
    print("PROBE 155 PASS")


if __name__ == "__main__":
    main()
