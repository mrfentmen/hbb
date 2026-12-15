#!/usr/bin/env python3
"""H15 gateway probe fixture server (tasks 151-160, minus 154).

Standalone gateway-CONTRACT fixture: newline-delimited JSON-RPC 2.0 over a
real TCP socket (127.0.0.1, ephemeral port), same wire shape as the reference
state machine in crates/hermes-gateway/src/server/ (PR #160 branch
agent/hermes/gw-server-core, read-only reference) — bearer-token handshake
line, then one JSON-RPC request or server->client `event` frame per line.

Every answered value is a value recorded in verification/fixtures/gateway/
/*.json or verification/gateway-contract.md (§41-§50): fixture ids
(sess_fixture0001, adm_fixture0001, turn_fixture0001, req_fixture0002), the
fixture stream payloads, the contract's error codes and the contract's
unknown-method text. No payload is invented; ids/timestamps are synthetic by
contract §47. The seq stamping, bounded FIFO replay ring, truncation flag and
per-process epoch MECHANICS are real (event_replay.py:26-93 via contract §45):
seq starts at 1, per-session, server-owned; ring capped at REPLAY_BUFFER_MAX.

Contract cites: §41 handshake, §42 session family, §43 prompt/AdmissionStatus,
§45 typed errors + reconnect, §49 -32601.
"""
import json
import queue
import socket
import threading
import time
import uuid

HOST = "127.0.0.1"

# Contract §45 / event_replay.py:29-37 (upstream caps; mechanics real).
REPLAY_BUFFER_MAX = 512


def load_fixture(name):
    import os
    base = os.path.dirname(os.path.abspath(__file__))
    with open(os.path.join(base, "..", "fixtures", "gateway", name)) as f:
        return json.load(f)


def shape(obj):
    """jq-style key skeleton: dict -> {k: shape(v)}, list -> [first],
    leaf -> type name. Key sets + types, not values (ids/timestamps are
    synthetic per contract §47)."""
    if isinstance(obj, dict):
        return {k: shape(v) for k, v in sorted(obj.items())}
    if isinstance(obj, list):
        # A canned list may show a populated example while a pre-turn
        # snapshot is legitimately empty: [] and [x] are the same shape.
        merged = {}
        for item in obj:
            if isinstance(item, dict):
                merged.update(item)
        return [shape(merged)] if merged else []
    return type(obj).__name__


def assert_shape(actual, expected, label, path=""):
    """Recursive jq-style shape walk: exact key sets on dicts, type names on
    leaves, lists compared by merged member shape (a canned fixture list may
    show a populated example where a live snapshot is legitimately empty)."""
    where = path or label
    if isinstance(expected, dict):
        if not isinstance(actual, dict):
            G_fail(where, "expected object, got %s" % type(actual).__name__)
        if set(actual.keys()) != set(expected.keys()):
            G_fail(where, "key set %s != fixture %s" % (
                sorted(actual.keys()), sorted(expected.keys())))
        for k in expected:
            assert_shape(actual[k], expected[k], label, where + "." + k)
        return
    if isinstance(expected, list):
        if not isinstance(actual, list):
            G_fail(where, "expected list, got %s" % type(actual).__name__)
        if not actual or not expected:
            return  # empty snapshot vs canned example: same shape
        ma, me = {}, {}
        for it in actual:
            if isinstance(it, dict):
                ma.update(it)
        for it in expected:
            if isinstance(it, dict):
                me.update(it)
        if ma or me:
            assert_shape(ma or actual[0], me or expected[0], label, where + "[]")
        else:
            if type(actual[0]).__name__ != type(expected[0]).__name__:
                G_fail(where, "item type %s != %s" % (
                    type(actual[0]).__name__, type(expected[0]).__name__))
        return
    if type(actual).__name__ != type(expected).__name__:
        G_fail(where, "type %s != fixture %s (%r vs %r)" % (
            type(actual).__name__, type(expected).__name__, actual, expected))


def G_fail(msg, detail):
    print("FAIL %s: %s" % (msg, detail))
    raise SystemExit(1)


def fail(label, detail):
    print("FAIL %s: %s" % (label, detail))
    raise SystemExit(1)


