# Hermes but better — complete system plan

Status: full scan complete, scaffold started.
Target: native Rust terminal client for an existing Hermes Agent installation.
Date: 2026-12-05.
Installed Hermes: v0.23.6 (2026.9.24), git install, Python 3.14.9.

This document covers the whole system, not only the CLI. Every subsystem below was
found by scanning the installed tree, its documentation, its config, its database,
and its live command surface. Raw inventories are in `research/`.

> Scope (2026-12-05): `hb` ships a default line-oriented CLI and an opt-in
> full-screen TUI over one shared backend. `--tui`/`--cli`, `HB_INTERFACE`, and
> `display.interface` select the frontend. "TUI gateway" below is Hermes'
> transport name, not the `hb` interface.

---

## 0. Decision

Rewrite the **terminal front-end** in Rust. Keep the Hermes agent runtime in Python.

The Python CLI is already a gateway client: it starts or attaches to a profile
gateway and talks to the session authority. That boundary is the replacement seam.
A Rust binary can own the terminal UX, protocol client, rendering, input, and
command dispatch while reusing sessions, models, tools, skills, MCP servers,
approvals, cron, and messaging.

A full runtime rewrite is a multi-year parity project across:

| Surface | Size |
|---|---:|
| Python files / LOC | 13,266 / 3,129,127 |
| Test files | 9,070 |
| TypeScript / TSX files | 5,861 |
| Top-level source directories | 37 |
| Docs pages / lines | 438 / ~160,000 |
| Git commits | 79,962 |

That is a non-goal. The Rust client must not fork agent semantics, config schema,
protocols, or storage.

## 1. How this scan was done

| Source | What was captured |
|---|---|
| Installed tree | Directory atlas, file counts, sizes, entry points, package layout |
| Docs site | All 438 pages indexed; 65 developer-guide pages outlined |
| Live CLI | `--help` for 70 commands; subcommands for each; 67 full help bodies |
| Config | 345 key paths from active config + example config, values omitted |
| Secrets | 24 env-var names present locally; categories from env reference |
| Database | 46 SQLite tables; full schema for `sessions` and `messages` |
| Tools | 23 configured toolsets, 42 registry identifiers, 189 tool modules |
| Providers | 38 model-provider plugin profiles, API-key registry rows, OAuth flows |
| Platforms | 21 bundled adapter dirs + core API/webhook/msgraph surfaces |
| Tests / CI | 46 test dirs, 9,070 test files, 343 eval files, 50 CI workflows |

Artifacts:

```text
research/cli-help.txt          67 captured help sections
research/cli-subcommands.txt   70 commands and their subcommands
research/config-keys.txt       345 key paths, values omitted
research/config-shape.txt      top-level config shape
research/env-names.txt         env names found locally
research/db-tables.txt         46 tables
research/doc-index.txt         438 doc pages
research/notes.md              install, size, protocol notes
research/cli-rewrite-requirements.md  verified attach, profile, RPC, event, approval contracts
```

## 2. System at a glance

```text
Surfaces
  CLI (classic) | TUI (Ink) | Desktop (Electron) | Webapp | Dashboard
  ACP (stdio)   | API server (HTTP/SSE) | Messaging gateway | Cron | Batch

Protocols
  TUI gateway JSON-RPC / WebSocket  (full interactive surface)
  ACP JSON-RPC / stdio              (IDE surface, narrower toolset)
  OpenAI-compatible HTTP + SSE      (language-agnostic clients)

Core
  GatewayRunner -> session authority -> AIAgent
  AIAgent: prompt builder, provider resolver, 70+ tools, compression, persistence

Storage
  state.db (46 tables), projects.db, kanban.db, FTS5 transcripts, checkpoints

Config
  HERMES_HOME / profiles / config.yaml / .env / auth.json / SOUL.md / memories

Extensions
  plugins, skills, MCP servers, providers, platform adapters, context engines,
  memory providers, secret sources, image/video/search backends
```

## 3. Source atlas (37 top-level trees)

