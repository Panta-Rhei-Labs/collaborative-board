#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --locked -p collaborative-board-server
exec python3 -B scripts/local_stack.py test