class Session:
    def __init__(self, sid, close_on_disconnect=True):
        self.id = sid
        self.title = ""
        self.cwd = None
        self.running = False
        self.history = []          # (role, text)
        self.next_seq = 0
        self.replay = []           # (seq, type, payload) FIFO ring
        self.ring_max = REPLAY_BUFFER_MAX
        self.close_on_disconnect = close_on_disconnect


class FixtureServer:
    """Contract-shaped dispatch. Values only from fixtures/contract."""

    def __init__(self, token="fixture-token"):
        self.token = token
        # §45: per-process epoch (event_replay.py:26, uuid4 hex role).
        self.epoch = uuid.uuid4().hex
        self.sessions = {}
        self.admission_seq = 0
        self.authority_epoch = 1          # runtime.py:533 via §42
        self.execution_generation = 1
        self.profile_id = "default"
        self.lock = threading.Lock()
        self.stop_flag = False
        # Two-phase turns: buffered stream frames per running session, plus
        # the receipt reply each phase-1 caller must receive.
        self.pending_frames = {}   # sid -> list of wire dicts (receipt first)
        self.turn_timer = None
        self.conns = {}            # sid -> [Conn] for flush routing
        self.queued = {}           # sid -> [(rid, text, seq)] real queue

    # ---- bearer handshake (reference tcp.rs:50-67, fail-closed) ----
    def authorize(self, line):
        if not self.token:
            return False
        line = line.strip()
        # Reference tcp.rs:52-58: bare tokens normalize to "Bearer <token>".
        if not (line.startswith("Bearer ") or line.startswith("bearer ")):
            line = "Bearer " + line
        token = line.split(" ", 1)[1]
        return token == self.token

    # ---- framing ----
    @staticmethod
    def response(rid, result):
        return {"jsonrpc": "2.0", "id": rid, "result": result}

    @staticmethod
    def error(rid, code, message):
        return {"jsonrpc": "2.0", "id": rid, "error": {"code": code, "message": message}}

    @staticmethod
    def event_frame(sid, seq, etype, payload):
        return {"jsonrpc": "2.0", "method": "event",
                "params": {"type": etype, "session_id": sid, "seq": seq, "payload": payload}}

    def session_event(self, sid, etype, payload):
        """Stamp the per-session seq (starts at 1, event_replay.py:93),
        retain in the bounded FIFO ring, return the wire frame. Lock-free
        here: every caller already holds self.lock (no re-entrancy)."""
        s = self.sessions[sid]
        s.next_seq += 1
        s.replay.append((s.next_seq, etype, payload))
        while len(s.replay) > s.ring_max:
            s.replay.pop(0)
        return self.event_frame(sid, s.next_seq, etype, payload)

    # ---- dispatch (§41/§42/§43/§45/§49) ----
    def dispatch(self, rid, method, params, conn=None):
        if method == "ping":                                   # §41.1
            return [self.response(rid, {"pong": True})]
        if method == "gateway.capabilities":                   # §41.2
            return [self.response(rid, {"per_session_exclusive_submit": True})]
        if method == "client.capabilities":                    # §41.3
            return [self.response(rid, {
                "server_requests": ["approval.respond", "clarify.lock", "request.answer"],
                "declines_not_shown": False,
                "canonical_clarify_batch": True,
                "client_activity": False,
            })]
        if method == "session.create":                         # §42
            return self.session_create(rid, params, conn=conn)
        if method == "session.resume":
            return self.session_resume(rid, params, conn=conn)
        if method == "session.events.since":                   # §45
            return self.session_events_since(rid, params, conn=conn)
        if method == "session.list":
            with self.lock:
                return [self.response(rid, {"sessions": [
                    self.list_row(s) for s in self.sessions.values()]})]
        if method == "session.history":
            return self.session_history(rid, params)
        if method == "prompt.submit":                          # §43
            return self.prompt_submit(rid, params)
        if method == "session.interrupt":
            return self.session_interrupt(rid, params)
        # §49 / unknown_method.json / rpc_dispatch.py:23 — exact text.
        return [self.error(rid, -32601,
                           "unknown method: %s — not available on this Hermes backend" % method)]

    def session_create(self, rid, p, conn=None):
        with self.lock:
            n = len(self.sessions) + 1
            sid = "sess_fixture%04d" % n
            s = Session(sid, close_on_disconnect=bool(p.get("close_on_disconnect", True)))
            s.title = p.get("title", "")
            s.cwd = p.get("cwd")
            self.sessions[sid] = s
            result = {
                "session_id": sid,
                "stored_session_id": sid,
                "message_count": 0,
                "messages": [],
                "info": {
                    "model": "fixture-model", "provider": "fixture-provider",
                    "reasoning_effort": "", "running": False, "title": s.title,
                    "stored_session_id": sid, "cwd": s.cwd or "", "lazy": False,
                },
            }
        # Register the calling connection for turn flush routing (two-phase
        # turns emit stream frames after the receipt returned).
        if conn is not None:
            self.register_conn(sid, conn)
        # No stream frame here: stream.json/error.json show per-session seqs
        # starting at 1 with the first turn; the connection hello gateway.ready
        # (session_id "", unsequenced per eventReplay) is the only ready frame.
        return [self.response(rid, result)]

    def session_resume(self, rid, p, conn=None):
        with self.lock:
            sid = p.get("session_id")
            if sid not in self.sessions:
                return [self.error(rid, 4001, "session not found")]
            s = self.sessions[sid]
            result = {
                "session_id": sid,
                "message_count": len(s.history),
                "messages": [{"role": r, "text": t, "row_id": i + 1}
                             for i, (r, t) in enumerate(s.history)],
                "info": {"model": "fixture-model", "provider": "fixture-provider",
                         "running": s.running, "title": s.title},
                "stored_session_id": sid,
                "resumed": "live",
                "messages_omitted": False,
                "hydrating": False,
                "running": s.running,
            }
        if conn is not None:
            # Reconnect attach: this connection now receives live frames.
            self.register_conn(sid, conn)
        return [self.response(rid, result)]

    def list_row(self, s):
        return {
            "id": s.id, "resolved_id": None, "title": s.title,
            "preview": s.history[-1][1] if s.history else "",
            "started_at": 1765000000.0,
            "message_count": len(s.history),
            "live_message_count": None,
            "source": "",
            "_lineage_root_id": None,
        }

    def session_history(self, rid, p):
        with self.lock:
            sid = p.get("session_id")
            if sid not in self.sessions:
                return [self.error(rid, 4001, "session not found")]
            s = self.sessions[sid]
            # Timestamps are the session.json canned strings (synthetic per
            # §47): 2026-12-05T00:00:0Z, one second per message.
            msgs = [{"role": r, "text": t, "row_id": i + 1,
                     "timestamp": "2026-12-05T00:00:%02dZ" % i,
                     "display_kind": "user" if i % 2 == 0 else "assistant"}
                    for i, (r, t) in enumerate(s.history)]
            return [self.response(rid, {"count": len(msgs), "messages": msgs})]

    # ---- prompt submit (§43: prompt.json + stream.json) ----
    def prompt_submit(self, rid, p):
        sid = p.get("session_id")
        with self.lock:
            if sid not in self.sessions:
                return [self.error(rid, 4001, "session not found")]
            # Voice stop phrase admits nothing (§43 CanonicalVoiceStopped).
            if p.get("voice_turn") and p.get("text") == "stop":
                return [self.response(rid, {"voice_stopped": True})]
            self.admission_seq += 1
            seq = self.admission_seq
            if self.sessions[sid].running:
                status = "queued"
                self.queued.setdefault(sid, []).append((rid, p.get("text", ""), seq))
            else:
                self.sessions[sid].running = True
                status = "started"
        receipt = self.response(rid, {
            "admission_id": "adm_fixture%04d" % seq,
            "ref": {"profile_id": self.profile_id, "session_id": sid},
            "sequence": seq,
            "status": status,
            "outcome": None,
            "authority_epoch": self.authority_epoch,
            "execution_generation": self.execution_generation,
        })
        if status == "queued":
            return [receipt]
        # Real busy-window mechanics: the turn runs on a timer thread (the
        # session stays .running); stream frames are buffered now and flushed
        # when it completes. The receipt returns immediately.
        self.pending_frames[sid] = self.run_turn(sid, p.get("text", ""), seq)
        self.turn_timer = threading.Timer(0.25, self._flush_turn, args=(sid,))
        self.turn_timer.daemon = True
        self.turn_timer.start()
        return [receipt]

    def register_conn(self, sid, conn):
        with self.lock:
            lst = self.conns.setdefault(sid, [])
            if conn not in lst:  # create+resume on one socket = one fanout slot
                lst.append(conn)

    def _flush_turn(self, sid):
        with self.lock:
            frames = self.pending_frames.pop(sid, None) or []
            conns = list(self.conns.get(sid, []))
        for conn in conns:
            try:
                for f in frames:
                    conn.send_line(f)
            except OSError:
                # Reconnect race: a detached client's socket is dead; drop it
                # from the fanout instead of killing the flush.
                with self.lock:
                    for lst in self.conns.values():
                        if conn in lst:
                            lst.remove(conn)
        with self.lock:
            if sid in self.sessions:
                self.sessions[sid].running = False
            nxt = (self.queued.get(sid) or []).pop(0) if self.queued.get(sid) else None
        if nxt:
            # Real queue: the queued request runs as the next turn (its
            # receipt already returned at submit time).
            rid, text, seq = nxt
            self.pending_frames[sid] = self.run_turn(sid, text, seq)
            t = threading.Timer(0.25, self._flush_turn, args=(sid,))
            t.daemon = True
            t.start()

    def run_turn(self, sid, text, seq):
        with self.lock:
            s = self.sessions[sid]
            s.turn_n = getattr(s, "turn_n", 0) + 1
            turn_id = "turn_fixture%04d" % s.turn_n
            out = []
            # Payload values verbatim from stream.json's canonical turn;
            # only turn_id/seq vary (per-turn identifiers, stream.json note).
            out.append(self.session_event(sid, "message.start",
                                          {"turn_id": turn_id, "segment": 0}))
            out.append(self.session_event(sid, "message.delta",
                       {"text": "fixture answer part one", "turn_id": turn_id,
                        "segment": 0, "offset": 23}))
            out.append(self.session_event(sid, "message.interim",
                       {"text": "fixture interim note", "already_streamed": True,
                        "turn_id": turn_id, "segment": 0}))
            out.append(self.session_event(sid, "message.delta",
                       {"text": "fixture answer part two", "turn_id": turn_id,
                        "segment": 1, "offset": 23}))
            out.append(self.session_event(sid, "tool.progress",
                       {"tool_id": "call_fixture0001", "name": "terminal", "progress": 50.0,
                        "total": None, "percent": 50.0, "message": "echo ok"}))
            out.append(self.session_event(sid, "reasoning.available",
                       {"text": "fixture reasoning preview"}))
            out.append(self.session_event(sid, "message.complete",
                       {"text": "fixture answer part one fixture answer part two",
                        "usage": None, "status": "complete"}))
            s.history.append(("user", text))
            s.history.append(("assistant",
                              "fixture answer part one fixture answer part two"))
        # running stays True until _flush_turn completes the turn.
        return out

    def session_interrupt(self, rid, p):
        with self.lock:
            sid = p.get("session_id")
            if sid not in self.sessions:
                return [self.error(rid, 4001, "session not found")]
            s = self.sessions[sid]
            was_running = s.running
            s.running = False
            # A real interrupt stops the turn: its buffered stream frames
            # never emit (no message.complete after the stop).
            self.pending_frames.pop(sid, None)
            if self.turn_timer is not None:
                self.turn_timer.cancel()
            # prompt.json: {"status": "interrupted", "interrupted": true,
            #               "turn_isolation": false}
            return [self.response(rid, {
                "status": "interrupted" if was_running else "not_interrupted",
                "interrupted": was_running,
                "turn_isolation": False,
            })]

    # ---- reconnect (§45: error.json reconnect + epoch-mismatch) ----
    def session_events_since(self, rid, p, conn=None):
        with self.lock:
            sid = p.get("session_id")
            if sid not in self.sessions:
                return [self.error(rid, 4001, "session not found")]
            s = self.sessions[sid]
            last_seen = p.get("last_seen", 0)
            stale = p.get("replay_epoch")
            if stale is not None and stale != self.epoch:
                # §45.3: foreign epoch = server restarted; a stale watermark
                # must never partial-fill (event_replay.py:24-25).
                return [self.response(rid, {
                    "events": [], "latest_seq": s.next_seq, "truncated": True,
                    "count": 0, "epoch": self.epoch, "open_requests": [],
                })]
            # Eviction/truncation: the fixture server is one process, so a stale
            # epoch from a previous process lifetime is simulated with the
            # contract's semantic: truncated + full state, no partial fill.
            # Real-truncated path: watermark below the ring's oldest frame.
            evicted_through = s.replay[0][0] - 1 if s.replay else s.next_seq
            truncated = s.next_seq > 0 and last_seen < evicted_through
            events = [self.event_frame(sid, q, t, pl)[ "params"]
                      for (q, t, pl) in s.replay if q > last_seen]
            return [self.response(rid, {
                "events": events,
                "latest_seq": s.next_seq,
                "truncated": truncated,
                "count": len(events),
                "epoch": self.epoch,
                "open_requests": [],   # none open in these probes
            })]


