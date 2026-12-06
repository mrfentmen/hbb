#!/bin/sh
# Hermes lane gate runner (task #91). Runs every gate the Hermes lane owns
# or depends on, in one command, for CI or the release owner.
#
# NOT run by the authoring agent (RULES §0.1, agent execution disabled).
# Usage: ./verification/run_gates.sh
set -eu

cd "$(dirname "$0")/.."

echo "== cargo fmt --check"
cargo fmt --check

echo "== cargo clippy --all-targets -- -D warnings"
cargo clippy --all-targets -- -D warnings

echo "== cargo test --workspace"
cargo test --workspace --no-fail-fast -- --test-threads=1

echo "== xtask docs"
cargo run -q -p xtask -- docs

echo "== xtask scan-secrets"
cargo run -q -p xtask -- scan-secrets

echo "== xtask scan-no-mock"
cargo run -q -p xtask -- scan-no-mock

echo "== xtask oracle-scan"
cargo run -q -p xtask -- oracle-scan

echo "== hermes gate summary"
echo "hermes task checkboxes vs verification evidence:"
awk '/^## H[0-9]/{pkg=$0} /^- \[ \]/{print "OPEN  " pkg " :: " $0} /^- \[x\]/{n++} END{print "checked: " n}' agents/hermes.md
