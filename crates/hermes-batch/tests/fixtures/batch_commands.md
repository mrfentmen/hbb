# Exact commands for the batch contract fixtures

Run the batch contract tests (crate hermes-batch):

```bash
cargo test -p hermes-batch
```

Run the batch runner tests (V1):

```bash
cargo test -p hermes-batch runner
```

Fixture: `sample_batch.jsonl` — three jobs, loaded by the contract tests
via `Batch::load(Path)` and `Batch::load_dir(Path)`. The runner consumes
it through `run_batch` with an injected `ItemExecutor`.