| Directory | Files | Size | Role |
|---|---:|---:|---|
| `acp_adapter` | 24 | 420K | ACP stdio server for IDEs |
| `agent` | 942 | 21M | AIAgent loop, prompts, providers, compression, memory |
| `approval` | 77 | 1.3M | Dangerous-command detection, hardline blocklist, approval flow |
| `apps` | 5,279 | 64M | Desktop (5,141 files), shared client (85), bootstrap installer (53) |
| `assets` | 10 | 820K | Banner and brand assets |
| `bots` | 33 | 652K | Bot Mode roster/presentation |
| `browser` | 27 | 620K | Chromium launch, CDP supervisor, cloud/real-profile sessions |
| `contributors` | 3,336 | 13M | Contributor data and tooling |
| `cron` | 121 | 2.5M | Scheduler, jobs, Chronos managed cron |
| `docker` | 26 | 128K | Entrypoints, s6 supervision, sandbox desktop |
| `evals` | 343 | 2.7M | Eval scripts and fixtures |
| `gateway` | 771 | 18M | Gateway runner, session routing, delivery, control socket |
| `hermes_agent` | 12 | 96K | Library facade |
| `hermes_cli` | 1,668 | 40M | CLI, config, auth, setup, subcommands, skins, updates |
| `hermes_platform` | 33 | 344K | Platform package helpers |
| `locales` | 35 | 7M | Translations |
| `nix` | 26 | 508K | Nix flake and modules |
| `optional-mcps` | 66 | 268K | Catalog MCP server definitions |
| `optional-skills` | 820 | 13M | 141 installable skills |
| `persistence` | 334 | 7.4M | Storage contracts, SQLite, authority, workers |
| `plugin-catalog` | 2,789 | 12M | Plugin catalog payload |
| `plugins` | 740 | 15M | Platform, memory, provider, cron, dashboard, security plugins |
| `pm` | 99 | 2M | Package manager, environments, dependency preparation |
| `providers` | 7 | 252K | Provider base and plugin reload |
| `scripts` | 358 | 5.4M | Build, install, release, migration scripts |
| `session_rules` | 34 | 648K | Session rule evaluation |
| `skills` | 308 | 3.5M | 44 bundled skills |
| `speech` | 55 | 1.7M | STT/TTS |
| `terminal_backends` | 91 | 2.1M | Local, Docker, SSH, Modal, Daytona, Vercel, Sprites, Apptainer |
| `tests-js` | 59 | 604K | JS/TS tests |
| `tests` | 9,704 | 101M | 46 test dirs, 9,070 test files |
| `tools` | 449 | 9.4M | 189 tool modules, registry, MCP client, environments |
| `tui_gateway` | 243 | 6.1M | TUI/Desktop JSON-RPC method and event catalog |
| `ui-tui` | 699 | 10M | Ink terminal UI |
| `utils` | 19 | 272K | Shared utilities |
| `web` | 294 | 3.5M | Dashboard frontend |
| `website` | 781 | 29M | Docusaurus docs site |

Root docs: `AGENTS.md`, `CONTRIBUTING.md`, `SECURITY.md`, `SOUL.md`, README in
English, Spanish, Chinese, Urdu.

## 4. Entry points and binaries

| Entry | Module | Purpose |
|---|---|---|
| `hermes` | `hermes_cli.main:main` | Full CLI and admin surface |
| `hermes-agent` | `agent.legacy_cli:main` | Legacy single-query runner |
| `hermes-acp` | `acp_adapter.entry:main` | ACP server |
| `hermes serve` | dashboard/serve backend | JSON-RPC/WebSocket backend for Desktop/remote |
| `hermes dashboard` | web dashboard | Config, keys, sessions, cron, profiles |
| `hermes webapp` | gateway-served workspace | Desktop workspace in a browser |
| `hermes desktop` | Electron app | Native desktop client |
| `hermes gateway` | GatewayRunner | Telegram/Discord/Slack/WhatsApp/etc. |
| `hermes cron` | scheduler | Agent jobs and Chronos |

Package scripts are exactly three: `hermes`, `hermes-agent`, `hermes-acp`.
Everything else is a subcommand.

## 5. CLI catalog (70 top-level commands)

Full subcommand map: `research/cli-subcommands.txt`.

| Family | Commands |
|---|---|
| Agent | `chat`, `model`, `moa`, `fallback`, `acp` |
| Runtime | `gateway`, `proxy`, `lsp`, `egress`, `codex-runtime`, `serve`, `dashboard`, `webapp`, `desktop` |
| Setup/auth | `setup`, `portal`, `auth`, `logout`, `secrets`, `pairing` |
| State | `sessions`, `backup`, `import`, `checkpoints`, `project`, `kanban`, `worktree` |
| Automation | `cron`, `hooks`, `webhook`, `pause`, `resume` |
| Extensions | `plugins`, `skills`, `bundles`, `curator`, `tools`, `mcp`, `connectors`, `memory`, `pets`, `computer-use`, `browser` |
| Messaging | `whatsapp`, `whatsapp-cloud`, `slack`, `send`, `peer` |
| Diagnostics | `status`, `doctor`, `verify`, `security`, `approvals`, `dump`, `debug`, `logs`, `insights`, `usage`, `prompt-size`, `monitoring` |
| Profiles/packaging | `profile`, `completion`, `update`, `uninstall`, `skin`, `console`, `clipboard`, `journey` |
| Migration | `migrate`, `import` (backup), `import-agent` via plugin |

