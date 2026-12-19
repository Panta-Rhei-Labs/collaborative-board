use collaborative_board_server::{App, migrate, pool, router};
use collaborative_board_storage::is_current;
use sqlx::sqlite::SqliteConnectOptions;
use std::{
    env,
    fs::{File, OpenOptions},
    io,
    path::{Path, PathBuf},
};
use tokio::net::TcpListener;

type StartupResult<T> = Result<T, Box<dyn std::error::Error>>;

fn database_path(url: &str) -> StartupResult<PathBuf> {
    let file_url = url.strip_suffix("?mode=rwc").unwrap_or(url);
    let invalid = "expected sqlite://path/to/board.sqlite3 on persistent local disk";
    if !file_url.starts_with("sqlite:") || file_url.contains('?') {
        return Err(invalid.into());
    }
    let options = file_url.parse::<SqliteConnectOptions>()?;
    let path = options.get_filename();
    let name = path.to_string_lossy();
    if name.is_empty() || name.starts_with("file:") || name == ":memory:" {
        return Err(invalid.into());
    }
    Ok(path.to_owned())
}

// Lock a sibling, never the database itself. The OS releases this advisory
// lock when the server exits, including after an unclean shutdown.
fn lock_board(path: &Path, create: bool) -> StartupResult<File> {
    let mut lock_path = path.as_os_str().to_owned();
    lock_path.push(".server.lock");
    let mut options = OpenOptions::new();
    options.read(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    if Path::new(&lock_path).is_symlink() {
        return Err("board lock must not be a symlink".into());
    }
    let guard = options
        .clone()
        .create(true)
        .truncate(false)
        .open(lock_path)?;
    guard
        .try_lock()
        .map_err(|_| "cannot lock SQLite board, check for an existing server")?;
    if !path.try_exists()? {
        if !create {
            return Err(
                "SQLite board does not exist. Run collaborative-board-server migrate first".into(),
            );
        }
        options.create_new(true).open(path)?;
    }
    let file = path.symlink_metadata()?;
    if !file.is_file() {
        return Err("board must be a regular file".into());
    }
    #[cfg(unix)]
    if std::os::unix::fs::MetadataExt::nlink(&file) != 1 {
        return Err("SQLite board must have a single path for WAL and locking".into());
    }
    Ok(guard)
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut term) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {},
                _ = term.recv() => {},
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}

#[tokio::main]
async fn main() -> StartupResult<()> {
    let mut args = env::args().skip(1);
    let migrate_only = match (args.next().as_deref(), args.next()) {
        (None, None) => false,
        (Some("migrate"), None) => true,
        _ => return Err("usage: collaborative-board-server [migrate]".into()),
    };
    let url = env::var("DATABASE_URL").map_err(|_| "DATABASE_URL must point to a SQLite file")?;
    let apply = migrate_only || env::var("BOARD_MIGRATE").as_deref() == Ok("true");
    let _guard = lock_board(&database_path(&url)?, apply)?;
    let pool = pool(&url).await.map_err(|_| "SQLite connection failed")?;
    if apply {
        migrate(&pool).await?;
        if migrate_only {
            pool.close().await;
            return Ok(());
        }
    } else if !is_current(&pool).await? {
        return Err("SQLite migration history differs from this build. Check versions and run migrations before serving".into());
    }
    let app =
        App::new(pool, env::var("BOARD_ADMIN_TOKEN").ok()).map_err(|e| io::Error::other(e.code))?;
    let listener =
        TcpListener::bind(env::var("BOARD_BIND").unwrap_or_else(|_| "127.0.0.1:3000".to_owned()))
            .await?;
    eprintln!("Listening on http://{}", listener.local_addr()?);
    app.start_cleanup();
    let shutdown_pool = app.pool.clone();
    axum::serve(listener, router(Some(app)))
        .with_graceful_shutdown(async move {
            shutdown_signal().await;
            shutdown_pool.close().await;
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

    #[test]
    fn only_accepts_persistent_files() {
        for url in [
            "postgres://host/db",
            "sqlite://",
            "sqlite::memory:",
            "sqlite://%3Amemory%3A",
            "sqlite:file:temp?mode=memory",
            "sqlite://board?mode=memory",
        ] {
            assert!(database_path(url).is_err(), "{url}");
        }
        assert_eq!(
            database_path("sqlite://lab%20results.sqlite?mode=rwc").unwrap(),
            Path::new("lab results.sqlite")
        );
    }

    #[test]
    fn excludes_another_server_until_guard_drops() -> StartupResult<()> {
        let directory = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir(&directory)?;
        let path = directory.join("board.sqlite");
        assert!(lock_board(&path, false).is_err());
        let guard = lock_board(&path, true)?;
        assert!(lock_board(&path, true).is_err());
        drop(guard);
        drop(lock_board(&path, false)?);
        std::fs::remove_dir_all(directory)?;
        Ok(())
    }

    #[tokio::test]
    async fn health_requires_no_credentials_or_database() {
        let request = Request::get("/healthz").body(Body::empty()).unwrap();
        let response = router(None).oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(to_bytes(response.into_body(), 2).await.unwrap(), "ok");
    }
}
