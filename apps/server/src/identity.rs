mod deletion;
mod grants;
mod supabase;
pub(crate) use grants::minimum_permission;
pub(crate) use supabase::Supabase;

use crate::{App, Db, Error, Result, required};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::HeaderMap,
    routing::{delete, get, post},
};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Actor {
    pub id: String,
    pub workspace_id: String,
    pub name: String,
    pub role: String,
    pub channel_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    permission: Option<String>,
}

pub fn bearer(headers: &HeaderMap) -> Result<&str> {
    headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split_once(' '))
        .filter(|(k, v)| k.eq_ignore_ascii_case("bearer") && !v.is_empty())
        .map(|(_, v)| v)
        .ok_or_else(Error::unauthorized)
}

fn hash(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

// Stored invitation hashes can never match a standalone bearer lookup, even
// when a database is restarted without the Supabase configuration.
fn invitation_hash(token: &str) -> String {
    format!("invite:{}", hash(token))
}

/// Verify remote credentials before taking a connection, then hold the
/// membership lock through the operation so revocation cannot race a write.
pub async fn authenticate(
    app: &App,
    token: &str,
) -> Result<(sqlx::Transaction<'static, sqlx::Postgres>, Actor)> {
    if let Some(auth) = &app.supabase
        && !token.starts_with("cb_")
    {
        let uid = auth.user_id(token).await?;
        let mut tx = app.pool.begin().await?;
        let actor = supabase::member(&mut tx, uid)
            .await?
            .ok_or_else(Error::unauthorized)?;
        return Ok((tx, actor));
    }
    let mut tx = app.pool.begin().await?;
    let actor = sqlx::query_as(
        "SELECT id,workspace_id,name,role,channel_id,permission FROM principals
         WHERE token_hash=$1 AND NOT revoked AND (NOT $2 OR role='agent') FOR SHARE",
    )
    .bind(hash(token))
    .bind(app.supabase.is_some())
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(Error::unauthorized)?;
    Ok((tx, actor))
}

pub async fn authorize(db: &mut Db, actor: &Actor, channel_id: &str) -> Result<()> {
    if actor.channel_id.as_deref().is_some_and(|c| c != channel_id) {
        return Err(Error::not_found());
    }
    sqlx::query("SELECT 1 FROM channels WHERE id=$1 AND workspace_id=$2")
        .bind(channel_id)
        .bind(&actor.workspace_id)
        .fetch_one(db)
        .await?;
    Ok(())
}

fn owner(actor: &Actor) -> Result<()> {
    if actor.role == "owner" {
        Ok(())
    } else {
        Err(Error::forbidden())
    }
}

pub fn routes() -> Router<App> {
    Router::new()
        .route(
            "/v1/channels/{channel_id}",
            delete(deletion::delete_project),
        )
        .route("/v1/session", post(supabase::session))
        .route("/v1/workspaces", post(provision))
        .route("/v1/channels", get(channels).post(create_channel))
        .route("/v1/principals", get(principals).post(invite))
        .route("/v1/principals/{id}", delete(revoke))
        .route("/v1/principals/{id}/rotate", post(rotate))
}

fn new_token() -> String {
    format!("cb_{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

async fn issue(
    db: &mut Db,
    workspace: &str,
    name: &str,
    role: &str,
    channel: Option<&str>,
    supabase: bool,
    grant: Option<grants::Grant<'_>>,
) -> Result<(String, String)> {
    let id = Uuid::new_v4().to_string();
    let secret = new_token();
    let digest = if supabase && role == "member" {
        invitation_hash(&secret)
    } else {
        hash(&secret)
    };
    sqlx::query(
        "INSERT INTO principals(id,workspace_id,name,role,channel_id,token_hash,sponsor_id,permission)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8)",
    )
    .bind(&id)
    .bind(workspace)
    .bind(name)
    .bind(role)
    .bind(channel)
    .bind(digest)
    .bind(grant.as_ref().map(|g| g.sponsor_id))
    .bind(grant.as_ref().map(|g| g.permission))
    .execute(db)
    .await?;
    Ok((id, secret))
}

async fn provision(
    State(app): State<App>,
    headers: HeaderMap,
    Json(input): Json<Value>,
) -> Result<Json<Value>> {
    if app.supabase.is_some() {
        return Err(Error::not_found());
    }
    let expected = app.admin.ok_or_else(Error::forbidden)?;
    let digest = Sha256::digest(bearer(&headers)?.as_bytes());
    if !bool::from(expected.ct_eq(&digest)) {
        return Err(Error::unauthorized());
    }
    let id = Uuid::new_v4().to_string();
    let mut tx = app.pool.begin().await?;
    sqlx::query("INSERT INTO workspaces(id,name) VALUES ($1,$2)")
        .bind(&id)
        .bind(required(&input, "name", 120)?)
        .execute(&mut *tx)
        .await?;
    let (principal_id, token) = issue(
        &mut tx,
        &id,
        required(&input, "owner", 100)?,
        "owner",
        None,
        false,
        None,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(
        json!({"id":id,"principal_id":principal_id,"token":token}),
    ))
}

async fn invite(
    State(app): State<App>,
    headers: HeaderMap,
    Json(input): Json<Value>,
) -> Result<Json<Value>> {
    let (mut tx, actor) = authenticate(&app, bearer(&headers)?).await?;
    owner(&actor)?;
    let role = required(&input, "role", 10)?;
    if !matches!(role, "member" | "agent") {
        return Err(Error::bad("invalid_role"));
    }
    let channel = if input["channel_id"].is_null() {
        None
    } else {
        Some(required(&input, "channel_id", 64)?)
    };
    if let Some(c) = channel {
        authorize(&mut tx, &actor, c).await?
    }
    let supabase = app.supabase.is_some();
    let grant = if role == "agent" {
        let channel = channel.ok_or_else(|| Error::bad("channel_required"))?;
        Some(grants::grant(&mut tx, &actor, &input, channel, supabase).await?)
    } else {
        if !input["sponsor_id"].is_null() || !input["permission"].is_null() {
            return Err(Error::bad("invalid_role"));
        }
        None
    };
    let (id, token) = issue(
        &mut tx,
        &actor.workspace_id,
        required(&input, "name", 100)?,
        role,
        channel,
        supabase,
        grant,
    )
    .await?;
    tx.commit().await?;
    app.notify(&actor.workspace_id, None);
    Ok(Json(json!({"id":id,"token":token})))
}

async fn rotate(
    State(app): State<App>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>> {
    let (mut tx, actor) = authenticate(&app, bearer(&headers)?).await?;
    owner(&actor)?;
    let token = new_token();
    sqlx::query(
        "UPDATE principals SET token_hash=$3
         WHERE workspace_id=$1 AND id=$2 AND role='agent' AND NOT revoked RETURNING id",
    )
    .bind(&actor.workspace_id)
    .bind(&id)
    .bind(hash(&token))
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    app.notify(&actor.workspace_id, None);
    Ok(Json(json!({"id":id,"token":token})))
}

async fn revoke(
    State(app): State<App>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>> {
    let (mut db, actor) = authenticate(&app, bearer(&headers)?).await?;
    owner(&actor)?;
    sqlx::query(
        "UPDATE principals SET revoked=true WHERE workspace_id=$1 AND id=$2 AND role<>'owner' RETURNING id",
    )
    .bind(&actor.workspace_id)
    .bind(&id)
    .fetch_one(&mut *db)
    .await?;
    // A separate statement takes a fresh snapshot after any concurrent grant.
    sqlx::query(
        "UPDATE principals SET revoked=true WHERE workspace_id=$1 AND sponsor_id=$2 AND NOT revoked",
    )
    .bind(&actor.workspace_id)
    .bind(&id)
    .execute(&mut *db)
    .await?;
    db.commit().await?;
    app.notify(&actor.workspace_id, None);
    Ok(Json(json!({"id":id,"revoked":true})))
}

async fn principals(State(app): State<App>, headers: HeaderMap) -> Result<Json<Value>> {
    Ok(Json(
        crate::call(&app, bearer(&headers)?, "list_principals", json!({})).await?,
    ))
}

const MEMBERS: &str = "SELECT jsonb_build_object(
            'id',id,'workspace_id',workspace_id,'name',name,'role',role,'channel_id',channel_id,
            'pending',role='member' AND coalesce(token_hash LIKE 'invite:%',false))
         || CASE WHEN role='agent' THEN jsonb_build_object(
            'sponsor_id',sponsor_id,'permission',permission,
            'last_seen_at',to_char(last_seen_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.MS\"Z\"'))
         ELSE '{}'::jsonb END
         FROM principals WHERE workspace_id=$1 AND NOT revoked
           AND ($2::text IS NULL OR channel_id IS NULL OR channel_id=$2)
         ORDER BY name,id";

pub async fn members(db: &mut Db, actor: &Actor) -> Result<Value> {
    let items: Vec<Value> = sqlx::query_scalar(MEMBERS)
        .bind(&actor.workspace_id)
        .bind(&actor.channel_id)
        .fetch_all(db)
        .await?;
    Ok(json!({"items":items}))
}

async fn create_channel(
    State(app): State<App>,
    headers: HeaderMap,
    Json(input): Json<Value>,
) -> Result<Json<Value>> {
    let (mut db, actor) = authenticate(&app, bearer(&headers)?).await?;
    owner(&actor)?;
    let name = required(&input, "name", 120)?;
    let context = input["context"].as_str().unwrap_or_default();
    if context.len() > 16000 || context.contains('\0') {
        return Err(Error::bad("invalid_context"));
    }
    let id = Uuid::new_v4().to_string();
    sqlx::query("INSERT INTO channels(id,workspace_id,name,context) VALUES ($1,$2,$3,$4)")
        .bind(&id)
        .bind(&actor.workspace_id)
        .bind(name)
        .bind(context)
        .execute(&mut *db)
        .await?;
    db.commit().await?;
    app.notify(&actor.workspace_id, None);
    Ok(Json(
        json!({"id":id,"name":name,"context":context,"cursor":0}),
    ))
}

async fn channels(State(app): State<App>, headers: HeaderMap) -> Result<Json<Value>> {
    Ok(Json(
        crate::call(&app, bearer(&headers)?, "list_channels", json!({})).await?,
    ))
}

const CHANNELS: &str =
    "SELECT jsonb_build_object('id',id,'name',name,'context',context,'cursor',cursor)
    FROM channels WHERE workspace_id=$1 AND ($2::text IS NULL OR id=$2) ORDER BY name,id";

pub async fn list(db: &mut Db, actor: &Actor) -> Result<Value> {
    let items: Vec<Value> = sqlx::query_scalar(CHANNELS)
        .bind(&actor.workspace_id)
        .bind(&actor.channel_id)
        .fetch_all(db)
        .await?;
    Ok(json!({"items":items,"actor":actor}))
}

// Reuse the scoped list queries in one statement so the tag covers one snapshot.
// Only the digest crosses the database connection on an unchanged refresh.
pub(super) async fn directory(
    db: &mut Db,
    actor: &Actor,
    previous: Option<&str>,
) -> Result<(String, Option<String>)> {
    static QUERY: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!(
            r#"WITH snapshot AS MATERIALIZED (
            SELECT jsonb_build_object(
                'channels', jsonb_build_object('actor', $3::jsonb, 'items', ARRAY({CHANNELS})),
                'principals', jsonb_build_object('items', ARRAY({MEMBERS}))
            )::text AS body
        ), tagged AS MATERIALIZED (
            SELECT body, '"' || encode(sha256(convert_to(body,'UTF8')), 'hex') || '"' AS tag
            FROM snapshot
        )
        SELECT tag, CASE WHEN tag IS DISTINCT FROM $4 THEN body END FROM tagged"#
        )
    });
    Ok(sqlx::query_as(&QUERY)
        .bind(&actor.workspace_id)
        .bind(&actor.channel_id)
        .bind(sqlx::types::Json(actor))
        .bind(previous)
        .fetch_one(db)
        .await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invitation_hashes_cannot_match_bearer_lookups() {
        let invite = invitation_hash("cb_fixture");
        assert_ne!(invite, hash("cb_fixture"));
        assert!(invite.contains(':'));
    }
}
