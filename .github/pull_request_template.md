## Package and task IDs

- Package:
- Branch:
- Task IDs:

## What changed

## Commands and exact results

```text
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --no-fail-fast -- --test-threads=1
```

- fmt:
- clippy:
- tests:

## Gaps and blockers

No claim of parity without a ledger row and a test. Missing oracle evidence is
reported as blocked, never as passed.

## Checklist

- [ ] Changes are only in owned paths.
- [ ] No mock, stub, placeholder, or fake-success path in production code.
- [ ] `.env`, credentials, `target/`, and generated junk are not committed.
- [ ] `TODO.md` and `CHANGELOG.md` updated when behavior or status changed.
