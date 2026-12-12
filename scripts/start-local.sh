#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

usage() {
  echo "Usage: $0 [server|desktop]"
  echo "  server   Run local Supabase and the Rust API until Ctrl+C"
  echo "  desktop  Attach a desktop to a running local server"
  echo "  No arguments start both and stop the API when the desktop closes"
}

if (( $# > 1 )); then usage >&2; exit 2; fi
mode=${1-combined}
case "$mode" in
  server) packages=(-p collaborative-board-server) ;;
  desktop) packages=(-p collaborative-board-desktop) ;;
  combined) packages=(-p collaborative-board-server -p collaborative-board-desktop) ;;
  -h|--help) usage; exit 0 ;;
  *) usage >&2; exit 2 ;;
esac

cargo build --locked --release "${packages[@]}"
exec python3 -B scripts/local_stack.py "$mode"
