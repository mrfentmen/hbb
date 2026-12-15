# hbb fixture provenance — gateway/

Golden JSON fixtures for the gateway protocol contract
(`verification/gateway-contract.md`). Values derived from the pinned OpenRPC
contract and the cited Python sources — **all synthetic**, nothing captured
from a running server (repo RULES.md §0.1 forbids running it), no real paths,
tokens, or hostnames.

- Pin: upstream Hermes Agent `a6d60eda2aa6d0bf59189a79647ca8e35600a141`.
- Machine-readable contract: `.upstream-pin/a6d60ed/apps/shared/src/gateway-contract.openrpc.json`
  (OpenRPC 1.3.2, 265 methods, 922 schemas).

| Fixture | Message family | Derived from |
|---|---|---|
| `handshake.json` | ping + capability exchange | `ping`, `gateway.capabilities`, `client.capabilities` methods; `PingParams/PingResult`, `GatewayCapabilitiesResult`, `ClientCapabilitiesParams/Result`, `CanonicalClientIdentity` schemas; `event_replay.py:26,51-53` replay epoch |
| `session.json` | session create/resume/list/history | `session.create/resume/list/history` methods; `SessionCreateParams/Result`, `SessionResumeParams/Result`, `SessionListParams/Result`, `SessionHistoryParams/Result`, `CanonicalSessionListRow` schemas |
| `prompt.json` | prompt submit + admission receipt + interrupt | `prompt.submit`, `session.interrupt` methods; `PromptSubmitParams`, `AdmissionStatus`, `CanonicalVoiceStopped`, `SessionInterruptParams/Result` schemas |
| `stream.json` | server→client stream frames | `gateway/local_viewer_events.py:126-174` publish path; `tui_gateway/stream_segments.py:40-73` stamp shapes; `event_replay.py:79-93` `method:'event'` + per-session `seq` |
| `approval.json` | approval card + decision | `approval.pending/received/respond` methods; `ApprovalPendingParams/Result`, `PendingApproval`, `ApprovalRespondParams` schemas; `server.py:639` `_approval_request_payload` choices default; `gateway/run.py:565` → `agent/redact.py:925` redaction |
| `clarify.json` | clarify lock + server-request answer | `clarify.lock`, `request.answer` methods; `ClarifyLockParams/Result`, `RequestAnswerParams`, `OpenRequestEntry` schemas |
| `error.json` | typed errors + reconnect replay | `ErrorPayload`, `ErrorSurface`, `SessionEventsSinceParams/Result` schemas; `rpc_dispatch.py` codes -32601/4000/4064/5035; `event_replay.py:26-53` constants + limits |
| `unknown_method.json` | -32601 rejection (negative case) | `rpc_dispatch.py:23`, `contracts/registry.py:71-74` |

Fixture ids use a synthetic `sess_fixture…` / `adm_fixture…` / `ap_fixture…` /
`cl_fixture…` / `req_fixture…` namespace; timestamps are fixed ISO strings or
round epoch seconds; commands are `echo ok`. A secret-shaped value would be a
string matching a credential pattern — none present (checked by scan before
commit).
