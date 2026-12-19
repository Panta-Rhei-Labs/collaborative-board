use super::{Actor, Db, Error, Result, Value, boolean};
use crate::required;
use serde_json::json;
use std::collections::BTreeSet;

fn ids<'a>(args: &'a Value, key: &str) -> Result<BTreeSet<&'a str>> {
    match &args[key] {
        Value::Null => Ok(BTreeSet::new()),
        Value::Array(values) if values.len() <= 32 => values
            .iter()
            .map(|v| {
                v.as_str()
                    .filter(|s| (1..=64).contains(&s.len()) && !s.contains('\0'))
                    .ok_or_else(|| Error::bad("invalid_ids"))
            })
            .collect(),
        _ => Err(Error::bad("invalid_ids")),
    }
}

/// Resolve explicit IDs for multiword names. Bare @names use unambiguous
/// workspace names only. Project aliases are display labels and can collide.
pub(crate) async fn post(
    db: &mut Db,
    _actor: &Actor,
    channel: &str,
    args: &Value,
    result: &mut Value,
) -> Result<()> {
    let id = required(result, "id", 64)?;
    let mut mentions = ids(args, "mention_ids")?;
    let names: BTreeSet<_> = required(args, "body", 16384)?
        .split_whitespace()
        .filter_map(|word| word.strip_prefix('@'))
        .map(|word| word.trim_end_matches(['.', ',', '!', '?', ':', ';']))
        .filter(|word| !word.is_empty())
        .collect();
    let resolved: Vec<String> = if names.is_empty() {
        Vec::new()
    } else {
        sqlx::query_scalar(
            "SELECT id FROM project_recipients WHERE channel_id=?1
             AND lower(name) IN (SELECT lower(value) FROM json_each(?2)) LIMIT 33",
        )
        .bind(channel)
        .bind(sqlx::types::Json(names))
        .fetch_all(&mut *db)
        .await?
    };
    mentions.extend(resolved.iter().map(String::as_str));
    if mentions.len() > 32 {
        return Err(Error::bad("too_many_mentions"));
    }
    if !mentions.is_empty() {
        let added = sqlx::query(
            "INSERT INTO mentions(channel_id,message_id,principal_id)
             SELECT ?1,?2,id FROM project_recipients
             WHERE channel_id=?1 AND id IN (SELECT value FROM json_each(?3))",
        )
        .bind(channel)
        .bind(id)
        .bind(sqlx::types::Json(&mentions))
        .execute(&mut *db)
        .await?;
        if added.rows_affected() != mentions.len() as u64 {
            return Err(Error::not_found());
        }
    }
    let files = ids(args, "artifact_ids")?;
    if !files.is_empty() {
        let added = sqlx::query(
            "INSERT INTO message_artifacts(channel_id,message_id,artifact_id)
             SELECT ?1,?2,id FROM artifacts WHERE channel_id=?1 AND finalized_at IS NOT NULL
             AND id IN (SELECT value FROM json_each(?3))",
        )
        .bind(channel)
        .bind(id)
        .bind(sqlx::types::Json(&files))
        .execute(db)
        .await?;
        if added.rows_affected() != files.len() as u64 {
            return Err(Error::not_found());
        }
    }
    result["mention_ids"] = json!(mentions);
    result["artifact_ids"] = json!(files);
    result["reactions"] = json!([]);
    Ok(())
}

/// Fetch all annotations for one bounded page without issuing a query per row.
pub(crate) async fn decorate(db: &mut Db, channel: &str, items: &mut [Value]) -> Result<()> {
    if items.is_empty() {
        return Ok(());
    }
    let ids: Vec<_> = items.iter().map(|m| &m["id"]).collect();
    let annotations: Vec<(Value, Value, Value)> = sqlx::query_as(
        "SELECT
           (SELECT json_group_array(principal_id ORDER BY principal_id) FROM mentions
               WHERE channel_id=?1 AND message_id=m.value),
           (SELECT json_group_array(artifact_id ORDER BY artifact_id) FROM message_artifacts
               WHERE channel_id=?1 AND message_id=m.value),
           (SELECT json_group_array(json_object('actor_id',actor_id,'reaction',reaction)
                ORDER BY actor_id,reaction) FROM reactions WHERE channel_id=?1 AND message_id=m.value)
         FROM json_each(?2) m ORDER BY m.key",
    )
    .bind(channel)
    .bind(sqlx::types::Json(ids))
    .fetch_all(db)
    .await?;
    for (item, (mentions, files, reactions)) in items.iter_mut().zip(annotations) {
        item["mention_ids"] = mentions;
        item["artifact_ids"] = files;
        item["reactions"] = reactions;
    }
    Ok(())
}

pub(super) async fn react(
    db: &mut Db,
    actor: &Actor,
    channel: &str,
    args: &Value,
) -> Result<Value> {
    let message = required(args, "message_id", 64)?;
    let reaction = required(args, "reaction", 32)?;
    let active = boolean(args, "active")?;
    if reaction.chars().any(char::is_control) {
        return Err(Error::bad("invalid_reaction"));
    }
    let idea: Option<String> =
        sqlx::query_scalar("SELECT idea_id FROM messages WHERE channel_id=?1 AND id=?2")
            .bind(channel)
            .bind(message)
            .fetch_one(&mut *db)
            .await?;
    let sql = if active {
        "INSERT INTO reactions(channel_id,message_id,actor_id,reaction)
         VALUES(?1,?2,?3,?4) ON CONFLICT DO NOTHING"
    } else {
        "DELETE FROM reactions WHERE channel_id=?1 AND message_id=?2 AND actor_id=?3 AND reaction=?4"
    };
    let changed = sqlx::query(sql)
        .bind(channel)
        .bind(message)
        .bind(&actor.id)
        .bind(reaction)
        .execute(db)
        .await?
        .rows_affected()
        != 0;
    Ok(
        json!({"message_id":message,"idea_id":idea,"actor_id":actor.id,"reaction":reaction,
              "active":active,"changed":changed}),
    )
}
