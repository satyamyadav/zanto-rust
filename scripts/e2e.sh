#!/usr/bin/env bash
# Drive the real desktop app like a user, on macOS (docs/test/testing.md).
#   scripts/e2e.sh                       with the scripted model of the test
#   scripts/e2e.sh --model qwen3.5:9b    with a model of the local Ollama: records, judges nothing
# The app gets an empty data folder of its own; screenshots and logs go to .zanto/e2e/.
set -euo pipefail
cd "$(dirname "$0")/.."
root=$PWD

model=
if [ "${1:-}" = --model ] && [ -n "${2:-}" ]; then
  model=$2
elif [ $# -gt 0 ]; then
  echo "usage: scripts/e2e.sh [--model <name>]" >&2
  exit 2
fi

# Its own number, so that the app can't meet a running zanto (as in scripts/dev.sh).
n=$((40000 + $(pwd -P | cksum | cut -d' ' -f1) % 9000))
evidence=$root/.zanto/e2e/$(date +%Y-%m-%d-%H%M%S)
data=$(mktemp -d)
trap 'rm -rf "$data"' EXIT
mkdir -p "$evidence"

cd crates/zanto-desktop
pnpm install --frozen-lockfile >/dev/null
# Without these a build could take the user's folder along.
unset ZANTO_HOME ZANTO_DB ZANTO_RELEASE
# A real .app, debug, with the test server built in.
pnpm tauri build --debug --bundles app --features e2e --config \
  "{\"identifier\":\"com.lazy.zanto.e2e$n\",\"productName\":\"zanto e2e\"}" >"$evidence/build.log" 2>&1 ||
  { tail -30 "$evidence/build.log"; exit 1; }

echo "Screenshots and logs: $evidence"
ZANTO_HOME=$data \
  E2E_APP="$root/target/debug/bundle/macos/zanto e2e.app/Contents/MacOS/zanto-desktop" \
  E2E_EVIDENCE=$evidence E2E_MODEL=$model \
  pnpm exec wdio run tests/e2e/wdio.conf.js
