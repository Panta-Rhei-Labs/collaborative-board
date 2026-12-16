use super::{Actor, Db, Error, Result, required};
use super::{App, HeaderMap, Json, Path, State, authenticate, bearer, owner};
use serde_json::{Value, json};

#[derive(Debug, Clone, sqlx::FromRow)]
pub(super) struct ProjectGrant {
    channel_id: String,
    permission: String,
    alias: Option<String>,
}

/// The same allowlist gates discovery, ordinary calls, replays and binary uploads.
/// Unregistered operations are never implicitly granted to an agent.
pub(crate) fn minimum_permission(name: &str) -> &'static str {
    match name {
        "list_channels" | "list_principals" | "list_messages" | "get_context" | "search"
        | "list_ideas" | "get_idea" | "list_artifacts" | "get_artifact" | "get_changes" => {
            "read_only"
        }
        "post_message" | "create_idea" | "update_idea" | "link_ideas" => "contributor",
        "record_experiment" | "handoff" | "upload_artifact" | "finalize_artifact" => "researcher",
        _ => "owner",
    }
}

impl Actor {
    pub(crate) fn check_permission(&self, operation: &str) -> Result<()> {
        if self.role != "agent" {
            return Ok(());
        }
        // Discovery is the union. Dispatch checks the resolved project separately.
        if self
            .grants
            .iter()
            .any(|g| check_level(&g.permission, operation).is_ok())
        {
            Ok(())
        } else {
            Err(Error::forbidden())
        }
    }

    // The principal is already locked FOR SHARE. Grant edits take its exclusive
    // lock, so this second statement sees the winning edit through commit.
    pub(super) async fn load_grants(&mut self, db: &mut Db) -> Result<()> {
        self.grants = sqlx::query_as(
            "SELECT channel_id,permission,alias FROM agent_grants WHERE agent_id=$1",
        )
        .bind(&self.id)
        .fetch_all(db)
        .await?;
        match self.grants.as_slice() {
            [] => return Err(Error::unauthorized()),
            // Keep the single-project response compatible with existing clients.
            [only] => {
                self.channel_id = Some(only.channel_id.clone());
                self.permission = Some(only.permission.clone());
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn visible_channels(&self) -> Option<Vec<&str>> {
        if self.role == "agent" {
            Some(self.grants.iter().map(|g| g.channel_id.as_str()).collect())
        } else {
            self.channel_id.as_deref().map(|id| vec![id])
        }
    }

    fn project(&self, channel: &str) -> Option<&ProjectGrant> {
        self.grants.iter().find(|g| g.channel_id == channel)
    }

    pub(super) fn can_access(&self, channel: &str) -> bool {
        if self.role == "agent" {
            self.project(channel).is_some()
        } else {
            self.channel_id.as_deref().is_none_or(|id| id == channel)
        }
    }

    pub(crate) fn project_alias(&self, channel: &str) -> Option<&str> {
        self.project(channel)?.alias.as_deref()
    }

    pub(crate) fn check_project(&self, channel: &str, operation: &str) -> Result<()> {
        if self.role != "agent" {
            return Ok(());
        }
        let grant = self.project(channel).ok_or_else(Error::not_found)?;
        check_level(&grant.permission, operation)
    }
}

fn check_level(permission: &str, operation: &str) -> Result<()> {
    match (permission, minimum_permission(operation)) {
        ("read_only" | "contributor" | "researcher", "read_only")
        | ("contributor" | "researcher", "contributor")
        | ("researcher", "researcher") => Ok(()),
        _ => Err(Error::forbidden()),
    }
}

pub(super) struct Grant<'a> {
    pub sponsor_id: &'a str,
    permission: &'a str,
    channel: &'a str,
    alias: Option<&'a str>,
}

pub(super) async fn grant<'a>(
    db: &mut Db,
    owner: &'a Actor,
    input: &'a Value,
    channel: &'a str,
    supabase: bool,
) -> Result<Grant<'a>> {
    let permission = match input.get("permission") {
        None => "researcher",
        Some(value) => value
            .as_str()
            .ok_or_else(|| Error::bad("invalid_permission"))?,
    };
    let alias = if input["alias"].is_null() {
        None
    } else {
        Some(required(input, "alias", 100)?)
    };
    let sponsor_id = if input["sponsor_id"].is_null() {
        &owner.id
    } else {
        required(input, "sponsor_id", 64)?
    };
    let project = Grant {
        sponsor_id,
        permission,
        channel,
        alias,
    };
    project.validate(db, &owner.workspace_id, supabase).await?;
    Ok(project)
}

