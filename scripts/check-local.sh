#!/usr/bin/env bash
# Launch an isolated PostgreSQL cluster with no persistent volumes.
set -euo pipefail
cd "$(dirname "$0")/.."
umask 077
unset BOARD_SUPABASE_URL BOARD_SUPABASE_PUBLISHABLE_KEY
unset BOARD_S3_BUCKET BOARD_S3_ENDPOINT BOARD_S3_REGION BOARD_S3_ACCESS_KEY_ID BOARD_S3_SECRET_ACCESS_KEY BOARD_MIGRATE
dir=$(mktemp -d)
export POSTGRES_PASSWORD=$(openssl rand -hex 24)
container=$(docker run --rm -d --tmpfs /var/lib/postgresql/data -e POSTGRES_PASSWORD -p 127.0.0.1::5432 postgres:17-alpine)
cleanup() {
  if [[ -n ${pid:-} ]]; then
    kill "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
  fi
  docker stop -t 2 "$container" >/dev/null
  rm -rf -- "$dir"
}
trap cleanup EXIT
port=$(docker port "$container" 5432/tcp | cut -d: -f2)
export DATABASE_URL="postgres://postgres:$POSTGRES_PASSWORD@127.0.0.1:$port/postgres"
export BOARD_ADMIN_TOKEN=$(openssl rand -hex 32)
export BOARD_BIND=127.0.0.1:0 BOARD_STORAGE="$dir/objects"
export RAILWAY_PUBLIC_DOMAIN=board.example.invalid
for _ in {1..60}; do
  if docker exec "$container" pg_isready -h 127.0.0.1 -U postgres >/dev/null; then break; fi
  sleep .5
done
server="${CARGO_TARGET_DIR:-target}/debug/collaborative-board-server"
"$server" migrate
"$server" 2>"$dir/server.log" &
pid=$!
for _ in {1..60}; do
  if grep -q "Listening on" "$dir/server.log"; then break; fi
  sleep .2
done
export BOARD_URL=$(awk '/Listening on/ { print $3; exit }' "$dir/server.log")
if [[ -z $BOARD_URL ]]; then cat "$dir/server.log"; exit 1; fi
python3 "${BOARD_TEST_SCRIPT:-tests/acceptance.py}" "$@" || { cat "$dir/server.log"; exit 1; }
