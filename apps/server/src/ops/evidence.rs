use super::{Db, Error, Page, Result, Scope, check_idea, optional, required, revision};
use serde_json::Value;

pub(super) async fn messages(db: &mut Db, channel: &str, args: &Value) -> Result<Value> {
    let page = Page::parse(args)?;
    let idea = optional(args, "idea_id", 64)?;
    if let Some(id) = idea {
        check_idea(db, channel, id).await?;
    }
    let sql = if idea.is_some() {
        "SELECT to_jsonb(m) FROM messages m WHERE channel_id=$1 AND idea_id=$4
         ORDER BY created_at DESC,id DESC LIMIT $2 OFFSET $3"
    } else {
        "SELECT to_jsonb(m) FROM messages m WHERE channel_id=$1 AND idea_id IS NULL
         ORDER BY created_at DESC,id DESC LIMIT $2 OFFSET $3"
    };
    let mut query = sqlx::query_scalar(sql)
        .bind(channel)
        .bind(page.limit + 1)
        .bind(page.offset);
    if let Some(id) = idea {
        query = query.bind(id);
    }
    Ok(page.finish(query.fetch_all(db).await?))
}

pub(super) async fn post(db: &mut Db, scope: &Scope<'_>, args: &Value) -> Result<Value> {
    let idea = optional(args, "idea_id", 64)?;
    if let Some(id) = idea {
        check_idea(db, scope.channel, id).await?;
    }
    let record = sqlx::query_scalar(
        "INSERT INTO messages AS m (channel_id,idea_id,actor_id,body,reported_subagent)
         VALUES ($1,$2,$3,$4,$5) RETURNING to_jsonb(m)",
    )
    .bind(scope.channel)
    .bind(idea)
    .bind(&scope.actor.id)
    .bind(required(args, "body", 16384)?)
    .bind(args["reported_subagent"].as_str())
    .fetch_one(db)
    .await?;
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
    let record=sqlx::query_scalar(
        "INSERT INTO experiments AS e (channel_id,idea_id,actor_id,outcome,summary,metrics,source_revision)
         VALUES ($1,$2,$3,$4,$5,$6,$7) RETURNING to_jsonb(e)"
    ).bind(scope.channel).bind(idea).bind(&scope.actor.id).bind(outcome)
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
    let missing: Vec<String> = sqlx::query_scalar(
        "SELECT s.id FROM unnest($2::text[]) AS s(id)
         WHERE s.id<>$1
         AND NOT EXISTS (SELECT 1 FROM ideas WHERE channel_id=$1 AND id=s.id)
         AND NOT EXISTS (SELECT 1 FROM experiments WHERE channel_id=$1 AND id=s.id)
         AND NOT EXISTS (SELECT 1 FROM messages WHERE channel_id=$1 AND id=s.id)
         AND NOT EXISTS (SELECT 1 FROM handoffs WHERE channel_id=$1 AND id=s.id)
         AND NOT EXISTS (SELECT 1 FROM idea_links WHERE channel_id=$1 AND id=s.id)",
    )
    .bind(channel)
    .bind(source_ids)
    .fetch_all(&mut *db)
    .await?;
    if missing.is_empty() {
        return Ok(());
    }
    let storage_ready: bool = sqlx::query_scalar("SELECT to_regclass('artifacts') IS NOT NULL")
        .fetch_one(&mut *db)
        .await?;
    if storage_ready {
        let valid: bool = sqlx::query_scalar(
            "SELECT NOT EXISTS (
                 SELECT 1 FROM unnest($2::text[]) AS s(id)
                 WHERE NOT EXISTS (
                     SELECT 1 FROM artifacts
                     WHERE channel_id=$1 AND id=s.id AND finalized_at IS NOT NULL
                 )
             )",
        )
        .bind(channel)
        .bind(&missing)
        .fetch_one(db)
        .await?;
        if valid {
            return Ok(());
        }
    }
    Err(Error::not_found())
}

pub(super) async fn handoff(db: &mut Db, scope: &Scope<'_>, args: &Value) -> Result<Value> {
    let idea = required(args, "idea_id", 64)?;
    let recipient = required(args, "recipient_id", 64)?;
    let expected = revision(args)?;
    let question = required(args, "question", 2048)?;
    let next_action = required(args, "next_action", 2048)?;
    let source_ids = sources(args)?;
    check_idea(db, scope.channel, idea).await?;
    // Revocation locks the sponsor before its agents. A sponsored agent
    // already holds its own row, so it must not wait on the reverse order.
    let role: String = sqlx::query_scalar(
        "SELECT role FROM principals WHERE id=$1 AND workspace_id=$2 AND NOT revoked
         AND (channel_id IS NULL OR channel_id=$3) FOR SHARE NOWAIT",
    )
    .bind(recipient)
    .bind(&scope.actor.workspace_id)
    .bind(scope.channel)
    .fetch_optional(&mut *db)
    .await
    .map_err(|err| match &err {
        sqlx::Error::Database(db) if db.code().as_deref() == Some("55P03") => {
            Error::conflict("recipient_busy")
        }
        _ => err.into(),
    })?
    .ok_or_else(Error::not_found)?;
    if role == "agent" {
        sqlx::query("SELECT 1 FROM agent_grants WHERE agent_id=$1 AND channel_id=$2")
            .bind(recipient)
            .bind(scope.channel)
            .fetch_one(&mut *db)
            .await?;
    }
    validate_sources(db, scope.channel, &source_ids).await?;
    let record = sqlx::query_scalar(
        "WITH transfer AS (
             UPDATE ideas SET owner_id=$3, revision=revision+1, updated_at=clock_timestamp()
             WHERE channel_id=$1 AND id=$2 AND revision=$4 RETURNING revision
         ) INSERT INTO handoffs AS h
           (channel_id,idea_id,recipient_id,revision,actor_id,question,next_action,source_ids)
           SELECT $1,$2,$3,revision,$5,$6,$7,$8 FROM transfer RETURNING to_jsonb(h)",
    )
    .bind(scope.channel)
    .bind(idea)
    .bind(recipient)
    .bind(expected)
    .bind(&scope.actor.id)
    .bind(question)
    .bind(next_action)
    .bind(source_ids)
    .fetch_optional(db)
    .await?
    .ok_or_else(|| Error::conflict("stale_revision"))?;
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
