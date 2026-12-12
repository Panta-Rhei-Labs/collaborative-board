use crate::{Actor, App, Db, Error, Result, bearer, call, required};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::HeaderMap,
    response::{
        IntoResponse, Response, Sse,
        sse::{Event, KeepAlive},
    },
    routing::{get, patch},
};
use serde_json::{Value, json};
use std::{convert::Infallible, time::Duration};

pub fn routes() -> Router<App> {
    Router::new()
        .route("/v1/channels/{channel_id}/events", get(events))
        .route("/v1/channels/{channel_id}/changes", get(changes))
        .route("/v1/channels/{channel_id}", patch(update))
}

pub async fn edit(db: &mut Db, actor: &Actor, channel_id: &str, args: &Value) -> Result<Value> {
    if actor.role != "owner" {
        return Err(Error::forbidden());
    }
    let cursor = args["expected_cursor"]
        .as_i64()
        .ok_or(Error::bad("invalid_cursor"))?;
    let context = required(args, "context", 16000)?;
    let updated = sqlx::query("UPDATE channels SET context=$1 WHERE id=$2 AND cursor=$3")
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
    let head: i64 = sqlx::query_scalar("SELECT cursor FROM channels WHERE id=$1")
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
    let mut items:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object('actor_id',actor_id,'operation',operation,'result',result,'cursor',cursor,'created_at',created_at) FROM events WHERE channel_id=$1 AND cursor>$2 ORDER BY cursor LIMIT $3")
        .bind(id).bind(after).bind(limit).fetch_all(db).await?;
    // Preserve cursor continuity without disclosing unverified file metadata.
    for event in &mut items {
        if event["operation"] == "upload_artifact"
            && event["result"]["status"] == "reserved"
            && event["actor_id"] != actor.id
        {
            event["result"] = Value::Null;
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
    let mut batch = call(&app, &token, "get_changes", args.clone()).await?;
    let stream = async_stream::stream! {
        while let Some(items)=batch["items"].as_array() {
            for item in items {
                yield Ok::<_,Infallible>(Event::default().id(item["cursor"].to_string()).data(item.to_string()));
            }
            if items.is_empty() {tokio::time::sleep(Duration::from_millis(800)).await;}
            args["after"]=batch["cursor"].take();
            let Ok(next)=call(&app,&token,"get_changes",args.clone()).await else {break};
            batch=next;
        }
    };
    Ok(Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response())
}
