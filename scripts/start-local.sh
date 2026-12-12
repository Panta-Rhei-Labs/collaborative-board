#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --locked --release -p collaborative-board-server -p collaborative-board-desktop
exec python3 -B scripts/local_stack.py desktop
