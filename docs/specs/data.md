# Data integrity and access

The [MVP](mvp.md) stores durable data in a private PostgreSQL schema. See the [SQLx migrations](../../supabase/migrations/).

## Ownership

| Record | Owner and constraints |
|---|---|
| Workspace | One personal or group boundary. Active membership determines visibility. |
| Principal | Distinct human or external agent identity. Supabase users bind by verified UUID. The server hashes one-time invitations, agent tokens and standalone credentials. Owners revoke member and agent credentials. |
| Channel | One project in one workspace. Name unique within that workspace. Owns shared context, decisions, messages and files. |
| Idea | One channel, one thread identity, title, hypothesis, owner, status and revision. No separate graph-node record. |
| Message | One channel, optional idea in that channel, author and timestamp. |
| Experiment | One idea, author, source revision, configuration, outcome, result summary and metrics with explicit units. Failed trials remain readable. |
| Link | Subject idea, relationship, object idea, author and supporting source IDs. Unique triple within the channel. |
| Artifact version | Immutable object reference or external locator with provenance. Always belongs to a channel. May narrow to an idea or experiment. |
| Handoff | Idea, sender, recipient, source IDs, next action, timestamp and revision. |
| Event and receipt | Committed change and original command outcome, scoped to the authorized operation. |

Use database constraints to enforce parent scope, including composite foreign keys across nested records. Use append-only evidence and explicit corrections. State changes use an expected revision. An idea can be proposed, in progress, validated, rejected or inconclusive. A run outcome never decides the idea's status automatically.

## Authorization

