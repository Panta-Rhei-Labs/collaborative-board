use crate::{
    Actor, App, Db, Error, Result, authenticate_read, bearer, call, dispatch, identity, required,
};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{
        IntoResponse, Response, Sse,
        sse::{Event, KeepAlive},
    },
    routing::{get, patch},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{convert::Infallible, time::Duration};
use tokio::{
    sync::broadcast,
    time::{Instant, timeout_at},
};

pub fn routes() -> Router<App> {
    Router::new()
        .route("/v1/directory", get(directory))
        .route("/v1/channels/{channel_id}/events", get(events))
        .route("/v1/channels/{channel_id}/changes", get(changes))
        .route("/v1/channels/{channel_id}", patch(update))
}

// A notification only prompts a fresh authorized read. SQLite owns the state.
#[derive(Clone)]
pub(crate) struct Change {
    workspace: String,
    channel: Option<String>,
}

impl Change {
    fn matches(&self, workspace: &str, channel: Option<&str>) -> bool {
        self.workspace == workspace
            && (channel.is_none() || self.channel.is_none() || self.channel.as_deref() == channel)
    }
}

impl App {
    pub(crate) fn notify(&self, workspace: &str, channel: Option<String>) {
        let _ = self.changes.send(Change {
            workspace: workspace.to_owned(),
            channel,
        });
    }
}

pub(super) const MAX_WAIT: u64 = 20;

async fn wait_for_change(
    receiver: &mut broadcast::Receiver<Change>,
    workspace: &str,
    channel: Option<&str>,
    deadline: Instant,
) -> bool {
    while Instant::now() < deadline {
        match timeout_at(deadline, receiver.recv()).await {
            Err(_) => return false,
            // A slow consumer may have missed a relevant commit.
            Ok(Err(_)) => return true,
            Ok(Ok(change)) if change.matches(workspace, channel) => return true,
            _ => {}
        }
    }
    false
}

#[derive(Deserialize)]
struct Poll {
    #[serde(default)]
    wait: u64,
}

async fn directory(
    State(app): State<App>,
    headers: HeaderMap,
    Query(poll): Query<Poll>,
) -> Result<Response> {
    if poll.wait > MAX_WAIT {
        return Err(Error::bad("invalid_wait"));
    }
    let token = bearer(&headers)?;
    let previous = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok());
    let deadline = Instant::now() + Duration::from_secs(poll.wait);
    loop {
        // Subscribe before reading, and release all locks before waiting.
        let mut changes = app.changes.subscribe();
        let (mut tx, actor) = authenticate_read(&app, token).await?;
        let (tag, body) = identity::directory(&mut tx, &actor, previous).await?;
        tx.commit().await?;
        if let Some(body) = body {
            return Ok((
                [
                    (header::ETAG, tag.as_str()),
                    (header::HeaderName::from_static("x-board-operations"), "1"),
                    (header::CONTENT_TYPE, "application/json"),
                ],
                body,
            )
                .into_response());
        }
        let changed = tokio::select! {
            _ = app.pool.close_event() => false,
            signal = wait_for_change(
            &mut changes,
            &actor.workspace_id,
            actor.channel_id.as_deref(),
            deadline,
        ) => signal,
        };
        if !changed {
            return Ok((StatusCode::NOT_MODIFIED, [(header::ETAG, tag)]).into_response());
        }
    }
}

pub async fn edit(db: &mut Db, actor: &Actor, channel_id: &str, args: &Value) -> Result<Value> {
    if actor.role != "owner" {
        return Err(Error::forbidden());
    }
    let cursor = args["expected_cursor"]
        .as_i64()
        .ok_or(Error::bad("invalid_cursor"))?;
    let context = required(args, "context", 16000)?;
    let updated = sqlx::query("UPDATE channels SET context=?1 WHERE id=?2 AND cursor=?3")
        .bind(context)
        .bind(channel_id)
        .bind(cursor)
        .execute(db)
        .await?;
    if updated.rows_affected() != 1 {
        return Err(Error::conflict("stale_revision"));
    }
    Ok(json!({"id":channel_id,"context":context,"cursor":cursor+1}))
}

async fn update(
    State(app): State<App>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(mut input): Json<Value>,
) -> Result<Json<Value>> {
    if !input.is_object() {
        return Err(Error::bad("invalid_input"));
    }
    input["channel_id"] = Value::String(id);
    input["idempotency_key"] = json!(headers.get("idempotency-key").and_then(|k| k.to_str().ok()));
    Ok(Json(
        call(&app, bearer(&headers)?, "update_channel", input).await?,
    ))
}