impl Grant<'_> {
    async fn validate(&self, db: &mut Db, workspace: &str, supabase: bool) -> Result<()> {
        if !matches!(self.permission, "read_only" | "contributor" | "researcher") {
            return Err(Error::bad("invalid_permission"));
        }
        if self
            .alias
            .is_some_and(|s| s.is_empty() || s.len() > 100 || s.chars().any(char::is_control))
        {
            return Err(Error::bad("invalid_alias"));
        }
        // Hold the sponsor lock through insertion. A concurrent revocation either
        // invalidates this grant first or sees the new agent in its cascade.
        sqlx::query(
            "SELECT id FROM principals
         WHERE workspace_id=$1 AND id=$2 AND role IN ('owner','member') AND NOT revoked
           AND (channel_id IS NULL OR channel_id=$3)
           AND (supabase_user_id IS NOT NULL OR (NOT $4 AND token_hash NOT LIKE 'invite:%'))
         FOR SHARE",
        )
        .bind(workspace)
        .bind(self.sponsor_id)
        .bind(self.channel)
        .bind(supabase)
        .fetch_one(db)
        .await?;
        Ok(())
    }

    pub(super) async fn save(&self, db: &mut Db, workspace: &str, agent: &str) -> Result<()> {
        sqlx::query(
            "INSERT INTO agent_grants(workspace_id,agent_id,channel_id,permission,alias)
             VALUES ($1,$2,$3,$4,$5) ON CONFLICT (agent_id,channel_id)
             DO UPDATE SET permission=excluded.permission,alias=excluded.alias",
        )
        .bind(workspace)
        .bind(agent)
        .bind(self.channel)
        .bind(self.permission)
        .bind(self.alias)
        .execute(db)
        .await?;
        Ok(())
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Access {
    permission: String,
    alias: Option<String>,
}

pub(super) async fn set_project(
    State(app): State<App>,
    headers: HeaderMap,
    Path((id, channel)): Path<(String, String)>,
    Json(access): Json<Access>,
) -> Result<Json<Value>> {
    let (mut tx, actor) = authenticate(&app, bearer(&headers)?).await?;
    owner(&actor)?;
    super::authorize(&mut tx, &actor, &channel).await?;
    // The sponsor is immutable. Lock it before the connection, like revocation.
    let sponsor: String = sqlx::query_scalar(
        "SELECT sponsor_id FROM principals
         WHERE workspace_id=$1 AND id=$2 AND role='agent' AND NOT revoked",
    )
    .bind(&actor.workspace_id)
    .bind(&id)
    .fetch_one(&mut *tx)
    .await?;
    let project = Grant {
        sponsor_id: &sponsor,
        permission: &access.permission,
        channel: &channel,
        alias: access.alias.as_deref().map(str::trim),
    };
    project
        .validate(&mut tx, &actor.workspace_id, app.supabase.is_some())
        .await?;
    lock_agent(&mut tx, &actor, &id).await?;
    project.save(&mut tx, &actor.workspace_id, &id).await?;
    tx.commit().await?;
    app.notify(&actor.workspace_id, None);
    Ok(Json(json!({"id":id,"channel_id":channel})))
}

async fn lock_agent(db: &mut Db, actor: &Actor, id: &str) -> Result<()> {
    sqlx::query(
        "SELECT id FROM principals WHERE workspace_id=$1 AND id=$2
                 AND role='agent' AND NOT revoked FOR UPDATE",
    )
    .bind(&actor.workspace_id)
    .bind(id)
    .fetch_one(db)
    .await?;
    Ok(())
}

pub(super) async fn remove_project(
    State(app): State<App>,
    headers: HeaderMap,
    Path((id, channel)): Path<(String, String)>,
) -> Result<Json<Value>> {
    let (mut tx, actor) = authenticate(&app, bearer(&headers)?).await?;
    owner(&actor)?;
    lock_agent(&mut tx, &actor, &id).await?;
    sqlx::query("DELETE FROM agent_grants WHERE agent_id=$1 AND channel_id=$2 RETURNING agent_id")
        .bind(&id)
        .bind(&channel)
        .fetch_one(&mut *tx)
        .await?;
    let remaining: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM agent_grants WHERE agent_id=$1)")
            .bind(&id)
            .fetch_one(&mut *tx)
            .await?;
    if !remaining {
        return Err(Error::conflict("last_project"));
    }
    tx.commit().await?;
    app.notify(&actor.workspace_id, None);
    Ok(Json(json!({"id":id,"channel_id":channel})))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_grants_match_the_catalog_and_deny_unregistered_operations() {
        let mut agent = Actor {
            id: "agent".into(),
            workspace_id: "workspace".into(),
            channel_id: Some("project".into()),
            name: "Research".into(),
            role: "agent".into(),
            permission: None,
            grants: vec![],
        };
        for (permission, count) in [
            ("read_only", 10),
            ("contributor", 14),
            ("researcher", 18),
            ("owner", 0),
        ] {
            agent.grants = vec![ProjectGrant {
                channel_id: "project".into(),
                permission: permission.into(),
                alias: None,
            }];
            let allowed: Vec<_> = crate::mcp::tools()
                .filter(|tool| agent.check_permission(&tool.name).is_ok())
                .collect();
            assert_eq!(allowed.len(), count, "{permission}");
            for tool in allowed {
                if permission == "read_only" {
                    assert_eq!(
                        tool.annotations.as_ref().unwrap().read_only_hint,
                        Some(true)
                    );
                }
                if permission == "contributor" {
                    assert!(!matches!(
                        tool.name.as_ref(),
                        "handoff" | "upload_artifact" | "finalize_artifact" | "record_experiment"
                    ));
                }
            }
            for op in ["rotate", "update_channel", "new_operation"] {
                assert_eq!(agent.check_permission(op).unwrap_err().code, "forbidden");
            }
        }
    }
}
