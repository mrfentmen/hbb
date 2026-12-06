# CHANGELOG drafts — Hermes-owned surfaces (task 95)

Date: 2026-12-05. Lane: Hermes. Branch: `agent/hermes/h9-release-docs`
(same package as #94/#96).

`CHANGELOG.md` is Buffy-owned (ASSIGNMENTS ownership map; Buffy applies
changelog entries after merge). This file carries the drafted entries for
each surface this lane ships, ready to paste under `## [Unreleased]`.
Nothing is user-visible product change yet — the lane shipped contracts,
audits, and evidence only — so every draft goes under
`### Added (verification)`.

## Shipped-surface status (source of truth for the drafts)

| Surface | Crate on main | Shipped so far | Entry needed |
|---|---|---|---|
| Gateway | `crates/hermes-gateway` (parity import: qqbot, hooks, stall, readiness) | log-leakage audit (H8 #81); protocol contract pending H4 | audit line now; product line when H5 lands |
| Cron | absent | contract pending H6; log/run-history audit (H8 #82) | audit line now; product line when H6 runtime lands |
| ACP | absent | method-surface contract frozen (H7 #71); log audit (H8 #83) | contract + audit lines; product line when H7 runtime lands |

## Draft — paste under `## [Unreleased]`

```markdown
### Added (verification)

- ACP: method surface frozen from the installed adapter
  (`agent-client-protocol==0.9.0`, upstream pin `a6d60ed`): transport,
  method table, capability struct, permission option ids
  (`verification/acp-contract.md`). Rust runtime not started; 72–80
  blocked on the H7 crate.
- Gateway: static secret-leakage audit of crate logging — clean; 4 log
  calls emit platform ids and truncated routing keys only
  (`verification/h8-gateway-log-audit.md`). Re-audit required when the
  H5 server code lands.
- Cron: static payload-leakage audit of the upstream scheduler — run
  history stores sanitized bounded error text only; one accepted
  prompt-snippet log site documented with a porting recommendation
  (`verification/h8-cron-log-audit.md`).
- ACP: static prompt/credential leakage audit of the upstream adapter —
  credentials clean; one accepted prompt-snippet log site documented
  (`verification/h8-acp-log-audit.md`).
- Live evidence: ordered rerun checklist for the H3 package
  (`verification/live-rerun-checklist.md`); tasks 31–39 blocked with
  named blockers, never passed.
- Release: client compatibility notes
  (`verification/compatibility-notes.md`), release checklist for
  gateway/cron/ACP (`verification/release-checklist.md`), one-command
  gate runner (`verification/run_gates.sh`).
```

Gateway-contract and cron-contract lines are appended by their packages
(H4/H6) when their PRs land; this draft is updated then, or Buffy adds
them from the package PR bodies.

## Provenance

- Sources: `agents/hermes.md` checkbox state, the evidence files listed,
  `git ls-tree origin/main crates/` (2026-12-05). No execution
  (RULES §0.1).
