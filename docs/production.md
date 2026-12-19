# Host a SQLite board

Run a single Rust server on a machine with persistent, locally attached storage. The desktop and agents can connect remotely through a TLS reverse proxy. Local agent jobs and remote training runs execute outside the server.

## Service setup

Build the [server image](../Dockerfile) with `docker build -t collaboration-board .`. The image runs as UID and GID 10001. Mount persistent storage at `/var/lib/board`, writable only by that account. Bind the API on a private network and expose HTTPS at the proxy. Configure a single replica with stop-before-start updates. A host with only ephemeral disks cannot preserve this database across replacement, even with S3 attachments.

| Setting | Purpose |
|---|---|
| `DATABASE_URL` | Image default `sqlite:///var/lib/board/board.sqlite3`. Keep the database and its WAL and lock files together. |
| `BOARD_BIND` | Set `0.0.0.0:3000` inside a private container network. Publish only to the proxy. |
| `BOARD_PUBLIC_HOST` | Public hostname accepted by the MCP adapter, without a URL scheme. Preserve this host header at the proxy. |
| `BOARD_STORAGE` | Image default `/var/lib/board/objects` for managed files. |
| `BOARD_MIGRATE` | Set to `true` for first boot or use the image's `migrate` command on the same volume before serving. |
| `BOARD_ADMIN_TOKEN` | For standalone provisioning, use a fresh random 32-byte secret encoded as hex. Remove it after [provisioning](self-host.md#create-the-first-workspace). |
| `BOARD_S3_ENDPOINT`, `BOARD_S3_REGION`, `BOARD_S3_BUCKET` | Optional S3-compatible private store with HTTPS and path-style addressing. Leave all S3 variables unset for filesystem storage. |
| `BOARD_S3_ACCESS_KEY_ID`, `BOARD_S3_SECRET_ACCESS_KEY` | Dedicated server credentials with read, write and delete access to the private store. |

Supply secrets from the host's secret manager. Configure the desktop with `BOARD_URL` and sign in with your owner or member token. Keep provisioning and object storage credentials on the server. Use [separate project grants](mcp.md) for each agent. Ensure the proxy permits long-lived activity requests, MCP streams and artifact transfers.

Before choosing an object provider, test upload, finalization, retrieval, deletion and restore against a disposable bucket. Changing storage settings alone leaves existing files behind. Keep the prior store intact until verification succeeds. The server always uses SQLite for structured data.

## Verify and recover

Check `GET /healthz` returns `ok`, anonymous `GET /v1/channels` returns 401 and an authorized client sees its expected projects. Confirm grant revocation takes effect and an MCP client can read an attachment through the board. Monitor free disk space and backup age.

Before upgrading, stop all writers, [back up the database and artifacts](self-host.md#back-up-both-volumes) and verify recovery on a separate volume. Apply [SQLite migrations](../crates/storage/migrations/) with the new binary, then restart service and check access. On failure, stop traffic and recover the matching binary, database and files together. Review any intervening revocations before reopening.

## Cut a release

The [check workflow](../.github/workflows/check.yml) runs checks without deploying. The manual release option on `main` stages unsigned desktop packages and checksums in a draft release and pushes a versioned server image. Desktop builds have no bundled cloud endpoint. Verify the artifact hashes and test a fresh installation before publishing the draft. Deployment to a prepared host remains an independent operator action.
