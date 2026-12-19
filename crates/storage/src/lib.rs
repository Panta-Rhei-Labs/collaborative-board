//! Connection policy and ordered SQLite migrations, shared by the server and offline tools.
use sqlx::{
    SqlitePool,
    migrate::{Migrate, MigrateError, Migrator},
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
};
use std::{str::FromStr, time::Duration};

/// Keep the live database on local disk. WAL allows concurrent readers while
/// writers serialize through BEGIN IMMEDIATE at the application boundary.
pub async fn pool(url: &str) -> Result<SqlitePool, sqlx::Error> {
    let options = SqliteConnectOptions::from_str(url)?
        .create_if_missing(true)
        .foreign_keys(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Full)
        .busy_timeout(Duration::from_secs(10));
    SqlitePoolOptions::new()
        .max_connections(8)
        .acquire_timeout(Duration::from_secs(15))
        .connect_with(options)
        .await
}

static MIGRATIONS: Migrator = sqlx::migrate!("./migrations");

pub async fn migrate(pool: &SqlitePool) -> Result<(), MigrateError> {
    MIGRATIONS.run(pool).await
}

/// Verify the complete installed history without applying pending migrations.
/// A newer server's schema must never be opened by an older executable.
pub async fn is_current(pool: &SqlitePool) -> Result<bool, MigrateError> {
    let mut db = pool.acquire().await?;
    if let Some(version) = db.dirty_version().await? {
        return Err(MigrateError::Dirty(version));
    }
    let applied = db.list_applied_migrations().await?;
    let expected = MIGRATIONS
        .iter()
        .filter(|m| !m.migration_type.is_down_migration());
    Ok(expected
        .map(|m| (m.version, m.checksum.as_ref()))
        .eq(applied.iter().map(|m| (m.version, m.checksum.as_ref()))))
}