Notable subcommand counts: `kanban` 60+, `sessions` 22, `skills` 21, `plugins` 20,
`curator` 19, `profile` 14, `auth` 10, `mcp` 12, `gateway` 14, `cron` 19.

Top-level flags that must survive: `--version/-V`, `--profile/-p`, `--resume/-r`,
`--continue/-c`, `--in`, `--worktree/-w`, `--yolo`, `--pass-session-id`,
`--ignore-user-config`, `--ignore-rules`, `--safe-mode`, `--tui`, `--native`,
`--cli`, `--dev`, `--accept-hooks`, `--usage-file`, `--cpu-profile`, `-z`.

Output contracts:

```text
hermes -z "prompt"            final text only, nothing else
chat --format stream-json     JSONL: system, text, tool_use, tool_result, result
--usage-file PATH             JSON usage report, written even on failure
```

Exit codes: `0` complete, `1` failed/partial/budget, `2` usage/unsupported,
`3` owner lost while queued, `75` transient provider failure for kanban,
`130` interrupted.

## 6. Slash commands and interactive UX

Slash commands are grouped in the docs as Session, Configuration, Tools & Skills,
Info, and Exit, plus dynamic skill commands and user quick commands.

Critical session commands: `/new`, `/clear`, `/history`, `/save`, `/prompt`,
`/retry`, `/undo`, `/rewind`, `/title`, `/compress`, `/rollback`, `/diff`,
`/backup`, `/stop`, `/pause`, `/queue`, `/steer`, `/goal`, `/loop`, `/refine`,
`/review`, `/resume`, `/status`, `/context`, `/agents`, `/bg`, `/btw`, `/branch`,
`/worktree`, `/handoff`, `/journey`.

Configuration commands: `/config`, `/model`, `/personality`, `/verbose`, `/fast`,
`/reasoning`, `/skin`, `/statusbar`, `/voice`, `/yolo`, `/approvals`, `/footer`,
`/busy`, `/autoprune`, `/timestamps`, `/wake`.

Tools/skills: `/tools`, `/toolsets`, `/browser`, `/skills`, `/memory`, `/bundles`,
`/learn`, `/plan`, `/init`, `/cron`, `/suggestions`, `/blueprint`, `/curator`,
`/kanban`, `/connectors`, `/reload`, `/plugins`, `/pet`.

Info: `/help`, `/palette`, `/version`, `/whoami`, `/usage`, `/billing`, `/login`,
`/insights`, `/update`, `/platforms`, `/paste`, `/copy`, `/image`, `/debug`,
`/profile`.

Keybindings that define the UX: Enter send; Alt/Ctrl+J/Shift+Enter newline;
Alt+V / Ctrl+V image paste; Ctrl+B voice; Ctrl+G external editor; Ctrl+S stash;
Ctrl+C clear/interrupt; Esc Esc backtrack/rewind; Ctrl+T live work monitor;
Ctrl+R dock toggle; Ctrl+D exit; Ctrl+Z suspend; Tab accept/queue; `!` shell mode.

Approval UX must support: approve once, approve always, deny, deny-and-steer,
timeout fail-closed, hardline refusal, and server-to-client requests.

## 7. Agent runtime

Source: `agent/`, `run_agent.py`, `agent/conversation_loop.py`, `agent/turn_*.py`.

- `AIAgent` is the synchronous orchestration facade used by CLI, gateway, ACP,
  cron, batch, and API server.
- Three API modes: `chat_completions`, `codex_responses`, `anthropic_messages`.
- Turn lifecycle: build system prompt, resolve provider, call model, dispatch
  tool calls, loop, stream callbacks, compress, persist, return result.
- Callback surfaces: tool progress, thinking, step, clarify, approval, sudo.
- Iteration budget, wall-clock budget, fallback model chain, retries.
- Context compression with configurable threshold, target ratio, protected head
  and tail messages; compression lineage in session storage.
- Prompt assembly is layered: SOUL/identity, tool guidance, memory snapshot, user
  profile, skills index, project context files, timestamp, platform hint.
- Persistent memory (`MEMORY.md`, `USER.md`), external memory providers, Honcho.
- Skills index is mandatory in the prompt; `skill_view` loads full SKILL.md.
- Trajectories: ShareGPT-format export in `agent/trajectory.py`.

## 8. Models, providers, auth

`plugins/model-providers/` holds 38 provider profiles:

```text
actual, ai-gateway, alibaba, alibaba-coding-plan, anthropic, arcee,
azure-foundry, bedrock, commandcode, custom, deepinfra, deepseek, fireworks,
gmi, google, huggingface, kilocode, kimi-coding, lmstudio, meta-ai, minimax,
nebius-token-factory, nous, novita, nvidia, ollama-cloud, openai-codex,
opencode-zen, openrouter, qwen-oauth, router, stepfun, tencent-tokenhub,
upstage, vertex, xai, xiaomi, zai
```