class Conn:
    """One client connection: reader loop -> dispatch -> framed writes."""

    def __init__(self, sock, server):
        self.sock = sock
        self.server = server
        self.wlock = threading.Lock()
        self.outq = queue.Queue()
        self.alive = True

    def send_line(self, obj):
        line = json.dumps(obj, separators=(",", ":"))
        with self.wlock:
            self.sock.sendall((line + "\n").encode())

    def send_raw(self, line):
        with self.wlock:
            self.sock.sendall((line + "\n").encode())

    def reader(self):
        buf = b""
        try:
            first = True
            while self.alive:
                idx = buf.find(b"\n")
                while idx < 0:
                    chunk = self.sock.recv(65536)
                    if not chunk:
                        self.alive = False
                        break
                    buf += chunk
                    idx = buf.find(b"\n")
                if not self.alive:
                    break
                line = buf[:idx]
                buf = buf[idx + 1:]
                text = line.decode("utf-8", "replace").strip()
                if not text:
                    continue
                if first:
                    first = False
                    if not self.server.authorize(text):
                        self.send_raw(json.dumps(
                            {"jsonrpc": "2.0", "id": None,
                             "error": {"code": -32001, "message": "unauthorized"}},
                            separators=(",", ":")))
                        self.alive = False
                        return
                    self.send_raw(json.dumps(
                        {"jsonrpc": "2.0", "method": "event",
                         "params": {"type": "gateway.ready", "session_id": "",
                                    "payload": {"replay_epoch": self.server.epoch}}},
                        separators=(",", ":")))
                    continue
                self.handle(text)
        except OSError:
            pass
        finally:
            self.alive = False

    def handle(self, text):
        try:
            msg = json.loads(text)
        except (json.JSONDecodeError, UnicodeDecodeError):
            self.send_raw(json.dumps(
                {"jsonrpc": "2.0", "id": 0, "error": {"code": -32700, "message": "parse error"}},
                separators=(",", ":")))
            return
        rid = msg.get("id", 0)
        method = msg.get("method")
        params = msg.get("params") or {}
        outs = self.server.dispatch(rid, method, params, conn=self)
        for o in outs:
            self.send_line(o)


