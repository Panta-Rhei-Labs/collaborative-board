//! Owner-only hard deletion. PostgreSQL commits the file work with the removal.
use super::{
    App, Error, HeaderMap, Json, Path, Result, State, Value, authenticate, bearer, json, owner,
};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Confirmation {
    confirm_name: String,
    expected_cursor: i64,
}

pub(super) async fn delete_project(
    State(app): State<App>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(input): Json<Confirmation>,
) -> Result<Json<Value>> {
    let (mut tx, actor) = authenticate(&app, bearer(&headers)?).await?;
    owner(&actor)?;
    let (name, cursor): (String, i64) = sqlx::query_as(
        "SELECT name,cursor FROM channels WHERE workspace_id=$1 AND id=$2 FOR UPDATE",
    )
    .bind(&actor.workspace_id)
    .bind(&id)
    .fetch_one(&mut *tx)
    .await?;
    if input.confirm_name != name {
        return Err(Error::bad("confirmation_mismatch"));
    }
    if input.expected_cursor != cursor {
        return Err(Error::conflict("stale_cursor"));
    }

    // Writers may already hold their membership while waiting for this channel.
    // Never wait in the opposite order. A concurrent login also blocks removal.
    sqlx::query(
        "SELECT id FROM principals WHERE channel_id=$1 OR id IN
        (SELECT agent_id FROM agent_grants WHERE channel_id=$1) FOR UPDATE NOWAIT",
    )
    .bind(&id)
    .fetch_all(&mut *tx)
    .await
    .map_err(|err| match &err {
        sqlx::Error::Database(db) if db.code().as_deref() == Some("55P03") => {
            Error::conflict("project_busy")
        }
        _ => err.into(),
    })?;
    // Retire connections losing their last grant. Keep shared tokens intact.
    sqlx::query(
        "UPDATE principals p SET revoked=true WHERE id IN
                 (SELECT agent_id FROM agent_grants WHERE channel_id=$1)
                 AND NOT EXISTS (SELECT 1 FROM agent_grants g
                                 WHERE g.agent_id=p.id AND g.channel_id<>$1)",
    )
    .bind(&id)
    .execute(&mut *tx)
    .await?;
    // Keep a revoked Supabase binding reserved. Never promote it to workspace access.
    sqlx::query(
        "UPDATE principals SET revoked=true,channel_id=NULL
                 WHERE channel_id=$1 AND supabase_user_id IS NOT NULL",
    )
    .bind(&id)
    .execute(&mut *tx)
    .await?;
    let pending = sqlx::query(
        "INSERT INTO pending_object_deletions(workspace_id,channel_id,artifact_id)
         SELECT workspace_id,channel_id,id FROM artifacts
         WHERE channel_id=$1 AND external_uri IS NULL",
    )
    .bind(&id)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    sqlx::query("DELETE FROM channels WHERE workspace_id=$1 AND id=$2 RETURNING id")
        .bind(&actor.workspace_id)
        .bind(&id)
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    app.notify(&actor.workspace_id, None);
    if pending > 0 {
        app.cleanup.notify_one();
    }
    Ok(Json(json!({"id":id,"deleted":true,"files_queued":pending})))
}
