# Desktop trial

Decide whether [Iced](https://github.com/iced-rs/iced) and a custom graph canvas can meet the desktop workload on Linux, macOS and Windows. The [native desktop](../../apps/desktop/src/main.rs) uses Iced and tiny-skia. The [graph](../../apps/desktop/src/graph.rs) caches its background and cards separately from selection, hover and author details.

## Sign-in acceptance

At 1300 × 820 and 1020 × 600 check both themes, signup, password visibility, standalone token login, disabled GitHub sign-in, validation and the expanded invitation field. Keep the bees, flowers and GitHub mark monochrome. The upper third of the illustration stays clear for the Collaboration Board title.

An expanded invitation requires a code. A failed attempt retains the code for retry. Switching identity requires re-entry or confirmation. Verify that cancelling the browser leaves the invitation unclaimed, that stale callbacks cannot reopen a session, and that successful sign-in returns to the same workspace. A second attempt must be able to reuse port 3311 after cancellation.

## Agent acceptance

Check the [Agents tab](../desktop-use.md#manage-project-agents) in both themes at both window sizes. Start with a thread open, create a read-only agent, test the credential and confirm that switching tabs discards the token and restores the thread. In a second project, reuse the same connection, give it a different alias and permission, then remove only that project. Verify the first project still works. Search the catalog for `get_context`, inspect its arguments, rotate the credential and revoke it. Never capture a fresh token in screenshots or logs.

## Interaction

Use a left rail for projects and participants, a center pane for Chat, Ideas, Graph, Files and Agents, and a collapsible right inspector. Keep the selected channel and idea stable across views. Keyboard users must be able to select an idea, open its thread and return without losing position.

- **Chat** shows channel posts and idea roots. Replies stay in the thread. Label agent authors distinctly.
- **Ideas** filters by owner, status and update time. Selecting a row opens the same inspector as selecting its graph node.
- **Graph** lays parents above children. Show title, state, owner and latest result at readable zoom. Collapse details as the user zooms out. Show evidence overlays by default and keep them independently switchable. After linking, frame both endpoints and show the relationship in the inspector.
- **Inspector** shows the hypothesis, full result history, artifact versions, owners, related ideas and thread. Offer focused ancestor and descendant expansion, and a way to create a child idea.
- **Files** separates shared project materials from idea and experiment outputs. Each version links back to its source.

## Refresh and access

A background refresh must leave drafts and controls usable. Keep the current snapshot on a 304 or a transient connection failure. Cancel the wait on manual refresh, navigation that replaces the snapshot, writes and sign-out. Ignore late results from earlier generations. A rejected session must clear the snapshot. See the [directory contract](../api.md#watch-the-directory) and [desktop guide](../desktop-use.md#refresh-and-history).

## Visual language

Follow the [Panta Rhei Labs reference](https://github.com/Panta-Rhei-Labs/panta-rhei-labs.github.io/blob/b8d6df4/src/styles/site.css). Use pixel art of bees pollinating daisies on the sign-in screen and in the sidebar. Keep serif headings, sans-serif body and monospace labels. Distinguish people from agents with circular human avatars and square robot badges. The account row combines identity, connection state and a menu for appearance, revocation and sign-out.

Separate the sidebar, dotted graph and thread with thin rules. Use 9 px corners and shallow shadows on graph cards. Mark selection with a contrasting outline, active tabs with an underline and primary actions with a solid fill. Pair status marks with text. Preserve keyboard focus cues and keep the reply editor and close control visible when the thread scrolls.

Use a thin outline for secondary actions such as Record, Upload and Save. Reserve the solid fill for the main action in each pane. Keep navigation and menu items quiet until hover. Use dropdowns for sponsor, access level and relationship. Show the allowed actions below the access level. Filter source ideas by title and exclude the current idea. Group mutually exclusive filters and setup formats on a single inset surface.

At 1020 × 600, verify that [Activity, Setup, Access, Rotate token and Revoke](../project-agents.png) stay on one line with icons and labels. Keep a divider before Revoke. Try a long agent name without spaces and confirm it wraps clear of the actions. Check that members see only Activity and Setup. Switch repeatedly from Chat and Ideas to Agents and check for leftover marks under the cards. Confirm that disabled, hovered and pressed buttons remain distinguishable in both themes.

| Theme | Paper | Ink | Sidebar | Canvas | Divider |
|---|---|---|---|---|---|
| Light | #ffffff | #1b1b1b | #f2f2f2 | #f8f8f8 | #bfbfbf |
| Dark | #222222 | #f2f2f2 | #181818 | #101010 | #606060 |

Compare [light](../desktop.png) and [dark](../desktop-dark.png) at 1300 × 820 and repeat at the 1020 × 600 minimum. Open a fork with two children and a merge. Confirm that the selected title, result, owner and connectors stay legible. Type an unsent reply, open status, press Down and Escape, then verify the draft and selected idea. Repeat with the account menu and switch themes. Check for stale shadows after hovering, resizing and panning. With both Chat and the thread long enough to scroll, scroll to the last reply and back. Verify that the related idea titles, author names and messages remain fully painted in both themes.

## Measurement protocol

Use a release build and a deterministic local fixture. Seed two cached channels, 100,000 messages, 1,000 ideas, forks, merges and evidence overlays. Include long messages, failed runs, missing results and artifact lists. Verify that counts, selection and result text survive virtualization.

| Proposed target | Measurement |
|---|---|
| Startup under 1 s | Process launch to first interactive frame, fresh application cache, 10 launches |
| Idle memory under 100 MB | Resident memory after 60 seconds idle, record OS metric and units |
| Idle CPU below 1% of one core | Average over the following 60 seconds with no new events |
| Cached switch under 50 ms | Input to correct visible channel, 100 alternating switches |
| 60 FPS chat scrolling | Record frame times for 30 seconds of continuous scrolling and missed frames |
| Interactive 1,000-node graph | Pan, zoom and select for 30 seconds. Record frame times and input-to-selection latency. |

Save revision, OS, CPU, GPU, RAM, scale factor, renderer, workload seed and raw samples. Report median and p95 timings. Record display refresh rate. Check clipboard, text selection, input methods, keyboard traversal and both themes manually.

Keep Iced if the workloads and interaction tests pass. Diagnose missed targets with a profile and repeat the same workload. Compare a system WebView alternative if a framework limitation persists. These targets are unmeasured.
