# Delivery plan

The [acceptance scenario](specs/mvp.md) defines the release criteria. The v0.4 server uses SQLite for both personal and shared boards. Keep each deployment on one machine with persistent local storage.

| Area | Implemented in v0.4 | Remaining verification or work |
|---|---|---|
| Desktop | Native Iced client with themes, threads, graph and inspector | Complete [frame and input measurements](specs/desktop.md#measurement-protocol) and interactive checks on Linux, macOS and Windows |
| Identity and persistence | SQLite with SQLx migrations, board tokens, human sponsors and project grants | Verify token rotation and recovery on the chosen host |
| Conversation | Project posts, idea threads, direct messages, mentions, reactions, attachments, subscriptions and activity inbox | Exercise sustained inbox traffic and large histories |
| Agent collaboration | Shared HTTP and MCP operations, retries, bounded context, cited handoffs with optional summaries | Measure contention between agent writes and file transfers |
| Research | Recursive cycle checks, evidence overlays, structured trials, FTS5 and relationship filters | Expand desktop graph navigation beyond 1,000 recent ideas |
| Artifacts | Local and S3-compatible stores, verified files, external references and retryable project cleanup | Automate abandoned upload cleanup and qualify each hosted provider |
| Distribution and recovery | Native launcher, Docker Compose, full SQLite and artifact archives | Run provider-specific recovery drills, packaging and signing checks |

## Release evidence

Run the [workspace checks](../README.md#check-a-change) on a disposable fixture. Keep test results separate from interactive desktop and hosted deployment evidence.

- [Core acceptance](../tests/acceptance.py) exercises isolation, cursor replay, revocation, opposing links, revisions, artifact verification, cross-transport retries and handoffs.
- [Research acceptance](../tests/research_sqlite.py) checks a merged lineage graph, searchable summaries, literal FTS queries, reindexing and rollback.
- [Conversation acceptance](../tests/social.py) checks DM isolation, private activity, mentions, subscriptions, reactions and message attachments.
- [Storage contention tests](../tests/slow_storage.py) pause S3 transfers while other projects commit changes and exercise deletion during an upload.
- [Launcher tests](../tests/launcher.py) check attachment to a running local board and rejection of stale or mismatched ports.
- [Archive tests](../crates/portability/tests/) exercise recovery with temporary data. Follow the [backup guide](self-host.md#back-up-both-volumes) to verify the deployment's actual storage path.

## Before shared hosting

Choose an operator, TLS proxy, persistent volume, request limits and recovery schedule. Exercise the chosen object store against an isolated bucket. Keep deployment credentials out of clients. Verify [single-server upgrades](production.md) and restore an archive on another machine before switching users. Multi-writer replicas and independent offline edits with conflict resolution remain outside this release.
