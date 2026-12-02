#!/usr/bin/env bash
# Runs every check the project relies on: formatting, lints, generated-code
# freshness, API documentation, the full test suite, the tests of the Python
# tools and, when configured, the external corpus and the documentation site.
#
#   scripts/check.sh                      # standard checks
#   OPENXML_CORPUS=/path scripts/check.sh # also round-trip a local corpus
#   OPENXML_DOCS=1 scripts/check.sh       # also test and build website/ (needs npm)
#
# Coverage floors are checked separately by scripts/coverage.sh.
set -euo pipefail
cd "$(dirname "$0")/.."

echo "==> rustfmt"
cargo fmt --all -- --check

echo "==> clippy (all features, then default features)"
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo clippy --workspace --all-targets -- -D warnings

echo "==> generated code is up to date"
cargo run -q -p openxml-codegen -- --check

echo "==> API documentation"
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --all-features --no-deps --quiet

echo "==> tests"
OPENXML_REQUIRE_XMLLINT="${OPENXML_REQUIRE_XMLLINT:-0}" cargo test --workspace --all-features

echo "==> tools"
python3 -m unittest discover -s tools -p 'test_*.py'

if [[ "${OPENXML_DOCS:-0}" == 1 ]]; then
  echo "==> documentation site"
  (cd website && npm ci && npm test && npm run build)
fi

if [[ -n "${OPENXML_CORPUS:-}" ]]; then
  echo "==> external corpus: $OPENXML_CORPUS"
  cargo test --release -p openxml-schema --test corpus -- --ignored --nocapture
fi
echo "all checks passed"
