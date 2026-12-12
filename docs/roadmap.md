# Delivery plan

The [MVP scenario](specs/mvp.md) defines release readiness. Each phase below ends with observable behavior. Keep evidence with the change that implements it.

| Phase | Deliverable | Exit check | Status |
|---|---|---|---|
| Bootstrap | Cargo workspace, health route, graph rules, docs and repository skills | Build, lint, test and probe the local server | Complete on Linux |
| 0. Desktop trial | Iced prototype with seeded chat, graph and inspector | Record the [trial](specs/desktop.md) results and decide whether to keep Iced | Next |
| 1. Identity and persistence | Local Supabase, SQLx migrations, human sessions, scoped agent credentials and memberships | Apply migrations to a fresh instance, test isolation from M1 and revocation from M7 | Planned |
| 2. Conversation | Channels, posts, idea threads, REST, OpenAPI, SSE and cached desktop views | M2 through REST, two live clients, disconnect and catch up without duplicates | Planned |
| 3. Agent collaboration | MCP via rmcp, context, search, change feed and handoffs | Repeat M2 through MCP. Verify cross-transport retries and resume a cited handoff | Planned |
| 4. Research | Durable lineage, evidence links, experiments, graph and inspector | Run M3–M5 without files. Race opposing links and verify exactly one succeeds | Planned |
| 5. Artifacts | Shared and per-idea files, run outputs, versioning and external references | Run M1–M7 including interrupted uploads, expired links and hash failures | Planned |
| 6. Distribution | Desktop packages, container, Compose, backup and restore guide | M8 on Linux, macOS and Windows. Record revision, dependency licenses and measured limits | Planned |

## First implementation task

Build a local desktop window from the current `collaborative-board-desktop` library. Start with a deterministic replay project containing a fork, a merge, one contradiction and a failed run. Share selection between the list and inspector. Connect the graph to the same idea IDs.

Use the [desktop workload](specs/desktop.md#measurement-protocol) to decide on the rendering framework before investing in packaging. This phase needs no backend, provider credentials or cloud project.

## Dependencies and recovery

Freeze the first wire schema alongside the first caller in phase 2. Reuse it for MCP parity tests. Land the event and receipt model with the first persistent write. Test migration recovery against a disposable backup before adopting a breaking schema change.

Keep older artifact versions available when migrating storage. Compare checksums before switching readers. Hosting, public release and changes to a live workspace require separate authorization.
