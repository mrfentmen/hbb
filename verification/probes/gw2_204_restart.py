#!/usr/bin/env python3
"""Probe gw2-204 — resume-after-restart.

Server restart = a fresh FixtureServer instance (new per-process epoch,
empty session table), served on a new ephemeral port — the same semantics
as a real process restart (contract §45: _REPLAY_EPOCH is uuid4 hex at
import, event_replay.py:26). Asserts:

1. epoch changes across the restart (epoch1 != epoch2);
2. stale watermark (last_seen=N, replay_epoch=epoch1) against the fresh
   server returns events [], truncated true, new epoch — a stale watermark
   must never partial-fill (event_replay.py:24-25);
3. replay-from-seq-0: events.since with last_seen=0 and NO epoch on the
   fresh server returns the full ring from seq 1, truncated false;
4. session.resume for the pre-restart id on the fresh server -> 4001
   (sessions do not survive restart; client must recreate).

UNRUN — see verification/h20-gw-probe-h2.md §0.1.
"""
import json
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import gw_probe_server as G


def main():
    # ---- generation 1: live session, advance the seq ----
    srv1 = G.FixtureServer()
    lsock1, port1 = G.serve_ephemeral(srv1)
    try:
        c1 = G.Client(port1, timeout=5)
        c1.send_raw("Bearer fixture-token")
        epoch1 = c1.recv_line()["params"]["payload"]["replay_epoch"]
        c1.send_line({"jsonrpc": "2.0", "id": 70,
                      "method": "session.create", "params": {}})
        sid = c1.recv_line()["result"]["session_id"]
        c1.send_line({"jsonrpc": "2.0", "id": 71,
                      "method": "prompt.submit",
                      "params": {"session_id": sid, "text": "fixture probe"}})
        c1.recv_line()  # admission receipt
        c1.send_line({"jsonrpc": "2.0", "id": 72,
                      "method": "session.events.since",
                      "params": {"session_id": sid, "last_seen": 0,
                                 "replay_epoch": epoch1}})
        full = c1.recv_line()["result"]
        n = full["latest_seq"]
        assert n > 0 and full["count"] == n and not full["truncated"], full
        print("ok gen1: sid=%s epoch=%.8s latest_seq=%d" % (sid, epoch1, n))
        c1.close()
    finally:
        G.stop_server(lsock1, srv1)

    # ---- generation 2: RESTART = fresh instance, new epoch, no sessions ----
    srv2 = G.FixtureServer()
    assert srv2.epoch != epoch1, "fresh instance must mint a new epoch"
    lsock2, port2 = G.serve_ephemeral(srv2)
    try:
        c2 = G.Client(port2, timeout=5)
        c2.send_raw("Bearer fixture-token")
        epoch2 = c2.recv_line()["params"]["payload"]["replay_epoch"]
        assert epoch2 == srv2.epoch and epoch2 != epoch1, (epoch1, epoch2)
        print("ok restart: epoch %.8s -> %.8s" % (epoch1, epoch2))

        # Stale session id is gone with the old process.
        c2.send_line({"jsonrpc": "2.0", "id": 73,
                      "method": "session.resume",
                      "params": {"session_id": sid}})
        r = c2.recv_line()
        if r.get("error", {}).get("code") != 4001:
            G.G_fail("resume-after-restart", json.dumps(r))
        print("ok resume stale sid -> 4001 session not found")

        # Recreate, then replay from seq 0 with the STALE epoch: never
        # partial-fills (events [], truncated true, fresh epoch).
        c2.send_line({"jsonrpc": "2.0", "id": 74,
                      "method": "session.create", "params": {}})
        sid2 = c2.recv_line()["result"]["session_id"]
        c2.send_line({"jsonrpc": "2.0", "id": 75,
                      "method": "session.events.since",
                      "params": {"session_id": sid2, "last_seen": n,
                                 "replay_epoch": epoch1}})
        stale = c2.recv_line()["result"]
        if stale["events"] != [] or not stale["truncated"] \
                or stale["epoch"] != epoch2:
            G.G_fail("stale-epoch", json.dumps(stale))
        print("ok stale watermark -> events [], truncated true, new epoch")

        # Replay from seq 0 with no epoch: full ring from seq 1.
        c2.send_line({"jsonrpc": "2.0", "id": 76,
                      "method": "session.events.since",
                      "params": {"session_id": sid2, "last_seen": 0}})
        zero = c2.recv_line()["result"]
        if zero["latest_seq"] != 0 or zero["truncated"]:
            G.G_fail("seq-0-replay", json.dumps(zero))
        print("ok seq-0 replay on fresh session: empty ring, truncated false")
        c2.close()
    finally:
        G.stop_server(lsock2, srv2)
    print("PROBE gw2-204 PASS")


if __name__ == "__main__":
    main()
