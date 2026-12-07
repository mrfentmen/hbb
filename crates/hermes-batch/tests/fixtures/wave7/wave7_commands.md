# Exact commands for the wave-seven batch fixtures

Run the wave-seven batch tests (crate hermes-batch):

```bash
cargo test -p hermes-batch --test wave7_batch
```

Fixtures:

- `wave7_jobs.jsonl` — five jobs, loaded by the wave-seven tests via
  `Batch::load(Path)` and `Batch::load_dir(Path)`. Replay runs without any
  service: record once with a deterministic local executor, checkpoint one
  trajectory per item to disk, then replay from those checkpoint files
  only. No network, no environment reads, no live credentials.
- `wave7_schedule.json` — the caller-side versioned schedule ledger
  (format version 1): one record, two interval jobs pinned to the same
  local wall clock in two fixed-offset zones, and one cron-kind row that
  the caller carries verbatim (cron fire computation is the scheduling
  crate's job, pinned by source in the wave-seven tests).
