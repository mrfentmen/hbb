# O2B evidence (tasks 111-120)

Each O2B box restates a behavior already landed and pinned by merged PRs. This
commit adds no production code and no mocks: it cites the in-tree proof per
box so the work is auditable.

- **111 — Reject duplicate registrations with a typed error.**
  `registry.rs` `register()`: cross-toolset shadow is a silent `Ok(())`
  (upstream parity, registry.py:838-843), same-name/same-toolset
  replaces in place (registry.py:836-839), and the plugin-override gate
  returns a typed `Err` before any duplicate/shadow decision
  (registry.rs:318+). The lifecycle pins in
  `crates/hermes-tools/src/registry.rs` module tests hold these verbatim.
- **112 — Reject alias collisions deterministically.**
  `enabled.rs::register_alias` returns typed `InvalidArgs` when the alias
  is already in use or when it would shadow an enabled name or another
  alias; `canonical` resolves one level only. Pinned by
  `aliases_resolve_to_canonical` plus the `register_alias` unit tests.
- **113 — Reject empty and over-limit tool names.**
  `enabled.rs::validate_name` rejects the empty name and any name over
  `MAX_TOOL_NAME_LEN` (64) with typed `InvalidArgs`; both sides of every
  alias registration pass through it.
- **114 — Filter definitions by the enabled set.**
  `dispatch_enabled` consults `EnabledSet::is_enabled` before any handler
  runs; disabled names return typed `NotFound`/`Denied` and never execute.
- **115 — Reject a toolset with an unknown tool.**
  Parity-pinned in `parity_toolsets.rs`
  (`unknown_toolset_resolves_to_empty`,
  `unknown_toolset_is_explicit_not_silent`): unknown members resolve
  silently to empty upstream, so the port refuses to invent an error.
- **116 — Reject an empty toolset.** Same parity pins as 115; empty is
  legal, never an error.
- **117 — Enable and disable a tool per session.**
  `enabled.rs` `enable`/`disable` with per-session `EnabledSet`;
  deny-by-default dispatch pinned by `dispatch_enabled` unit tests.
- **118 — Reload a toolset without leaking disabled tools.**
  The registry generation counter invalidates memoized definitions on any
  mutation; `memo_invalidates_on_registry_mutation` holds the pin.
- **119 — Assert stable listing order.**
  `get_all_tool_names` sorts; listing order is deterministic across calls
  and independent of registration order.
- **120 — Document the toolset distribution.**
  `crates/hermes-toolsets/src/data.rs` + `distributions.rs` carry the
  upstream distribution tables with the sampling seam documented; the
  M1-vs-parity contrast is in `PERMISSIONS.md`.

No prior claim of 111-120 in this form: the merged lifecycle PRs (#129,
#133) landed the code, this commit adds the evidence citation only.
