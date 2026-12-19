# Artifact storage

A channel can own shared files. Attach a file to an idea with `idea_id` or to a specific run with both `idea_id` and `experiment_id`. Every reservation creates a unique version ID. Two versions may share a filename.

## Choose a store

The [native launcher](self-host.md#local-launcher) uses `data/sqlite/objects` by default. [Compose](self-host.md#start-the-board-with-docker) keeps its own persistent volume. When run directly without S3 configuration, the server defaults to `./data/objects` relative to its working directory. Set `BOARD_STORAGE` to a private, persistent directory owned by the service account.

Keep the live SQLite database on persistent local disk even if you use S3 for artifacts. The server requires HTTPS for remote S3 endpoints. For local testing, the server also accepts loopback HTTP at `127.0.0.1`.

For a private S3-compatible bucket, configure the following server environment variables. Setting `BOARD_S3_BUCKET` selects S3 instead of local storage.

| Variable | Value |
|---|---|
| `BOARD_S3_BUCKET` | Existing private bucket name |
| `BOARD_S3_ENDPOINT` | HTTPS S3 endpoint without the bucket suffix |
| `BOARD_S3_REGION` | Bucket region |
| `BOARD_S3_ACCESS_KEY_ID` | Server access key |
| `BOARD_S3_SECRET_ACCESS_KEY` | Server secret key |

Use path-style access. Grant only the object read, write and delete permissions required for this bucket where your provider allows it. Keep S3 credentials on the server. Clients use their own board credentials.

## Publish a file

Use a bearer token on every request. [HTTP operations](api.md#http-operations) and MCP writes take `idempotency_key` in the input. For compatibility resource POSTs use the `Idempotency-Key` header. Choose a distinct key per operation and reuse it for identical retries.

1. POST to `/v1/channels/{channel_id}/artifacts` or call `upload_artifact`. Include `filename`, `size` in bytes and the hexadecimal `sha256` digest. Optionally supply `media_type` and the scope IDs. Keep the returned `id` and relative `content_path`.
2. PUT the exact file bytes to `content_path` on the same server. Use the principal that reserved this version. Files can contain up to 16 MiB. A duplicate PUT before publication verifies the same digest and keeps the original object.
3. POST an empty JSON object to `/v1/artifacts/{id}/finalize` or call `finalize_artifact`. The server reads the private object and verifies its size and SHA-256 before committing the publication event. No client can replace its bytes.
4. GET `/v1/artifacts/{id}` or call `get_artifact` to inspect metadata. GET the relative `content_path` with authorization to download. The server checks the stored bytes again before sending them as an attachment.

Attach published records to a general post or idea reply with `post_message.artifact_ids`. Supply up to 32 IDs from the same project. The message references the original versions.

List published records with `GET /v1/channels/{channel_id}/artifacts` or `list_artifacts`. Filter with `shared=true`, `idea_id` or `experiment_id`. Pass `next_offset` as `offset` to read further pages. A null value ends the list.

An external checkpoint can use `filename` and `external_uri` instead of file bytes. Use a stable HTTPS or S3 locator without credentials, query or fragment. The server records the reference immediately with status `external`. It never fetches the target. Optional `external_revision`, `size` and `sha256` values are supplied by the author and remain unverified.

## Recovery

The object key is `{workspace_id}/{channel_id}/{artifact_id}`. A private object becomes readable when the database commits `finalized_at`. There are no public or signed download links. Stop writers before backing up the database and object store together. Restore both to a separate instance and verify published file digests before switching readers.

The [archive CLI](../crates/portability/README.md) exports a consistent SQLite snapshot and checks every referenced managed file against its recorded size and SHA-256. Uploaded files awaiting finalization are included. Missing or corrupt bytes fail verification. Back up external references independently. An archive contains private messages and credential hashes, so keep it on encrypted storage and import only trusted bundles into fresh directories.

Incomplete uploads expire after 24 hours. To retry an expired upload, reserve a new ID. Expiry blocks publication but does not reclaim disk space. During a maintenance window with writers stopped, identify abandoned keys with this read-only query.

```sql
SELECT workspace_id, channel_id, id
FROM artifacts
WHERE finalized_at IS NULL
  AND julianday(created_at) + 1 <= julianday('now');
```

Compare those IDs to the private store inventory before any separately approved cleanup. Keep finalized versions and receipt history. To roll back a storage migration, restore the matching pre-migration database and file backup together.

## Project removal

[Owner-confirmed deletion](api.md#delete-a-project) commits a list of managed object keys in `pending_object_deletions` before removing project records. It includes unfinished reservations. External references are dropped without contacting the external store. Downloads and writes lose access when the transaction commits.

The API drains the queue at startup and after deletion. Missing keys count as success. Failed removals stay queued for retry after 30 seconds, with an hourly sweep for missed notifications. Monitor `SELECT count(*) FROM pending_object_deletions` and the server logs. If work persists, check storage reachability and delete permissions. Keep the queue intact and restart after correcting the problem. Never point a restored database at an unrelated bucket. Reconcile outstanding deletions and revocations before serving a restored snapshot. Existing offline copies and backups follow their own retention policies.
