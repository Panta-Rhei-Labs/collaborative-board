#!/usr/bin/env bash
# Exercise both transports on an isolated SQLite database and local object store.
set -euo pipefail
cd "$(dirname "$0")/.."
umask 077
unset BOARD_S3_BUCKET BOARD_S3_ENDPOINT BOARD_S3_REGION BOARD_S3_ACCESS_KEY_ID BOARD_S3_SECRET_ACCESS_KEY BOARD_MIGRATE
dir=$(mktemp -d)
cleanup() {
  if [[ -n ${pid:-} ]]; then
    kill -INT "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
  fi
  rm -rf -- "$dir"
}
trap cleanup EXIT
export DATABASE_URL="sqlite://$dir/board.sqlite3"
BOARD_ADMIN_TOKEN=$(openssl rand -hex 32)
export BOARD_ADMIN_TOKEN
export BOARD_BIND=127.0.0.1:0 BOARD_STORAGE="$dir/objects"
export BOARD_PUBLIC_HOST=board.example.invalid
server="${CARGO_TARGET_DIR:-target}/debug/collaborative-board-server"
"$server" migrate
"$server" 2>"$dir/server.log" &
pid=$!
for _ in {1..60}; do
  if grep -q "Listening on" "$dir/server.log"; then break; fi
  kill -0 "$pid" 2>/dev/null || break
  sleep .2
done
BOARD_URL=$(awk '/Listening on/ { print $3; exit }' "$dir/server.log")
export BOARD_URL
if [[ -z $BOARD_URL ]]; then cat "$dir/server.log"; exit 1; fi
python3 -B tests/acceptance.py "$@" || { cat "$dir/server.log"; exit 1; }
if [[ $# == 0 || "$*" == "--stage all" ]]; then
  python3 -B tests/social.py || { cat "$dir/server.log"; exit 1; }
  python3 -B tests/research_sqlite.py || { cat "$dir/server.log"; exit 1; }
  python3 -B tests/slow_storage.py "$server"
  python3 -B tests/launcher.py
fi
