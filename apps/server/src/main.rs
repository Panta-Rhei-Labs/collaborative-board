use collaborative_board_server::{App, migrate, pool, router};
use std::{env, io};
use tokio::net::TcpListener;

#[tokio::main]
async fn main() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let migrate_only = match env::args().nth(1).as_deref() {
        None => false,
        Some("migrate") => true,
        _ => return Err("usage: collaborative-board-server [migrate]".into()),
    };
    // A health-only process or ephemeral local uploads would appear healthy on Railway.
    if !migrate_only && env::var_os("RAILWAY_SERVICE_ID").is_some() {
        for key in ["DATABASE_URL", "BOARD_SUPABASE_URL", "BOARD_S3_BUCKET"] {
            if !env::var(key).is_ok_and(|value| !value.trim().is_empty()) {
                return Err(format!("{key} is required on Railway").into());
            }
        }
    }
    let app = match env::var("DATABASE_URL") {
        Ok(url) => {
            let pool = pool(&url).await.map_err(|_| "database connection failed")?;
            if migrate_only || env::var("BOARD_MIGRATE").as_deref() == Ok("true") {
                migrate(&pool).await?;
                if migrate_only {
                    return Ok(());
                }
            }
            // During a hosted cutover the old replica stays in service until
            // this one has a usable schema. Never serve a partial upgrade.
            let max_wait = if env::var_os("RAILWAY_SERVICE_ID").is_some() {
                std::time::Duration::from_secs(180)
            } else {
                std::time::Duration::ZERO
            };
            let deadline = tokio::time::Instant::now() + max_wait;
            loop {
                let ready = sqlx::query_scalar::<_, bool>(
                    "SELECT has_table_privilege('channels', 'DELETE')
                    AND has_table_privilege('pending_object_deletions', 'SELECT')
                    AND has_table_privilege('pending_object_deletions', 'INSERT')
                    AND has_table_privilege('pending_object_deletions', 'DELETE')
                    AND has_column_privilege('idea_cards', 'creator_id', 'SELECT')
                    AND has_column_privilege('idea_cards', 'reported_subagent', 'SELECT')
                    AND has_column_privilege('messages', 'reported_subagent', 'SELECT')
                    AND has_column_privilege('events', 'reported_subagent', 'SELECT')
                    AND has_column_privilege('events', 'project_alias', 'SELECT')
                    AND has_column_privilege('events', 'project_alias', 'INSERT')
                    AND has_table_privilege('agent_grants', 'SELECT')
                    AND has_table_privilege('agent_grants', 'INSERT')
                    AND has_table_privilege('agent_grants', 'UPDATE')
                    AND has_table_privilege('agent_grants', 'DELETE')",
                )
                .fetch_one(&pool)
                .await;
                match ready {
                    Ok(true) => break,
                    Ok(false) => {}
                    Err(sqlx::Error::Database(e))
                        if matches!(e.code().as_deref(), Some("42P01" | "42703")) => {}
                    Err(_) => return Err("database readiness check failed".into()),
                }
                if tokio::time::Instant::now() >= deadline {
                    return Err("run migrations and check database grants".into());
                }
                eprintln!("Waiting for board schema and runtime grants");
                tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            }
            Some(
                App::new(pool, env::var("BOARD_ADMIN_TOKEN").ok())
                    .map_err(|e| io::Error::other(e.code))?,
            )
        }
        Err(env::VarError::NotPresent) if !migrate_only => {
            eprintln!(
                "No DATABASE_URL set. Only health checks and the API specification are enabled."
            );
            None
        }
        _ => return Err("DATABASE_URL is required".into()),
    };
    let listener =
        TcpListener::bind(env::var("BOARD_BIND").unwrap_or_else(|_| "127.0.0.1:3000".to_owned()))
            .await?;
    eprintln!("Listening on http://{}", listener.local_addr()?);
    if let Some(app) = &app {
        app.start_cleanup();
    }
    let shutdown_pool = app.as_ref().map(|app| app.pool.clone());
    axum::serve(listener, router(app))
        .with_graceful_shutdown(async move {
            let _ = tokio::signal::ctrl_c().await;
            if let Some(pool) = shutdown_pool {
                pool.close().await;
            }
        })
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::{Body, to_bytes},
        http::{Request, StatusCode},
    };
    use tower::ServiceExt;

    #[tokio::test]
    async fn health_requires_no_credentials_or_database() {
        let request = Request::get("/healthz").body(Body::empty()).unwrap();
        let response = router(None).oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(to_bytes(response.into_body(), 2).await.unwrap(), "ok");
    }
}
