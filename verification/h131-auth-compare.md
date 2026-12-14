# H131 — Auth handling compare: gateway / cron / ACP

Date: 2026-12-08. Branch: `agent/hermes/cross-131-133` (from `origin/main` @ `950a0df2670c1daa2b53d16c6f69d1d2678379a5`). Method: static read only (RULES §0.1 — nothing run). Worktree: `/Users/test/hbb/.worktrees/hermes/cross-131-133`.

## Verdict table

| Surface | Mechanism | Fail-closed behavior | Cite |
|---|---|---|---|
| Gateway | Bearer token from env `GATEWAY_TOKEN`; first TCP line is `Bearer <token>` (bare token accepted and normalized); per-frame revalidation of the handshake bearer; constant-time compare | Unset/empty token ⇒ `AuthConfig.token == None` ⇒ every connection denied. Mismatch/EOF/malformed ⇒ `-32001 unauthorized`, connection closed (handshake) or frame denied and loop broken (mid-session) | `server/mod.rs:231-266`, `:330-338`; `server/tcp.rs:48-68`, `:82-91` |
| Cron | No network auth surface. `hermes-cron` is pure scheduling math (parse, next-fire, grace, ticker math) — no listener, no threads, no dispatch | Nothing to fail closed. `FIRE_CLAIM_TTL_SECONDS` (300 s) and skew (60 s) are overlap guards, not auth | `cron/src/lib.rs:1-15` (v1 scope); `cron/src/ticker.rs:7-16`, `:39-48` |
| ACP | `authenticate` acknowledges only advertised auth methods; capability table advertises none (`authMethods: []`). Every other method gated on `initialized`. Permissions are agent→client requests with fail-closed client-reply mapping | Every `authenticate` fails with app error `-32001 AUTH_FAILED`. `session/*` before `initialize` fails with `-32600 not initialized`. Permission no-reply/EOF/error/timeout/unknown-option/dismissal ⇒ deny (timeout is its own still-closed verdict) | `acp/server/mod.rs:72-81`, `:237-254`, `:286`, `:292-308`; `acp/server/permission.rs:19-35`, `:72-98`; `acp/types.rs:22`, `:675` |

## Gateway (detail)

- `AuthConfig::from_env` (`server/mod.rs:240-246`) reads `GATEWAY_TOKEN`; missing or empty ⇒ `token: None`.
- `authorize_bearer` (`server/mod.rs:249-266`): `None` config always denies; header must carry `Bearer `/`bearer ` prefix after transport normalization; compare is constant-time (`server/mod.rs:259-265`, RULES §8).
- `ServerCore::authorize_bearer` (`server/mod.rs:330-332`) exposes the check to the transport; `rotate_token` (`server/mod.rs:334-338`) swaps or clears (`None`) the token mid-session.
- TCP handshake (`server/tcp.rs:48-68`): first line normalized to `Bearer <token>`; EOF/malformed/mismatch ⇒ `-32001 unauthorized` frame, connection closed.
- Per-frame revalidation (`server/tcp.rs:82-91`, task 107): the stored handshake bearer is re-checked before every dispatch; a rotated/expired token denies the next frame fail-closed with `-32001` before any state change.

## Cron (detail)

- V1 scope is pure functions only — no threads, no process spawning, no file I/O, no dispatch (`cron/src/lib.rs:5-15`).
- Static grep over `crates/hermes-cron/src/` found no `auth`/`token`/`permission` identifiers except timing constants; there is no listener or credential path to audit.
- `FIRE_CLAIM_TTL_SECONDS = 300`, `FIRE_CLAIM_SKEW_SECONDS = 60` (`cron/src/ticker.rs:9-12`); stale-claim rule (`ticker.rs:44-48`) releases stuck slots — an overlap guard, not authentication.

## ACP (detail)

- `initialize` advertises `auth_methods: Vec::new()` (`acp/server/mod.rs:286`); type doc notes contents TBD (`acp/types.rs:22`); golden shape asserts `"authMethods": []` (`acp/types.rs:675`, `acp/server/mod.rs:630`).
- `handle_authenticate` (`acp/server/mod.rs:294-308`) parses params then unconditionally returns `app_error::AUTH_FAILED` (`-32001`, defined `acp/server/mod.rs:78-81`) with `unknown auth method`/`no auth method given` detail.
- Pre-initialize gate (`acp/server/mod.rs:238-244`): any method other than `initialize` before `initialize` ⇒ `-32600 not initialized`.
- Permission model (`acp/server/permission.rs`): `Decision::{Allow, Deny, Timeout}` (`:19-28`); only an explicit client echo of an offered allow id allows (`:72-98`); `NoReply` (EOF/disconnect/error) ⇒ `Deny`; `Timeout` ⇒ `Timeout` (distinct, still closed); dismissal/non-selected outcome/missing or unoffered option id ⇒ `Deny`. Round-trip bound `PERMISSION_TIMEOUT_SECS = 60.0` (`acp/server/mod.rs:72-74`); request builder `permission_request` (`:461-472`), decision entry `permission_decide` (`:475-481`).

## Unknowns (marked explicitly)

- Gateway live-attach behavior against a real client (handshake, replay reconnect, mid-session expiry) is implemented and unit-covered but has no live-connection probe this session.
- Cron has no auth-relevant runtime path by design; there is nothing further to verify.
- ACP `authMethods` non-empty contents are TBD upstream (`TODO(contract)`); no decision needed here.

## Deferred checks (RULES §0.1 — CI owns executables)

Not run in this session; recorded for CI/Buffy:

```bash
cargo test -p hermes-gateway --test server_core
cargo test -p hermes-acp
cargo test -p hermes-cron
```

Plus a future live-attach probe (real client vs merged gateway server) for handshake/revalidation timing once the H5 runtime target lands.
