//! Artifact metadata and authenticated content exchange. No public object URLs.
mod cleanup;
mod content;
mod storage;

use crate::{Actor, Db, Error, Result, required};
use axum::http::Uri;
use serde_json::{Value, json};
use storage::MAX_BYTES;
use uuid::Uuid;

pub use content::routes;
pub(crate) use content::verify_upload;

/// Serialize PUT and cleanup of the same key without growing a map of locks.
/// A collision only delays file transfers. No SQLite transaction waits for a lock.
#[derive(Default)]
pub(crate) struct ObjectLocks([tokio::sync::Mutex<()>; 32]);

impl ObjectLocks {
    async fn acquire(&self, id: &str) -> tokio::sync::MutexGuard<'_, ()> {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut hash = DefaultHasher::new();
        id.hash(&mut hash);
        self.0[hash.finish() as usize % self.0.len()].lock().await
    }
}

pub use storage::Storage;

pub async fn run(
    db: &mut Db,
    actor: &Actor,
    channel_id: &str,
    op: &str,
    args: &Value,
) -> Result<Value> {
    match op {
        "upload_artifact" => reserve(db, actor, channel_id, args).await,
        "list_artifacts" => list(db, channel_id, args).await,
        "get_artifact" => metadata(db, channel_id, required(args, "artifact_id", 64)?, false).await,
        "finalize_artifact" => {
            let id = required(args, "artifact_id", 64)?;
            content::finalize(db, actor, channel_id, id).await?;
            metadata(db, channel_id, id, false).await
        }
        _ => Err(Error::bad("unknown_operation")),
    }
}

fn optional<'a>(args: &'a Value, key: &str, max: usize) -> Result<Option<&'a str>> {
    if args[key].is_null() {
        Ok(None)
    } else {
        required(args, key, max).map(Some)
    }
}

fn valid_filename(name: &str) -> bool {
    !matches!(name, "." | "..")
        && !name.contains(['/', '\\', ':'])
        && !name.chars().any(char::is_control)
}

fn valid_locator(raw: &str) -> bool {
    let Ok(uri) = raw.parse::<Uri>() else {
        return false;
    };
    matches!(uri.scheme_str(), Some("https" | "s3"))
        && uri.host().is_some_and(|host| !host.is_empty())
        && !raw.contains(['?', '#', '@', '\\'])
}

async fn reserve(db: &mut Db, actor: &Actor, channel: &str, args: &Value) -> Result<Value> {
    let filename = required(args, "filename", 255)?;
    if !valid_filename(filename) {
        return Err(Error::bad("invalid_filename"));
    }
    let media_type = optional(args, "media_type", 128)?.unwrap_or("application/octet-stream");
    let external = optional(args, "external_uri", 2048)?;
    let revision = optional(args, "external_revision", 128)?;
    if external.is_some_and(|uri| !valid_locator(uri)) || (external.is_none() && revision.is_some())
    {
        return Err(Error::bad("invalid_external_uri"));
    }
    let size = match args.get("size") {
        None | Some(Value::Null) if external.is_some() => None,
        _ => Some(
            args["size"]
                .as_i64()
                .filter(|&n| n >= 0 && (external.is_some() || n <= MAX_BYTES as i64))
                .ok_or_else(|| Error::bad("invalid_size"))?,
        ),
    };
    let digest = optional(args, "sha256", 64)?.map(str::to_ascii_lowercase);
    if digest
        .as_ref()
        .is_some_and(|s| s.len() != 64 || !s.bytes().all(|b| b.is_ascii_hexdigit()))
        || (external.is_none() && digest.is_none())
    {
        return Err(Error::bad("invalid_sha256"));
    }

    let idea = optional(args, "idea_id", 64)?;
    let experiment = optional(args, "experiment_id", 64)?;
    if experiment.is_some() && idea.is_none() {
        return Err(Error::bad("missing_idea_id"));
    }
    let id = Uuid::new_v4().to_string();
    let inserted = sqlx::query(
        "INSERT INTO artifacts
         (id, workspace_id, channel_id, actor_id, idea_id, experiment_id,
          filename, media_type, size, sha256, external_uri, external_revision, finalized_at)
         SELECT ?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,
                CASE WHEN ?11 IS NOT NULL THEN strftime('%Y-%m-%dT%H:%M:%fZ','now') END
         WHERE (?5 IS NULL OR EXISTS (
            SELECT 1 FROM ideas WHERE channel_id = ?3 AND id = ?5
         )) AND (?6 IS NULL OR EXISTS (
            SELECT 1 FROM experiments WHERE channel_id = ?3 AND idea_id = ?5 AND id = ?6
         ))",
    )
    .bind(&id)
    .bind(&actor.workspace_id)
    .bind(channel)
    .bind(&actor.id)
    .bind(idea)
    .bind(experiment)
    .bind(filename)
    .bind(media_type)
    .bind(size)
    .bind(digest)
    .bind(external)
    .bind(revision)
    .execute(&mut *db)
    .await?;
    if inserted.rows_affected() != 1 {
        return Err(Error::not_found());
    }
    metadata(db, channel, &id, true).await
}

