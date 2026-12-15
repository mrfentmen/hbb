# Exact commands for the platform-6 fixtures

Run the platform-6 hardening tests (crate hermes-platforms, vibe.md V61,
tasks 611-620):

```bash
cargo test -p hermes-platforms --test wave7_platforms
```

Fixture: `platform6_corpus.json` — the recorded platform-6 wire corpus. Two
sections: `replay_steps`, six recorded wire receipts covering one full
cross-platform arc (telegram inbound update, slack send receipt, matrix send
event, discord send receipt, telegram edit receipt and delete ack), and
`error_scripts`, the nineteen recorded per-platform error responses the
typed error mapping drives (auth, not-found, rate-limit with each platform's
own retry-after carrier, server-error and envelope refusals). The matrix
login that arms the adapter for its error probes is recorded in the wave
file itself (a planted synthetic value), not in the corpus.

The wave-seven tests load the corpus with serde and replay it through the
real adapters' wire paths (getUpdates, sendMessage, editMessageText,
deleteMessage, chat.postMessage, POST channels message, the matrix r0 send
and login routes) against 127.0.0.1-only scripted listeners started by the
tests themselves. Replay needs no network, no environment reads and no live
credentials: every value in the corpus is a planted synthetic id, and the
only hosts the tests ever dial are the loopback listeners.
