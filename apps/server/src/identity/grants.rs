use super::{Actor, Db, Error, Result, required};
use serde_json::Value;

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
        match (self.permission.as_deref(), minimum_permission(operation)) {
            (Some("read_only" | "contributor" | "researcher"), "read_only")
            | (Some("contributor" | "researcher"), "contributor")
            | (Some("researcher"), "researcher") => Ok(()),
            _ => Err(Error::forbidden()),
        }
    }
}

pub(super) struct Grant<'a> {
    pub sponsor_id: &'a str,
    pub permission: &'a str,
}

pub(super) async fn grant<'a>(
    db: &mut Db,
    owner: &'a Actor,
    input: &'a Value,
    channel: &str,
    supabase: bool,
) -> Result<Grant<'a>> {
    let permission = match input.get("permission") {
        None => "researcher",
        Some(value) => value
            .as_str()
            .filter(|v| matches!(*v, "read_only" | "contributor" | "researcher"))
            .ok_or_else(|| Error::bad("invalid_permission"))?,
    };
    let sponsor_id = if input["sponsor_id"].is_null() {
        &owner.id
    } else {
        required(input, "sponsor_id", 64)?
    };
    // Hold the sponsor lock through insertion. A concurrent revocation either
    // invalidates this grant first or sees the new agent in its cascade.
    sqlx::query(
        "SELECT id FROM principals
         WHERE workspace_id=$1 AND id=$2 AND role IN ('owner','member') AND NOT revoked
           AND (channel_id IS NULL OR channel_id=$3)
           AND (supabase_user_id IS NOT NULL OR (NOT $4 AND token_hash NOT LIKE 'invite:%'))
         FOR SHARE",
    )
    .bind(&owner.workspace_id)
    .bind(sponsor_id)
    .bind(channel)
    .bind(supabase)
    .fetch_one(db)
    .await?;
    Ok(Grant {
        sponsor_id,
        permission,
    })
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
        };
        for (permission, count) in [
            ("read_only", 10),
            ("contributor", 14),
            ("researcher", 18),
            ("owner", 0),
        ] {
            agent.permission = Some(permission.into());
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
