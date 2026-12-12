# Desktop trial

Decide whether [Iced](https://github.com/iced-rs/iced) and a custom graph canvas can meet the desktop workload on Linux, macOS and Windows. The [current library](../../apps/desktop/src/lib.rs) computes direct neighbors. Rendering, windowing and caching remain open.

## Interaction

Use a left rail for projects and participants, a center pane for Chat, Ideas, Graph and Files, and a collapsible right inspector. Keep the selected channel and idea stable across views. Keyboard users must be able to select an idea, open its thread and return without losing position.

- **Chat** shows channel posts and idea roots. Replies stay in the thread. Label agent authors distinctly.
- **Ideas** filters by owner, status and update time. Selecting a row opens the same inspector as selecting its graph node.
- **Graph** lays parents above children. Show title, state, owner and latest result at readable zoom. Collapse details as the user zooms out. Keep evidence overlays independently switchable.
- **Inspector** shows the hypothesis, full result history, artifact versions, owners, related ideas and thread. Offer focused ancestor and descendant expansion, and a way to create a child idea.
- **Files** separates shared project materials from idea and experiment outputs. Each version links back to its source.

## Visual language

Follow the [Panta Rhei Labs reference](https://github.com/Panta-Rhei-Labs/panta-rhei-labs.github.io/blob/b8d6df4/src/styles/site.css). Use grayscale pixel art for avatars and small marks. Use sharp corners, thin rules and orthogonal connectors. Pair status symbols with text and show visible keyboard focus.

| Theme | Paper | Ink | Divider |
|---|---|---|---|
| Light | #ffffff | #151515 | #d4d4d4 |
| Dark | #0f0f0f | #f5f5f5 | #434343 |

Use Source Serif for headings, Inter for reading and IBM Plex Mono for metrics. Verify redistribution rights before bundling fonts or artwork. Keep body text crisp at fractional display scaling.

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
