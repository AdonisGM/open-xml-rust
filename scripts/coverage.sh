#!/usr/bin/env bash
# Measures line coverage per crate and enforces the floors in
# tools/coverage-floors.json. Generated schema code is reported on its own
# line but not gated (see tools/coverage_gate.py). Needs cargo-llvm-cov:
#
#   rustup component add llvm-tools-preview && cargo install cargo-llvm-cov
#
#   scripts/coverage.sh            # measure and check the floors
#   scripts/coverage.sh --update   # measure and raise the floors (never lowers them)
#   scripts/coverage.sh --html     # also write target/llvm-cov/html/index.html
set -euo pipefail
cd "$(dirname "$0")/.."

mode=check
html=0
for arg in "$@"; do
  case "$arg" in
    --update) mode=update ;;
    --html) html=1 ;;
    *) echo "unknown argument: $arg" >&2; exit 2 ;;
  esac
done

report=target/coverage.json
cargo llvm-cov --workspace --all-features --json --summary-only --output-path "$report"
if [[ $html == 1 ]]; then
  # The HTML report leaves out the 200k+ generated lines to stay usable.
  cargo llvm-cov report --ignore-filename-regex '/generated/' --html
  echo "HTML report: target/llvm-cov/html/index.html"
fi
python3 tools/coverage_gate.py "$mode" "$report" tools/coverage-floors.json
