# Architecture

Collaboration Board v0.4 runs one Rust server per SQLite database. A personal board runs on the same computer as the Iced desktop. A team can run the server on a shared host and connect over HTTPS. Both use the same application operations, research graph and artifact format.

```text
Native Iced desktop                   External agents
        | HTTP                         | HTTP or MCP
        +-------------------+----------+
                            |
                   Axum + Tokio server
              /v1/operations/{name}   /mcp
              resource routes and SSE
                            |
             Authorization and transactions
                     |             |
               SQLite (WAL)     Managed files
               local disk       local disk or S3
```

The server owns the database and object credentials. Clients keep their own credentials. The desktop holds an in-memory view and needs a reachable server. Independent copies have no merge or synchronization protocol.

## How an experiment reaches a desktop

1. An agent runs a trial externally and calls [record_experiment](specs/agents.md#operation-map) through HTTP or MCP. The server resolves the idea's project and checks the caller's membership and permission.
2. One transaction records the experiment, shared event, retry receipt and subscriber activity. The result includes the experiment ID. The agent can use it to [publish a verified file](storage.md#publish-a-file).
3. The server commits before responding or waking listeners. Retrying the same input with the same actor, operation and key through either adapter returns the original result.
4. The desktop [watches the directory](api.md#watch-the-directory) with conditional HTTP requests. It refreshes the active project when its cursor changes. Other clients can replay project changes over SSE. Personal activity uses a separate inbox.
5. The inspector shows the latest result. A handoff can transfer ownership with a question, a summary, citations and a next action. An agent returning later can request bounded context and inspect the cited sources.

## Why one service

The [operation catalog](../apps/server/src/mcp/catalog.rs) defines the inputs for JSON operations and MCP tools. Both adapters enter the same [dispatcher](../apps/server/src/lib.rs). The MCP adapter runs in process, so a tool call requires no second HTTP request to the server. Resource routes continue to support older clients, identity administration, file transfer and streams.

The [domain crate](../crates/domain/) defines graph semantics. The [server](../apps/server/) implements authorized operations, including recursive lineage checks and FTS5 search. The [storage crate](../crates/storage/) owns SQLx connection policy and migrations. The [portability crate](../crates/portability/) builds the archive command. The [desktop](../apps/desktop/) owns the graph layout and presentation.

## State and scaling

The server takes an exclusive advisory lock on a sibling `.server.lock` file. Keep the database, WAL and lock on persistent local storage. SQLite allows concurrent readers and one writer across all projects. Writes acquire the writer slot before checking mutable permissions, revisions or graph ancestry. File uploads and verification release SQLite before object I/O. A per-key guard orders uploads and cleanup. The server rechecks authorization and reservation state before committing metadata.

Readers release their database connection before waiting. In-process notifications prompt a new authorized read. The directory wait expires after at most 20 seconds. Project cursors provide durable ordering. Private messages, subscriptions and read markers use separate records and never advance the shared cursor.

## Deployment choices

| Environment | Entry point | State |
|---|---|---|
| Personal | [Local launcher](self-host.md#local-launcher) | SQLite and managed files under the selected data directory |
| Docker | [Compose](self-host.md#start-the-board-with-docker) | Separate persistent volume with its own board and owner |
| Shared | [Single hosted server](production.md) | Persistent SQLite, filesystem or private S3-compatible objects |
| Acceptance tests | [Local checks](../scripts/check-local.sh) | Disposable SQLite database, local objects and synthetic users |

S3 stores managed files only. Losing the SQLite volume loses the board history unless a [verified backup](self-host.md#back-up-both-volumes) is available. A full archive captures all workspaces, including private conversations and credential hashes. Treat it as sensitive recovery material.
