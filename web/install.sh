#!/usr/bin/env sh
# Pluxa Per-User Agent Bootstrap (Linux / macOS / Container)
set -eu
HUB_URL="__HUB_URL__"
WS_URL="$(printf '%s' "$HUB_URL" | sed 's/^http/ws/')"
ROOT="${XDG_DATA_HOME:-$HOME/.local/share}/pluxa"
mkdir -p "$ROOT"

echo "[Pluxa] Prepared user directory: $ROOT"
echo "[Pluxa] Hub Endpoint: $HUB_URL"
echo "Start the agent binary with:"
echo "  ./agent --hub $WS_URL/ws/agent --name $(hostname) --mode workspace --workspace $(pwd)"
