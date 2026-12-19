//! JSON operations share MCP input validation. Resource routes support older clients.
use crate::{App, Error, Result, bearer, call};
use axum::{
    Extension, Json, Router,
    extract::{Path, Query, RawQuery, State},
    http::HeaderMap,
    routing::{get, patch, post},
};
use serde_json::{Value, json};
use std::collections::HashMap;

pub fn routes() -> Router<App> {
    Router::new()
        .route("/v1/operations/{operation}", post(invoke))
        .route(
            "/v1/channels/{channel_id}/artifacts",
            get(read).layer(Extension("list_artifacts")),
        )
        .route(
            "/v1/channels/{channel_id}/artifacts",
            post(mutate).layer(Extension("upload_artifact")),
        )
        .route(
            "/v1/artifacts/{artifact_id}",
            get(read).layer(Extension("get_artifact")),
        )
        .route(
            "/v1/artifacts/{artifact_id}/finalize",
            post(mutate).layer(Extension("finalize_artifact")),
        )
        .route(
            "/v1/channels/{channel_id}/ideas",
            get(read).layer(Extension("list_ideas")),
        )
        .route(
            "/v1/channels/{channel_id}/ideas",
            post(mutate).layer(Extension("create_idea")),
        )
        .route(
            "/v1/channels/{channel_id}/messages",
            get(read).layer(Extension("list_messages")),
        )
        .route(
            "/v1/channels/{channel_id}/messages",
            post(mutate).layer(Extension("post_message")),
        )
        .route(
            "/v1/channels/{channel_id}/context",
            get(read).layer(Extension("get_context")),
        )
        .route(
            "/v1/channels/{channel_id}/search",
            get(read).layer(Extension("search")),
        )
        .route(
            "/v1/ideas/{idea_id}",
            get(read).layer(Extension("get_idea")),
        )
        .route(
            "/v1/ideas/{idea_id}",
            patch(mutate).layer(Extension("update_idea")),
        )
        .route(
            "/v1/ideas/{idea_id}/links",
            post(mutate).layer(Extension("link_ideas")),
        )
        .route(
            "/v1/ideas/{idea_id}/experiments",
            post(mutate).layer(Extension("record_experiment")),
        )
        .route(
            "/v1/ideas/{idea_id}/handoffs",
            post(mutate).layer(Extension("handoff")),
        )
}

async fn invoke(
    State(app): State<App>,
    Path(name): Path<String>,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
    Json(args): Json<Value>,
) -> Result<Json<Value>> {
    let token = bearer(&headers)?;
    validate(&name, &args, query.as_deref())?;
    if let Some(header) = headers.get("idempotency-key")
        && !header
            .to_str()
            .is_ok_and(|key| args["idempotency_key"] == key)
    {
        return Err(Error::bad("conflicting_key"));
    }
    Ok(Json(call(&app, token, &name, args).await?))
}

// Never silently turn a DM into a public post by ignoring recipient_id.
fn validate(name: &str, args: &Value, query: Option<&str>) -> Result<()> {
    let operation = crate::mcp::find(name).ok_or_else(Error::not_found)?;
    if query.is_some_and(|q| !q.is_empty()) || !(operation.accepts)(args) {
        return Err(Error::bad("invalid_input"));
    }
    Ok(())
}

fn bind(mut args: Value, path: HashMap<String, String>) -> Result<Value> {
    let fields = args.as_object_mut().ok_or(Error::bad("invalid_input"))?;
    for (key, value) in path {
        if let Some(old) = fields.insert(key, json!(value))
            && old != value
        {
            return Err(Error::bad("conflicting_path"));
        }
    }
    Ok(args)
}

async fn read(
    State(app): State<App>,
    Extension(op): Extension<&'static str>,
    headers: HeaderMap,
    Path(path): Path<HashMap<String, String>>,
    Query(args): Query<Value>,
) -> Result<Json<Value>> {
    let args = bind(args, path)?;
    Ok(Json(call(&app, bearer(&headers)?, op, args).await?))
}

async fn mutate(
    State(app): State<App>,
    Extension(op): Extension<&'static str>,
    headers: HeaderMap,
    Path(path): Path<HashMap<String, String>>,
    RawQuery(query): RawQuery,
    Json(input): Json<Value>,
) -> Result<Json<Value>> {
    let token = bearer(&headers)?;
    let mut args = bind(input, path)?;
    args["idempotency_key"] = json!(headers.get("idempotency-key").and_then(|k| k.to_str().ok()));
    if op == "post_message" {
        validate(op, &args, query.as_deref())?;
    }
    Ok(Json(call(&app, token, op, args).await?))
}
