#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
sh scripts/deps.sh
.venv/bin/python -B init.py
