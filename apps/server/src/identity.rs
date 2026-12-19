mod deletion;
mod grants;
pub(crate) use grants::minimum_permission;

use crate::{App, Db, Error, Result, required};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::HeaderMap,
    routing::{delete, get, post, put},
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
    #[sqlx(skip)]
    permission: Option<String>,
    #[sqlx(skip)]
    #[serde(skip)]
    grants: Vec<grants::ProjectGrant>,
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

type Session = (sqlx::Transaction<'static, sqlx::Sqlite>, Actor);

/// Take the SQLite writer slot before reading membership. Grant changes and
/// revocations cannot interleave with a command after authorization.
pub async fn authenticate(app: &App, token: &str) -> Result<Session> {
    begin_session(app, token, "BEGIN IMMEDIATE").await
}

/// The caller must not write. WAL readers share a snapshot with the operation
/// they authorize and release it before waiting for notifications.
pub async fn authenticate_read(app: &App, token: &str) -> Result<Session> {
    begin_session(app, token, "BEGIN").await
}

async fn begin_session(app: &App, token: &str, begin: &'static str) -> Result<Session> {
    let mut tx = app.pool.begin_with(begin).await?;
    let mut actor: Actor = sqlx::query_as(
        "SELECT id,workspace_id,name,role,channel_id FROM principals
         WHERE token_hash=?1 AND NOT revoked",
    )
    .bind(hash(token))
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(Error::unauthorized)?;
    if actor.role == "agent" {
        actor.load_grants(&mut tx).await?;
    }
    Ok((tx, actor))
}

pub async fn authorize(db: &mut Db, actor: &Actor, channel_id: &str) -> Result<()> {
    if !actor.can_access(channel_id) {
        return Err(Error::not_found());
    }
    sqlx::query("SELECT 1 FROM channels WHERE id=?1 AND workspace_id=?2")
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
        .route("/v1/workspaces", post(provision))
        .route("/v1/channels", get(channels).post(create_channel))
        .route("/v1/principals", get(principals).post(invite))
        .route("/v1/principals/{id}", delete(revoke))
        .route("/v1/principals/{id}/rotate", post(rotate))
        .route(
            "/v1/principals/{id}/projects/{channel_id}",
            put(grants::set_project).delete(grants::remove_project),
        )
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
    grant: Option<grants::Grant<'_>>,
) -> Result<(String, String)> {
    let id = Uuid::new_v4().to_string();
    let secret = new_token();
    sqlx::query(
        "INSERT INTO principals(id,workspace_id,name,role,channel_id,token_hash,sponsor_id)
         VALUES (?1,?2,?3,?4,?5,?6,?7)",
    )
    .bind(&id)
    .bind(workspace)
    .bind(name)
    .bind(role)
    .bind(channel.filter(|_| role != "agent"))
    .bind(hash(&secret))
    .bind(grant.as_ref().map(|g| g.sponsor_id))
    .execute(&mut *db)
    .await?;
    if let Some(grant) = grant {
        grant.save(db, workspace, &id).await?;
    }
    Ok((id, secret))
}

async fn provision(
    State(app): State<App>,
    headers: HeaderMap,
    Json(input): Json<Value>,
) -> Result<Json<Value>> {
    let expected = app.admin.ok_or_else(Error::forbidden)?;
    let digest = Sha256::digest(bearer(&headers)?.as_bytes());
    if !bool::from(expected.ct_eq(&digest)) {
        return Err(Error::unauthorized());
    }
    let id = Uuid::new_v4().to_string();
    let mut tx = app.pool.begin_with("BEGIN IMMEDIATE").await?;
    sqlx::query("INSERT INTO workspaces(id,name) VALUES (?1,?2)")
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
    let grant = if role == "agent" {
        let channel = channel.ok_or_else(|| Error::bad("channel_required"))?;
        Some(grants::grant(&mut tx, &actor, &input, channel).await?)
    } else {
        if !input["sponsor_id"].is_null()
            || !input["permission"].is_null()
            || !input["alias"].is_null()
        {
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
        "UPDATE principals SET token_hash=?3
         WHERE workspace_id=?1 AND id=?2 AND role='agent' AND NOT revoked RETURNING id",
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
        "UPDATE principals SET revoked=true WHERE workspace_id=?1 AND id=?2 AND role<>'owner' RETURNING id",
    )
    .bind(&actor.workspace_id)
    .bind(&id)
    .fetch_one(&mut *db)
    .await?;
    sqlx::query(
        "UPDATE principals SET revoked=true WHERE workspace_id=?1 AND sponsor_id=?2 AND NOT revoked",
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

// Filter the nested grants as well as the roster. A shared connection must
// never reveal its other projects to a project-only reader.
const MEMBERS: &str = "
    WITH visible AS (
        SELECT agent_id, json_group_array(json_object(
            'channel_id',channel_id,'permission',permission,'alias',alias)
            ORDER BY channel_id) AS projects,
            CASE WHEN count(*)=1 THEN min(channel_id) END AS single_channel,
            CASE WHEN count(*)=1 THEN min(permission) END AS single_permission
        FROM agent_grants WHERE workspace_id=?1
          AND (?2 IS NULL OR channel_id IN (SELECT value FROM json_each(?2)))
        GROUP BY agent_id
    )
    SELECT CASE WHEN role='agent' THEN
        json_object('id',id,'workspace_id',workspace_id,'name',name,'role',role,
            'channel_id',single_channel,
            'sponsor_id',sponsor_id,'permission',single_permission,'grants',json(projects),
            'last_seen_at',last_seen_at)
    ELSE
        json_object('id',id,'workspace_id',workspace_id,'name',name,'role',role,
            'channel_id',channel_id)
    END
    FROM principals p LEFT JOIN visible ON visible.agent_id=p.id
    WHERE workspace_id=?1 AND NOT revoked AND token_hash NOT LIKE 'invite:%'
       AND CASE WHEN role='agent' THEN projects IS NOT NULL
                ELSE (?2 IS NULL OR channel_id IS NULL OR channel_id IN (SELECT value FROM json_each(?2))) END
    ORDER BY name,id";

pub async fn members(db: &mut Db, actor: &Actor) -> Result<Value> {
    let items: Vec<Value> = sqlx::query_scalar(MEMBERS)
        .bind(&actor.workspace_id)
        .bind(actor.visible_channels().map(sqlx::types::Json))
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
    sqlx::query("INSERT INTO channels(id,workspace_id,name,context) VALUES (?1,?2,?3,?4)")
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

const CHANNELS: &str = "SELECT CASE WHEN g.agent_id IS NULL THEN
        json_object('id',id,'name',name,'context',context,'cursor',cursor)
    ELSE json_object('id',id,'name',name,'context',context,'cursor',cursor,
                     'permission',g.permission,'alias',g.alias) END
    FROM channels c LEFT JOIN agent_grants g ON g.channel_id=c.id AND g.agent_id=?3
    WHERE c.workspace_id=?1 AND (?2 IS NULL OR id IN (SELECT value FROM json_each(?2)))
    ORDER BY name,id";

pub async fn list(db: &mut Db, actor: &Actor) -> Result<Value> {
    let items: Vec<Value> = sqlx::query_scalar(CHANNELS)
        .bind(&actor.workspace_id)
        .bind(actor.visible_channels().map(sqlx::types::Json))
        .bind(&actor.id)
        .fetch_all(db)
        .await?;
    Ok(json!({"items":items,"actor":actor}))
}

// Both queries use the same authorized SQLite snapshot.
pub(super) async fn directory(
    db: &mut Db,
    actor: &Actor,
    previous: Option<&str>,
) -> Result<(String, Option<String>)> {
    let channels = list(db, actor).await?;
    let principals = members(db, actor).await?;
    let body = json!({"channels":channels, "principals":principals}).to_string();
    let tag = format!("\"{}\"", hash(&body));
    let changed = Some(tag.as_str()) != previous;
    Ok((tag, changed.then_some(body)))
}