`PROVIDER_REGISTRY` also carries API-key rows (OpenAI API, LM Studio, Z.AI,
Kimi, StepFun, Arcee, GMI, Actual, MiniMax, Anthropic, Qwen, DeepSeek, xAI,
NVIDIA, Vercel AI Gateway, OpenCode, Kilo, Hugging Face, Xiaomi, Tencent,
Ollama Cloud, Bedrock, Vertex, Azure Foundry, ...).

Auth surfaces:

- API keys in `.env`, `auth.json`, credential pools, and provider plugins.
- OAuth flows: Nous Portal, OpenAI Codex, xAI, Qwen, MiniMax, OpenRouter PKCE.
- Credential pools with priority, reset, refresh, exhaustion markers.
- Fallback provider chain; auxiliary model routing; Mixture of Agents presets.
- Custom OpenAI-compatible endpoints with `model.key_env` references.
- Secrets sources: Bitwarden Secrets Manager, 1Password, command source.
- Managed scope for org-pinned config/secrets.

## 9. Tools, toolsets, MCP

- 189 tool modules, 70+ registered tools, 42 registry identifiers (toolsets + internal bundle keys).
- Current CLI enables 23 toolsets, including web, browser, terminal, file,
  code_execution, vision, image_gen, tts, skills, todo, memory, session_search,
  connections, clarify, delegation, cronjob, computer_use.
- Disabled by default: video, video_gen, x_search, stt, kanban, context_engine.
- Plugin toolset example: `a2a`.
- MCP server `gateway` is configured and all its tools are enabled.
- Dynamic toolsets: `mcp-<server>`, plugin toolsets, custom bundles, wildcards.
- 66 optional MCP server definitions (Airtable, Linear, Figma, Datadog, etc.).
- Terminal backends: local, Docker, SSH, Modal, Daytona, Vercel Sandbox,
  Singularity/Apptainer, Sprites.
- Browser backends: local Chromium, CDP attach, Lightpanda, cloud sessions,
  real-profile logins.
- Tool search/deferral with token thresholds; per-tool result truncation.
- Approvals apply to terminal commands, execute_code, file writes, MCP writes,
  and some agent tools.

## 10. Plugins, skills, extensions

Plugin categories under `plugins/`: browser, computer_use, config_backends,
context_engine, cron_providers, dashboard_auth, delegation, disk-cleanup,
achievements, image_gen, kanban, memory, model-providers, platforms,
security-guidance, video_gen, web.

Plugin system:

- Discovery: user `~/.hermes/plugins/`, project `.hermes/plugins/`, pip entry
  points, and the catalog.
- Manifest v2 with capabilities, dependencies, settings, tools, hooks, RPC.
- Plugins can register tools, toolsets, hooks, CLI commands, RPC methods,
  session events, secret sources, memory/context providers, platform adapters.
- Portable Agent Plugins v1 packages and native compatibility contract.
- Plugin catalog: 2,789 files; install/update/validate/doctor/pack commands.

Skills:

- 44 bundled skills in `skills/`.
- 141 optional skills in `optional-skills/`.
- agentskills.io-compatible `SKILL.md`; bundles map several skills to one slash
  command; curator maintains/archives skills; write-approval gate available.
- Skill docs cover Apple, creative, devops, email, media, productivity, research,
  social, software development, web, finance, health, MLOps, security, and more.

## 11. Gateway and messaging

`gateway/` is a long-running service with 21 bundled platform adapters:

```text
a2a, bluebubbles, buzz, discord, email, google_chat, irc, line, matrix,
mattermost, ntfy, photon, raft, signal, simplex, slack, sms, teams, telegram,
whatsapp, whatsapp_cloud
```

Core gateway surfaces: `api_server`, `webhook`, `msgraph_webhook`. Docs also
cover Home Assistant, QQ Bot, DingTalk, Feishu, WeCom, Weixin, Yuanbao, and
relay through plugins/catalog.

Gateway behavior:

- Normalizes platform events into `MessageEvent`.
- Session key: `agent:{namespace}:{platform}:{chat_type}:{chat_id}`.
- Authorization order: platform allow-all, platform allowlist, DM pairing,
  global allow-all, default deny.
- Two-level message guard: adapter queue/interrupt, then runner command intercept.
- Slash command dispatch, running-agent guard, queue/steer/interrupt.
- Delivery ledger, token locks, heartbeats, routing, pairing store.
- Hooks: session start/end, message, tool, cron, delivery lifecycle.
- Multiplexed profiles: one gateway serves many profiles; profile contextvar.
- Local control socket, `hermes gateway attach`, ticket-based WebSocket.
- Cron ticking and kanban dispatch run in the gateway.
- Monitoring: health, diagnostics export, log views.

## 12. Storage and sessions

