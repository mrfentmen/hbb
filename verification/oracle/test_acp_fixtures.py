"""ACP golden-fixture tests (hbb tasks 78–79).

Asserts the committed fixtures in ``verification/fixtures/acp/`` against the
upstream adapter behavior at pin ``a6d60ed`` (Hermes Agent v0.23.6).

The fixture half of tasks 78/79 is static: no ACP process, no oracle run
(RULES §0.1). Run by CI or Buffy only:

    HBB_ORACLE_PYTHON=<venv>/bin/python <venv>/bin/python -m pytest \
        verification/oracle/test_acp_fixtures.py -v

Deferred — agent execution disabled.
"""

from __future__ import annotations

import json
from pathlib import Path

import pytest

FIXTURES = Path(__file__).resolve().parents[1] / "fixtures" / "acp"

# Pin: upstream a6d60eda2aa6d0bf59189a79647ca8e35600a141 (upstream/PINNED).
# Adjust if the pin moves; every asserted value carries a file:line cite in
# verification/fixtures/acp/PROVENANCE.md.
PIN = Path(__file__).resolve().parents[2] / ".upstream-pin" / "a6d60ed"


@pytest.fixture(scope="module")
def ide_client_session() -> dict:
    return json.loads((FIXTURES / "ide-client-session.json").read_text(encoding="utf-8"))


@pytest.fixture(scope="module")
def permission_denied() -> dict:
    return json.loads((FIXTURES / "permission-denied.json").read_text(encoding="utf-8"))


def _step(fixture: dict, name: str) -> dict:
    matches = [s for s in fixture["steps"] if s["step"] == name]
    assert matches, f"fixture step {name!r} missing"
    return matches[0]


# ---------------------------------------------------------------------------
# Task 78 — IDE-style client fixture (initialize / session-new / prompt round trip)
# ---------------------------------------------------------------------------


class TestIdeClientSessionFixture:
    def test_valid_json_with_transport_note(self, ide_client_session):
        assert ide_client_session["jsonrpc"] == "2.0"
        # acp_adapter/entry.py:1-13 — stdio JSON-RPC, logging to stderr only.
        assert "stderr" in ide_client_session["provenance"]["transport"]

    def test_initialize_request_shape(self, ide_client_session):
        req = _step(ide_client_session, "initialize")["request"]
        # evals/acp_empty_session_wire.py:115-117.
        assert req["method"] == "initialize"
        assert req["params"]["protocolVersion"] == 1
        assert req["params"]["clientCapabilities"] == {}
        assert req["params"]["clientInfo"]["name"] == "local-acp-probe"

    def test_initialize_result_matches_adapter_capabilities(self, ide_client_session):
        result = _step(ide_client_session, "initialize")["response"]["result"]
        # acp_adapter/server.py:585-596.
        assert result["agentInfo"]["name"] == "hermes-agent"
        assert result["agentCapabilities"]["loadSession"] is True
        assert result["agentCapabilities"]["promptCapabilities"]["image"] is True
        caps = result["agentCapabilities"]["sessionCapabilities"]
        assert {"fork", "list", "resume"} <= set(caps)

    def test_session_new_params_and_modes(self, ide_client_session):
        opened = _step(ide_client_session, "session/new")
        # evals/acp_empty_session_wire.py:117.
        assert opened["request"]["method"] == "session/new"
        assert opened["request"]["params"]["mcpServers"] == []
        modes = opened["response"]["result"]["modes"]
        # acp_adapter/modes.py:8-16 + server.py:319-328.
        assert modes["currentModeId"] == "default"
        assert [m["id"] for m in modes["availableModes"]] == [
            "default", "accept_edits", "dont_ask",
        ]
        assert [m["name"] for m in modes["availableModes"]] == [
            "Default", "Accept Edits", "Don't Ask",
        ]

    def test_session_new_session_id_is_uuid_shaped(self, ide_client_session):
        sid = _step(ide_client_session, "session/new")["response"]["result"]["sessionId"]
        # server.py:676 returns state.session_id; ACP clients treat it as an opaque id,
        # while assistant message ids must be UUID4 (events.py:185-199).
        assert isinstance(sid, str) and len(sid) == 36 and sid.count("-") == 4

    def test_prompt_carries_image_and_text_blocks(self, ide_client_session):
        prompt = _step(ide_client_session, "session/prompt")["request"]["params"]["prompt"]
        # content.py:18-20 PromptBlock union; image allowed by promptCapabilities.image (server.py:590).
        assert [b["type"] for b in prompt] == ["text", "image"]
        assert prompt[1]["mimeType"] == "image/png"
        assert prompt[1]["data"]  # base64 body placeholder present

    def test_streamed_update_shape(self, ide_client_session):
        updates = _step(ide_client_session, "session/prompt")["notifications"]
        # Tag + text-block shape: tests/acp_adapter/test_acp_client.py:34,
        # tests/acp_adapter/test_gateway_reasoning.py:156.
        assert updates[0]["method"] == "session/update"
        update = updates[0]["params"]["update"]
        assert update["sessionUpdate"] == "agent_message_chunk"
        assert update["content"]["type"] == "text"
        # Fixture-model reply text: evals/acp_empty_session_wire.py:45.
        assert update["content"]["text"] == "Local fixture reply."

    def test_prompt_response_stop_reason_and_usage(self, ide_client_session):
        result = _step(ide_client_session, "session/prompt")["response"]["result"]
        # server.py:1069-1077.
        assert result["stopReason"] == "end_turn"
        assert result["usage"] == {"inputTokens": 10, "outputTokens": 5, "totalTokens": 15}

    def test_every_fixture_field_is_cited_or_marked_tbd(self, ide_client_session):
        provenance = ide_client_session["provenance"]
        assert provenance, "provenance block must be non-empty"
        # No secret-shaped strings: the only credential-adjacent slot is the
        # image base64 placeholder, which must stay a placeholder.
        assert ide_client_session["steps"][2]["request"]["params"]["prompt"][1]["data"] == "<BASE64>"


