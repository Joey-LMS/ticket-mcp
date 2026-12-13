#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
if command -v uv >/dev/null 2>&1; then
    if [ ! -x .venv/bin/python ]; then uv venv --python 3.12 .venv; fi
    uv pip install --python .venv/bin/python -r requirements.txt
else
    if [ ! -x .venv/bin/python ]; then python3 -m venv .venv; fi
    .venv/bin/python -m pip install --disable-pip-version-check -r requirements.txt
fi
