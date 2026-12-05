# Backlog — 50 tasks

Status: `[x]` done, `[ ]` open. Ordered by dependency.
Verified client contract: `research/cli-rewrite-requirements.md`.

## A. Research and contracts (1–8)

- [x] 1. Inventory every top-level command and its options from the live CLI.
- [x] 2. Capture the full help corpus to `research/cli-help.txt` (67 sections).
- [x] 3. Document exact profile + config precedence, including sticky `active_profile`.
- [x] 4. Document gateway attach handshake and `hermes-gateway-v1` requirements.
- [x] 5. Document ACP method surface and its feature gaps vs the TUI gateway.
- [ ] 6. Record baseline startup, RSS, and session-open latency on this machine.
- [x] 7. Catalog slash commands, keybindings, and approval/clarify UX.
- [x] 8. Write the architecture and parity plan in `PLAN.md`.

## B. Workspace foundation (9–14)

- [x] 9. Create the Cargo workspace and `hb-cli` binary (scaffold started).
- [ ] 10. Define the error enum and exit-code mapping (0/1/2/3/75/130).
- [ ] 11. Add tracing/logging with `tracing` and a `--log-file` flag.
- [ ] 12. Add CI: `cargo fmt --check`, `clippy -D warnings`, `cargo test`.
- [x] 13. Configure release profile: LTO, strip, panic=abort, reproducible build.
- [ ] 14. Add license, README, and `CONTRIBUTING.md` for the new binary.

## C. Config and profiles (15–20)

- [ ] 15. Implement `HERMES_HOME` / `--profile` / sticky-profile resolution.
- [ ] 16. Parse `config.yaml` with serde and mirror defaults for required keys.
- [ ] 17. Load `.env` with substitution and never log secret values.
- [ ] 18. Implement `hb config path|get|set|unset|show|edit`.
- [ ] 19. Implement `hb doctor` config validation and missing-credential checks.
- [ ] 20. Add config migration/backup guard before any write.

## D. Gateway client (21–28)

- [ ] 21. Implement `hermes gateway attach --json [--start] [--recover]` discovery.
- [ ] 22. WebSocket connect with the single-use ticket and protocol negotiation.
- [ ] 23. Implement JSON-RPC request/response/notification framing with ids.
- [ ] 24. Reconnect with backoff, fresh tickets, and bounded retries.
- [ ] 25. Send `client.capabilities {server_requests:true}` and handle approvals.
- [ ] 26. Handle `runtime.describe` feature detection and `-32601`.
- [ ] 27. Demux `message.delta`, `message.complete`, `tool.*`, lifecycle events.
- [ ] 28. Map JSON-RPC errors into typed user-facing errors.

## E. Chat MVP (29–35)

- [ ] 29. Implement interactive `hb` / `hb chat` REPL against the gateway.
- [ ] 30. Implement `hb -z` and `--format stream-json` output contracts.
- [ ] 31. Implement session create/resume/list/transcript RPC calls.
- [ ] 32. Implement `--model`, `--provider`, `--reasoning`, `--toolsets` overrides.
- [ ] 33. Render tool start/progress/complete with name, args, duration, result.
- [ ] 34. Implement cancel, interrupt, queue, and steer.
- [ ] 35. Implement native approval and clarify prompts with safe defaults.

## F. Terminal UI (36–40)

- [ ] 36. Build the ratatui layout: transcript, composer, status line, overlays.
- [ ] 37. Render markdown, code blocks, and unified diffs.
- [ ] 38. Add multiline editor, history, paste, and slash autocomplete.
- [ ] 39. Match keybindings: Ctrl+C, Ctrl+D, Ctrl+G, Ctrl+T, Esc Esc, Tab.
- [ ] 40. Implement skins/themes from `config.yaml` and `~/.hermes/skins`.

## G. Command parity (41–46)

- [ ] 41. Port `model`, `config`, `profile` command families.
- [ ] 42. Port `sessions`, `skills`, `tools`, `mcp` read/write commands.
- [ ] 43. Port `status`, `doctor`, `logs`, `gateway`, `cron`.
- [ ] 44. Port `auth`, `secrets`, and `setup` with delegated credential flows.
- [ ] 45. Add shell completion and man pages generated from clap.
- [ ] 46. Implement explicit passthrough to `hermes <cmd>` for unimplemented commands.

## H. Verification and release (47–50)

- [ ] 47. Record and replay gateway contract fixtures in tests.
- [ ] 48. Add PTY/e2e tests for chat, approval, cancel, and resize.
- [ ] 49. Benchmark startup, RSS, binary size, and render latency against targets.
- [ ] 50. Package for Homebrew/cargo, document rollout, keep Python fallback.
