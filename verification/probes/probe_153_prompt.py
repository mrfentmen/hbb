#!/usr/bin/env python3
"""Probe 153 — prompt.submit → admission receipt → stream frames.

Contract §43 (prompt.json + stream.json). Sends the fixture's prompt.submit
requests verbatim (admitted → started receipt + 7 stream frames; queued
while busy → admission receipt only; voice stop → CanonicalVoiceStopped;
session.interrupt). Stream frame params compared shape-wise against
stream.json frames 2-8 (message.start / message.delta / message.interim /
message.delta / tool.progress / reasoning.available / message.complete).
"""
import json
import sys

import gw_probe_server as G


def record(name, wire):
    print("--- %s ---" % name)
    print(json.dumps(wire, sort_keys=True))


def main():
    srv = G.FixtureServer()
    lsock, port = G.serve_ephemeral(srv)
    c = G.Client(port, timeout=5)
    c.send_raw("Bearer fixture-token")
    hello = c.recv_line()
    assert hello["params"]["type"] == "gateway.ready"

    prompt = G.load_fixture("prompt.json")
    stream = G.load_fixture("stream.json")
    cases = {cs["name"]: cs for cs in prompt["cases"]}
    sess = G.load_fixture("session.json")
    create_req = {cs["name"]: cs for cs in sess["cases"]}["session.create"]["request"]

    # Session for the turn (fixture create request; close_on_disconnect false).
    c.send_line(create_req)
    create = c.recv_line()
    assert create["result"]["session_id"] == "sess_fixture0001"

    # 1. prompt.submit admitted (fixture request verbatim, id 20).
    c.send_line(cases["prompt.submit admitted"]["request"])
    receipt = c.recv_line()
    assert receipt["id"] == 20
    G.assert_shape(receipt["result"], cases["prompt.submit admitted"]["result"],
                   "prompt.submit admitted")
    for k, v in cases["prompt.submit admitted"]["result"].items():
        if receipt["result"].get(k) != v:
            G.fail("prompt.submit admitted", "%s: %r != %r" % (k, receipt["result"].get(k), v))
    record("prompt.submit admitted receipt", receipt)

    # 2. submit the fixture's queued request WHILE turn 1 runs: send both
    #    back-to-back, then read. Receipts are written by the connection
    #    thread before the 0.25s turn timer flushes any frames.
    c.send_line(cases["prompt.submit queued while busy"]["request"])
    q = c.recv_line()
    if q.get("id") != 21:
        G.fail("queued receipt id", json.dumps(q))
    # Fixture-exact values (its scenario is exactly this: admitted adm_0001,
    # then queued adm_0002 while busy).
    for k, v in cases["prompt.submit queued while busy"]["result"].items():
        if q["result"].get(k) != v:
            G.fail("prompt.submit queued", "%s: %r != %r" % (k, q["result"].get(k), v))
    G.assert_shape(q["result"], cases["prompt.submit queued while busy"]["result"],
                   "prompt.submit queued")
    record("prompt.submit queued receipt (while busy)", q)

    # 3. stream frames: turn 1's 7 frames, params shapes == stream.json
    #    frames 2-8, then the queued turn's 7 (same shape, next seqs).
    expected = stream["frames"][1:]
    got = [c.recvLine() if False else c.recv_line() for _ in range(len(expected))]
    for i, (g, e) in enumerate(zip(got, expected)):
        assert g["method"] == "event", g
        G.assert_shape(g["params"], e["params"], "stream frame %d (%s)" % (i, e["params"]["type"]))
        if g["params"]["type"] != e["params"]["type"]:
            G.fail("stream order", "frame %d: %s != %s" % (i, g["params"]["type"], e["params"]["type"]))
    record("stream frames (params)", [g["params"] for g in got])
    seqs = [g["params"]["seq"] for g in got]
    if seqs != list(range(1, 8)):
        G.fail("stream seqs", "%s != 1..7" % seqs)
    # queued turn runs after: drain its 7 frames (seqs 8..14).
    tail = [c.recv_line() for _ in range(7)]
    if [t["params"]["seq"] for t in tail] != list(range(8, 15)):
        G.fail("queued turn seqs", "%s != 8..14" % [t["params"]["seq"] for t in tail])
    if tail[0]["params"]["payload"]["turn_id"] != "turn_fixture0002":
        G.fail("queued turn id", tail[0]["params"]["payload"]["turn"])

    # 4. voice stop (fixture request verbatim, id 22) → CanonicalVoiceStopped.
    c.send_line(cases["prompt.submit voice stopped"]["request"])
    v = c.recv_line()
    assert v == {"jsonrpc": "2.0", "id": 22, "result": {"voice_stopped": True}}, v
    record("prompt.submit voice stopped", v)

    # 5. session.interrupt WHILE a turn runs (fixture request verbatim,
    #    id 23; fixture result interrupted:true — a real busy-window stop).
    c.send_line({"jsonrpc": "2.0", "id": 24, "method": "prompt.submit",
                 "params": {"session_id": "sess_fixture0001", "text": "fixture turn"}})
    r3 = c.recv_line()
    if r3.get("id") != 24 or r3["result"]["status"] != "started":
        G.fail("turn 3 receipt", json.dumps(r3))
    c.send_line(cases["session.interrupt"]["request"])
    it = c.recvLine() if False else c.recv_line()
    assert it["id"] == 23
    if it["result"] != cases["session.interrupt"]["result"]:
        G.fail("session.interrupt", "%r != %r" % (it["result"], cases["session.interrupt"]["result"]))
    record("session.interrupt", it)
    # A real stop cancels the buffered frames: nothing else arrives.
    c.sock.settimeout(0.4)
    try:
        extra = c.f.readline()
        if extra:
            G.fail("post-interrupt frames", "got %r" % extra)
    except Exception:
        pass  # timeout = no frame = correct
    finally:
        c.sock.settimeout(5.0)

    c.close()
    G.stop_server(lsock, srv)
    print("PROBE 153 PASS")


if __name__ == "__main__":
    main()
