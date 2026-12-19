//! Shared application boundary for HTTP and agent calls.
mod files;
mod http_api;
mod identity;
mod mcp;
mod openapi;
mod ops;
mod social;
mod streams;

use axum::{
    Json, Router,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
};
pub use collaborative_board_storage::{migrate, pool};
pub use identity::{Actor, authenticate, authenticate_read, authorize, bearer};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;

pub type Db = sqlx::SqliteConnection;
pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone)]
pub struct App {
    pub pool: SqlitePool,
    pub storage: files::Storage,
    object_locks: std::sync::Arc<files::ObjectLocks>,
    cleanup: std::sync::Arc<tokio::sync::Notify>,
    changes: tokio::sync::broadcast::Sender<streams::Change>,
    admin: Option<[u8; 32]>,
}

#[derive(Debug)]
pub struct Error {
    pub status: StatusCode,
    pub code: &'static str,
}

impl Error {
    pub fn bad(code: &'static str) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            code,
        }
    }
    pub fn conflict(code: &'static str) -> Self {
        Self {
            status: StatusCode::CONFLICT,
            code,
        }
    }
    pub fn unauthorized() -> Self {
        Self {
            status: StatusCode::UNAUTHORIZED,
            code: "unauthenticated",
        }
    }
    pub fn forbidden() -> Self {
        Self {
            status: StatusCode::FORBIDDEN,
            code: "forbidden",
        }
    }
    pub fn not_found() -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            code: "not_found",
        }
    }
    pub fn internal() -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            code: "internal_error",
        }
    }
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        (self.status, Json(json!({"error":self.code}))).into_response()
    }
}

impl From<sqlx::Error> for Error {
    fn from(err: sqlx::Error) -> Self {
        match err {
            sqlx::Error::RowNotFound => Self::not_found(),
            sqlx::Error::Database(e) if e.is_unique_violation() => Self::conflict("already_exists"),
            sqlx::Error::Database(e) if e.is_check_violation() || e.is_foreign_key_violation() => {
                Self::bad("invalid_record")
            }
            sqlx::Error::Database(e) => {
                eprintln!("SQLite error code {:?}", e.code());
                Self::internal()
            }
            _ => {
                eprintln!("Database request failed");
                Self::internal()
            }
        }
    }
}

pub fn required<'a>(args: &'a Value, key: &str, max: usize) -> Result<&'a str> {
    args[key]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= max && !s.contains('\0'))
        .ok_or(Error::bad("invalid_input"))
}

impl App {
    pub fn new(pool: SqlitePool, admin: Option<String>) -> Result<Self> {
        if admin
            .as_ref()
            .is_some_and(|s| s.len() < 32 || !s.bytes().all(|b| b.is_ascii_graphic()))
        {
            return Err(Error::bad("invalid_admin_token"));
        }
        Ok(Self {
            pool,
            storage: files::Storage::from_env()?,
            object_locks: Default::default(),
            cleanup: Default::default(),
            changes: tokio::sync::broadcast::Sender::new(128),
            admin: admin.map(|s| Sha256::digest(s.as_bytes()).into()),
        })
    }
}

pub fn router(app: Option<App>) -> Router {
    let health = Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .route("/openapi.json", get(openapi::serve));
    let Some(app) = app else { return health };
    health
        .merge(
            identity::routes()
                .merge(streams::routes())
                .merge(http_api::routes())
                .merge(files::routes())
                .with_state(app.clone()),
        )
        .merge(mcp::routes(app))
        .layer(axum::middleware::map_response(
            |mut r: Response| async move {
                r.headers_mut().insert(
                    "cache-control",
                    axum::http::HeaderValue::from_static("no-store"),
                );
                r.headers_mut().insert(
                    "x-content-type-options",
                    axum::http::HeaderValue::from_static("nosniff"),
                );
                r
            },
        ))
}

/// Gate every transport at the same transaction boundary.
pub async fn call(app: &App, token: &str, op: &str, args: Value) -> Result<Value> {
    dispatch(app, token, op, args).await.map(|(value, _)| value)
}

