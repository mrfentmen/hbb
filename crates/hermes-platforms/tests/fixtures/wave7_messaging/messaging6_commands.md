# Exact commands for the wave-seven messaging-6 fixtures

Run the wave-seven messaging tests (crate hermes-platforms):

```bash
cargo test -p hermes-platforms --test wave7_messaging
```

Fixture: `messaging6_edit_arc.json` — the recorded five-step edit arc (one
telegram inbound update plus four per-adapter edit receipts), loaded by the
wave-seven tests with serde and replayed through the real adapters' edit
wire paths (getUpdates, editMessageText, chat.update, PATCH channels
message, the matrix send event with the m.replace relation) against
127.0.0.1-only scripted listeners started by the tests themselves. Replay
needs no network, no environment reads and no live credentials: every value
in the corpus is a planted synthetic id, and the only hosts the tests ever
dial are the loopback listeners.
