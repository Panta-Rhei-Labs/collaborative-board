# Production backend

Start feature branches from `develop` and target it in pull requests. Promote reviewed changes with a pull request from `develop` to `main`. Keep both branches in sync after promotion. The [Check workflow](../.github/workflows/check.yml) runs Linux, Windows and macOS checks on pull requests. A push to `main` or a manual run on its current tip deploys after Linux and Windows pass. A macOS runner shortage cannot stall the Linux server rollout.

## Service setup

Use one Railway service called `board-api` in `production`, with a generated HTTPS domain, a single replica for local notifications and a deployment health check at `/healthz`. Use the Dockerfile at the repository root. Leave GitHub auto-deploy disconnected to avoid bypassing the check job.

Keep these settings in the Railway service.

| Setting | Value |
|---|---|
| `PORT`, `BOARD_BIND` | `8080`, `0.0.0.0:8080` |
| `DATABASE_URL` | Restricted `board_app` login through the Supabase session pooler on port 5432 with `sslmode=verify-full`. The server sets session state on each connection. |
| `PGSSLROOTCERT` | Full multiline PEM from the [Supabase database CA](https://supabase.com/docs/guides/platform/ssl-enforcement). Keep full hostname verification enabled. |
| `BOARD_SUPABASE_URL`, `BOARD_SUPABASE_PUBLISHABLE_KEY` | Project URL and publishable key |
| `BOARD_S3_ENDPOINT`, `BOARD_S3_REGION`, `BOARD_S3_BUCKET` | Project S3 endpoint, matching region and private bucket |
| `BOARD_S3_ACCESS_KEY_ID`, `BOARD_S3_SECRET_ACCESS_KEY` | Dedicated server credentials. Supabase S3 keys can access every bucket in the project. |

Apply [schema changes](../supabase/migrations/) and [runtime grants](../scripts/grant-runtime.sql) separately from API startup. Keep migration credentials, `BOARD_MIGRATE` and `BOARD_ADMIN_TOKEN` out of the service. The [connection grant migration](specs/data.md#upgrade-to-connection-grants) requires a maintenance window and a matched restore for rollback. Stop older API instances before applying it, or drain the old version with an exclusive database lock during a coordinated cutover.

For a coordinated Railway deployment, stage the migration and grants in one transaction. Confirm the deployment health check uses `/healthz`. Start the checked build first. The new process waits up to 180 seconds for the schema and grants before binding its listener. When it reaches that wait, take an access exclusive lock on `board.principals` before the backfill. This drains earlier authenticated operations. Commit the migration and grants together. Old authenticated calls will fail until traffic switches because the previous server requires the removed column. Confirm the new revision serves authenticated requests as well as health checks.

For [project removal](specs/data.md#project-removal), drain older writers before enabling the new API. On existing installations, after migrating, grant `DELETE` on `board.channels` and `SELECT, INSERT, DELETE` on `board.pending_object_deletions` to the runtime role. These grants can be applied without rotating the login. Confirm that storage permits deleting managed objects.

Store only the Railway production project token as `RAILWAY_TOKEN` in the GitHub `production` environment. Restrict that environment to the branch `main`, with no tags. Review workflow changes carefully because a project token can retrieve unsealed service variables.

## Verify and recover

Check the revision and health status in Railway. Confirm the startup logs report a listener on port 8080. A GET of `/healthz` should return `ok`. A GET of `/v1/directory` without credentials should return HTTP 401. Verify a real sign-in separately. Keep automated acceptance tests on disposable local systems.

For a failed rollout, inspect the failed deployment and retain the last healthy revision. To restore a previous compatible revision, use Railway's rollback control, then revert the change through review so the next deployment agrees with production. To retry after fixing configuration, run **Check** manually on the latest `main`.

## Cut a release

1. Set the public repository variables `BOARD_URL`, `BOARD_SUPABASE_URL` and `BOARD_SUPABASE_PUBLISHABLE_KEY`. These values ship in the desktop executable. Never use a secret or service-role key.
2. Review the workspace version in `Cargo.toml` and update `Cargo.lock` with each version bump. Check the native build artifacts from the promotion PR. They expire after seven days.
3. After promotion, run **Actions → Check → Run workflow** on `main` with the release box selected. Leave **Include Apple silicon** enabled for all three platforms. Clear it to build only Linux and Windows when macOS runners are unavailable. This reruns checks and deployment, builds the [desktop archives](desktop-use.md#install-a-release), stages a draft release with SHA-256 checksums and pushes the versioned server image to `ghcr.io/panta-rhei-labs/collaborative-board`. Ordinary pushes deploy without publishing packages.
4. Check the package visibility, image revision, download integrity, sign-in and file access before publishing the draft. A draft is created before the image push, so inspect both if a run fails. Never overwrite a published version.