Three SQLite stores:

- `state.db` — sessions, messages, FTS5, admissions, leases, routing, workers,
  hosted rooms, delegations, heartbeats.
- `projects.db` — named multi-folder projects.
- `kanban.db` — boards, tasks, links, comments, runs.

`state.db` observed at 362 MB; 46 tables including:

```text
sessions, messages, messages_fts, messages_fts_trigram,
conversation_generations, compression_locks, session_admissions,
session_turn_leases, session_model_usage, system_prompts,
gateway_routing, gateway_heartbeats, gateway_hygiene_state,
delivery_obligations, async_delegations, resumable_subagents,
worker_executions, worker_receipts, runtime_epoch, schema_version,
hosted_rooms and hosted_room_* policy/transcript/grant tables
```

`sessions` tracks id, source, session key, chat/thread, model, model config,
system prompt hash, parent session, tokens, cost, cwd, git branch/repo, title,
pinned/archived, transcript revision.

`messages` tracks role, content, tool calls, tool name, reasoning fields,
timestamp, token count, finish reason, platform id, active/compacted flags,
API content, display kind/metadata/order, message UIDs.

Session features: lineage across compressions, title uniqueness per lineage,
FTS5 search, archive/prune/export/import, stats, journal-mode repair, recovery,
checkpoints and rollback. The Rust client must never write these stores directly.

## 13. Automation and multi-agent

- Cron: jobs in `cron/`, natural-language schedules, attached skills/scripts,
  delivery to any platform, runs/history/incidents/doctor, Chronos managed cron.
- Kanban: multi-profile boards, tasks, links, comments, dispatch lanes, worker
  leases, review states, swarm/decompose, notifications.
- Projects: named multi-folder workspaces, primary folder, board binding.
- Worktrees: isolated git worktrees, audit/prune/restore, session retargeting.
- Delegation: `delegate_task` subagents, parallel workstreams, review subagent,
  live monitor, steer/stop.
- Goals: standing goal with judge model, subgoals, turn budget.
- Loops: recurring prompt in-session with interval/cap/until.
- Heartbeat, background sessions `/bg`, side questions `/btw`.
- Hooks, webhooks, dynamic webhook subscriptions, A2A.
- Bot Mode: profile as a named bot with avatar, roster, persistent Bot Chat.
- Hosted rooms: multi-agent discussion/policy/transcript tables.

## 14. Configuration, profiles, secrets

Config precedence (highest first), corrected from the docs:

1. CLI arguments
2. `~/.hermes/config.yaml` (or profile config)
3. `~/.hermes/.env` (required for secrets)
4. Built-in defaults

Profile selection happens before config load: explicit `-p name` wins; then a
`HERMES_HOME` that points directly at `<root>/profiles/<name>`; then the sticky
`<root>/active_profile`; otherwise the root is `~/.hermes` (or `HERMES_HOME`).
A named profile resolves under `<root>/profiles/<name>` and a missing profile is
an error, not a fallback. Profiles isolate config, `.env`, `SOUL.md`, memories,
sessions, skills, cron, logs, gateway PID, and state. Static API keys are copied
or shared; single-use OAuth logins are shared from root, not copied.
`profile.yaml` carries per-profile metadata (description, display name, bot
title, previous names); it is not the sticky selector.

Config inventory: 345 key paths across active + example. Top-level sections
include `_config_version`, `database`, `runtime`, `attachments`, `plugins`,
`model`, `kanban`, `cron`, `terminal`, `browser`, `tool_loop_guardrails`,
`compression`, `memory`, `hosted_rooms`, `streaming`, `skills`, `agent`,
`gateway`, `display`, `approvals`, `auxiliary`, `delegation`, `custom_providers`,
`providers`, `platform_toolsets`, `toolsets`, `quick_commands`, `worktree`,
`stt`, `tts`, `voice`, `web`, `security`, `timezone`, `updates`, and more.

Secrets:

- `.env` is required for API keys, bot tokens, passwords.
- `auth.json` holds OAuth and pool state, 0600, cross-process flock.
- `hermes config set UPPER_SNAKE` routes to `.env`; dotted keys to `config.yaml`.
- Credentials written by Hermes become `${VAR}` references, not inline values.
- 24 env names present locally; full surface is in the environment reference
  (LLM providers, OAuth, tool APIs, terminal, SSH, containers, egress, messaging,
  relay, agent, interface, session, aux, fallback, routing).
- Managed scope pins org config/secrets; remote config backend supported.
- Secret sources: Bitwarden, 1Password, command source.

## 15. Security model

- Approval modes: `smart` (default), `manual`, `off` / YOLO.
- Context-specific defaults: cron deny, single-query deny, unattended deny.
- Hardline blocklist always refuses root wipes, fork bombs, live mkfs, raw disk
  writes, Windows drive formats, and remote-pipe-to-shell, even under YOLO.