The human owner manages membership, agent grants and credentials. Human contributors can collaborate within allowed projects. An agent principal owns one connection token and has one active human sponsor. Each row of `agent_grants` provides a project, an explicit [access level](agents.md#agent-permissions) and an optional alias. A null principal channel never gives an agent workspace access. Revoking a sponsor disables their agents in the same transaction. The owner controls membership and channel administration. Deny ungranted actions. Derive authorship from the token.

Use a private application schema and a least-privileged runtime role distinct from the migration role. Keep application tables out of the public Data API. Apply [explicit grants and row policies](https://supabase.com/docs/guides/api/securing-your-api) to any exposed surface. Scope database identity to each transaction and test connection reuse between tenants.

Each verified Auth ID binds to at most one principal. Concurrent first logins resolve to the same workspace. Claiming a member invitation consumes the token hash atomically. A revoked binding stays reserved. Only agent tokens may authenticate directly in Supabase mode.

A revoked principal loses access to subsequent reads, writes, stream batches and downloads. The server authenticates each file request. Clear account-specific caches on sign-out.

## Project removal

A human owner confirms a channel ID, exact name and cursor. The server locks the channel and checks for busy scoped principals before deletion. Composite foreign keys still enforce scope. Cascades remove project data, events, receipts and scoped credentials. A claimed project-only Supabase membership remains revoked with its Auth binding reserved. Deleting a project revokes connections losing their last grant. Shared connections retain their sibling grants. Workspace memberships and sibling projects survive.

The [project deletion migration](../../supabase/migrations/20261215001000_delete_projects.sql) adds cascading constraints and the durable file queue. The [attribution migration](../../supabase/migrations/20261215002000_reported_subagents.sql) adds optional labels and creator IDs. Apply both and update [runtime grants](../../scripts/grant-runtime.sql) before starting the new API. Stop older writers before enabling deletion. Take a matched database and storage backup before upgrading. A rollback cannot recover deleted bytes from metadata alone. See [project removal](../storage.md#project-removal) before restoring.

## Graph direction

In the API, `B derived_from A` has subject B and object A. Draw **A → B**. Lineage comprises `derived_from`, `inspired_by` and `combines`. The graph permits multiple parents. Render `contradicts`, `replicates` and `related_to` as optional overlays. Preserve their original assertions and exclude them from cycle detection.

Reject self-links, missing endpoints and cross-channel edges. Before adding a lineage link, walk the object's ancestors. Reject the link if the subject is reachable. Serialize graph writes for the same channel before reading ancestry. In a race between opposite links, exactly one may commit. A rejected multi-parent creation leaves no partial thread or links.

## Upgrade to connection grants

[Back up both volumes](../self-host.md#back-up-both-volumes) and stop all API instances or follow the [coordinated cutover](../production.md#service-setup). The [connection migration](../../supabase/migrations/20261216124825_connection_grants.sql) moves every existing agent's project and permission into a single grant. It preserves token hashes, revocations, sponsor IDs and authorship. Historical events have no alias. It drops `principals.permission`, so the previous server cannot run against this schema.

Apply migrations and [runtime grants](../../scripts/grant-runtime.sql) before serving traffic on the new version. Verify existing credentials list exactly their original project and level before granting more. For rollback, stop traffic and restore the pre-upgrade database, matching storage and old binary together. Reconcile intervening revocations before reopening access.

Grant changes take an exclusive lock on the connection principal. Authentication holds a shared lock while reading its grants and executing the operation. This serializes concurrent removals and keeps permission changes consistent with writes, including retries.

## Agent grant migration

[The grant migration](../../supabase/migrations/20261212173000_project_agents.sql) assigns existing agents to the workspace owner with researcher access and preserves IDs, token hashes and revocation. An agent without an active owner or channel fails the migration. Resolve the invalid membership before retrying. Stop old API instances before upgrading. An older server cannot enforce reduced permissions.

[Back up the database and files](../self-host.md#back-up-both-volumes) before upgrading a persistent deployment. On failure, leave traffic stopped and fix forward or restore the matching pre-upgrade snapshot and binary together. A restore can revive previously revoked credentials. Reconcile revocations and rotate exposed tokens before resuming access.

## Write ordering and retries

1. Authenticate, resolve scope and authorize. For a channel mutation, lock its channel row inside a transaction before inspecting mutable state.
2. Look up the unique receipt by workspace, principal, operation and idempotency key. Compare canonical input including target IDs. Return the prior outcome on an exact retry before checking expected revision.
3. Validate revision, membership and relationships. Apply the change. Increment the channel event counter under the same lock.
4. Persist one event and the receipt in that transaction. Commit before returning success or waking readers. Rollback leaves no partial write or visible event.

Use the channel counter for ordering. An independently allocated sequence can become visible out of commit order. Keep receipts stable across reconnects. Store durable IDs in receipts and mint fresh short-lived capabilities only after authorization.

## Artifacts

Reserve an upload with filename, size in bytes, media type, SHA-256, target scope and author. Reject sizes above the configured limit. Use one private bucket and generated keys scoped by workspace, channel and version. Keep display names separate from keys.

Upload through the authenticated content route. The server seals the object key once, reads the stored bytes and checks their size and digest before publishing metadata. Retries return the same version. Reservations expire after 24 hours. See [manual cleanup](../storage.md#recovery).

External checkpoints can use a stable locator with optional digest and revision. Mark unverified references explicitly. The server stores the reference without fetching arbitrary URLs. Standard storage credentials remain server-side because [Supabase S3 access keys bypass row policies](https://supabase.com/docs/guides/storage/s3/authentication).

## Required integration checks

Use a disposable local database and private bucket. Exercise both adapters with identical fixtures.

- Attempt cross-workspace reads, writes, search, cursor reuse and file grants. Exercise a reused database connection.
- Race opposing edges and two edits against the same revision. Confirm one winner in each case.
- Drop a response after commit, retry through the other adapter and compare event counts and IDs.
- Interrupt an upload, submit an incorrect hash, attempt to replace a finalized file and request bytes after revocation. Verify no unverified bytes become visible.
- Restore a backup into a new instance and compare record counts, parent links and file digests.
