## Package and task IDs

- Package:
- Branch:
- Task IDs:

## What changed

## Verification

**Agent execution disabled:** do not run these locally (RULES §0.1). CI or
Buffy runs them.

- Not run locally (agent execution disabled):
- CI run link:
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
- [ ] PR states “not run locally (agent execution disabled)” and links CI.
- [ ] `TODO.md` and `CHANGELOG.md` updated when behavior or status changed.
