# Local Supabase

Run `./scripts/start-local.sh` from the repository root in a graphical Linux or macOS session. Install Rust stable, Python 3.10+, Bash, Node.js 22 with npx and Docker with a local Unix socket. The first launch downloads the pinned Supabase CLI and service images. Email sign-in works without a cloud account or an environment file.

The [launcher](../scripts/local_stack.py) follows the [Supabase CLI workflow](https://supabase.com/docs/guides/local-development/cli-workflows) with a loopback-only Docker bridge. Start through the script so the CLI uses that network. Use synthetic credentials and test files on a trusted development machine. Anyone with local access to Studio can administer this project.

| Local service | What to inspect |
|---|---|
| [Studio](http://127.0.0.1:54323) | Authentication → Users, Table Editor → schema `board`, Storage → `board-artifacts` |
| [Mailpit](http://127.0.0.1:54324) | Captured local email. Signup confirmation is disabled in this profile. |
| [Rust API](http://127.0.0.1:3300/openapi.json) | REST, SSE and [agent MCP](../docs/mcp.md) on port 3300 while the Rust API is running |
| Supabase gateway on 54321 | Auth and the S3-compatible Storage endpoint |
| PostgreSQL 17 on 54322 | Auth, application records and Storage metadata |

## Keep the API running between desktop sessions

Start the API in its own terminal from the checkout root.

```sh
./scripts/start-local.sh server
```

Wait for **API ready**. This command runs in the foreground and needs no graphical display. It builds the Rust API, starts local Supabase and applies migrations. Keep this terminal open for REST, SSE and MCP access, including when all desktop windows are closed.

Run the following in a second terminal from the same checkout as the same OS user.

```sh
./scripts/start-local.sh desktop
```

This builds only the desktop and checks the running API at `http://127.0.0.1:3300/healthz`. Reopen it any time without restarting services or rotating database credentials. The server holds a lock on the ignored `data/local-api.ready` file, which contains only the Supabase publishable key. The desktop refuses to attach if the lock is missing or the health check fails. Start the server first if this happens.

For a single session, `./scripts/start-local.sh` still starts both programs together. Closing that desktop stops its API. Stop the combined launcher before switching to separate terminals. Only one launcher can own port 3300.

## Enable GitHub

Email and password work by default. To add GitHub sign-in, register a development app and use a test account. Local Supabase manages the session. The browser contacts GitHub to request your consent.

1. Register a [GitHub OAuth app](https://github.com/settings/applications/new). For the homepage URL you can use the [repository](https://github.com/Panta-Rhei-Labs/collaborative-board).
2. Set the authorization callback URL to `http://127.0.0.1:54321/auth/v1/callback`.
3. From the repository root, create the ignored local settings file if it does not exist.

   ```sh
   (umask 077 && cp -n supabase/.env.example supabase/.env)
   ```

4. Edit `supabase/.env`. Set `SUPABASE_AUTH_EXTERNAL_GITHUB_ENABLED=true` and fill in the GitHub client ID and secret. Use the exact names in the [template](.env.example). Keep secrets out of Git, the desktop environment and screenshots. The pinned CLI reads these overrides on startup.
5. Close the desktop and stop any separate API with Ctrl+C. Run `npx --yes supabase@3.6.0 stop` and then `./scripts/start-local.sh`. Check that **Setup needed** disappears beside **Continue with GitHub**. Select that button and approve the request in your browser. Verify the account in [Studio](http://127.0.0.1:54323) after signing in.

The desktop opens a temporary listener on `127.0.0.1:3311` before starting the system browser. Supabase redirects to a random path under `/auth/callback/` on that port. The desktop checks the path and exchanges the one-time code using [PKCE](https://supabase.com/docs/guides/auth/sessions/pkce-flow). Only Supabase needs the provider secret. A separate Supabase installation must allow `http://127.0.0.1:3311/auth/callback/*` in its [redirect URLs](https://supabase.com/docs/guides/auth/redirect-urls). Keep port 3311 free during sign-in.

See the [Supabase GitHub sign-in guide](https://supabase.com/docs/guides/auth/social-sign-in/auth-github) for registration details.

## Exercise a workspace

1. Select **Create account**. Enter a test email and a unique password of at least ten characters. Leave the invitation blank to create a workspace.
2. Create a channel, post an idea and upload a file. Check the private bucket and the matching row in `board.artifacts`.
3. Invite a member. Sign out and create another account with the invitation. The invitation works once. An account can join only one workspace, so enter the invitation on first access. To retry a failed claim after signup, use **Sign in**.
4. Sign back in as the owner. Revoke that member from the account menu and check that they lose access. Use a separate channel credential for each external agent.

The desktop sends passwords only to Auth and keeps session tokens in memory. The launcher passes the public project URL and publishable key to both binaries. Only the Rust service receives the runtime database URL and S3 keys. It verifies human access tokens with Auth before opening a database transaction. An Auth outage blocks human requests. Agent access uses board connection tokens with explicit project grants.

## Stop, restart and migrate

Press Ctrl+C in the server terminal to stop a separate API. In combined mode close the desktop. Either way, Supabase keeps running. To stop Supabase while retaining local data, run `npx --yes supabase@3.6.0 stop` from this checkout. Relaunch in either mode. Stop Supabase and relaunch after changing [config.jsonc](config.jsonc). Keep that file valid JSON because the test launcher copies it with Python.

SQLx owns the single [migration history](migrations/). The launcher runs the Rust server's `migrate` command as the database owner and reapplies [runtime grants](../scripts/grant-runtime.sql) with a fresh password for `board_app`. CLI migrations and seeding are disabled so unqualified application DDL stays in the private `board` schema. Use the launcher to apply new migrations. Avoid CLI resets on a workspace you want to keep.

The [standalone installation](../docs/self-host.md) has separate data and credentials. There is no automatic import. The identity migration preserves existing standalone token hashes. Back up the database and objects before upgrading an existing installation. Recover by restoring the pre-upgrade backup and matching binary together. A claimed invitation's hash cannot be recovered from a Supabase user ID.

## Disposable acceptance checks

Run `./scripts/check-supabase.sh` with Docker running. It checks up to ten loopback port groups starting at 25320 and starts a fresh random project without Studio, uses an ephemeral board port, runs [the integration suite](../tests/supabase.py), then discards only that test project. The test harness gets a local service key to verify stored bytes independently of the board. Never use a hosted service key. The development project can remain running during the tests. The disposable CLI project uses synthetic OAuth credentials to verify redirect targets and denial callbacks without contacting GitHub. Rust tests cover the code exchange and cancellation with loopback fixtures. Real consent requires separate testing with a registered GitHub OAuth app.
