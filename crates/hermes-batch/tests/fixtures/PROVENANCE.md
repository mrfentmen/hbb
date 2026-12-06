# Batch fixture provenance — Vibe V2 task 30

These fixtures are hand-authored from the V0/V2 contract, not captured from a
live model call. They contain no credentials or user data.

- `batch.jsonl` — two-item input for `Batch::load`.
- `trajectory.json` — one v1 trajectory for `Trajectory::read`.

Exact check (CI or integrator):

```bash
cargo test -p hermes-batch --test batch_fixtures
```
