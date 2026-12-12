# Run Collaborative Board on one machine

Use Docker with Compose v2 or newer, a POSIX shell, OpenSSL and curl. On Windows, run these commands in WSL with Docker Desktop integration. The first build downloads public images and Rust crates. The running stack needs no cloud account.

## Local launcher

For Supabase Auth and Storage, follow the [local Supabase guide](../supabase/README.md). The instructions below cover the standalone Compose installation. Install Bash, jq and stable Rust in addition to the server prerequisites.

Use [the standalone launcher](../scripts/start-standalone.sh) for a single local workspace. It creates an owner named Owner and keeps the login in `data/local-owner.json`. This file grants owner access. Anyone who can run the launcher under your account can reopen the workspace after sign-out.

If provisioning stops partway through, inspect `data/provisioning/result.json` privately before trying again. A successful response contains a token and principal ID. Preserve the response as `data/local-owner.json` and remove the empty provisioning directory. A lost response can leave an owner without a recoverable token. Verify the database before provisioning again.

Use the manual steps below for multiple workspaces or a separately managed client.

## Start the board

From the checkout root, generate credentials **once**. Keep the resulting `.env` private. The script refuses to overwrite an existing file. If you supply your own values, use three different random 32-byte values encoded as hex in `BOARD_DB_PASSWORD`, `BOARD_APP_PASSWORD` and `BOARD_ADMIN_TOKEN`.

```sh
sh scripts/init-env.sh
docker compose up --build -d
docker compose ps -a
curl --fail --retry 5 --retry-connrefused http://127.0.0.1:3000/healthz
```

Expect the `migrate` and `grants` jobs to exit with code zero. The `db` and `server` services stay running. The health response is `ok`. Set `BOARD_PORT` in `.env` to change the local port.

Only the API port is published, on loopback. The server runs as user 10001 with a read-only root filesystem and stores files in the `objects` volume. The `database` volume holds PostgreSQL 17. The runtime role cannot create schema objects or read migration history. Docker operators can inspect service environment variables. Use this configuration on a trusted host.

## Create the first workspace

The administration token can create workspaces. Keep it out of clients. The following command uses the token from the generated `.env` and saves the owner's separate bearer credential in a private temporary directory. Use the configured port if you changed it.

```sh
credentials=$(mktemp -d)
awk -F= '/^BOARD_ADMIN_TOKEN=/ {print "Authorization: Bearer " $2}' .env |
  curl --fail --header @- --json '{"name":"Lab","owner":"Researcher"}' \
    http://127.0.0.1:3000/v1/workspaces --output "$credentials/owner.json"
printf 'Owner credential file: %s\n' "$credentials/owner.json"
```

Save the `token` field in a password manager and use it to sign in to the desktop. Issue separate credentials to other people and agents. Protect the temporary file until you remove it.

Use `docker compose stop` to pause the stack. Run `docker compose up -d` to resume. Back up before upgrading and rebuild with `docker compose up --build -d`. Removing volumes discards your data.

## Back up both volumes

Use a private directory outside the checkout. Quiesce the server first so database records and objects describe the same point in time. The example assumes only this service writes to the board. These commands run in a subshell that restarts the server on exit.

```sh
backup=$(mktemp -d "$HOME/board-backup.XXXXXXXX")
(
  set -eu
  umask 077
  docker compose stop server
  trap 'docker compose start server' EXIT
  docker compose exec -T db pg_dump -U postgres -d board -n board -Fc > "$backup/board.dump"
  docker compose run --rm -T --no-deps --entrypoint tar server \
    -C /var/lib/board -cf - . > "$backup/objects.tar"
  git rev-parse HEAD > "$backup/revision"
  (cd "$backup" && openssl dgst -sha256 board.dump objects.tar revision > checksums)
)
```

Check that every command succeeded. Store the backup in encrypted storage. Preserve client credentials separately. External references require separate backups of the referenced files.

## Restore into a fresh project

Use a trusted backup and a clean checkout at the recorded revision. Set `backup` to the backup directory. If the checkout lacks a private `.env`, generate one as above. Choose an unused Compose project name and local port. Reusing an existing project's volumes could mix two boards.

```sh
(
  set -eu
  (cd "$backup" && openssl dgst -sha256 board.dump objects.tar revision | diff checksums -)
  export COMPOSE_PROJECT_NAME="board-restore-$(openssl rand -hex 6)"
  export BOARD_PORT=13000
  printf 'Restore project: %s\n' "$COMPOSE_PROJECT_NAME"
  docker compose up -d --wait db
  docker compose exec -T db pg_restore -U postgres -d board \
    --single-transaction --no-owner --no-acl < "$backup/board.dump"
  docker compose build server
  docker compose run --rm -T --no-deps --entrypoint tar server \
    -C /var/lib/board -xf - < "$backup/objects.tar"
  docker compose up --build -d
  curl --fail --retry 5 --retry-connrefused http://127.0.0.1:13000/healthz
)
```

Use the original owner's credential to compare channels, parent links and trial counts. Download a restored file and compare `openssl dgst -sha256` with its recorded digest. Keep the source intact until both checks pass. Use `docker compose -p <restore-project> stop` to stop the restored copy.
