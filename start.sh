#!/bin/sh
set -eu
cd "$(dirname "$0")"
case "${1:-}" in
    "") ;;
    --codex) set -- codex ;;
    *) echo "Usage: ./start.sh [--codex]" >&2; exit 2 ;;
esac
cargo build --release --locked --target-dir target
if [ ! -f "$HOME/.config/ticket-mcp/connection.json" ]; then
    target/release/ticket-mcp init
fi
if [ "$#" -gt 0 ]; then
    sh scripts/deps.sh
    .venv/bin/python -B register.py "$@"
fi
exec target/release/ticket-mcp serve
