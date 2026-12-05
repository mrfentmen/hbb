# Changelog

All notable changes to `hbb` are recorded here.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).
Versions follow [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

- Deep `SPEC.md` product contract: requirement IDs, lifecycle flows, protocol
  obligations, command surface, UI states, testing matrix, milestones, and
  per-task ownership.
- Integrator work order `agents/buffy.md` for spec control, PR gating, live
  conformance, security, performance, release, and acceptance sign-off.
- `verification/` workspace for reproducible merge, security, performance, and
  acceptance evidence.
- `SPEC.md` product contract for the native Rust terminal client.
- `RULES.md` engineering rules, including the no-constant-Rust-rebuild and
  build-storage hygiene policy.
- `CHANGELOG.md` update log.
- Verified client requirements in
  `research/cli-rewrite-requirements.md`: attach handshake, profile/config
  precedence, P0 RPC methods, events, server requests, replay, approvals, and
  exit codes.
- Corrected sticky profile selection to `<root>/active_profile`; documented
  `profile.yaml` as per-profile metadata, not the selector.
- Corrected the transcript method to `session.history` (`session.transcript`
  does not exist).
- Parallel work orders for Lyra (backend/protocol/config) and Rowan
  (CLI/TUI/ops/release), with no overlapping file ownership.
- Crate skeletons for `hb-core`, `hb-protocol`, `hb-rpc`, `hb-tui`, and
  `hb-compat` so each agent has an exclusive workspace path.
- Root `AGENTS.md` entry point for repository agents.

### Changed

- `agents/README.md` now assigns shared docs and `verification/**` to Buffy and
  adds the integrator merge gate.
- `TODO.md` tags every open task with its single owner and package.
- The repository is public.
- `RULES.md` bans mock code in production paths and defines a package as done
  only after its branch is pushed and a pull request is open.
- `RULES.md` now requires every agent to create its own `agent/<agent>/<slug>`
  branch and commit only there; `main` moves only through pull requests.
- `PLAN.md` profile and session notes now match the verified contract.
- `TODO.md` marks research and scaffold tasks 3, 9, and 13 complete.

## [0.1.0] - 2026-12-05

### Added

- Cargo workspace with the `hb` binary.
- Offline `hb doctor` and `hb config path`.
- Release profile: LTO, one codegen unit, abort on panic, strip symbols.
- Project research corpus: CLI help, subcommands, config keys, environment
  names, database tables/schema, documentation index, provider, toolset, and
  platform inventories.
- Full-system plan and 50-task backlog.

### Known limitations

- `hb chat` and the gateway client are not implemented.
- No model call, live chat, approval flow, or reconnect test has run.
- Remote gateway auth/TLS and performance baselines are unverified.