- User deny rules (`approvals.deny`) are fnmatch globs applied before YOLO.
- Approval timeout default 300s, fail-closed; expired prompt cannot reopen.
- Write safety: protected paths always blocked; optional `HERMES_WRITE_SAFE_ROOT`.
- Supervised-gateway lifecycle guard refuses self-restart and python-wide kills.
- Container isolation with Docker flags, resource limits, read-only mounts.
- Egress iron-proxy: credential injection firewall for sandboxes.
- Supply-chain audit via OSV.dev for venv, plugins, MCP pins.
- MCP trust levels, write approval, spend limits, elicitation.
- DM pairing and platform allowlists for gateway authorization.
- Credential vault for autofill/payment cards, gated prompts.
- Secrets auto-redacted from logs; `.env` and `auth.json` excluded from exports.

## 16. Interfaces and protocols

### TUI gateway JSON-RPC

Transport: WebSocket `/api/ws` or stdio. Protocol `hermes-gateway-v1`. Attach via
`hermes gateway attach --json [--start] [--recover]` returning
`{url, protocols, endpoint:{profile_id, instance_id}}`.

Method inventory from the docs: 114 served by the shared gateway, 162 answered by
older handlers, 16 refused. Core families:

```text
runtime.describe, client.capabilities, ping
session.create/resume/list/transcript/history/info/stats/control
prompt.submit/cancel/background/btw/steer_queued/replace_queued
command.dispatch/observe, commands.catalog, complete.slash/path
approval.pending/respond, clarify.respond
model.options, config.get/set, profiles.list, plugins.list, tools.show
skills.reload, cron.*, kanban.run, delegation.*, subagent.*
rollback.*, session.export, shell.exec
```

Events: `message.delta`, `message.complete`, `tool.start`, `tool.generating`,
`tool.complete`, `gateway.ready`, `request.cancel`, lifecycle/error events.

Server-to-client requests: `approval`, `clarify`, `sudo`, `secret`, `vault.code`,
`vault.unlock_prompt`, `connection`, `terminal.read`, `window.read`,
`preview.act`, `tour`. A client must send `client.capabilities
{server_requests:true}` after `gateway.ready`.

### ACP

Stdio JSON-RPC for VS Code, Zed, JetBrains. Methods: initialize, authenticate,
session new/load/resume/fork/list, prompt, cancel. Feature gaps vs TUI gateway:
`hermes-acp` toolset drops clarify, cronjob, image gen, TTS, computer-use,
kanban. ACP sessions persist to `state.db`; non-text prompt blocks ignored.

### OpenAI-compatible API server

Endpoints: `/v1/chat/completions`, `/v1/responses`, `/v1/models`,
`/api/model/options`, `/v1/capabilities`, `/v1/runs` plus status/events/approval/
steer/resolve-unknown/stop, jobs API, `/health`, `/health/detailed`.

### Other surfaces

- Web dashboard: status, chat, config, API keys, sessions, logs, analytics, cron,
  profiles, skills, MCP, webhooks, pairing, channels, system.
- Desktop: Electron app, 5,141 files, multi-connection registry, remote backend,
  Bot Mode, artifacts, panes, terminal, subagents, git review, memory graph.
- Webapp: desktop workspace in browser, gateway-served, terminal, remote gateways.
- Messaging: 21 adapters plus core API/webhook/msgraph.
- MCP: Hermes can also run as an MCP server via the `mcp-serve` plugin.

## 17. Packaging, install, update, platforms

- Source installer (macOS/Linux/WSL2), PowerShell native Windows installer, MSIX/
  App Installer, Termux APT repo, Docker image, Nix flake, manual source install.
- Desktop packages for macOS, Windows, Linux; Electron app plus webapp.
- Docker: s6-overlay supervises per-profile gateways; multiple profiles in one
  container; persistent volumes; immutable install tree; resource limits.
- Update pipeline: plan -> snapshot -> apply -> restart-per-kind -> verify ->
  report, with receipts, fleet version matrix, rollback, `--check`, `--plan`,
  `--backup`, Windows ZIP fallback, service restarts.
- PM (package manager) prepares Python envs, plugins, tools, skill dependencies.
- Backup/restore: zip of Hermes home, profile export/import, state snapshots.
- Platforms: macOS, Linux, Windows native, WSL2, Termux/Android, Docker, Nix.
- The repo already has a `rust-tests.yml` workflow; inspect existing Rust support
  before adding duplicate build tooling.

## 18. Testing, CI, evals

- 9,070 `test_*.py` files across 46 test dirs, including acp_adapter, agent,
  approval, bots, browser, contracts, cron, dashboard, desktop, docker, e2e,
  gateway, install, integration, monitoring, persistence, plugins, providers,
  security, skills, terminal_backends, tools, tui_gateway, website.
