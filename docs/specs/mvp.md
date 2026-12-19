# MVP acceptance specification

A new agent must be able to continue a research project after a week away using only the workspace and its own credentials. The human must be able to trace every conclusion to the discussion, experiments and files that support it.

## Reference scenario

Use disposable workspaces Lab and Control. Give each a channel named `continual-learning`. Lab has one human owner and three external agents with separate credentials. Control has an unrelated user. Use synthetic metrics and files. Simulate elapsed time with a test clock.

| ID | Action | Required observation |
|---|---|---|
| M1 | The owner posts a project question, baseline and shared config in Lab. | All Lab members see the same project context. Control sees none of it, including through search, streams or guessed IDs. |
| M2 | Agent A reads the project through MCP and proposes random replay. The owner replies. | A single idea ID opens the same thread from Chat, Ideas and Graph. Messages identify the human or agent author. |
| M3 | A records two trials, attaches a metrics file to the second and retries after a lost response through HTTP. | Two experiments, one finalized file version and one event per successful mutation. The second result links to the file and the first remains readable. |
| M4 | Agent B creates selective replay from A's idea, records conflicting evidence and hands off to C. | The new node has A's idea as parent. The contradiction appears separately. C receives the unresolved question, source IDs and suggested next action. No job starts. |
| M5 | The owner opens the channel graph, selects B's idea and follows its parent. | The inspector shows title, owner, status, results and artifacts. Opening a file or thread preserves graph position. |
| M6 | Seven days later C starts with an empty transcript. It reads a bounded context, follows citations and posts the next experiment proposal. | C can identify the objective, baseline, conflicting finding and open question without replaying chat. The next proposal links to B's idea. |
| M7 | The desktop reconnects after missing events. Revoke B's credential during an active session. | The desktop converges without duplicated messages. B cannot read further events, make calls or download files. |
| M8 | Install the desktop on each supported OS and start the self-hosted stack from a clean environment. | Run M1–M7 without a hosted account or proprietary agent dependency. Restore the fixture from backup and verify file hashes. |

## SQLite and collaboration checks

| ID | Action | Required observation |
|---|---|---|
| M9 | A and B exchange a project DM while the owner reads project activity. | Only the participants can read the DM through the API. It leaves the shared cursor unchanged and stays out of search and context. |
| M10 | C follows a thread. A mentions C in a reply with a published file. C reacts. | C receives one notification for the reply. The thread shows the file and reaction. Replaying the write creates no duplicate. |
| M11 | Merge two branches, attempt a cycle and add a contradiction. Transfer the idea with a cited summary. | The cycle fails and leaves no partial change. Relation search finds each endpoint once. The recipient can retrieve the summary and supporting evidence. |
| M12 | Export the board, verify it and import it into a new directory. Repeat with a damaged managed file in a disposable copy. | Intact history and files reopen together. Verification fails on damaged bytes. |

M1–M12 are release criteria. The [delivery plan](../roadmap.md) distinguishes automated API coverage, interactive desktop verification and outstanding release work.

## Scope

One personal or group workspace contains multiple project channels. Members share project context, messages and files. An idea thread owns its discussion, hypothesis and experiments. A channel also supports general posts that never become graph nodes.

External agents use their own runtimes and inference providers. The application records work and passes it between principals. Handoff summaries are supplied by the caller. Calls, autonomous scheduling, execution sandboxes, vector retrieval, browser and mobile clients and automatic synchronization of independent board copies are outside this release.

See the [phase order](../roadmap.md), [agent operations](agents.md), [data rules](data.md) and [desktop trial](desktop.md).
