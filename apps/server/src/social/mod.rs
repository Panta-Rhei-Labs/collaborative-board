//! All operations run inside an authenticated, project-authorized transaction.
//! Only reactions and message annotations appear in shared project history.
mod messages;
mod private;

use crate::{
    Actor, Db, Error, Result,
    ops::{Page, optional},
};
use serde_json::Value;

pub(crate) use messages::{decorate, post};

pub(crate) async fn run(
    db: &mut Db,
    actor: &Actor,
    channel: &str,
    op: &str,
    args: &Value,
) -> Result<Value> {
    match op {
        "react" => messages::react(db, actor, channel, args).await,
        "send_dm" | "mark_read" | "set_subscription" => {
            private::write(db, actor, channel, op, args).await
        }
        "list_dms" | "list_activity" | "list_subscriptions" => {
            list(db, actor, channel, op, args).await
        }
        _ => Err(Error::not_found()),
    }
}

fn boolean(args: &Value, key: &str) -> Result<bool> {
    args[key]
        .as_bool()
        .ok_or_else(|| Error::bad("invalid_input"))
}

async fn list(db: &mut Db, actor: &Actor, channel: &str, op: &str, args: &Value) -> Result<Value> {
    let page = Page::parse(args)?;
    let query = match op {
        "list_dms" => sqlx::query_scalar(
            "SELECT json_object('id',id,'actor_id',actor_id,'recipient_id',recipient_id,
                'body',body,'reported_subagent',reported_subagent,'created_at',created_at)
             FROM direct_messages WHERE channel_id=?1 AND (
                  (actor_id=?2 AND (?5 IS NULL OR recipient_id=?5))
               OR (recipient_id=?2 AND (?5 IS NULL OR actor_id=?5)))
             ORDER BY rowid DESC LIMIT ?3 OFFSET ?4",
        ),
        "list_activity" => sqlx::query_scalar(
            "SELECT json_object('id',id,'actor_id',actor_id,'kind',kind,'source_id',source_id,
                    'idea_id',idea_id,'created_at',created_at,
                    'read',json(CASE WHEN read THEN 'true' ELSE 'false' END))
             FROM activity WHERE channel_id=?1 AND recipient_id=?2 AND (NOT ?5 OR NOT read)
             ORDER BY rowid DESC LIMIT ?3 OFFSET ?4",
        ),
        "list_subscriptions" => sqlx::query_scalar(
            "SELECT json_object('idea_id',idea_id) FROM subscriptions
             WHERE channel_id=?1 AND actor_id=?2 ORDER BY rowid DESC LIMIT ?3 OFFSET ?4",
        ),
        _ => return Err(Error::not_found()),
    }
    .bind(channel)
    .bind(&actor.id)
    .bind(page.limit + 1)
    .bind(page.offset);
    let query = match op {
        "list_dms" => query.bind(optional(args, "peer_id", 64)?),
        "list_activity" => query.bind(!args["unread"].is_null() && boolean(args, "unread")?),
        _ => query,
    };
    Ok(page.finish(query.fetch_all(db).await?))
}

/// Fan out once per recipient on fresh public writes only. Direct mentions and
/// assignments take precedence when a person also follows the project/thread.
pub(crate) async fn notify(
    db: &mut Db,
    actor: &Actor,
    channel: &str,
    op: &str,
    result: &Value,
) -> Result<()> {
    let idea = match op {
        "create_idea" | "update_idea" => &result["id"],
        "link_ideas" => &result["subject_id"],
        "post_message" | "handoff" | "record_experiment" | "finalize_artifact" => {
            &result["idea_id"]
        }
        "react" if result["active"] == true && result["changed"] == true => &result["idea_id"],
        _ => return Ok(()),
    };
    let source = if op == "react" {
        &result["message_id"]
    } else {
        &result["id"]
    };
    let source = source.as_str().ok_or_else(Error::internal)?;
    sqlx::query(
        "WITH targets AS (
            SELECT actor_id AS id, 2 AS priority FROM subscriptions
             WHERE channel_id=?1 AND (idea_id IS NULL OR idea_id=?3) AND ?4<>'react'
            UNION ALL SELECT principal_id,1 FROM mentions
             WHERE channel_id=?1 AND message_id=?5 AND ?4='post_message'
            UNION ALL SELECT actor_id,1 FROM messages
             WHERE channel_id=?1 AND id=?5 AND ?4='react'
            UNION ALL SELECT ?6,1 WHERE ?4='handoff'
         )
         INSERT INTO activity(channel_id,actor_id,recipient_id,idea_id,kind,source_id)
         SELECT ?1,?2,t.id,?3,CASE WHEN min(t.priority)=1 AND ?4='post_message' THEN 'mention'
                                   WHEN ?4='react' THEN 'reaction' ELSE ?4 END,?5
         FROM targets t JOIN project_recipients p ON p.channel_id=?1 AND p.id=t.id
         WHERE t.id<>?2 GROUP BY t.id",
    )
    .bind(channel)
    .bind(&actor.id)
    .bind(idea.as_str())
    .bind(op)
    .bind(source)
    .bind(result["recipient_id"].as_str())
    .execute(db)
    .await?;
    Ok(())
}