pub async fn page(db: &mut Db, actor: &Actor, id: &str, args: &Value) -> Result<Value> {
    let after = match &args["after"] {
        Value::Null => 0,
        Value::String(s) => s.parse().map_err(|_| Error::bad("invalid_cursor"))?,
        v => v.as_i64().ok_or(Error::bad("invalid_cursor"))?,
    };
    if after < 0 {
        return Err(Error::bad("invalid_cursor"));
    }
    let head: i64 = sqlx::query_scalar("SELECT cursor FROM channels WHERE id=?1")
        .bind(id)
        .fetch_one(&mut *db)
        .await?;
    if after > head {
        return Err(Error {
            status: axum::http::StatusCode::GONE,
            code: "resync_required",
        });
    }
    if after == head {
        return Ok(json!({"cursor":head,"items":[]}));
    }
    let limit = if args["_stream"] == true { 1i64 } else { 100 };
    let mut items: Vec<Value> = sqlx::query_scalar(
        "SELECT json_object('actor_id',actor_id,'project_alias',project_alias,'reported_subagent',reported_subagent,
            'operation',operation,'result',json(result),'cursor',cursor,'created_at',created_at)
         FROM events WHERE channel_id=?1 AND cursor>?2 ORDER BY cursor LIMIT ?3",
    )
    .bind(id)
    .bind(after)
    .bind(limit)
    .fetch_all(db)
    .await?;
    // Preserve cursor continuity without disclosing unverified file metadata.
    for event in &mut items {
        if event["operation"] == "upload_artifact"
            && event["result"]["status"] == "reserved"
            && event["actor_id"] != actor.id
        {
            event["result"] = Value::Null;
            event["reported_subagent"] = Value::Null;
            event["project_alias"] = Value::Null;
        }
    }
    let cursor = items
        .last()
        .map_or(after, |item| item["cursor"].as_i64().unwrap_or(after));
    Ok(json!({"items":items,"cursor":cursor}))
}

async fn changes(
    State(app): State<App>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(mut args): Query<Value>,
) -> Result<Json<Value>> {
    args["channel_id"] = json!(id);
    Ok(Json(
        call(&app, bearer(&headers)?, "get_changes", args).await?,
    ))
}

async fn events(
    State(app): State<App>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(mut args): Query<Value>,
) -> Result<Response> {
    let token = bearer(&headers)?.to_owned();
    args["channel_id"] = json!(id);
    if let Some(cursor) = headers.get("last-event-id") {
        args["after"] = json!(cursor.to_str().map_err(|_| Error::bad("invalid_cursor"))?);
    }
    args["_stream"] = json!(true);
    let mut changes = app.changes.subscribe();
    let (mut batch, actor) = dispatch(&app, &token, "get_changes", args.clone()).await?;
    let stream = async_stream::stream! {
        while let Some(items) = batch["items"].as_array() {
            for item in items {
                yield Ok::<_, Infallible>(
                    Event::default().id(item["cursor"].to_string()).data(item.to_string())
                );
            }
            if items.is_empty() {
                let deadline = Instant::now() + Duration::from_secs(MAX_WAIT);
                tokio::select! {
                    _ = app.pool.close_event() => break,
                    _ = wait_for_change(&mut changes, &actor.workspace_id, Some(&id), deadline) => {}
                }
            }
            changes = app.changes.subscribe();
            args["after"] = batch["cursor"].take();
            let Ok(next) = call(&app, &token, "get_changes", args.clone()).await else { break };
            batch = next;
        }
    };
    Ok(Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn waits_filter_unrelated_commits_and_recover_after_lag() {
        let (sender, mut receiver) = broadcast::channel(4);
        let send = |workspace: &str, channel: Option<&str>| {
            assert!(
                sender
                    .send(Change {
                        workspace: workspace.into(),
                        channel: channel.map(str::to_owned),
                    })
                    .is_ok()
            );
        };
        let deadline = Instant::now() + Duration::from_secs(2);
        send("control", None);
        send("lab", Some("other"));
        send("lab", Some("project"));
        assert!(wait_for_change(&mut receiver, "lab", Some("project"), deadline).await);
        assert!(receiver.is_empty());
        send("lab", None);
        assert!(wait_for_change(&mut receiver, "lab", Some("project"), deadline).await);
        send("lab", Some("project"));
        for _ in 0..4 {
            send("control", None);
        }
        assert!(wait_for_change(&mut receiver, "lab", None, deadline).await);
    }
}
