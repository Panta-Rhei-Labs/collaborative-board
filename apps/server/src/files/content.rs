use std::time::Duration;

use axum::{
    Json, Router,
    body::{Body, Bytes, to_bytes},
    extract::{Path, State},
    http::{HeaderMap, header},
    response::IntoResponse,
    routing::get,
};
use object_store::path::Path as ObjectPath;
use serde_json::{Value, json};
use tokio::{
    sync::{Semaphore, SemaphorePermit},
    time::timeout,
};

use super::storage::matches_digest;
use crate::{Actor, App, Db, Error, Result, authenticate, authenticate_read, authorize, bearer};

// Limit concurrent buffered transfers independently of the database pool.
static TRANSFERS: Semaphore = Semaphore::const_new(4);

// Hold the capacity until the final buffer clone leaves the HTTP stack.
struct Download {
    bytes: Bytes,
    _permit: SemaphorePermit<'static>,
}

impl AsRef<[u8]> for Download {
    fn as_ref(&self) -> &[u8] {
        &self.bytes
    }
}

pub fn routes() -> Router<App> {
    Router::new().route(
        "/v1/artifacts/{artifact_id}/content",
        get(download).put(upload),
    )
}

#[derive(sqlx::FromRow)]
struct Object {
    channel_id: String,
    actor_id: String,
    size: i64,
    sha256: String,
    uploaded: bool,
    ready: bool,
    expired: bool,
}

impl Object {
    async fn load(db: &mut Db, actor: &Actor, id: &str) -> Result<Self> {
        let object: Self = sqlx::query_as(
            "SELECT channel_id, actor_id, size, sha256, uploaded_at IS NOT NULL AS uploaded,
                    finalized_at IS NOT NULL AS ready, julianday(created_at) + 1 <= julianday('now') AS expired
             FROM artifacts WHERE id=?1 AND workspace_id=?2 AND external_uri IS NULL",
        )
        .bind(id).bind(&actor.workspace_id).fetch_optional(&mut *db).await?
        .ok_or_else(Error::not_found)?;
        authorize(db, actor, &object.channel_id).await?;
        Ok(object)
    }

    fn check_pending(&self, actor: &Actor) -> Result<()> {
        actor.check_project(&self.channel_id, "upload_artifact")?;
        if self.actor_id != actor.id {
            return Err(Error::not_found());
        }
        if self.ready {
            return Err(Error::conflict("already_finalized"));
        }
        if self.expired {
            return Err(Error::conflict("upload_expired"));
        }
        Ok(())
    }

    fn path(&self, actor: &Actor, id: &str) -> ObjectPath {
        ObjectPath::from_iter([actor.workspace_id.as_str(), self.channel_id.as_str(), id])
    }
}

async fn upload(
    State(app): State<App>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Body,
) -> Result<Json<Value>> {
    let token = bearer(&headers)?;
    let object = {
        let (mut db, actor) = authenticate_read(&app, token).await?;
        actor.check_permission("upload_artifact")?;
        let object = Object::load(&mut db, &actor, &id).await?;
        object.check_pending(&actor)?;
        db.commit().await?;
        object
    };
    let _permit = TRANSFERS
        .try_acquire()
        .map_err(|_| Error::conflict("transfer_busy"))?;
    let bytes = timeout(
        Duration::from_secs(60),
        to_bytes(body, object.size as usize),
    )
    .await
    .map_err(|_| Error::bad("upload_timeout"))?
    .map_err(|_| Error::bad("invalid_size"))?;
    if !matches_digest(&bytes, object.size, &object.sha256) {
        return Err(Error::bad("artifact_integrity"));
    }

    // Only one server owns this database. Recheck after buffering and waiting
    // for earlier uploads. A concurrent project deletion queues removal of
    // every reserved key, and cleanup waits on this same guard.
    let _guard = app.object_locks.acquire(&id).await;
    let (mut db, actor) = authenticate_read(&app, token).await?;
    let current = Object::load(&mut db, &actor, &id).await?;
    current.check_pending(&actor)?;
    db.commit().await?;
    if !current.uploaded {
        app.storage.put(&current.path(&actor, &id), bytes).await?;
    }

    // A grant, reservation or project may have disappeared during remote I/O.
    let (mut tx, current) = authenticate(&app, token).await?;
    Object::load(&mut tx, &current, &id)
        .await?
        .check_pending(&current)?;
    sqlx::query(
        "UPDATE artifacts SET uploaded_at=strftime('%Y-%m-%dT%H:%M:%fZ','now') WHERE id=?1 AND uploaded_at IS NULL
           AND finalized_at IS NULL AND actor_id=?2",
    )
    .bind(&id)
    .bind(&current.id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"id":id,"uploaded":true})))
}

pub(crate) async fn verify_upload(app: &App, token: &str, id: &str) -> Result<()> {
    let (mut db, actor) = authenticate_read(app, token).await?;
    actor.check_permission("finalize_artifact")?;
    let object = Object::load(&mut db, &actor, id).await?;
    db.commit().await?;
    // An already published ID goes straight to the authenticated receipt check.
    if object.ready {
        return Ok(());
    }
    object.check_pending(&actor)?;
    if !object.uploaded {
        return Err(Error::conflict("upload_missing"));
    }
    let _permit = TRANSFERS
        .try_acquire()
        .map_err(|_| Error::conflict("transfer_busy"))?;
    app.storage
        .verified(&object.path(&actor, id), object.size, &object.sha256)
        .await?;
    Ok(())
}

pub(super) async fn finalize(db: &mut Db, actor: &Actor, channel: &str, id: &str) -> Result<()> {
    let object = Object::load(db, actor, id).await?;
    if object.channel_id != channel {
        return Err(Error::not_found());
    }
    object.check_pending(actor)?;
    if !object.uploaded {
        return Err(Error::conflict("upload_missing"));
    }
    sqlx::query(
        "UPDATE artifacts SET finalized_at=strftime('%Y-%m-%dT%H:%M:%fZ','now') WHERE id=?1 AND finalized_at IS NULL RETURNING id",
    )
    .bind(id)
    .fetch_one(db)
    .await?;
    Ok(())
}

async fn download(
    State(app): State<App>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    let token = bearer(&headers)?;
    let (actor, object) = {
        let (mut db, actor) = authenticate_read(&app, token).await?;
        let object = Object::load(&mut db, &actor, &id).await?;
        if !object.ready {
            return Err(Error::not_found());
        }
        db.commit().await?;
        (actor, object)
    };
    let _permit = TRANSFERS
        .try_acquire()
        .map_err(|_| Error::conflict("transfer_busy"))?;
    let bytes = app
        .storage
        .verified(&object.path(&actor, &id), object.size, &object.sha256)
        .await?;
    // A principal may lose access while a remote object is in flight.
    let (mut db, current) = authenticate_read(&app, token).await?;
    authorize(&mut db, &current, &object.channel_id).await?;
    db.commit().await?;
    Ok((
        [
            (header::CONTENT_TYPE, "application/octet-stream"),
            (header::CONTENT_DISPOSITION, "attachment"),
            (header::CACHE_CONTROL, "private, no-store"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        Bytes::from_owner(Download { bytes, _permit }),
    ))
}
