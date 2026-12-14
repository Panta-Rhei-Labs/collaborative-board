# Production backend

Start feature branches from `develop` and target it in pull requests. Promote reviewed changes with a pull request from `develop` to `main`. Keep both branches in sync after promotion. The [Check workflow](../.github/workflows/check.yml) runs on pull requests and pushes to both branches. Only a push to `main` or a manual run on its current tip can deploy after the full test matrix passes.

## Service setup

Use one Railway service called `board-api` in `production`, with a generated HTTPS domain, a single replica for local notifications and a deployment health check at `/healthz`. Use the Dockerfile at the repository root. Leave GitHub auto-deploy disconnected to avoid bypassing the check job.

Keep these settings in the Railway service.

| Setting | Value |
|---|---|
| `PORT`, `BOARD_BIND` | `8080`, `0.0.0.0:8080` |
| `DATABASE_URL` | Restricted `board_app` login through the Supabase session pooler on port 5432 with `sslmode=verify-full`. The server sets session state on each connection. |
| `BOARD_SUPABASE_URL`, `BOARD_SUPABASE_PUBLISHABLE_KEY` | Project URL and publishable key |
| `BOARD_S3_ENDPOINT`, `BOARD_S3_REGION`, `BOARD_S3_BUCKET` | Project S3 endpoint, matching region and private bucket |
| `BOARD_S3_ACCESS_KEY_ID`, `BOARD_S3_SECRET_ACCESS_KEY` | Dedicated server credentials. Supabase S3 keys can access every bucket in the project. |

Apply [schema changes](../supabase/migrations/) and [runtime grants](../scripts/grant-runtime.sql) separately before promotion. Keep migration credentials, `BOARD_MIGRATE` and `BOARD_ADMIN_TOKEN` out of the service. Plan backward-compatible changes so the prior image can still use the database during rollback.

Store only the Railway production project token as `RAILWAY_TOKEN` in the GitHub `production` environment. Restrict that environment to the branch `main`, with no tags. Review workflow changes carefully because a project token can retrieve unsealed service variables.

## Verify and recover

Check the revision and health status in Railway. Confirm the startup logs report a listener on port 8080. A GET of `/healthz` should return `ok`. A GET of `/v1/directory` without credentials should return HTTP 401. Verify a real sign-in separately. Keep automated acceptance tests on disposable local systems.

For a failed rollout, inspect the failed deployment and retain the last healthy revision. To restore a previous compatible revision, use Railway's rollback control, then revert the change through review so the next deployment agrees with production. To retry after fixing configuration, run **Check** manually on the latest `main`.
