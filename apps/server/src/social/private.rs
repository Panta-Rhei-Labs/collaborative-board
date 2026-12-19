use super::{Actor, Db, Error, Result, Value, boolean, optional};
use crate::{ops::check_idea, reported_subagent, required};
use serde_json::json;

/// Private mutations deliberately do not touch project events, receipts or
/// cursors. Authorization has already been rechecked before every replay.
pub(super) async fn write(
    db: &mut Db,
    actor: &Actor,
    channel: &str,
    op: &str,
    args: &Value,
) -> Result<Value> {
    let key = required(args, "idempotency_key", 160)?;
    let reported = reported_subagent(actor, args)?;
    let digest = crate::command_digest(args)?;
    let prior: Option<(Vec<u8>, Value)> = sqlx::query_as(
        "SELECT digest,result FROM private_receipts WHERE actor_id=?1 AND operation=?2 AND key=?3",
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
        return Ok(result);
    }
    let result = match op {
        "send_dm" => send(db, actor, channel, args, reported).await?,
        "mark_read" => {
            let activity = optional(args, "activity_id", 64)?;
            let changed = sqlx::query(
                "UPDATE activity SET read=1 WHERE channel_id=?1 AND recipient_id=?2
                 AND NOT read AND (?3 IS NULL OR id=?3)",
            )
            .bind(channel)
            .bind(&actor.id)
            .bind(activity)
            .execute(&mut *db)
            .await?
            .rows_affected();
            json!({"marked":changed})
        }
        "set_subscription" => {
            let idea = optional(args, "idea_id", 64)?;
            let subscribed = boolean(args, "subscribed")?;
            if let Some(id) = idea {
                check_idea(db, channel, id).await?;
            }
            let sql = if subscribed {
                "INSERT INTO subscriptions(channel_id,actor_id,idea_id) VALUES(?1,?2,?3)
                 ON CONFLICT DO NOTHING"
            } else {
                "DELETE FROM subscriptions WHERE channel_id=?1 AND actor_id=?2 AND idea_id IS ?3"
            };
            sqlx::query(sql)
                .bind(channel)
                .bind(&actor.id)
                .bind(idea)
                .execute(&mut *db)
                .await?;
            json!({"idea_id":idea,"subscribed":subscribed})
        }
        _ => return Err(Error::not_found()),
    };
    sqlx::query(
        "INSERT INTO private_receipts(actor_id,operation,key,channel_id,digest,result)
         VALUES(?1,?2,?3,?4,?5,?6)",
    )
    .bind(&actor.id)
    .bind(op)
    .bind(key)
    .bind(channel)
    .bind(digest)
    .bind(&result)
    .execute(db)
    .await?;
    Ok(result)
}

async fn send(
    db: &mut Db,
    actor: &Actor,
    channel: &str,
    args: &Value,
    reported: Option<&str>,
) -> Result<Value> {
    let recipient = required(args, "recipient_id", 64)?;
    if recipient == actor.id {
        return Err(Error::bad("self_dm"));
    }
    let message: Value = sqlx::query_scalar(
        "INSERT INTO direct_messages(channel_id,actor_id,recipient_id,body,reported_subagent)
         SELECT ?1,?2,?3,?4,?5 FROM project_recipients WHERE channel_id=?1 AND id=?3
         RETURNING json_object('id',id,'actor_id',actor_id,'recipient_id',recipient_id,
               'body',body,'reported_subagent',reported_subagent,'created_at',created_at)",
    )
    .bind(channel)
    .bind(&actor.id)
    .bind(recipient)
    .bind(required(args, "body", 16384)?)
    .bind(reported)
    .fetch_one(&mut *db)
    .await?;
    sqlx::query(
        "INSERT INTO activity(channel_id,actor_id,recipient_id,kind,source_id)
         VALUES(?1,?2,?3,'dm',?4)",
    )
    .bind(channel)
    .bind(&actor.id)
    .bind(recipient)
    .bind(message["id"].as_str())
    .execute(db)
    .await?;
    Ok(message)
}
