# Utils alias map

Date: 2026-12-05. Pin: `a6d60eda2aa6d0bf59189a79647ca8e35600a141`
(Hermes Agent v0.23.6). Base: `09c3003`. Ledger: 68/18,093.

## The alias rule

The upstream `utils` package is **not** a Rust crate or module. The ledger key
`utils` is a package-level historical alias; it stays `partial` by design and
gets no credit. Credit belongs only to concrete `utils.*` rows.

Every upstream `utils.*` row maps to the `hermes-utils` crate
(`crates/hermes-utils`). There is no `utils.rs` and there must not be one.
Do not mark the `utils` alias row done to raise the percentage.

## Completed package rows

| Ledger row | Rust module | Source | State | Evidence |
|---|---|---|---|---|
| `utils.files` | `hermes_utils::files` | `crates/hermes-utils/src/files.rs` | done | PR #65; 7 new tests; `CHANGELOG.md` |
| `utils.git` | `hermes_utils::git` | `crates/hermes-utils/src/git.rs` | done | PR #68; 5 tests; `CHANGELOG.md` |

The evidence links are stored in the ledger source
([`tools/port_status.json`](../tools/port_status.json)) so regenerating
[`CONVERSION-LEDGER.md`](../CONVERSION-LEDGER.md) does not lose them.

## Next package queue

All five rows target `crates/hermes-utils/src/` and are owned by Lyra. They are
independent branches cut from `main`; no row waits on another lane.

| Order | Ledger row | Upstream LOC | Target file | Why this order |
|---:|---|---:|---|---|
| 1 | `utils.path_safety` | 30 | `path_safety.rs` | Smallest; spill and file-callers depend on its containment rule. |
| 2 | `utils.env` | 115 | `env.rs` | Pure env parsing; no path or network dependency. |
| 3 | `utils.text` | 111 | `text.rs` | Pure text helpers; no dependency on the other four. |
| 4 | `utils.spill_safety` | 92 | `spill_safety.rs` | Needs path containment and output bounds. |
| 5 | `utils.url_safety` | 694 | `url_safety.rs` | Largest and security-critical; do it last with the full oracle suite. |

`utils.urls` already has a carrier in `urls.rs`. That is **not**
`utils.url_safety`; URL safety must not be marked done from the existing
`urls.rs` helpers.

## Ledger and execution

The generated ledger recommends a size-sorted order. This queue is
dependency-sorted; completing a different row is valid only when its
dependency boundary is prepared. Tests are written in the same PR; executable
checks are deferred to CI/Buffy under [`RULES.md`](../RULES.md) §0.1.
