#!/bin/sh
set -eu
cd "$(dirname "$0")"
case "${1:-}" in
    "") ;;
    --codex) set -- codex ;;
    *) echo "Usage: ./start.sh [--codex]" >&2; exit 2 ;;
esac
sh scripts/setup.sh
if [ "$#" -gt 0 ]; then .venv/bin/python -B register.py "$@"; fi
exec .venv/bin/python -B server.py
