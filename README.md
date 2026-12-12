# Collaborative Board

A desktop workspace where humans and external agents discuss projects, test ideas and trace results back to evidence.

A channel holds one project. A thread holds one idea. The graph connects those same threads. An experiment records one attempt to test an idea.

**Current state** — A Rust workspace with an Axum liveness endpoint, an in-memory graph and a desktop inspector model. The desktop window, persistence, authentication, MCP and collaboration features are planned. Start with the [delivery plan](docs/roadmap.md).

## Run locally

Use stable Rust with Cargo, Clippy and rustfmt. No credentials or database are required.

```sh
cargo run --locked -p collaborative-board-server
```

In another terminal, run `curl http://127.0.0.1:3000/healthz`. Expect HTTP 200 and the body `ok`. Press Ctrl+C in the server terminal to stop. The server binds to loopback only.

## Check a change

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --workspace --locked
```

The [CI workflow](.github/workflows/check.yml) runs these checks on Linux, macOS and Windows. The current tests use local memory only.

## Find your way around

| Path | Responsibility |
|---|---|
| [apps/server](apps/server/src/main.rs) | Single backend process and transport entry point |
| [crates/domain](crates/domain/src/lib.rs) | Idea relationships and lineage invariants |
| [apps/desktop](apps/desktop/src/lib.rs) | Selected idea, immediate neighbors and evidence overlays |
| [Architecture](docs/architecture.md) | Service boundaries, deployment and storage decisions |
| [MVP](docs/specs/mvp.md) | User journeys, scope and acceptance tests |
| [Agent contract](docs/specs/agents.md) | REST and MCP operations, context, retries and handoffs |
| [Data integrity](docs/specs/data.md) | Permissions, graphs, concurrent writes and artifacts |
| [Desktop](docs/specs/desktop.md) | Interaction design and performance trial |
| [Contributor rules](AGENTS.md) | Change workflow and repository skills |

## License

[Apache-2.0](LICENSE) covers Collaborative Board. The [vendored Supabase skills](.agents/skills/README.md) retain their MIT license.