- 343 eval files for protocol probes, provider wires, approvals, compaction,
  kanban, desktop, gateway, output caps, liveness, plugin isolation.
- 50 GitHub Actions workflows: CI, lint, JS tests, Rust tests, e2e desktop,
  install e2e (macOS/Windows/Linux/Termux), Docker, Nix, OSV, stable releases,
  docs checks, plugin catalog, remote backends, Windows bundle/update e2e.
- Useful fixtures already exist for contracts and conformance.

## 19. Performance baseline

| Metric | Observed |
|---|---:|
| `hermes --version` wall | 0.41–0.49 s |
| Repo | 1.1 GB |
| Python files / LOC | 13,266 / 3.1M |
| `state.db` | 362 MB |
| CLI package | 40 MB |
| Agent package | 21 MB |

Rust client targets (measure, do not claim):

| Metric | Target |
|---|---:|
| Cold `--version` | < 30 ms |
| Idle RSS | < 30 MB |
| Stripped binary | < 15 MB |
| Event-to-render p95 | < 16 ms |

## 20. Rust CLI parity matrix (all 70 commands)

### P0 — native, required for daily use

`chat`, `-z`, `--version`, `config`, `profile`, `sessions`, `model`, `doctor`,
`status`, `logs`, `completion`.

Behavior: full chat REPL, one-shot, stream-json, resume/continue, model/provider/
reasoning/toolsets overrides, session list/transcript/export/rename, config
get/set/unset/path/show/edit, profile list/show/create/use/rename/delete,
doctor/status/log tail/filter, shell completions.

### P1 — native, full interactive parity

`gateway` (attach/status/tickets only), `tools`, `skills`, `mcp`, `cron`,
`auth` (status/list/add/remove/reset/priority/refresh), `acp` (client),
`serve` (client), `approvals`, `insights`, `usage`, `monitoring`, `memory`,
`bundles`, `plugins` (list/enable/disable/doctor), `skin`.

### P2 — native convenience or read-only

`moa`, `fallback`, `worktree`, `browser`, `secrets` (list/sources), `proxy`
(status/providers), `lsp` (status/list), `send`, `peer`, `portal` (info/status),
`kanban` (list/show/comment), `project` (list/show), `hooks` (list/test),
`verify`, `security` (audit), `dump`, `debug` (local), `backup`, `checkpoints`,
`import`, `console`, `pairing`, `curator` (status/list), `pets`, `clipboard`,
`journey`, `connectors`, `vault`, `prompt-size`, `codex-runtime` (migrate).

### Delegate to the installed `hermes` binary (never reimplement)

`setup`, `update`, `uninstall`, `migrate`, `dashboard`, `webapp`, `desktop`,
`whatsapp`, `whatsapp-cloud`, `slack`, `egress`, `secrets` (mutations),
`vault` (mutations), `gateway` (service install/uninstall/restart/migrate),
`auth` (OAuth login), `pairing` (mutations), `backup`/`import` (mutations),
`security` (supply-chain execution), `debug` (upload), `plugins` (install/remove),
`skills` (install/publish), `mcp` (add/remove/login), `update`, `uninstall`.

Rationale: these touch install trees, OS services, OAuth browsers, package
managers, or signing. Wrapping them keeps one implementation and preserves safety.
Anything delegated must print the exact command and propagate exit code.

## 21. Rust architecture (expanded)

```text
hermes but better/
├── Cargo.toml
├── crates/
│   ├── hb-cli/        # binary `hb`, clap tree, dispatch, passthrough
│   ├── hb-config/     # HERMES_HOME, profiles, YAML, .env, precedence
│   ├── hb-proto/      # JSON-RPC framing, gateway/ACP types, errors
│   ├── hb-gateway/    # attach, WebSocket, tickets, reconnect, event demux
│   ├── hb-tui/        # ratatui app, transcript, overlays, tabs, agent view
│   └── hb-compat/     # `hermes` subprocess delegation
├── research/
└── docs/
```

Start with `hb-cli` only; split when a second binary or another library consumer
needs it.

### Boot sequence

```text
parse CLI -> resolve profile/HERMES_HOME -> load config + .env
  -> for chat: `hermes gateway attach --json [--start]`
  -> WebSocket connect (protocol hermes-gateway-v1, single-use ticket)
  -> client.capabilities {server_requests:true}
  -> runtime.describe, feature detect
  -> session.create or session.resume
  -> prompt.submit
  -> stream events, render, answer server requests
  -> session.interrupt / prompt.cancel on user action
```

### State ownership

- Gateway owns `state.db`, sessions, admissions, leases, routing.
- Rust client reads config and auth; never writes the database.
- Sessions are created/resumed through RPC; transcripts via `session.history`.
- Config writes go through `config.set` or directly to YAML only when the gateway
  is stopped, with backup and atomic replace.
