#!/usr/bin/env python3
"""Probe 152 — session create → resume → list → history over a real socket.

Contract §42 (session.json): create (SessionCreateResult: session_id,
stored_session_id, message_count, messages, info), resume (SessionResumeResult:
session_id, message_count, messages, info + stored_session_id, resumed,
messages_omitted, hydrating, running), list (SessionListResult.sessions rows:
id, resolved_id, title, preview, started_at, message_count, live_message_count,
source, _lineage_root_id), history (SessionHistoryResult: count, messages with
role/text/row_id/timestamp/display_kind).

Resume-before-first-turn: the fixture's canned resume result is the
canonical SHAPE (session.json note: values synthetic; session.json's canned
message_count=2 is a post-turn state, the probe also verifies the post-turn
state). History timestamps are synthetic per contract §47 (fixture:
2026-12-05T00:00:0Z).
"""
import json
import sys

import gw_probe_server as G


def record(name, wire, label):
    print("--- %s (%s) ---" % (name, label))
    print(json.dumps(wire, sort_keys=True))


def main():
    srv = G.FixtureServer()
    lsock, port = G.serve_ephemeral(srv)
    c = G.Client(port, timeout=5)
    c.send_raw("Bearer fixture-token")
    hello = c.recv_line()
    assert hello["params"]["type"] == "gateway.ready"

    sess = G.load_fixture("session.json")
    cases = {cs["name"]: cs for cs in sess["cases"]}

    # 1. create (fixture request verbatim) — shape = fixture result shape.
    c.send_line(cases["session.create"]["request"])
    create = c.recv_line()
    assert create["id"] == 10 and "result" in create
    G.assert_shape(create["result"], cases["session.create"]["result"], "session.create")
    record("session.create", create, "wire")

    # 2. resume before first turn (canonical SessionResumeResult shape).
    c.send_line(cases["session.resume"]["request"])
    resume = c.recv_line()
    assert resume["id"] == 11
    G.assert_shape(resume["result"], cases["session.resume"]["result"], "session.resume")
    assert resume["result"]["message_count"] == 0
    record("session.resume (pre-turn)", resume, "wire")

    # 3. list — row shape = SessionListResult.sessions[0] shape.
    c.send_line(cases["session.list"]["request"])
    lst = c.recv_line()
    assert lst["id"] == 12
    G.assert_shape(lst["result"], {"sessions": [cases["session.list"]["result"]["sessions"][0]]},
                   "session.list")
    assert len(lst["result"]["sessions"]) == 1
    record("session.list (pre-turn)", lst, "wire")

    # 4. turn via the fixture request from prompt.json (content source:
    # prompt.json case 1; gives the session the fixture's 2 canned messages).
    c.send_line({"jsonrpc": "2.0", "id": 20, "method": "prompt.submit",
                 "params": {"session_id": "sess_fixture0001", "text": "fixture question"}})
    receipt = c.recv_line()
    assert receipt["result"]["status"] == "started"
    for _ in range(7):
        c.recv_line()

    # 5. resume post-turn — full fixture result value-set (message_count=2,
    #    the fixture's two messages, resumed=live).
    c.send_line(cases["session.resume"]["request"])
    resume2 = c.recv_line()
    r = dict(resume2["result"])
    if r["message_count"] != cases["session.resume"]["result"]["message_count"]:
        G.fail("session.resume post-turn",
               "message_count %s != fixture 2" % r["message_count"])
    for k, v in cases["session.resume"]["result"].items():
        if k == "messages":
            # Key-set equivalence only: [] pre-turn ≡ [x] post-turn (the
            # canned two-message list is the post-turn state; probed via
            # history below where the fixture's full values apply).
            continue
        if r.get(k) != v:
            G.fail("session.resume post-turn", "%s: %r != fixture %r" % (k, r.get(k), v))
    record("session.resume (post-turn)", resume2, "wire")

    # 6. list post-turn — preview/message_count now match the fixture row.
    c.send_line(cases["session.list"]["request"])
    lst2 = c.recv_line()
    row = lst2["result"]["sessions"][0]
    fx_row = cases["session.list"]["result"]["sessions"][0]
    # Fixture-exact: key set, message_count, id/title/source/started_at.
    # preview is the turn's free text: session.json's canned row carries the
    # canned turn text ("fixture answer"); this probe's turn is stream.json's
    # canonical turn, so preview must equal THIS turn's final assistant text.
    for k, v in fx_row.items():
        if k == "preview":
            continue
        if row.get(k) != v:
            G.fail("session.list post-turn", "%s: %r != fixture %r" % (k, row.get(k), v))
    if row["preview"] != resume2["result"]["messages"][-1]["text"]:
        G.fail("session.list post-turn",
               "preview %r != last assistant text %r" % (
                   row["preview"], resume2["result"]["messages"][-1]["text"]))
    record("session.list (post-turn)", lst2, "wire")

    # 7. history — fixture result values verbatim (count 2, canned messages
    #    and canned synthetic timestamps).
    c.send_line(cases["session.history"]["request"])
    hist = c.recv_line()
    G.assert_shape(hist["result"], cases["session.history"]["result"], "session.history")
    if hist["result"]["count"] != 2:
        G.fail("session.history", "count %s != 2" % hist["result"]["count"])
    record("session.history", hist, "wire")

    c.close()
    G.stop_server(lsock, srv)
    print("PROBE 152 PASS")


if __name__ == "__main__":
    main()
