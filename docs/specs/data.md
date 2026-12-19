# Data integrity and access

The [MVP](mvp.md) stores durable data in a SQLite database on the server’s local disk. The [SQLite migrations](../../crates/storage/migrations/) define the schema.

## Ownership

| Record | Owner and constraints |
|---|---|
| Workspace | One personal or group boundary. Active membership determines visibility. |
| Principal | Distinct human or external agent identity. The server stores a hash of each owner, member or agent token. Owners revoke member and agent credentials. |
| Channel | One project in one workspace. Name unique within that workspace. Owns shared context, decisions, messages and files. |
| Idea | One channel, one thread identity, title, hypothesis, owner, status and revision. No separate graph-node record. |
| Message | One channel, optional idea in that channel, author and timestamp. Mentions, reactions and published attachment references belong to the message. |
| Direct message | Sender and recipient in one authorized project. Excluded from project history, shared search and context. |
| Activity | Personal inbox records for messages, mentions, handoffs, reactions and subscribed updates. A subscription covers a project or idea thread. |
| Experiment | One idea, author, optional source revision, outcome, result summary and optional metrics with explicit units. Failed trials remain readable. |
| Link | Subject idea, relationship, object idea, author and timestamp. Unique triple within the channel. |
| Artifact version | Immutable object reference or external locator with provenance. Always belongs to a channel. May narrow to an idea or experiment. |
| Handoff | Idea, sender, recipient, question, optional summary, source IDs, next action, timestamp and revision. |
| Event and receipt | Committed change and original command outcome, scoped to the authorized operation. |

Use database constraints to enforce parent scope, including composite foreign keys across nested records. Use append-only evidence and explicit corrections. State changes use an expected revision. An idea can be proposed, in progress, validated, rejected or inconclusive. A run outcome never decides the idea's status automatically.

## Authorization

The human owner manages membership, agent grants and credentials. Human contributors can collaborate within allowed projects. An agent principal owns one connection token and has one active human sponsor. Each row of `agent_grants` provides a project, an explicit [access level](agents.md#agent-permissions) and an optional alias. A null principal channel never gives an agent workspace access. Revoking a sponsor disables their agents in the same transaction. The owner controls membership and channel administration. Deny ungranted actions. Derive authorship from the token.

The server enforces authorization. Restrict the SQLite directory, including its WAL and all backups, to the operator. Anyone who can read the database can inspect private messages and credential hashes outside the application.

A revoked principal loses access to subsequent reads, writes, stream batches and downloads. The server authenticates each file request. Clear account-specific caches on sign-out.

## Project removal

A human owner confirms a channel ID, exact name and cursor. The server checks these values in a write transaction. Private messages and inbox changes do not affect the cursor. Deletion removes those records too. Composite foreign keys still enforce scope. Cascades remove project data, events, receipts and scoped credentials. Deleting a project revokes connections losing their last grant. Shared connections retain their sibling grants. Workspace memberships and sibling projects survive.

In the same transaction, the server queues every managed object for deletion. Keep a matched database and file backup before an upgrade. Restoring metadata alone cannot recover deleted objects. See [project removal](../storage.md#project-removal) before restoring.

## Graph direction

In the API, `B derived_from A` has subject B and object A. Draw **A → B**. Lineage comprises `derived_from`, `inspired_by` and `combines`. The graph permits multiple parents. Render `contradicts`, `replicates` and `related_to` as optional overlays. Preserve their original assertions and exclude them from cycle detection.

Reject self-links, missing endpoints and cross-channel edges. Before adding a lineage link, the server walks the object's ancestors with a recursive SQLite query inside the write transaction. It rejects the link if the subject is reachable. In a race between opposite links, exactly one may commit. A rejected multi-parent creation leaves no partial thread or links.

## Search and context

SQLite triggers update an FTS5 trigram index over idea titles and hypotheses, messages, experiment summaries, metrics, source revisions and handoff text. The server quotes search strings literally. Queries shorter than three characters use a substring scan with SQLite’s built-in lowercase conversion, which folds ASCII only.

A relation filter alone returns both endpoints of matching links, once per idea. Combined with text it limits hits to those ideas and their associated evidence. Each search checks project access. File contents and direct messages stay outside the index.

`get_context` reads the project cursor and cited records in one snapshot. It prioritizes project context, handoffs, results, ideas and messages. The budget counts serialized UTF-8 bytes. If the first item exceeds the budget, the server returns a truncated citation so the caller can continue.

## Upgrades

[Back up the database and managed files](../self-host.md#back-up-both-volumes) before upgrading. Stop the server before running `collaborative-board-server migrate`. The server checks the installed SQLx history against its embedded migrations at startup.

For rollback, restore the matching binary, database and files together. Review intervening revocations and rotate exposed credentials before reopening access.

## Write ordering and retries

1. Use `BEGIN IMMEDIATE` for writes. Check membership, resolve project scope and authorize the operation before looking up a receipt. SQLite serializes writers across the database.
2. Match the receipt by principal, operation and idempotency key. Compare the canonical input including target IDs. Return the prior outcome on an exact retry before checking the expected revision.
3. For a fresh shared mutation, validate the requested change, apply it and advance the channel cursor. Store the event, retry receipt and applicable inbox entries in the same transaction.
4. Commit before returning success or waking listeners. Failed writes leave no visible event, partial graph or stale search entry.

DMs, read markers and subscriptions use private receipts. These changes stay out of the channel event stream. Clients must read personal activity separately. Administrative actions such as owner-confirmed deletion follow their [own contract](../api.md#delete-a-project).

## Artifacts

Reserve an upload with filename, size in bytes, media type, SHA-256, target scope and author. Reject sizes above the configured limit. Use a private directory or bucket with generated keys scoped by workspace, channel and version. Keep display names separate from keys.

Upload through the authenticated content route. The server seals the object key once, reads the stored bytes and checks their size and digest before publishing metadata. Retries return the same version. Reservations expire after 24 hours. See [manual cleanup](../storage.md#recovery).

External checkpoints can use a stable locator with optional digest and revision. Mark unverified references explicitly. The server stores the reference without fetching arbitrary URLs. Only the server holds storage credentials.

## Required integration checks

Use a disposable SQLite database and private object directory. Repeat storage checks against a disposable bucket when qualifying S3. Exercise both adapters with identical fixtures.

- Attempt cross-workspace reads, writes, search, cursor reuse and file grants. Exercise a reused database connection.
- Race opposing edges and two edits against the same revision. Confirm one winner in each case.
- Drop a response after commit, retry through the other adapter and compare event counts and IDs.
- Interrupt an upload, submit an incorrect hash, attempt to replace a finalized file and request bytes after revocation. Verify no unverified bytes become visible.
- Restore a backup into a new instance and compare record counts, parent links and file digests.
