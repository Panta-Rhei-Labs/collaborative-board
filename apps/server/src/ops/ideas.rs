use super::{Db, Error, Page, Result, Scope, check_idea, optional, required, revision};
use axum::http::StatusCode;
use collaborative_board_domain::Relation;
use serde_json::Value;

fn status(args: &Value) -> Result<Option<&str>> {
    match optional(args, "status", 24)? {
        Some(s @ ("proposed" | "in_progress" | "validated" | "rejected" | "inconclusive")) => {
            Ok(Some(s))
        }
        None => Ok(None),
        _ => Err(Error::bad("invalid_status")),
    }
}

pub(super) async fn list(db: &mut Db, channel: &str, args: &Value) -> Result<Value> {
    let page = Page::parse(args)?;
    let rows = sqlx::query_scalar(
        "SELECT to_jsonb(i) FROM idea_cards i WHERE channel_id=$1
          AND ($2::text IS NULL OR status=$2)
          AND ($3::text IS NULL OR owner_id=$3)
          AND ($4::text IS NULL OR updated_at >= $4::text::timestamptz)
         ORDER BY created_at DESC,id DESC LIMIT $5 OFFSET $6",
    )
    .bind(channel)
    .bind(status(args)?)
    .bind(optional(args, "owner_id", 64)?)
    .bind(optional(args, "since", 64)?)
    .bind(page.limit + 1)
    .bind(page.offset)
    .fetch_all(db)
    .await
    .map_err(
        |e| match e.as_database_error().and_then(|d| d.code()).as_deref() {
            Some("22007" | "22008" | "22009") => Error::bad("invalid_timestamp"),
            _ => e.into(),
        },
    )?;
    Ok(page.finish(rows))
}

async fn card(db: &mut Db, channel: &str, idea: &str) -> Result<Value> {
    sqlx::query_scalar("SELECT to_jsonb(i) FROM idea_cards i WHERE channel_id=$1 AND id=$2")
        .bind(channel)
        .bind(idea)
        .fetch_optional(db)
        .await?
        .ok_or_else(Error::not_found)
}

pub(super) async fn get(db: &mut Db, channel: &str, args: &Value) -> Result<Value> {
    let idea = required(args, "idea_id", 64)?;
    let page = Page::parse(args)?;
    let mut more = false;
    let mut response = card(db, channel, idea).await?;
    for table in ["messages", "experiments", "handoffs"] {
        // Identifiers come exclusively from this closed list.
        let mut items: Vec<Value> = sqlx::query_scalar(&format!(
            "SELECT to_jsonb(r) FROM {table} r WHERE channel_id=$1 AND idea_id=$2
             ORDER BY created_at DESC,id DESC LIMIT $3 OFFSET $4"
        ))
        .bind(channel)
        .bind(idea)
        .bind(page.limit + 1)
        .bind(page.offset)
        .fetch_all(&mut *db)
        .await?;
        let has_more = items.len() > page.limit as usize;
        more |= has_more;
        response[format!("more_{table}")] = Value::Bool(has_more);
        items.truncate(page.limit as usize);
        items.reverse();
        response[table] = Value::Array(items);
    }
    response["next_offset"] = more.then_some(page.offset + page.limit).into();
    Ok(response)
}

pub(super) async fn create(db: &mut Db, scope: &Scope<'_>, args: &Value) -> Result<Value> {
    let links = match &args["links"] {
        Value::Null => &[][..],
        Value::Array(links) if links.len() <= 32 => links.as_slice(),
        _ => return Err(Error::bad("invalid_links")),
    };
    let idea:String = sqlx::query_scalar(
        "INSERT INTO ideas (channel_id,owner_id,title,hypothesis,creator_id,reported_subagent) VALUES ($1,$2,$3,$4,$2,$5) RETURNING id"
    ).bind(scope.channel).bind(&scope.actor.id)
        .bind(required(args,"title",240)?).bind(required(args,"hypothesis",8192)?)
        .bind(args["reported_subagent"].as_str())
        .fetch_one(&mut *db).await?;
    for link in links {
        insert_link(db, scope, &idea, link).await?;
    }
    card(db, scope.channel, &idea).await
}

