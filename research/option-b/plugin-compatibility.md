# Python plugin compatibility — decision

Date: 2026-12-05. Refreshed 2026-12-06 against `main` `383ed62` + this
branch. Owner: Buffy. Status: accepted (closes TODO 80).

## Decision

**Gap through M4.** The Rust agent does not execute Python `register(ctx)`
plugins in the M1–M4 slice. At M5, the only compatibility path worth building is
an **opt-in sidecar** that speaks the upstream plugin-host wire protocol. A
native ABI (embedding CPython) is rejected.

The gap is deliberate and documented. It is not "scaffolded": `hbb` will not
discover or list Python plugins as loaded when it cannot run them.

## What upstream actually does

The plugin surface is large and Python-shaped:

- General plugins are directories with `plugin.yaml` and an `__init__.py` that
  exposes `register(ctx)`. They register tools, hooks, slash commands, skills,
  providers, and CLI subcommands.
- Discovery also reads pip entry points in `hermes_agent.plugins`, packaged
  plugins under `<repo>/plugins/`, user `~/.hermes/plugins/`, and opt-in project
  `./.hermes/plugins/`.
- `hermes_cli/plugins.py` is 1,570 lines; the plugin tree is about 86k LOC.
- Isolation mode `plugins.isolation: host` already runs third-party plugins in a
  child process: `python -P -m hermes_cli.plugin_host_child`
  (`hermes_cli/plugin_host.py:48,196`).
- The child/parent boundary is framed JSON-RPC with a value codec, protocol
  version 1 (`hermes_cli/plugin_host_wire.py:39`). Callables and provider
  objects cross as references and become proxies; the parent replays `ctx`
  calls against the real `PluginContext`.
- A host death disables its proxies (`PluginHostUnavailable`) and triggers a
  bounded restart; Hermes keeps running.

## Options

| Option | What it costs | Verdict |
|---|---|---|
| Native ABI | Embed CPython (pyo3), hold the GIL across async agent work, load arbitrary plugin code in-process, accept that a plugin crash or memory bug kills the agent, and lock the binary to a CPython ABI. Still a Python runtime dependency, with a worse failure mode. | Rejected |
| Sidecar | Spawn a Python plugin host and implement the parent side of wire protocol v1: encoding, proxies, re-entrant calls, profile-scoped context, restarts, capability consent, secret scrubbing. Real compatibility, but it makes Python an opt-in runtime dependency and couples `hbb` to upstream internals that can change between pins. | Deferred to M5, opt-in only |
| Gap | No Python plugin execution. Config-driven surfaces that need no Python (MCP servers, shell hooks, skills directories, later portable Agent Plugins v1 packages) can still be supported on their own merits. Native plugins are reported unsupported. | **Chosen for M1–M4** |

## Why the gap now

- `RULES.md` §1: the Python tree is an oracle and reference, never a runtime
  dependency. A plugin host would be the first exception and needs an explicit
  product decision, not an M1 shortcut.
- M1 is one no-Python turn: config, provider, prompt, loop, tool, approval,
  session, CLI. Plugins are explicitly out of the week-one slice
  (`research/option-b/week-one.md`).
- The parent side is not a thin RPC shim. The 436-line wire codec and 735-line
  host manage proxies, nested re-entry, contextvars, opaque handles, and
  restarts. Porting it before the core agent works would invert the critical
  path.
- A half-implemented host that returns canned registrations would violate the
  no-mock rule. Better to have no path than a fake one.

## What "gap" must do

- `hbb` never claims a Python plugin is loaded, enabled, or listed as active.
- Any future `plugins` command prints the documented limitation and exits
  non-zero for unsupported operations.
- Config-driven MCP servers, shell hooks, and skills discovery are separate
  features and may land on their own schedules.
- `PLAN.md` and `CHANGELOG.md` carry the divergence; no parity credit is taken
  for plugin modules in the ledger.

## Revisit trigger and shape

Revisit at M5, or earlier only if a real user plugin is required for the
vertical slice. Conditions for the sidecar path:

1. An opt-in setting (for example `plugins.python_host: true`) with a clear
   warning that Python and the upstream plugin runtime are required.
2. Reuse protocol version 1 rather than inventing a Rust-only plugin ABI.
3. Bounded restarts, filtered environment, no secret values across the wire,
   and deny-by-default capability consent, matching upstream.
4. Compatibility evidence against the pinned upstream tree, recorded in
   `verification/`; no live plugin claim without a real run.

Until then, plugin parity stays **not started**, not partial.

## Pointer

This is the decision of record for gap 26 in
[`../harness-gap-analysis.md`](../harness-gap-analysis.md): gap through M4,
opt-in sidecar at M5. No code or scaffold exists under this decision.
