# Wire flake — macOS `wire.rs:67`

Date: 2026-12-06. Static review plus a controlled local reproduction run by
Buffy as integrator (RULES §0.1 permits integrator verification; no lane
agent executed project code). Evidence comes from CI logs, the committed
test/transport code, and the local wire suite.

## Evidence

| Run | Head | Result |
|---|---|---|
| 47688519436 | `5ec601e` main | macOS `Tests` failed; Ubuntu and repo gates passed |
| 47687475091 | `3b044eb` (#222) | macOS `Tests` failed; same `wire.rs:67` panic |
| 47686958461 | `05bd6c7c` (#215) | same test failed |
| 47686873789 | `821bf349` (#212) | same test failed |
| 47686845640 | `2cd17c22` (#211) | same test failed |
| 47686522285 | `504380fd` (#189) | same test failed |
| 47667970874 | `e5e8e675` | same test failed |

Failure:

```text
thread 'chat_request_and_response_cross_the_wire' panicked at
crates/hermes-providers/tests/wire.rs:67:56:
response: Transport { provider: "alpha", message: "error sending request" }
test result: FAILED. 2 passed; 1 failed; 0 ignored
```

`wire.rs:67` is the non-streaming `provider(&base).request(&request())` call.
The rerun of the failed main job passed on the same head, so the test is not
deterministically broken; it is environment-sensitive.

## Controlled reproduction — 2026-12-06

Host: macOS (darwin). Command:
`cargo test -p hermes-providers --test wire` (the real transport against the
loopback `TestServer`). Proxy variables were controlled explicitly; no live
provider was called.

| Condition | Result |
|---|---|
| no proxy vars, no `NO_PROXY` (first run) | **3/3 failed**, `Transport { ... "error sending request" }` |
| no proxy vars, no `NO_PROXY` (three A/B/A reruns) | **3/3 passed** each time |
| dead `HTTP(S)_PROXY`/`ALL_PROXY` at `127.0.0.1:9`, no `NO_PROXY` | **3/3 failed**, same error |
| dead proxy plus `NO_PROXY=127.0.0.1,localhost` | **3/3 passed** |

The forced-proxy rows confirm the mechanism: with a proxy configured and
loopback not excluded, the exact CI panic repeats; adding `NO_PROXY` flips the
suite to green. The first baseline failure did **not** reproduce in three A/B/A
reruns, and `scutil --proxy` shows no active system proxy on this host. The
guard is therefore a safe mitigation and a confirmed reproduction of the
failure mode, not proof that a proxy caused the CI failure. A test-server race
remains possible.

## Failure path

1. [`wire.rs`](../crates/hermes-providers/tests/wire.rs) starts
   `TestServer` on `127.0.0.1:0`, then builds
   `ChatCompletionsProvider::from_profile`.
2. [`transport.rs`](../crates/hermes-providers/src/transport.rs)
   `from_profile` reads the proxy environment
   (`HTTPS_PROXY`/`https_proxy`/`ALL_PROXY`/`all_proxy`/`HTTP_PROXY`/`http_proxy`)
   and passes it to `build_client`.
3. `build_client` installs `reqwest::Proxy::all(url)` and honors
   `reqwest::NoProxy::from_env()`. The test does not set `NO_PROXY` or force a
   no-proxy client.
4. `request` calls `send`, which returns `ProviderError::Transport` with the
   URL-stripped reqwest text `error sending request`. That is the observed
   panic.

## Hypotheses

1. **Loopback is proxied on the macOS runner (confirmed under a forced proxy,
   CI cause unproven).** If the client resolves a proxy and `NO_PROXY` does not
   cover `127.0.0.1`, the test's HTTP request can leave the loopback interface
   and fail before reaching `TestServer`. Ubuntu passed in the same run; macOS
   failed. This matches the forced-proxy reproduction, but the first baseline
   failure did not repeat.
2. **Test-server accept/close race (lower).** `TestServer` accepts on a
   nonblocking listener with a 2 ms sleep and closes after one response with
   `connection: close`. A connect backlog should still accept the request, and
   the response is `content-length`-framed. Static inspection found no
   write-before-read race, but this remains possible on a loaded runner.

## Recommendation

- Applied in `.github/workflows/ci.yml`: the `Tests` step now appends
  `127.0.0.1,localhost` to the inherited `NO_PROXY` and sets `no_proxy` to the
  same value. Existing entries are preserved. This is test isolation, not a
  product behavior change, and it is in Buffy-owned `.github/**`.
- If the flake survives that, instrument the reqwest error source in the test
  harness (owner: provider path) or use a blocking accept loop in
  `tests/common/mod.rs`. Do not skip or loosen the assertion.
- Keep the exact failing head in the record whenever it recurs.

## Ownership and status

`crates/hermes-providers/**` is an INACTIVE Lapis path. No product or test code
was changed by this review. The CI environment fix is Buffy-owned; any harness
change still needs the provider path owner.

Follow-up: observe the next macOS runs for a recurrence. If one appears,
capture the head and move to the harness fix.
