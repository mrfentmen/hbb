#!/usr/bin/env bash
# Regenerate the inventory ledger from the pinned upstream clone.
set -euo pipefail
# Default to the local, gitignored export of the pin in upstream/PINNED.
UPSTREAM="${HERMES_UPSTREAM:-.upstream-pin/a6d60ed}"
cd "$(dirname "$0")/.."
python3 tools/inventory.py "$UPSTREAM" --out tools/inventory.json
