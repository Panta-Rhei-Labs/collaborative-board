use crate::{App, Result};
use object_store::path::Path;
use std::time::Duration;

impl App {
    // Drain on startup as well as after commits. Never hold a database transaction
    // during network I/O. An interrupted or concurrent delete is safe to repeat.
    pub fn start_cleanup(&self) {
        let app = self.clone();
        tokio::spawn(async move {
            loop {
                let delay = match app.drain_deletions().await {
                    Ok(true) => Duration::from_secs(3600),
                    Ok(false) | Err(_) => {
                        eprintln!("Project file cleanup incomplete. Retrying in 30 seconds.");
                        Duration::from_secs(30)
                    }
                };
                tokio::select! {
                    _ = app.cleanup.notified() => {},
                    _ = tokio::time::sleep(delay) => {},
                    _ = app.pool.close_event() => break,
                }
            }
        });
    }

    async fn drain_deletions(&self) -> Result<bool> {
        let mut last = String::new();
        let mut complete = true;
        loop {
            let keys: Vec<(String, String, String)> = sqlx::query_as(
                "SELECT workspace_id,channel_id,artifact_id FROM pending_object_deletions
                 WHERE artifact_id > ?1 ORDER BY artifact_id LIMIT 64",
            )
            .bind(&last)
            .fetch_all(&self.pool)
            .await?;
            if keys.is_empty() {
                return Ok(complete);
            }
            let mut removed = Vec::new();
            for (workspace, channel, id) in keys {
                last.clone_from(&id);
                let key = Path::from_iter([workspace.as_str(), channel.as_str(), id.as_str()]);
                // If project deletion raced an upload, remove its bytes last.
                let _guard = self.object_locks.acquire(&id).await;
                if self.storage.remove(&key).await.is_ok() {
                    removed.push(id);
                } else {
                    complete = false;
                }
            }
            sqlx::query("DELETE FROM pending_object_deletions WHERE artifact_id IN (SELECT value FROM json_each(?1))")
                .bind(sqlx::types::Json(removed))
                .execute(&self.pool)
                .await?;
        }
    }
}
