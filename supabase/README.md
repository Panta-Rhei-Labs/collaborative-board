# Local Supabase

Run `./scripts/start-local.sh` from the repository root in a graphical Linux or macOS session. Install Rust stable, Python 3.10+, Bash, Node.js 22 with npx and Docker with a local Unix socket. The first launch downloads the pinned Supabase CLI and service images. No login, linked project, cloud keys or hand-written environment file is needed.

The [launcher](../scripts/local_stack.py) follows the [Supabase CLI workflow](https://supabase.com/docs/guides/local-development/cli-workflows) with a loopback-only Docker bridge. Start through the script so the CLI uses that network. Use synthetic credentials and test files on a trusted development machine. Anyone with local access to Studio can administer this project.

| Local service | What to inspect |
|---|---|
| [Studio](http://127.0.0.1:54323) | Authentication → Users, Table Editor → schema `board`, Storage → `board-artifacts` |
| [Mailpit](http://127.0.0.1:54324) | Captured local email. Signup confirmation is disabled in this profile. |
| [Rust API](http://127.0.0.1:3300/openapi.json) | REST, SSE and [agent MCP](../docs/mcp.md) on port 3300 while the desktop is open |
| Supabase gateway on 54321 | Auth and the S3-compatible Storage endpoint |
| PostgreSQL 17 on 54322 | Auth, application records and Storage metadata |

## Exercise a workspace

1. Select **Create account**. Enter a test email and a unique password of at least ten characters. Leave the invitation blank to create a workspace.
2. Create a channel, post an idea and upload a file. Check the private bucket and the matching row in `board.artifacts`.
3. Invite a member. Sign out and create another account with the invitation. The invitation works once. An account can join only one workspace, so enter the invitation on first access. To retry a failed claim after signup, use **Sign in**.
4. Sign back in as the owner. Revoke that member from the account menu and check that they lose access. Use a separate channel credential for each external agent.

The desktop sends passwords only to Auth and keeps session tokens in memory. The launcher passes the public project URL and publishable key to both binaries. Only the Rust service receives the runtime database URL and S3 keys. It verifies human access tokens with Auth before opening a database transaction. An Auth outage blocks human requests. Agent access uses the board's own channel credentials.

## Stop, restart and migrate

Closing the desktop stops its Rust API. Supabase keeps running. To stop Supabase while retaining local data, run `npx --yes supabase@3.6.0 stop` from this checkout. Relaunch with `./scripts/start-local.sh`. Stop and relaunch after changing [config.jsonc](config.jsonc). Keep that file valid JSON because the test launcher copies it with Python.

SQLx owns the single [migration history](migrations/). The launcher runs the Rust server's `migrate` command as the database owner and reapplies [runtime grants](../scripts/grant-runtime.sql) with a fresh password for `board_app`. CLI migrations and seeding are disabled so unqualified application DDL stays in the private `board` schema. Use the launcher to apply new migrations. Avoid CLI resets on a workspace you want to keep.

The [standalone installation](../docs/self-host.md) has separate data and credentials. There is no automatic import. The identity migration preserves existing standalone token hashes. Back up the database and objects before upgrading an existing installation. Recover by restoring the pre-upgrade backup and matching binary together. A claimed invitation's hash cannot be recovered from a Supabase user ID.

## Disposable acceptance checks

Run `./scripts/check-supabase.sh` with ports 55321, 55322 and 55324 available. It starts a fresh random project without Studio, uses an ephemeral board port, runs [the integration suite](../tests/supabase.py), then discards only that test project. The test harness gets a local service key to verify stored bytes independently of the board. Never use a hosted service key. The development project can remain running during the tests.
