# Exact commands for the adapter-3 fixtures

Run the adapter-matrix tests (crate hermes-platforms):

```bash
cargo test -p hermes-platforms --test wave7_adapter_matrix
```

Fixture: `adapter3_corpus.json` — 24 recorded wire interactions across the
four real adapters (telegram send/edit/delete/poll/getFile/file/429;
discord send/edit/delete/attachment/429; matrix send/edit/redact/sync/
upload/download/429; slack send/edit/delete/file/429), loaded by the
adapter-matrix tests with serde and replayed through the real adapters'
wire paths (sendMessage, editMessageText, deleteMessage, getUpdates,
getFile, POST channels message, PATCH/DELETE channel message, matrix send
event, redaction, /sync, /upload, mxc download, chat.postMessage,
chat.update, chat.deleteMessage) against 127.0.0.1-only scripted listeners
started by the tests themselves. The matrix login envelope is synthesized
at serve time because a committed fixture may not carry a token-named key
(the task-347 fixture rule); every other value in the corpus is a planted
synthetic id. Replay needs no network, no environment reads and no live
credentials: the only hosts the tests ever dial are the loopback listeners.
