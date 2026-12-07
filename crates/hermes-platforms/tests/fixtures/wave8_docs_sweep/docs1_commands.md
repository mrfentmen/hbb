# Exact commands for the docs-sweep fixtures

Run the docs-sweep tests (crate hermes-platforms, vibe.md V67,
tasks 671-680):

```bash
cargo test -p hermes-platforms --test wave8_docs_sweep
```

Fixture: `docs1_corpus.json` — the docs-1 recorded corpus. Three sections:

- `platform_error_scripts`, six recorded wire responses, one per runnable
  platform-error example (E1-E6): telegram 401/404/429/500, the slack 429
  whose retry number rides the `Retry-After` header, and the discord 404.
  The docs-1 examples replay them through the real adapters' send paths
  against 127.0.0.1-only scripted listeners started by the tests
  themselves; the transport example (E7) needs no recorded body — it rides
  the unroutable loopback seam (the dead port 1 on 127.0.0.1, where nothing
  listens).
- `batch_error_cases`, the B1-B5 records: for each `BatchError` variant the
  example input (JSONL lines or a scenario descriptor) and the display
  format string the hermes-batch source carries (fs-pinned, since
  hermes-batch is not a dev-dependency of this crate — the examples replay
  at the data level, never through a re-implementation).
- `runner_error_cases`, the R1-R2 records: the same data-level replay for
  the two `RunnerError` variants.
- `config_cases`, the E8-E10 records: the three credential-source
  scenarios (a full table, a missing table, a blank entry) the examples
  drive through the real `load_credentials`; the config objects themselves
  are built at run time with planted synthetic values, because fixture
  files carry no credential-shaped key.

Every value in the corpus is a planted synthetic id; there are no live
credentials, no network beyond the loopback, and no environment reads.
The matrix login is not part of this corpus: the docs-1 examples need no
matrix leg (the setup docs pin matrix's constructor from source, and its
error mapping was recorded in the platform-6 corpus).
