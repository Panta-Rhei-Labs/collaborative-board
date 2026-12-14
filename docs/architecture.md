# Architecture

**Decision** — Deploy one Rust service with two request adapters and one durable store for structured state. Keep the desktop client a separate process. This is the target design. The [README](../README.md) lists what runs today.

```text
Linux / macOS / Windows              External agents
  Rust desktop + memory                REST or MCP
           | REST + SSE                   |
           +---------------+--------------+
                           |
                Axum + Tokio process
           REST /v1    /mcp    Event stream
                           |
             Authorized application operations
          identity | projects | ideas | evidence
                           |
         +-----------------+-------------------+
         |                 |                   |
  PostgreSQL + SQLx    Token checks      S3-compatible API
  records and events   role grants    private objects
```

## How an experiment reaches a desktop

1. An external agent runs a trial in its own environment. It submits a result through the [MCP or REST contract](specs/agents.md).
2. The adapter parses the request. The application resolves the principal, checks membership and loads the idea in scope.
3. One transaction records the experiment, retry receipt and change event. The response includes the experiment ID and revision.
4. The desktop [waits for directory changes](api.md#watch-the-directory). PostgreSQL hashes the visible channels and principals in one statement and skips returning the JSON when the hash matches. The desktop reloads the active project only when its cursor changes. SSE clients can replay events from a durable cursor.
5. The inspector resolves the latest result and links to the original run. Uploads become visible only after [artifact verification](specs/data.md#artifacts).

## Why one service

Separate API and MCP implementations would each need to handle a lost response and a subsequent retry. A single operation can return the original experiment through either adapter. Both adapters deploy together, so transport changes share a release cycle.

Begin with modules inside `apps/server` for handlers, commands and persistence as each gains a caller. Keep value types and graph rules in `collaborative-board-domain`. Avoid a separate service per entity.

## State and scaling

PostgreSQL owns membership, conversations, graph edges, experiments, artifact metadata, receipts and event cursors. Use indexed edge lookups, recursive traversal and full-text search before adding a second database. Request graph neighborhoods and bounded pages. Do not load every message to render a channel.

The Rust process sends bounded in-memory notifications after a commit. Waiters subscribe before reading and return the database connection before waiting. On a notification or queue overflow they recheck authorization and read fresh state. Idle waits expire after 20 seconds. A write on another replica or a missed notification becomes visible on the next database check. Database locks and uniqueness constraints hold across processes. The channel write lock is a throughput limit for a busy channel. Measure queue time and commit latency before changing ordering guarantees.

## Deployment choices

| Environment | Backend | Services |
|---|---|---|
| Local development | Rust on loopback | Supabase Auth, PostgreSQL and private Storage |
| Integration tests | Isolated Rust process | Disposable Supabase and standalone PostgreSQL 17, synthetic users and private storage |
| First shared instance | One Rust container on a host chosen later | PostgreSQL, application credentials and an optional S3 store |
| Self-hosted release | Same image via Compose | PostgreSQL and private persistent volumes, no cloud account |

Share only the Auth origin and publishable key with the desktop. Keep storage keys and database credentials on the server. Use TLS for remote connections. Package migration and backup procedures separately from process startup. Test restoration of database records and object bytes together.

A free hosted project is optional for small pilots. Recheck [capacity](https://supabase.com/pricing) and [upload limits](https://supabase.com/docs/guides/storage/uploads/file-limits) before deployment. Large datasets and checkpoints can stay in external stores. No Edge Functions or TypeScript runtime are required.

## Decisions still open

- Keep Iced for the MVP. Complete the remaining [desktop trial](specs/desktop.md) measurements before packaging.
- Choose the container host, region and backup policy before storing shared research.
- Set retention, upload limits and signed URL lifetimes before exposing storage outside a local installation.
