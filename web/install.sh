#!/usr/bin/env sh
# Pluxa Zero-Config Agent Launcher (Linux / macOS)
set -eu
HUB_URL="__HUB_URL__"
WS_URL="$(printf '%s' "$HUB_URL" | sed 's/^http/ws/')"

BIN_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/pluxa/bin"
mkdir -p "$BIN_DIR"
AGENT_BIN="$BIN_DIR/agent"

Q_UPDATE='__UPDATE__'
if [ ! -x "$AGENT_BIN" ] || [ "$Q_UPDATE" = "1" ] || [ "${PLUXA_UPDATE:-0}" = "1" ]; then
    echo "[Pluxa] Downloading Agent binary from $HUB_URL/bin/agent-linux ..."
    curl -fsSL "$HUB_URL/bin/agent-linux" -o "$AGENT_BIN"
    chmod +x "$AGENT_BIN"
fi

Q_NAME='__NAME__'
Q_MODE='__MODE__'
Q_DIR='__DIR__'
Q_EPHEMERAL='__EPHEMERAL__'

DEVICE_NAME="${Q_NAME:-${PLUXA_NAME:-$(hostname)}}"
MODE="${Q_MODE:-${PLUXA_MODE:-workspace}}"
WORK_DIR="${Q_DIR:-${PLUXA_DIR:-$HOME/pluxa-workspace}}"
mkdir -p "$WORK_DIR"

echo "[Pluxa] Starting agent '$DEVICE_NAME' (mode: $MODE, dir: $WORK_DIR)..."
if [ "$Q_EPHEMERAL" = "1" ] || [ "${PLUXA_EPHEMERAL:-0}" = "1" ]; then
    exec "$AGENT_BIN" --hub "$WS_URL/ws/agent" --name "$DEVICE_NAME" --mode "$MODE" --workspace "$WORK_DIR" --ephemeral
else
    exec "$AGENT_BIN" --hub "$WS_URL/ws/agent" --name "$DEVICE_NAME" --mode "$MODE" --workspace "$WORK_DIR"
fi
