"""Gateway fixture compatibility tests (H4 task 48).

Asserts every fixture in ``verification/fixtures/gateway/`` against the pinned
OpenRPC contract: every request method exists, every required schema field is
present, every enum-typed field holds a contract value, and the -32601
negative case matches the contract's rejection text.

Contract source: ``.upstream-pin/a6d60ed/apps/shared/src/gateway-contract.openrpc.json``
(OpenRPC 1.3.2, 265 methods, 922 schemas).

Run (deferred — agent execution disabled, repo RULES.md §0.1):

    HBB_ORACLE_PYTHON=<venv>/bin/python -m pytest verification/oracle/test_gateway_fixtures.py -v
"""

from __future__ import annotations

import json
from pathlib import Path

import pytest

# --- contract location ------------------------------------------------------

PIN = "a6d60ed"
CONTRACT_CANDIDATES = (
    Path(".upstream-pin") / PIN / "apps/shared/src/gateway-contract.openrpc.json",
    # the pin dir lives in the main checkout, not per-worktree; sibling fallback
    Path.home() / "Desktop" / "hermes but better" / ".upstream-pin" / PIN
    / "apps/shared/src/gateway-contract.openrpc.json",
)

FIXTURE_DIR = Path(__file__).resolve().parents[1] / "fixtures" / "gateway"

_CONTRACT: dict | None = None


def _contract() -> dict:
    global _CONTRACT
    if _CONTRACT is None:
        found: dict | None = None
        for cand in CONTRACT_CANDIDATES:
            if cand.is_file():
                found = json.loads(cand.read_text())
                break
        if found is None:
            pytest.skip(
                f"OpenRPC contract not found (pin {PIN}); "
                "fixtures unverifiable without the pinned upstream tree"
            )
        _CONTRACT = found
    return _CONTRACT


def _methods() -> dict[str, dict]:
    return {m["name"]: m for m in _contract()["methods"]}


def _schema(ref: str) -> dict:
    return _contract()["components"]["schemas"][ref.split("/")[-1]]


def _deref(schema: dict) -> dict:
    """Resolve one level of anyOf to a concrete object schema, if present."""
    if "anyOf" in schema:
        for variant in schema["anyOf"]:
            if "properties" in variant:
                return variant
    return schema


def _fixtures() -> list[tuple[Path, dict]]:
    files = sorted(FIXTURE_DIR.glob("*.json"))
    assert files, f"no gateway fixtures found in {FIXTURE_DIR}"
    cases: list[tuple[Path, dict]] = []
    for path in files:
        data = json.loads(path.read_text())
        for case in data.get("cases", []):
            cases.append((path, case))
        if "request" in data and "response" in data:
            cases.append((path, data))
    assert cases, f"no fixture cases found in {FIXTURE_DIR}"
    return cases


def _ids(value) -> str:
    return value.name if isinstance(value, Path) else str(value)


# --- method-name contract ---------------------------------------------------


@pytest.mark.parametrize("path,case", _fixtures(), ids=_ids)
def test_request_method_exists(path, case):
    """Every fixture request method is in the contract's method list."""
    if "method" not in case.get("request", {}):
        pytest.skip("not a request case")
    method = case["request"]["method"]
    assert method in _methods(), f"{path.name}: {method} not in contract"


# --- required-field contracts -----------------------------------------------


@pytest.mark.parametrize("path,case", _fixtures(), ids=_ids)
def test_required_result_fields(path, case):
    """Fixture results carry the schema-required fields for their method."""
    result = (case.get("response") or {}).get("result")
    if result is None or "method" not in case.get("request", {}):
        pytest.skip("not a method response")
    method = case["request"]["method"]
    entry = _methods().get(method)
    if entry is None:
        pytest.skip(f"{method} not in contract (covered by test_request_method_exists)")
    ref = entry.get("result", {}).get("schema", {}).get("$ref")
    if not ref:
        pytest.skip(f"{method}: result schema is not a $ref")
    schema = _deref(_schema(ref))
    required = schema.get("required", [])
    assert required, f"{method}: contract lists no required result fields"
    for field in required:
        assert field in result, f"{path.name}/{method}: missing {field}"
    # enum-typed fields hold contract values
    for field in required:
        variant = _deref(_schema(ref)).get("properties", {}).get(field, {})
        if "enum" in variant:
            assert result[field] in variant["enum"], (
                f"{path.name}/{method}: {field}={result[field]!r} not in enum"
            )


def test_approval_choices_end_with_deny():
    """server.py:639: every approval choices list ends with the deny default."""
    data = json.loads((FIXTURE_DIR / "approval.json").read_text())
    for case in data.get("cases", []):
        for approval in (case.get("response") or {}).get("result", {}).get("approvals", []):
            choices = approval.get("choices")
            if choices:
                assert choices[-1] == "deny", f"choices must end with deny: {choices}"


# --- negative case: unknown method -------------------------------------------


def test_unknown_method_rejection():
    """Unknown method gets -32601 with the contract's rejection text shape."""
    data = json.loads((FIXTURE_DIR / "unknown_method.json").read_text())
    assert data["response"]["error"]["code"] == -32601
    message = data["response"]["error"]["message"]
    requested = data["request"]["method"]
    assert message.startswith(f"unknown method: {requested}")
    assert message.endswith("not available on this Hermes backend")


def test_known_method_not_rejected():
    """Sanity: the rejection fixture's method is genuinely not in the contract."""
    data = json.loads((FIXTURE_DIR / "unknown_method.json").read_text())
    assert data["request"]["method"] not in _methods()