async fn metadata(db: &mut Db, channel: &str, id: &str, include_pending: bool) -> Result<Value> {
    sqlx::query_scalar(
        "SELECT record FROM artifact_metadata a
         WHERE channel_id = ?1 AND id = ?2 AND (?3 OR finalized_at IS NOT NULL)",
    )
    .bind(channel)
    .bind(id)
    .bind(include_pending)
    .fetch_optional(db)
    .await?
    .ok_or_else(Error::not_found)
}

async fn list(db: &mut Db, channel: &str, args: &Value) -> Result<Value> {
    const PAGE: i64 = 100;
    let idea = optional(args, "idea_id", 64)?;
    let experiment = optional(args, "experiment_id", 64)?;
    let shared = match &args["shared"] {
        Value::Bool(b) => *b,
        Value::Null => false,
        Value::String(s) => s.parse().map_err(|_| Error::bad("invalid_shared"))?,
        _ => return Err(Error::bad("invalid_shared")),
    };
    let offset = match &args["offset"] {
        Value::Null => Some(0),
        Value::String(s) => s.parse().ok(),
        n => n.as_i64(),
    }
    .filter(|n| (0..=i32::MAX as i64).contains(n))
    .ok_or_else(|| Error::bad("invalid_offset"))?;
    let mut items: Vec<Value> = sqlx::query_scalar(
        "SELECT record FROM artifact_metadata a
         WHERE channel_id = ?1 AND finalized_at IS NOT NULL
           AND (?2 IS NULL OR idea_id = ?2)
           AND (?3 IS NULL OR experiment_id = ?3)
           AND (NOT ?4 OR idea_id IS NULL)
         ORDER BY finalized_at DESC, id LIMIT ?5 OFFSET ?6",
    )
    .bind(channel)
    .bind(idea)
    .bind(experiment)
    .bind(shared)
    .bind(PAGE + 1)
    .bind(offset)
    .fetch_all(db)
    .await?;
    let more = items.len() > PAGE as usize;
    items.truncate(PAGE as usize);
    Ok(json!({"items":items, "next_offset":more.then_some(offset + PAGE)}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_names_never_contain_path_components() {
        for name in ["../a", "a/b", "..", "a\\b", "a:b", "a\nb"] {
            assert!(!valid_filename(name));
        }
        assert!(valid_filename("my study.csv"));
    }

    #[test]
    fn references_are_stable_locators_only() {
        for locator in [
            "http://example.org",
            "file:///tmp/model",
            "https://user:pw@example.org",
            "https://example.org/key?token=x",
            "https://example.org/#token",
        ] {
            assert!(!valid_locator(locator));
        }
        assert!(valid_locator("s3://bucket/key"));
        assert!(valid_locator("https://example.org/revisions/7"));
    }
}
