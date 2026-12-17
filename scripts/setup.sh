#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
cargo build --release --locked --target-dir target
sh scripts/deps.sh
target/release/ticket-mcp init
