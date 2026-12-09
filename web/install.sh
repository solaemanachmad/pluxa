#!/usr/bin/env sh
# Pluxa Zero-Config Agent Launcher (Linux / macOS)
set -eu
HUB_URL="__HUB_URL__"
WS_URL="$(printf '%s' "$HUB_URL" | sed 's/^http/ws/')"

DATA_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/pluxa"
BIN_DIR="$DATA_DIR/bin"
mkdir -p "$BIN_DIR"
AGENT_BIN="$BIN_DIR/agent"

OS="$(uname -s)"
ARCH="$(uname -m)"
Q_UPDATE='__UPDATE__'
NEED_INSTALL=0
if [ ! -x "$AGENT_BIN" ] || [ "$Q_UPDATE" = "1" ] || [ "${PLUXA_UPDATE:-0}" = "1" ]; then
    NEED_INSTALL=1
elif [ "$OS" = "Darwin" ] && command -v file >/dev/null 2>&1; then
    case "$(file -b "$AGENT_BIN" 2>/dev/null || true)" in
        *Mach-O*) ;;
        *) NEED_INSTALL=1 ;;
    esac
fi

if [ "$NEED_INSTALL" = "1" ]; then
    if [ "$OS" = "Darwin" ]; then
        case "$ARCH" in
            arm64|aarch64) MAC_URL="$HUB_URL/bin/agent-macos-arm64" ;;
            *) MAC_URL="$HUB_URL/bin/agent-macos-amd64" ;;
        esac
        if curl -fsSL "$MAC_URL" -o "$AGENT_BIN.tmp" 2>/dev/null; then
            mv "$AGENT_BIN.tmp" "$AGENT_BIN"
            chmod +x "$AGENT_BIN"
        else
            rm -f "$AGENT_BIN.tmp"
            if ! command -v cargo >/dev/null 2>&1 || ! command -v git >/dev/null 2>&1; then
                echo "[Pluxa] macOS agent binary is not bundled on this Hub." >&2
                echo "[Pluxa] Install git and Rust (https://rustup.rs) then re-run this command:" >&2
                echo "  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh" >&2
                exit 1
            fi
            SRC_DIR="$DATA_DIR/src"
            REPO_URL="${PLUXA_REPO:-https://github.com/solaemanachmad/pluxa.git}"
            REPO_REF="${PLUXA_REF:-feat/pluxa-integrated-development}"
            echo "[Pluxa] Building macOS Agent from source ($REPO_REF)..."
            if [ -d "$SRC_DIR/.git" ]; then
                git -C "$SRC_DIR" fetch --depth 1 origin "$REPO_REF"
                git -C "$SRC_DIR" checkout -B "$REPO_REF" FETCH_HEAD
            else
                rm -rf "$SRC_DIR"
                git clone --depth 1 --branch "$REPO_REF" "$REPO_URL" "$SRC_DIR"
            fi
            cargo build --release -p agent --manifest-path "$SRC_DIR/Cargo.toml"
            cp "$SRC_DIR/target/release/agent" "$AGENT_BIN"
            chmod +x "$AGENT_BIN"
        fi
    else
        echo "[Pluxa] Downloading Agent binary from $HUB_URL/bin/agent-linux ..."
        curl -fsSL "$HUB_URL/bin/agent-linux" -o "$AGENT_BIN"
        chmod +x "$AGENT_BIN"
    fi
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