async fn dispatch(app: &App, token: &str, op: &str, args: Value) -> Result<(Value, Actor)> {
    // Uploaded objects are immutable. Verify outside SQLite, then repeat all
    // authorization and pending-state checks within the publication transaction.
    if op == "finalize_artifact" {
        files::verify_upload(app, token, required(&args, "artifact_id", 64)?).await?;
    }
    // Take the writer slot before checking mutable authorization or revisions.
    let (mut tx, actor) = match op {
        "list_channels" | "list_principals" | "get_changes" | "list_artifacts" | "get_artifact"
        | "list_ideas" | "get_idea" | "list_messages" | "search" | "get_context" | "list_dms"
        | "list_activity" | "list_subscriptions" => authenticate_read(app, token).await?,
        _ => authenticate(app, token).await?,
    };
    let mut changed = None;
    actor.check_permission(op)?;
    let result = match op {
        "list_channels" => identity::list(&mut tx, &actor).await?,
        "list_principals" => identity::members(&mut tx, &actor).await?,
        _ => {
            let resolved: String;
            let channel = match op {
                "get_idea" | "update_idea" | "link_ideas" | "record_experiment" | "handoff" => {
                    resolved = sqlx::query_scalar("SELECT channel_id FROM ideas WHERE id=?1")
                        .bind(required(&args, "idea_id", 64)?)
                        .fetch_one(&mut *tx)
                        .await?;
                    resolved.as_str()
                }
                "get_artifact" | "finalize_artifact" => {
                    resolved = sqlx::query_scalar("SELECT channel_id FROM artifacts WHERE id=?1")
                        .bind(required(&args, "artifact_id", 64)?)
                        .fetch_one(&mut *tx)
                        .await?;
                    resolved.as_str()
                }
                _ => required(&args, "channel_id", 64)?,
            };
            authorize(&mut tx, &actor, channel).await?;
            actor.check_project(channel, op)?;
            match op {
                "send_dm" | "mark_read" | "set_subscription" | "list_dms" | "list_activity"
                | "list_subscriptions" => {
                    // Private data never enters the project change feed.
                    social::run(&mut tx, &actor, channel, op, &args).await?
                }
                "get_changes" => streams::page(&mut tx, &actor, channel, &args).await?,
                "list_artifacts" | "get_artifact" => {
                    files::run(&mut tx, &actor, channel, op, &args).await?
                }
                "list_ideas" | "get_idea" | "list_messages" | "search" | "get_context" => {
                    ops::run(app, &mut tx, &actor, channel, op, &args).await?
                }
                "upload_artifact" | "finalize_artifact" | "update_channel" | "post_message"
                | "create_idea" | "update_idea" | "link_ideas" | "record_experiment"
                | "handoff" | "react" => {
                    let (value, fresh) = write(app, &mut tx, &actor, channel, op, &args).await?;
                    if fresh {
                        social::notify(&mut tx, &actor, channel, op, &value).await?;
                        changed = Some(channel.to_owned());
                    }
                    value
                }
                _ => return Err(Error::not_found()),
            }
        }
    };
    tx.commit().await?;
    if let Some(channel) = changed {
        app.notify(&actor.workspace_id, Some(channel));
    }
    Ok((result, actor))
}

pub(crate) fn reported_subagent<'a>(actor: &Actor, args: &'a Value) -> Result<Option<&'a str>> {
    Ok(match &args["reported_subagent"] {
        Value::Null => None,
        _ if actor.role != "agent" => return Err(Error::forbidden()),
        Value::String(name)
            if name.trim() == name
                && !name.is_empty()
                && name.chars().count() <= 48
                && name
                    .chars()
                    .all(|c| c.is_alphanumeric() || " ._-".contains(c)) =>
        {
            Some(name.as_str())
        }
        _ => return Err(Error::bad("invalid_subagent")),
    })
}

fn command_digest(args: &Value) -> Result<Vec<u8>> {
    let mut canonical = args.clone();
    canonical.sort_all_objects();
    let bytes = serde_json::to_vec(&canonical).map_err(|_| Error::internal())?;
    Ok(Sha256::digest(bytes).to_vec())
}

async fn write(
    app: &App,
    db: &mut Db,
    actor: &Actor,
    channel: &str,
    op: &str,
    args: &Value,
) -> Result<(Value, bool)> {
    let key = required(args, "idempotency_key", 160)?;
    let reported = reported_subagent(actor, args)?;
    let digest = command_digest(args)?;
    let prior: Option<(Vec<u8>, Value)> = sqlx::query_as(
        "SELECT r.digest,e.result FROM receipts r JOIN events e USING (channel_id,cursor)
         WHERE r.actor_id=?1 AND r.operation=?2 AND r.key=?3",
    )
    .bind(&actor.id)
    .bind(op)
    .bind(key)
    .fetch_optional(&mut *db)
    .await?;
    if let Some((old, result)) = prior {
        if old != digest {
            return Err(Error::conflict("key_conflict"));
        }
        return Ok((result, false));
    }
    let result = match op {
        "upload_artifact" | "finalize_artifact" => files::run(db, actor, channel, op, args).await?,
        "react" => social::run(db, actor, channel, op, args).await?,
        "update_channel" => streams::edit(db, actor, channel, args).await?,
        _ => ops::run(app, db, actor, channel, op, args).await?,
    };
    let cursor: i64 =
        sqlx::query_scalar("UPDATE channels SET cursor=cursor+1 WHERE id=?1 RETURNING cursor")
            .bind(channel)
            .fetch_one(&mut *db)
            .await?;
    sqlx::query(
        "INSERT INTO events(channel_id,cursor,actor_id,operation,result,reported_subagent,project_alias) VALUES (?1,?2,?3,?4,?5,?6,?7)",
    )
    .bind(channel)
    .bind(cursor)
    .bind(&actor.id)
    .bind(op)
    .bind(&result)
    .bind(reported)
    .bind(actor.project_alias(channel))
    .execute(&mut *db)
    .await?;
    sqlx::query("INSERT INTO receipts(actor_id,operation,key,channel_id,cursor,digest) VALUES (?1,?2,?3,?4,?5,?6)")
        .bind(&actor.id).bind(op).bind(key).bind(channel).bind(cursor).bind(digest).execute(&mut *db).await?;
    Ok((result, true))
}