pub(super) async fn update(db: &mut Db, channel: &str, args: &Value) -> Result<Value> {
    let idea = required(args, "idea_id", 64)?;
    let status = status(args)?;
    let hypothesis = optional(args, "hypothesis", 8192)?;
    if status.is_none() && hypothesis.is_none() {
        return Err(Error::bad("empty_patch"));
    }
    let result = sqlx::query(
        "UPDATE ideas SET status=COALESCE($3,status), hypothesis=COALESCE($4,hypothesis),
         updated_at=clock_timestamp(), revision=revision+1
         WHERE channel_id=$1 AND id=$2 AND revision=$5",
    )
    .bind(channel)
    .bind(idea)
    .bind(status)
    .bind(hypothesis)
    .bind(revision(args)?)
    .execute(&mut *db)
    .await?;
    if result.rows_affected() == 0 {
        check_idea(db, channel, idea).await?;
        return Err(Error::conflict("stale_revision"));
    }
    card(db, channel, idea).await
}

pub(super) async fn link(db: &mut Db, scope: &Scope<'_>, args: &Value) -> Result<Value> {
    let subject = required(args, "idea_id", 64)?;
    check_idea(db, scope.channel, subject).await?;
    let mut record = insert_link(db, scope, subject, args).await?;
    let revision: i64 = sqlx::query_scalar(
        "UPDATE ideas SET revision=revision+1,updated_at=clock_timestamp()
         WHERE channel_id=$1 AND id=$2 RETURNING revision",
    )
    .bind(scope.channel)
    .bind(subject)
    .fetch_one(db)
    .await?;
    record["revision"] = revision.into();
    Ok(record)
}

async fn insert_link(db: &mut Db, scope: &Scope<'_>, subject: &str, args: &Value) -> Result<Value> {
    let object = required(args, "object_id", 64)?;
    let relation = required(args, "relation", 32)?;
    let kind = match relation {
        "derived_from" => Relation::DerivedFrom,
        "inspired_by" => Relation::InspiredBy,
        "combines" => Relation::Combines,
        "contradicts" => Relation::Contradicts,
        "replicates" => Relation::Replicates,
        "related_to" => Relation::RelatedTo,
        _ => return Err(Error::bad("invalid_relation")),
    };
    if subject == object {
        return Err(Error::bad("self_link"));
    }
    check_idea(db, scope.channel, object).await?;
    if kind.is_lineage() {
        let cycle: bool = sqlx::query_scalar(
            "WITH RECURSIVE ancestors(id) AS (
                 SELECT $2::text UNION
                 SELECT l.object_id FROM idea_links l JOIN ancestors a ON a.id=l.subject_id
                 WHERE l.channel_id=$1 AND l.relation IN ('derived_from','inspired_by','combines')
             ) SELECT EXISTS(SELECT 1 FROM ancestors WHERE id=$3)",
        )
        .bind(scope.channel)
        .bind(object)
        .bind(subject)
        .fetch_one(&mut *db)
        .await?;
        if cycle {
            return Err(Error {
                status: StatusCode::UNPROCESSABLE_ENTITY,
                code: "lineage_cycle",
            });
        }
    }
    sqlx::query_scalar(
        "INSERT INTO idea_links AS l (channel_id,subject_id,object_id,relation,actor_id)
         VALUES ($1,$2,$3,$4,$5) ON CONFLICT (channel_id,subject_id,relation,object_id)
         DO NOTHING RETURNING to_jsonb(l)",
    )
    .bind(scope.channel)
    .bind(subject)
    .bind(object)
    .bind(relation)
    .bind(&scope.actor.id)
    .fetch_optional(db)
    .await?
    .ok_or_else(|| Error::conflict("duplicate_link"))
}
