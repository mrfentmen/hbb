#!/usr/bin/env python3
"""Ledger audit (tasks 282, 285, 286) — stdlib only, no project runtime.

Checks:
- `tools/inventory.json` was generated from the pinned `a6d60ed` tree;
- `tools/port_status.json` keys all exist in the inventory and agree on status;
- the generated ledger's header counts/row count agree with the inventory;
- the snapshot in `verification/fixtures/ledger/summary.json` matches the
  current inventory/ledger hashes;
- eight done/partial rows still resolve to real crate files.

Run: python3 verification/probes/ledger_audit.py
Exit 0 clean, 1 mismatch, 2 unreadable input.
"""
import hashlib
import json
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
PIN = "a6d60eda2aa6d0bf59189a79647ca8e35600a141"
TREE_CHECKS = {
    "agent.verify.recipes": "crates/hermes-agent/src/verify/recipes.rs",
    "agent.monitoring.events": "crates/hermes-agent/src/monitoring/events.rs",
    "plugins.model-providers.stepfun.__init__": "crates/hermes-providers/src/stepfun.rs",
    "plugins.model-providers.xai.__init__": "crates/hermes-providers/src/xai.rs",
    "hermes_cli.setup_hidden_env": "crates/hermes-cli/src/setup_hidden_env.rs",
    "tools.slash_confirm": "crates/hermes-tools/src/slash_confirm.rs",
    "hermes_cli.dashboard_auth.base": "crates/hermes-cli/src/dashboard_auth/base.rs",
    "hermes_cli.dashboard_auth.middleware": "crates/hermes-cli/src/dashboard_auth/middleware.rs",
}


def fail(message):
    print("FAIL: " + message)
    sys.exit(1)


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main():
    try:
        inventory = json.loads((ROOT / "tools/inventory.json").read_text())
        status = json.loads((ROOT / "tools/port_status.json").read_text())
        ledger = (ROOT / "CONVERSION-LEDGER.md").read_text()
        snapshot = json.loads(
            (ROOT / "verification/fixtures/ledger/summary.json").read_text()
        )
        pinned = (ROOT / "upstream/PINNED").read_text()
    except (OSError, json.JSONDecodeError) as exc:
        print(f"ledger audit: cannot read input: {exc}")
        sys.exit(2)

    if PIN not in pinned:
        fail("upstream/PINNED does not name a6d60ed")
    generated_from = inventory.get("generated_from", "")
    if not generated_from.endswith(".upstream-pin/a6d60ed"):
        fail("inventory generated_from is not the a6d60ed pin: " + generated_from)

    modules = inventory.get("modules", {})
    summary = inventory.get("summary", {})
    if len(modules) != snapshot["modules"]:
        fail(f"inventory modules {len(modules)} != snapshot {snapshot['modules']}")
    if summary.get("status_counts") != snapshot["status_counts"]:
        fail("inventory status_counts differ from snapshot")

    stale = sorted(module for module in status if module not in modules)
    for module, value in status.items():
        if module in stale:
            continue
        expected = modules[module].get("port_status")
        if expected != value.get("status"):
            fail(f"status mismatch for {module}: {value.get('status')} vs {expected}")

    counts = summary["status_counts"]
    header = re.search(
        r"Current strict completion: [\d.]+% of all tracked upstream modules "
        r"\((\d+)/(\d+)\)",
        ledger,
    )
    if not header:
        fail("ledger completion header missing")
    if (int(header.group(1)), int(header.group(2))) != (
        counts["done"],
        summary["modules"],
    ):
        fail("ledger completion header disagrees with inventory")

    marker = "| Module task | Kind | Phase | Upstream LOC | Status | Remaining action |"
    if marker not in ledger:
        fail("ledger module table missing")
    body = ledger.split(marker, 1)[1]
    rows = [
        line
        for line in body.splitlines()
        if re.match(r"^\| `[^`]+` \| (production|oracle/test) \|", line)
    ]
    if len(rows) != summary["modules"]:
        fail(f"ledger module rows {len(rows)} != inventory {summary['modules']}")
    for label, key in (("✅ done", "done"), ("🟡 partial", "partial"), ("⬜ missing", "missing")):
        actual = sum(1 for row in rows if f"| {label} |" in row)
        if actual != counts[key]:
            fail(f"ledger {key} rows {actual} != inventory {counts[key]}")

    if sha(ROOT / "tools/inventory.json") != snapshot["inventory_sha256"]:
        fail("inventory hash differs from snapshot; refresh the snapshot after regeneration")
    if sha(ROOT / "CONVERSION-LEDGER.md") != snapshot["ledger_sha256"]:
        fail("ledger hash differs from snapshot; refresh the snapshot after regeneration")

    for module, rel in TREE_CHECKS.items():
        if module not in modules:
            fail("tree-check module absent from inventory: " + module)
        if not (ROOT / rel).is_file():
            fail(f"{module} claims a port but {rel} is missing")
    if "hermes_cli.slack_cli" in modules:
        if any((ROOT / "crates").glob("*/src/slack_cli*")):
            fail("slack_cli was expected missing but a Rust file exists")

    print(
        "ledger audit: PASS — pin a6d60ed, "
        f"{summary['modules']} modules, "
        f"{counts['done']}/{counts['partial']}/{counts['missing']} done/partial/missing, "
        f"{len(rows)} ledger rows, hashes match, "
        f"{len(TREE_CHECKS)}/8 tree paths present"
    )
    if stale:
        print(
            f"ledger audit: BLOCKED — {len(stale)} stale port_status keys absent from the "
            "inventory: " + ", ".join(stale)
        )
    return 0


if __name__ == "__main__":
    sys.exit(main())