- Remote gateway: `hb --url wss://... --token-file ...`; no insecure mode.

### Error model

| Exit | Meaning |
|---:|---|
| 0 | success |
| 1 | command failed / partial turn / budget |
| 2 | usage, unsupported option, or unsupported command |
| 3 | session owner lost while queued |
| 75 | transient provider failure (kanban) |
| 130 | interrupted |

JSON-RPC errors map to typed variants (`Unavailable`, `Busy`, `TruncateRejected`,
`ApprovalTimeout`, `OwnerLost`, `Protocol`), never string matching.

### Rendering and UX

- CLI: line-oriented output, normal scrollback, assistant text on stdout,
  prompt/status/tool progress on stderr, line approvals. No alternate screen.
- TUI: transcript, session tabs, composer, status line, overlays, model/session
  pickers, rewind/fork, agent view, command palette, transcript search.
- Markdown, code fences, unified diffs, LaTeX where supported; plain fallback.
- Approvals and clarify default to deny in both interfaces.
- Skins, light/dark detection, inline images, voice, auto-resume in the TUI.
- Accessibility: no color-only meaning, `NO_COLOR`, `TERM=dumb`, keyboard-only
  path for every TUI action.

### Security requirements for the client

- Never log secrets or full env; redact tool output patterns.
- Never auto-approve; respect hardline and deny rules server-side.
- No `--insecure`; require explicit token for non-loopback.
- Validate TLS; support custom CA bundle.
- Show YOLO/approval-off warnings persistently.
- Refuse to write outside the profile or workspace without explicit flags.
- Do not implement its own shell execution for agent commands; use gateway tools.

## 22. Delivery phases

| Phase | Scope | Exit criterion |
|---|---|---|
| M0 | Scan, docs, 50-task backlog, scaffold | `cargo check`, doctor path |
| M1 | Attach, handshake, session create, prompt, stream, cancel, `hb -z` | real one-shot works |
| M2 | Interactive REPL + approvals + transcript | daily chat usable |
| M3 | P0 commands: config, profile, sessions, model, doctor, status, logs | no Python CLI for P0 |
| M4 | TUI + CLI parity: shell, overlays, tabs, agent view, palette, search | both interfaces usable |
| M5 | P1/P2 commands and passthrough | 70-command matrix covered |
| M6 | Contract tests, PTY tests, benchmarks, packaging | release candidate |

No schedule estimates until M1 is measured.

## 23. Risks and unknowns

| Risk | Impact | Mitigation |
|---|---|---|
| Gateway protocol drift | Client breaks each release | Pin `hermes-gateway-v1`, feature-detect, contract fixtures per release |
| `gateway attach` changes | Boot fails | Subprocess boundary, documented JSON only, `--url` fallback |
| Approval/clarify differences | Unsafe or stuck turns | Advertise capabilities, typed server-request handlers, fail-closed |
| Auth duplication | Secret sprawl | Reuse `.env`/`auth.json`; no new store |
| Session DB corruption | Data loss | Never write DB; use RPC only |
| Config schema drift | Bad writes | Read known keys, preserve unknown, backup before write |
| Remote auth | Exposure | Token file/env, TLS validation, no insecure mode |
| Windows terminal behavior | Broken input | ConPTY + Windows CI early |
| Upstream already has Rust | Duplicate work | Inspect `rust-tests.yml` and existing crates before adding |
| Scope creep into runtime | Multi-year detour | Hard non-goal; CLI only |

Open research gaps:

Resolved: sticky selection uses `<root>/active_profile`; `profile.yaml` is
per-profile metadata, not a config/selection layer.
Resolved: P0 method, event, server-request, and attach contracts are captured in
`research/cli-rewrite-requirements.md`.

Still open: RSS / render-latency baseline; remote backend token/ticket flow;
full config getter/setter map; session export formats; older-owner
`client.capabilities` negotiation edge cases.

## 24. Research artifacts

```text
research/cli-help.txt          full help bodies
research/cli-subcommands.txt   70 commands x subcommands
research/config-keys.txt       345 config paths
research/config-shape.txt      top-level shape
research/env-names.txt         local env names
research/db-tables.txt         46 tables
research/doc-index.txt         438 docs pages
research/notes.md              install/size/protocol notes
```

Source docs worth reading first: `developer-guide/architecture.md`,
`agent-loop.md`, `prompt-assembly.md`, `gateway-internals.md`,
`session-storage.md`, `tools-runtime.md`, `provider-runtime.md`,
`programmatic-integration.md`, `acp-internals.md`, `user-guide/configuration.md`,
`user-guide/security.md`, `user-guide/profiles.md`, `reference/cli-commands.md`.
