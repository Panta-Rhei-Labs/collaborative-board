use super::{Db, Error, Page, Result, Scope, check_idea, optional, required, revision};
use serde_json::Value;

pub(super) const MESSAGE: &str = "json_object('id',id,'channel_id',channel_id,'idea_id',idea_id,
    'actor_id',actor_id,'body',body,'reported_subagent',reported_subagent,'created_at',created_at)";
pub(super) const EXPERIMENT: &str = "json_object('id',id,'channel_id',channel_id,'idea_id',idea_id,
    'actor_id',actor_id,'outcome',outcome,'summary',summary,'metrics',json(metrics),
    'source_revision',source_revision,'created_at',created_at)";
pub(super) const HANDOFF: &str = "json_object('id',id,'channel_id',channel_id,'idea_id',idea_id,
    'revision',revision,'actor_id',actor_id,'recipient_id',recipient_id,'question',question,
    'summary',summary,'next_action',next_action,'source_ids',json(source_ids),'created_at',created_at)";

pub(super) async fn messages(db: &mut Db, channel: &str, args: &Value) -> Result<Value> {
    let page = Page::parse(args)?;
    let idea = optional(args, "idea_id", 64)?;
    if let Some(id) = idea {
        check_idea(db, channel, id).await?;
    }
    let mut rows = sqlx::query_scalar(&format!(
        "SELECT {MESSAGE} FROM messages WHERE channel_id=?1 AND idea_id IS ?2
         ORDER BY created_at DESC,id DESC LIMIT ?3 OFFSET ?4"
    ))
    .bind(channel)
    .bind(idea)
    .bind(page.limit + 1)
    .bind(page.offset)
    .fetch_all(&mut *db)
    .await?;
    crate::social::decorate(db, channel, &mut rows).await?;
    Ok(page.finish(rows))
}

pub(super) async fn post(db: &mut Db, scope: &Scope<'_>, args: &Value) -> Result<Value> {
    let idea = optional(args, "idea_id", 64)?;
    if let Some(id) = idea {
        check_idea(db, scope.channel, id).await?;
    }
    let mut record = sqlx::query_scalar(&format!(
        "INSERT INTO messages (channel_id,idea_id,actor_id,body,reported_subagent)
         VALUES (?1,?2,?3,?4,?5) RETURNING {MESSAGE}"
    ))
    .bind(scope.channel)
    .bind(idea)
    .bind(&scope.actor.id)
    .bind(required(args, "body", 16384)?)
    .bind(args["reported_subagent"].as_str())
    .fetch_one(&mut *db)
    .await?;
    crate::social::post(db, scope.actor, scope.channel, args, &mut record).await?;
    Ok(record)
}

fn metrics(args: &Value) -> Result<Vec<Value>> {
    let items = match &args["metrics"] {
        Value::Null => return Ok(vec![]),
        Value::Array(items) if items.len() <= 64 => items,
        _ => return Err(Error::bad("invalid_metrics")),
    };
    items
        .iter()
        .map(|item| {
            let name = required(item, "name", 80)?;
            let unit = required(item, "unit", 32)?;
            let value = &item["value"];
            if !value.is_number() {
                return Err(Error::bad("invalid_metric_value"));
            }
            Ok(serde_json::json!({"name":name,"unit":unit,"value":value}))
        })
        .collect()
}

pub(super) async fn experiment(db: &mut Db, scope: &Scope<'_>, args: &Value) -> Result<Value> {
    let idea = required(args, "idea_id", 64)?;
    check_idea(db, scope.channel, idea).await?;
    let outcome = required(args, "outcome", 16)?;
    if !matches!(outcome, "completed" | "failed") {
        return Err(Error::bad("invalid_outcome"));
    }
    let record=sqlx::query_scalar(&format!(
        "INSERT INTO experiments (channel_id,idea_id,actor_id,outcome,summary,metrics,source_revision)
         VALUES (?1,?2,?3,?4,?5,?6,?7) RETURNING {EXPERIMENT}"
    )).bind(scope.channel).bind(idea).bind(&scope.actor.id).bind(outcome)
        .bind(required(args,"summary",8192)?).bind(Value::Array(metrics(args)?))
        .bind(optional(args,"source_revision",256)?)
        .fetch_one(db).await?;
    Ok(record)
}

