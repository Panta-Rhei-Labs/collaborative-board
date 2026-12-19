# Back up and restore a board

`board-archive` copies the entire SQLite instance and its managed files. This includes
**all workspaces, private messages, identity mappings, credential hashes, access
grants and retry receipts**. Anyone who controls a copy controls its data. Store
the bundle encrypted and restrict access to its parent directory. Back up credentials separately. On Unix the tool creates
directories with mode `0700` and files with mode `0600` before writing sensitive
data. On Windows use a private directory with access restricted by its ACL. A restored database
can accept credentials that were valid at backup time, including credentials
revoked after the snapshot. Review access before reconnecting clients.

## Export

From the repository root, choose a new output path under an existing private
directory. Supply filesystem paths, including the path to the SQLite file.

```sh
cargo build --release --locked --bin board-archive
target/release/board-archive export /srv/live/board.sqlite3 /srv/live/objects /srv/backup/run-01
target/release/board-archive verify /srv/backup/run-01
```

For a server using S3-compatible storage, substitute `--s3` for the object
directory. Set the server's `BOARD_S3_BUCKET`, `BOARD_S3_ENDPOINT` (HTTPS),
`BOARD_S3_REGION`, `BOARD_S3_ACCESS_KEY_ID` and `BOARD_S3_SECRET_ACCESS_KEY`
in the environment. Read access to the referenced objects is sufficient.

SQLite's `VACUUM INTO` takes a consistent snapshot including committed WAL data.
The tool then reads the uploaded and finalized managed objects referenced by
that snapshot, checking each size and SHA-256 digest. Reservations awaiting
upload have no bytes yet. External URLs stay references and require separate
backups. Pause deletions during export. If a referenced object disappears,
export fails rather than silently omitting evidence.

A completed version 1 bundle contains `board.sqlite3`, `objects/` and
`manifest.json`. The manifest records the database SHA-256 and object count.
The database itself contains each expected object key, size and digest.
Checksums detect damage but cannot establish who produced the bundle. Import
only trusted backups from this tool. Never run a server against the bundle.

## Restore

```sh
target/release/board-archive import /srv/backup/run-01 /srv/recovered
```

Import requires a **new** destination. It checks the database digest, SQLite
integrity, foreign keys, object count and every managed file before publishing
`board.sqlite3`. Both operations can leave private partial directories after
failure. Inspect them separately and retry with fresh paths.

When restoring a workspace created by the local launcher, restore its matching
`local-owner.json` from your separate credential backup first. The archive
intentionally omits this plaintext credential. On Linux or macOS, run these
commands from the repository root with the appropriate private paths.

```sh
install -m 600 /private/credentials/local-owner.json /srv/recovered/local-owner.json
BOARD_DATA_DIR=/srv/recovered ./scripts/start-local.sh server
```

For a manually managed installation, start the same server version on the recovered `board.sqlite3` and `objects/`
with S3 variables unset. Verify a known thread, its source links and a downloaded
artifact before switching over. The CLI always restores to local storage. To
resume using S3, copy the restored object tree into a fresh private bucket,
preserve every relative key and verify the copies before connecting. Do not
point the restored server at a live bucket. Its restored deletion queue may
contain historical object removals.
