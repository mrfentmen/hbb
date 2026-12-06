# Wire flake — macOS `wire.rs:67`

Date: 2026-12-06. Static review only; no project code was executed by the agent
(RULES §0.1). Evidence comes from CI logs and the committed test/transport code.

## Evidence

| Run | Head | Result |
|---|---|---|
| 47688519436 | `5ec601e` main | macOS `Tests` failed; Ubuntu and repo gates passed |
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

1. **Loopback is proxied on the macOS runner (leading).** If a proxy variable
   is set and `NO_PROXY` does not cover `127.0.0.1`, the test's HTTP request can
   leave the loopback interface and fail before reaching `TestServer`. Ubuntu
   passed in the same run; macOS failed. This matches an environment-sensitive
   `error sending request`.
2. **Test-server accept/close race (lower).** `TestServer` accepts on a
   nonblocking listener with a 2 ms sleep and closes after one response with
   `connection: close`. A connect backlog should still accept the request, and
   the response is `content-length`-framed. Static inspection found no
   write-before-read race, but this remains possible on a loaded runner.

## Recommendation

- Add loopback exclusions to the Rust CI job:
  `NO_PROXY=127.0.0.1,localhost` and `no_proxy=127.0.0.1,localhost`. This is
  test isolation, not a product behavior change, and it is in Buffy-owned
  `.github/**`.
- If the flake survives that, instrument the reqwest error source in the test
  harness (owner: provider path) or use a blocking accept loop in
  `tests/common/mod.rs`. Do not skip or loosen the assertion.
- Keep the exact failing head in the record whenever it recurs.

## Ownership and status

`crates/hermes-providers/**` is an INACTIVE Lapis path. No product or test code
was changed by this review. The proposed CI environment fix is Buffy-owned; the
harness change needs the provider path owner.

Open follow-up: apply the `NO_PROXY` CI setting and observe the next runs.
