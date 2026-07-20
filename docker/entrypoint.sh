#!/bin/sh
set -e

# Select the MCP transport. Valid values: stdio, sse.
TRANSPORT="${TRANSPORT:-stdio}"
PORT="${PORT:-3000}"
HOST="${HOST:-}"

# Default bind address based on ALLOW_REMOTE when HOST is not explicitly set.
if [ -z "$HOST" ]; then
    if [ "$ALLOW_REMOTE" = "true" ]; then
        HOST="0.0.0.0"
    else
        HOST="127.0.0.1"
    fi
fi

ALLOW_REMOTE_FLAG=""
if [ "$ALLOW_REMOTE" = "true" ]; then
    ALLOW_REMOTE_FLAG="--allow-remote"
fi

case "$TRANSPORT" in
    stdio)
        exec /usr/local/bin/tauri-app-verify --transport stdio
        ;;
    sse)
        exec /usr/local/bin/tauri-app-verify --transport sse --port "$PORT" --host "$HOST" $ALLOW_REMOTE_FLAG
        ;;
    *)
        echo "Unknown transport: $TRANSPORT. Use 'stdio' or 'sse'." >&2
        exit 1
        ;;
esac
