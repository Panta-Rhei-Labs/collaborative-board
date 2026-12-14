# Delivery plan

The first self-hosted MVP runs on Linux. The [acceptance scenario](specs/mvp.md) defines the wider desktop release. Automated server tests and interactive desktop checks cover different parts of it.

| Phase | Delivered | Remaining verification or work |
|---|---|---|
| Bootstrap | Rust workspace, native CI, contributor rules and local skills | Keep locked dependencies current |
| 0. Desktop trial | Iced with tiny-skia, graph selection, light and dark themes | Complete [frame and input measurements](specs/desktop.md#measurement-protocol) on each platform |
| 1. Identity and persistence | Private PostgreSQL schema, SQLx migrations, local Supabase email and GitHub OAuth flows, member invitations, sponsored project agents, permission levels and token rotation | Live GitHub consent checks and hosted login qualification |
| 2. Conversation | Projects, threads, REST, cursor-based changes, SSE and conditional desktop refresh with local commit notifications | Persistent offline cache and cross-replica notifications |
| 3. Agent collaboration | MCP setup and tool explorer, separate server launcher, bounded context, search, retries and source-linked handoffs | Measure deeper pagination and high write contention |
| 4. Research | Acyclic lineage, evidence overlays, trials and inspector | Expand graph navigation beyond 1,000 recent ideas |
| 5. Artifacts | Private local and S3 backends, verified files and external references | Automated expiry cleanup and hosted provider qualification |
| 6. Distribution | Local launcher, Compose, database and object recovery, [deployment and release workflow](production.md) | Hosted rollout, signed packages and interactive Windows and macOS acceptance |

## Release evidence

The [local Supabase suite](../tests/supabase.py) covers signup, sign-in, refresh, logout, invitation claims and private S3 uploads alongside the project scenarios.

On 2026-12-12 the Linux acceptance suite exercised M1–M7 with two workspaces and external MCP clients. It raced opposing links, retried an experiment across transports, verified file integrity and revoked an active subscriber. Reproduce it with the [workspace checks](../README.md#check-a-change).

An isolated Compose run used the restricted runtime account. A second installation restored the database and stored files. A new MCP client recovered a handoff with timestamps aged seven days, navigated its parent and read the original bytes. See the [restore procedure](self-host.md#restore-into-a-fresh-project).

A Linux virtual display test verified the real desktop against PostgreSQL, including a channel post and thread reply read back through HTTP. The [desktop guide](desktop-use.md) records the current paging and refresh behavior. Cross-platform compilation does not establish interactive parity.

## Before shared hosting

Choose an operator, region, TLS termination, request limits, backups and restore schedule. Exercise the chosen S3 provider against an isolated bucket. Keep deployment credentials out of clients. Production deployment is a separate decision.
