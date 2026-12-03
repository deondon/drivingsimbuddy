#!/usr/bin/env bash
# Build the Arcade: Rust tests, wasm → dist/ (a complete static site), JS tests.
#   ./build.sh              # build + tests
#   DS_E2E=1 ./build.sh     # also the headless-Chromium tests (needs bun)
set -euo pipefail
cd "$(dirname "$0")"

(cd sim && cargo test --release --quiet && cargo build --release --quiet --target wasm32-unknown-unknown)

rm -rf dist
mkdir -p dist
cp -R web/. dist/
cp sim/target/wasm32-unknown-unknown/release/drivesim.wasm dist/sim-arcade.wasm
touch dist/.nojekyll # GitHub Pages: serve files as they are

# Syntax-check every page script (a typo would otherwise only show in the browser).
for f in web/*.js; do
  cp "$f" "${TMPDIR:-/tmp}/ds-syntax-check.mjs" && node --check "${TMPDIR:-/tmp}/ds-syntax-check.mjs" || { echo "syntax error in $f"; exit 1; }
done
for t in js_test/*.test.cjs; do node "$t"; done

if [ "${DS_E2E:-}" = 1 ]; then (cd js_test/e2e && bun install --frozen-lockfile && DS_DIST=../../dist bun run.ts); fi
echo "✅ dist/ ready · $(find dist -type f | wc -l | tr -d ' ') files"
