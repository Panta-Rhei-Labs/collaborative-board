#!/usr/bin/env bash
# Single-user launcher for a local checkout. The server stays up when the UI closes.
set -euo pipefail
umask 077
cd "$(dirname "$0")/.."
for tool in cargo docker openssl curl jq; do
  command -v "$tool" >/dev/null || { echo "Install $tool before starting the board." >&2; exit 1; }
done
docker compose version >/dev/null
if [[ -n ${DOCKER_CONTEXT:-} || -z ${DOCKER_HOST:-} ]]; then
  endpoint=$(docker context inspect "$(docker context show)" --format '{{.Endpoints.docker.Host}}')
else
  endpoint=$DOCKER_HOST
fi
case "$endpoint" in
  unix:///*|npipe:///*) ;;
  *) echo 'A local Docker socket is required.' >&2; exit 1 ;;
esac
# Pin the verified daemon even if the default context changes during the build.
unset DOCKER_CONTEXT
export DOCKER_HOST="$endpoint"
for path in .env data data/local-owner.json data/provisioning; do
  if [[ -L $path ]]; then echo "Refusing a symbolic link at $path." >&2; exit 1; fi
done
if [[ -e data/provisioning ]]; then
  echo 'Inspect data/provisioning before creating another workspace.' >&2
  exit 1
fi
unset BOARD_SUPABASE_URL BOARD_SUPABASE_PUBLISHABLE_KEY
unset BOARD_ADMIN_TOKEN BOARD_DB_PASSWORD BOARD_APP_PASSWORD BOARD_TOKEN BOARD_URL
cargo build --release --locked -p collaborative-board-desktop

if [[ ! -e .env ]]; then sh scripts/init-env.sh; fi
docker compose --env-file .env -f compose.yaml up --build -d
address=$(docker compose --env-file .env -f compose.yaml port server 3000)
[[ "$address" =~ ^127\.0\.0\.1:[0-9]+$ ]] || { echo 'Expected a loopback server port.' >&2; exit 1; }
export BOARD_URL="http://$address"
local_curl() {
  curl -q --silent --show-error --fail --noproxy '*' --connect-timeout 3 --max-time 10 "$@"
}
local_curl --retry 5 --retry-connrefused "$BOARD_URL/healthz" >/dev/null
mkdir -p data
owner=data/local-owner.json
if [[ ! -e "$owner" ]]; then
  # A failed response may follow a committed creation. Leave a marker for recovery.
  mkdir data/provisioning
  awk -F= '/^BOARD_ADMIN_TOKEN=/ {print "Authorization: Bearer " $2}' .env |
    local_curl --header @- --json '{"name":"Local board","owner":"Owner"}' \
      "$BOARD_URL/v1/workspaces" --output data/provisioning/result.json
  jq -e '.token | type == "string" and startswith("cb_")' data/provisioning/result.json >/dev/null
  mv data/provisioning/result.json "$owner"
  rmdir data/provisioning
fi
BOARD_TOKEN=$(jq -er '.token | select(type == "string" and startswith("cb_"))' "$owner")
export BOARD_TOKEN
exec "${CARGO_TARGET_DIR:-target}/release/collaborative-board-desktop"
