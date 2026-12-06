# Exact commands for the wave-six batch fixtures

Run the wave-six batch tests (crate hermes-batch):

```bash
cargo test -p hermes-batch --test wave6_batch
```

Fixture: `batch6_jobs.jsonl` — four jobs, loaded by the wave-six tests via
`Batch::load(Path)` and `Batch::load_dir(Path)`. Replay runs without any
service: record once with a deterministic local executor, checkpoint one
trajectory per item to disk, then replay from those checkpoint files only.
No network, no environment reads, no live credentials.
