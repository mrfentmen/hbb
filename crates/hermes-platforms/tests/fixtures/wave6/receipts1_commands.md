# Exact commands for the wave-six receipts-1 fixtures

Run the wave-six receipts tests (crate hermes-platforms):

```bash
cargo test -p hermes-platforms --test wave6_receipts
```

Fixture: `receipts1_corpus.json` — six recorded wire receipts (four sends,
one scripted send failure, one out-of-order poll), loaded by the wave-six
tests with serde and replayed through the real adapters' wire paths
(sendMessage, chat.postMessage, POST channels message, matrix send event,
getUpdates) against a 127.0.0.1-only scripted listener started by the tests
themselves. Replay needs no network, no environment reads and no live
credentials: every value in the corpus is a planted synthetic id, and the
only host the tests ever dial is the loopback listener.
