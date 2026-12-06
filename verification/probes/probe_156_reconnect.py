#!/usr/bin/env python3
"""Probe 156 — reconnect replay with §45.3 epoch semantics.

Contract §45 / error.json: one connection runs a turn to seq N=7, a second
connection reconnects with session.events.since (last_seen=4,
replay_epoch=conn1's) and must get exactly the frames after 4 in seq order
(tool.progress@5, reasoning.available@6, message.complete@7), latest_seq=7,
truncated=false, epoch=conn1's. Then the epoch-mismatch mechanic: a
replay_epoch from a dead process (§45.3) must NOT partial-fill — empty
events, truncated=true, client refetches. Plus the eviction case: a session
whose ring (max 8 here) evicted past the watermark → truncated=true with the
surviving tail.
"""
import json
import time

import gw_probe_server as G

# Eviction case needs a small ring; this server run uses 8.
RING = 8


def main():
    srv = G.FixtureServer()
    srv.sessions.clear()
    # Pre-seed one session with a small ring for the eviction case.
    s = G.Session("sess_fixture0001", close_on_disconnect=False)
    s.ring_max = RING
    srv.sessions["sess_fixture0001"] = s

    lsock, port = G.serve_ephemeral(srv)
    c1 = G.Client(port, timeout=5)
    c1.send_raw("Bearer fixture-token")
    hello = c1.recv_line()
    epoch = hello["params"]["payload"]["replay_epoch"]
    # Resume attaches c1's server-side connection for turn-frame fanout
    # (session.resume registers the calling connection).
    c1.send_line({"jsonrpc": "2.0", "id": 19, "method": "session.resume",
                  "params": {"session_id": "sess_fixture0001"}})
    c1.recv_line()

    # Turn to seq 7 (the canonical fixture turn emits exactly 7 frames).
    c1.send_line({"jsonrpc": "2.0", "id": 20, "method": "prompt.submit",
                  "params": {"session_id": "sess_fixture0001", "text": "fixture turn"}})
    receipts_frames = [c1.recv_line() for _ in range(8)]
    assert receipts_frames[0]["result"]["status"] == "started"
    seqs = [f["params"]["seq"] for f in receipts_frames[1:]]
    assert seqs == list(range(1, 8)), seqs
    print("--- conn1: turn frames seq 1..7 received; epoch=%s ---" % epoch)

    # --- reconnect (error.json 'reconnect' case, last_seen=4) ---
    c2 = G.Client(port, timeout=5)
    c2.send_raw("Bearer fixture-token")
    c2.recv_line()
    c2.send_line({"jsonrpc": "2.0", "id": 48, "method": "session.events.since",
                  "params": {"session_id": "sess_fixture0001", "last_seen": 4,
                             "replay_epoch": epoch}})
    rep = c2.recv_line()
    r = rep["result"]
    expected_events = [
        {"type": "tool.progress", "session_id": "sess_fixture0001", "seq": 5,
         "payload": {"tool_id": "call_fixture0001", "name": "terminal", "progress": 50.0,
                     "total": None, "percent": 50.0, "message": "echo ok"}},
        {"type": "reasoning.available", "session_id": "sess_fixture0001", "seq": 6,
         "payload": {"text": "fixture reasoning preview"}},
        {"type": "message.complete", "session_id": "sess_fixture0001", "seq": 7,
         "payload": {"text": "fixture answer part one fixture answer part two",
                     "usage": None, "status": "complete"}},
    ]
    if r["events"] != expected_events:
        G.G_fail("replay events", json.dumps(r["events"], sort_keys=True))
    if r["latest_seq"] != 7 or r["truncated"] is not False or r["count"] != 3:
        G.G_fail("replay meta", json.dumps({k: r[k] for k in ("latest_seq", "truncated", "count")}))
    if r["epoch"] != epoch:
        G.G_fail("replay epoch", "%r != %r" % (r["epoch"], epoch))
    print("--- reconnect last_seen=4 (error.json 'reconnect' case) ---")
    print(json.dumps(rep, sort_keys=True))
    # ordering strictly increasing, contiguous
    got_seqs = [e["seq"] for e in r["events"]]
    if got_seqs != sorted(got_seqs) or got_seqs != [5, 6, 7]:
        G.G_fail("replay ordering", got_seqs)

    # --- epoch mismatch (error.json 'reconnect_epoch_mismatch' mechanic) ---
    c2.send_line({"jsonrpc": "2.0", "id": 49, "method": "session.events.since",
                  "params": {"session_id": "sess_fixture0001", "last_seen": 4,
                             "replay_epoch": "deadprocess0000000000000000000000"}})
    rep2 = c2.recv_line()
    r2 = rep2["result"]
    if r2["events"] != [] or r2["truncated"] is not True or r2["epoch"] != epoch:
        G.G_fail("epoch mismatch", json.dumps(r2, sort_keys=True))
    print("--- epoch mismatch: no partial fill, truncated=true ---")
    print(json.dumps(rep2, sort_keys=True))

    # --- eviction: ring of 8; run 3 turns (21 frames), watermark 0 → tail ---
    for turn in range(3):
        c1.send_line({"jsonrpc": "2.0", "id": 30 + turn, "method": "prompt.submit",
                      "params": {"session_id": "sess_fixture0001", "text": "fixture turn"}})
        c1.recv_line()  # receipt
        for _ in range(7):
            c1.recv_line()
        time.sleep(0.3)  # let the flush timer finish each turn
    c2.send_line({"jsonrpc": "2.0", "id": 50, "method": "session.events.since",
                  "params": {"session_id": "sess_fixture0001", "last_seen": 0,
                             "replay_epoch": epoch}})
    rep3 = c2.recv_line()
    r3 = rep3["result"]
    if r3["truncated"] is not True:
        G.G_fail("eviction", "truncated %r != True (21 frames > ring 8)" % r3["truncated"])
    if [e["seq"] for e in r3["events"]] != list(range(21, 29)):
        G.G_fail("eviction tail", [e["seq"] for e in r3["events"]])
    if r3["latest_seq"] != 28 or r3["count"] != 8:
        G.G_fail("eviction meta", json.dumps({k: r3[k] for k in ("latest_seq", "count")}))
    print("--- eviction: ring 8, 28 frames emitted (4 turns), watermark 0 ---")
    print(json.dumps({k: r3[k] for k in ("truncated", "count", "latest_seq")}, sort_keys=True),
          "tail seqs:", [e["seq"] for e in r3["events"]])

    c1.close()
    c2.close()
    G.stop_server(lsock, srv)
    print("PROBE 156 PASS")


if __name__ == "__main__":
    main()