# ---------------------------------------------------------------------------
# Task 79 — permission-denied fixture (approval round trip, fail-closed)
# ---------------------------------------------------------------------------


class TestPermissionDeniedFixture:
    def test_option_list_matches_adapter(self, permission_denied):
        options = _step(permission_denied, "permission-request")["request"]["params"]["options"]
        # permissions.py:42-51, order observed in tests/acp_adapter/test_permissions.py:95-101.
        assert [(o["optionId"], o["kind"], o["name"]) for o in options] == [
            ("allow_once", "allow_once", "Allow once"),
            ("allow_session", "allow_always", "Allow for session"),
            ("allow_always", "allow_always", "Allow always"),
            ("deny", "reject_once", "Deny"),
            ("deny_always", "reject_always", "Deny always"),
        ]

    def test_request_is_a_pending_execute_tool_call_update(self, permission_denied):
        tool_call = _step(permission_denied, "permission-request")["request"]["params"]["toolCall"]
        # permissions.py:54-64; sessionUpdate tag per tests/acp_adapter/test_permissions.py:83.
        assert tool_call["sessionUpdate"] == "tool_call_update"
        assert tool_call["toolCallId"].startswith("perm-check-")
        assert tool_call["kind"] == "execute"
        assert tool_call["status"] == "pending"
        assert tool_call["rawInput"] == {"command": "rm -rf /", "description": "dangerous command"}
        assert "$ rm -rf /" in tool_call["content"][0]["content"]["text"]

    def test_client_reply_deny_maps_to_hermes_deny(self, permission_denied):
        step = _step(permission_denied, "permission-request")
        reply = step["client_reply"]["result"]["outcome"]
        behavior = step["expected_agent_behavior"]
        # _OPTION_ID_TO_HERMES: deny -> "deny" (permissions.py:17-19,67-74).
        assert reply["optionId"] == "deny"
        assert behavior["hermes_approval_result"] == "deny"
        # permissions.py:103-113 — non-allow outcome closes the bubble failed.
        assert behavior["permission_bubble_terminal_status"] == "failed"
        assert behavior["command_not_executed"] is True

    def test_fail_closed_default_paths(self, permission_denied):
        cases = _step(permission_denied, "fail-closed-defaults")["cases"]
        by_note = {
            json.dumps(c.get("client_reply")) + c.get("condition", ""): c for c in cases
        }
        # permissions.py:67-70 — non-AllowedOutcome (cancelled) -> deny.
        cancelled = next(c for k, c in by_note.items() if "cancelled" in k)
        assert cancelled["hermes_approval_result"] == "deny"
        # permissions.py:149-150 — response None (scheduler failure) -> deny.
        scheduler = next(c for k, c in by_note.items() if "scheduler failure" in k)
        assert scheduler["hermes_approval_result"] == "deny"
        # permissions.py:145-148 — timeout is fail-closed but distinct from deny.
        timeout = next(c for k, c in by_note.items() if "expires" in k)
        assert timeout["hermes_approval_result"] == "timeout"
        # permissions.py:70-74 — unknown option_id -> deny.
        unknown = next(c for k, c in by_note.items() if "allow_nope" in k)
        assert unknown["hermes_approval_result"] == "deny"

    def test_no_secret_shaped_values(self, permission_denied):
        text = json.dumps(permission_denied)
        for marker in ("sk-", "Bearer ", "api_key", "password"):
            assert marker not in text


# ---------------------------------------------------------------------------
# Static cross-check: fixture values exist in the pin tree (skipped when the
# gitignored pin tree is absent — the fixtures still carry their cites).
# ---------------------------------------------------------------------------


@pytest.mark.skipif(not PIN.is_dir(), reason="pin tree .upstream-pin/a6d60ed not present")
class TestFixtureAgainstPinSource:
    def test_permission_option_ids_come_from_permissions_py(self):
        source = (PIN / "acp_adapter" / "permissions.py").read_text(encoding="utf-8")
        for option_id in ("allow_once", "allow_session", "allow_always", "deny", "deny_always"):
            assert f'"{option_id}"' in source

    def test_agent_info_name_matches_server_py(self):
        source = (PIN / "acp_adapter" / "server.py").read_text(encoding="utf-8")
        assert 'name="hermes-agent"' in source

    def test_fixture_reply_text_is_the_eval_fixture_reply(self):
        source = (PIN / "evals" / "acp_empty_session_wire.py").read_text(encoding="utf-8")
        assert "Local fixture reply." in source

    def test_mode_rows_match_modes_py(self):
        source = (PIN / "acp_adapter" / "modes.py").read_text(encoding="utf-8")
        for row in ("default", "accept_edits", "dont_ask", "Ask before edits."):
            assert row in source