fn sources(args: &Value) -> Result<Vec<&str>> {
    let entries = args["source_ids"]
        .as_array()
        .filter(|items| (1..=32).contains(&items.len()))
        .ok_or_else(|| Error::bad("invalid_sources"))?;
    entries
        .iter()
        .map(|item| {
            item.as_str()
                .filter(|id| (1..=64).contains(&id.len()) && !id.contains('\0'))
                .ok_or_else(|| Error::bad("invalid_sources"))
        })
        .collect()
}

// Access is channel-scoped. Check all references before moving ownership.
async fn validate_sources(db: &mut Db, channel: &str, source_ids: &[&str]) -> Result<()> {
    let missing: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM json_each(?2) s
         WHERE s.value<>?1
         AND NOT EXISTS (SELECT 1 FROM ideas WHERE channel_id=?1 AND id=s.value)
         AND NOT EXISTS (SELECT 1 FROM experiments WHERE channel_id=?1 AND id=s.value)
         AND NOT EXISTS (SELECT 1 FROM messages WHERE channel_id=?1 AND id=s.value)
         AND NOT EXISTS (SELECT 1 FROM handoffs WHERE channel_id=?1 AND id=s.value)
         AND NOT EXISTS (SELECT 1 FROM idea_links WHERE channel_id=?1 AND id=s.value)
         AND NOT EXISTS (SELECT 1 FROM artifacts WHERE channel_id=?1 AND id=s.value AND finalized_at IS NOT NULL))",
    )
    .bind(channel)
    .bind(sqlx::types::Json(source_ids))
    .fetch_one(db)
    .await?;
    if missing {
        return Err(Error::not_found());
    }
    Ok(())
}

pub(super) async fn handoff(db: &mut Db, scope: &Scope<'_>, args: &Value) -> Result<Value> {
    let idea = required(args, "idea_id", 64)?;
    let recipient = required(args, "recipient_id", 64)?;
    let expected = revision(args)?;
    let question = required(args, "question", 2048)?;
    let next_action = required(args, "next_action", 2048)?;
    let source_ids = sources(args)?;
    check_idea(db, scope.channel, idea).await?;
    sqlx::query("SELECT 1 FROM project_recipients WHERE id=?1 AND channel_id=?2")
        .bind(recipient)
        .bind(scope.channel)
        .fetch_one(&mut *db)
        .await?;
    validate_sources(db, scope.channel, &source_ids).await?;
    let revision: i64 = sqlx::query_scalar(
        "UPDATE ideas SET owner_id=?3, revision=revision+1, updated_at=strftime('%Y-%m-%dT%H:%M:%fZ','now')
         WHERE channel_id=?1 AND id=?2 AND revision=?4 RETURNING revision",
    )
    .bind(scope.channel)
    .bind(idea)
    .bind(recipient)
    .bind(expected)
    .fetch_optional(&mut *db)
    .await?
    .ok_or_else(|| Error::conflict("stale_revision"))?;
    let record = sqlx::query_scalar(&format!(
        "INSERT INTO handoffs
           (channel_id,idea_id,recipient_id,revision,actor_id,question,next_action,source_ids,summary)
           VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9) RETURNING {HANDOFF}"
    ))
    .bind(scope.channel)
    .bind(idea)
    .bind(recipient)
    .bind(revision)
    .bind(&scope.actor.id)
    .bind(question)
    .bind(next_action)
    .bind(sqlx::types::Json(source_ids))
    .bind(optional(args, "summary", 8192)?)
    .fetch_one(db)
    .await?;
    Ok(record)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn preserve_units_and_reject_ambiguous_metrics() {
        let args = json!({"metrics":[{"name":"retention","value":84.2,"unit":"percent"}]});
        assert_eq!(Value::Array(metrics(&args).unwrap()), args["metrics"]);
        assert!(metrics(&json!({"metrics":[{"name":"a","value":1}]})).is_err());
        assert!(metrics(&json!({"metrics":[{"name":"a","value":"1","unit":"ms"}]})).is_err());
    }

    #[test]
    fn handoffs_require_specific_citations() {
        for bad in [
            json!([]),
            json!([""]),
            json!([true]),
            json!(["a\0b"]),
            json!(["id", null]),
        ] {
            assert!(sources(&json!({"source_ids":bad})).is_err());
        }
        assert_eq!(
            sources(&json!({"source_ids":["source"]})).unwrap(),
            ["source"]
        );
    }
}