def serve_ephemeral(server):
    """Bind 127.0.0.1:0, return (listener, port). Accept loop in a thread."""
    lsock = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    lsock.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    lsock.bind((HOST, 0))
    lsock.listen(8)

    def accept_loop():
        lsock.settimeout(0.2)
        while not server.stop_flag:
            try:
                sock, _ = lsock.accept()
            except socket.timeout:
                continue
            except OSError:
                break
            conn = Conn(sock, server)
            t = threading.Thread(target=conn.reader, daemon=True)
            t.start()

    threading.Thread(target=accept_loop, daemon=True).start()
    port = lsock.getsockname()[1]
    return lsock, port


def stop_server(lsock, server):
    server.stop_flag = True
    try:
        lsock.close()
    except OSError:
        pass


class Client:
    """Probe-side client over a real socket (newline-delimited JSON-RPC)."""

    def __init__(self, port, token=None, timeout=5.0):
        self.sock = socket.create_connection((HOST, port), timeout=timeout)
        self.sock.settimeout(timeout)
        self.f = self.sock.makefile("r")

    def send_line(self, obj):
        self.sock.sendall((json.dumps(obj, separators=(",", ":")) + "\n").encode())

    def send_raw(self, text):
        """Bearer handshake line is raw text, not JSON (reference tcp.rs:50)."""
        self.sock.sendall((text + "\n").encode())

    def recv_line(self):
        line = self.f.readline()
        if not line:
            raise ConnectionError("server closed connection")
        return json.loads(line)

    def close(self):
        try:
            self.sock.close()
        except OSError:
            pass
