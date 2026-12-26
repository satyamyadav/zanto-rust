#!/usr/bin/env bash
# Start the desktop app with its own data, never the real one.
#   ZANTO_HOME=<folder> scripts/dev.sh    use another folder
#   scripts/dev.sh build                  build an app that always uses that folder
set -euo pipefail
cd "$(dirname "$0")/.."
export ZANTO_HOME="${ZANTO_HOME:-$PWD/.zanto/dev-data}"
case "$ZANTO_HOME" in /*) ;; *) ZANTO_HOME="$PWD/$ZANTO_HOME" ;; esac
mkdir -p "$ZANTO_HOME"
# Its own number: two copies of the repo can run side by side, and the window's stored
# settings are kept apart from the real app.
n=$((40000 + $(pwd -P | cksum | cut -d' ' -f1) % 9000))
export ZANTO_DEV_PORT=$n
echo "Data folder: $ZANTO_HOME"
cd crates/zanto-desktop
exec pnpm tauri "${1:-dev}" --config \
  "{\"identifier\":\"com.lazy.zanto.dev$n\",\"productName\":\"zanto dev\",\"build\":{\"devUrl\":\"http://localhost:$n\"}}"
