use super::{Db, Error, Page, Result, check_idea, integer, optional, required};
use serde_json::{Value, json};

pub(super) async fn search(db: &mut Db, channel: &str, args: &Value) -> Result<Value> {
    let page = Page::parse(args)?;
    let relation = optional(args, "relation", 32)?;
    if let Some(name) = relation {
        super::ideas::relation_kind(name)?;
    }
    // Trigram MATCH requires at least three characters. Short queries use a
    // literal substring lookup instead. Never interpret user text as FTS syntax.
    let (matches, needle) = if relation.is_some()
        && (args["q"].is_null() || args["q"].as_str().is_some_and(|q| q.trim().is_empty()))
    {
        (
            "SELECT 'idea' AS kind,id FROM endpoints WHERE ?2 IS NULL",
            None,
        )
    } else {
        let q = required(args, "q", 256)?;
        if q.chars().count() < 3 {
            (
                "SELECT kind,id FROM search_fts WHERE channel_id=?1 AND instr(lower(body),lower(?2)) > 0",
                Some(q.to_owned()),
            )
        } else {
            (
                "SELECT kind,id FROM search_fts WHERE channel_id=?1 AND search_fts MATCH ?2",
                Some(format!("\"{}\"", q.replace('"', "\"\""))),
            )
        }
    };
    let hits = sqlx::query_scalar(&format!(
        "WITH endpoints(id) AS (
             SELECT subject_id FROM idea_links WHERE channel_id=?1 AND relation=?3
             UNION SELECT object_id FROM idea_links WHERE channel_id=?1 AND relation=?3
         ), matches AS MATERIALIZED ({matches}), hit(kind,id,idea_id,text,created_at) AS (
             SELECT m.kind,i.id,i.id,i.title,i.updated_at FROM matches m
             JOIN ideas i ON m.id=i.id WHERE m.kind='idea' AND i.channel_id=?1
             UNION ALL
             SELECT m.kind,p.id,p.idea_id,p.body,p.created_at FROM matches m
             JOIN messages p ON m.id=p.id WHERE m.kind='message' AND p.channel_id=?1
             UNION ALL
             SELECT m.kind,e.id,e.idea_id,e.summary,e.created_at FROM matches m
             JOIN experiments e ON m.id=e.id WHERE m.kind='experiment' AND e.channel_id=?1
             UNION ALL
             SELECT m.kind,h.id,h.idea_id,h.question,h.created_at FROM matches m
             JOIN handoffs h ON m.id=h.id WHERE m.kind='handoff' AND h.channel_id=?1
         )
         SELECT json_object('kind',kind,'id',id,'idea_id',idea_id,'text',text,'created_at',created_at)
         FROM hit WHERE ?3 IS NULL OR idea_id IN (SELECT id FROM endpoints)
         ORDER BY created_at DESC,id DESC LIMIT ?4 OFFSET ?5"
    ))
    .bind(channel)
    .bind(needle)
    .bind(relation)
    .bind(page.limit + 1)
    .bind(page.offset)
    .fetch_all(db)
    .await?;
    Ok(page.finish(hits))
}

fn sections(args: &Value) -> Result<Vec<i32>> {
    let names: Vec<&str> = match &args["sections"] {
        Value::Null => return Ok(vec![0, 1, 2, 3, 4]),
        Value::Array(items) => items.iter().map(|v| v.as_str().unwrap_or("")).collect(),
        Value::String(s) => s.split(',').map(str::trim).collect(),
        _ => return Err(Error::bad("invalid_sections")),
    };
    if names.is_empty() || names.len() > 16 {
        return Err(Error::bad("invalid_sections"));
    }
    names
        .into_iter()
        .map(|name| match name {
            "objectives" | "decisions" | "context" => Ok(0),
            "handoffs" | "open_questions" => Ok(1),
            "recent_results" | "experiments" | "results" => Ok(2),
            "active_ideas" | "ideas" => Ok(3),
            "messages" => Ok(4),
            _ => Err(Error::bad("invalid_sections")),
        })
        .collect()
}

pub(super) async fn context(db: &mut Db, channel: &str, args: &Value) -> Result<Value> {
    let budget = integer(args, "max_tokens", 4000, 256, 65536)? as usize;
    let offset = integer(args, "offset", 0, 0, i32::MAX as i64)?;
    let idea = optional(args, "idea_id", 64)?;
    if let Some(id) = idea {
        check_idea(db, channel, id).await?;
    }
    // Read the watermark and all citations in the same database snapshot. Only
    // pull large text fields for the requested page, never the whole transcript.
    let (watermark, remaining, items): (i64, i64, Value) =
        sqlx::query_as(include_str!("context.sql"))
            .bind(channel)
            .bind(idea)
            .bind(sqlx::types::Json(sections(args)?))
            .bind(offset)
            .fetch_one(db)
            .await?;
    pack(watermark, remaining, offset, budget, items)
}

fn pack(
    watermark: i64,
    remaining: i64,
    offset: i64,
    budget: usize,
    mut candidates: Value,
) -> Result<Value> {
    let envelope = |count: i64| {
        let omitted = remaining - count;
        json!({"tokenizer":"utf8_bytes","watermark":watermark,"omitted":omitted,
            "next_offset":(omitted>0).then_some(offset+count),"items":[]})
    };
    let mut kept = Vec::new();
    let mut bytes = 0;
    for record in candidates.as_array_mut().ok_or_else(Error::internal)? {
        let next = envelope(kept.len() as i64 + 1);
        let base = next.to_string().len() + bytes + usize::from(!kept.is_empty());
        let mut size = record.to_string().len();
        if base + size > budget {
            if !kept.is_empty() {
                break;
            }
            // A single long source must not trap the reader on one page.
            let mut citation =
                json!({"id":record["id"],"section":record["section"],"truncated":true});
            if let Some(idea) = record["idea_id"].as_str() {
                let mut scoped = citation.clone();
                scoped["idea_id"] = idea.into();
                if base + scoped.to_string().len() <= budget {
                    citation = scoped;
                }
            }
            *record = citation;
            size = record.to_string().len();
            if base + size > budget {
                return Err(Error::bad("budget_too_small"));
            }
        }
        bytes += size + usize::from(!kept.is_empty());
        kept.push(record.take());
    }
    let mut response = envelope(kept.len() as i64);
    response["items"] = Value::Array(kept);
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_counts_serialized_utf8_and_advances_past_an_oversized_source() {
        let id = "abcdefgh-1234-5678-9012-abcdefghijkl";
        let source = json!({"id":id,"section":"messages","body":"é\n\"".repeat(256)});
        let page = pack(123, 3, 2, 256, json!([source, source])).unwrap();
        assert!(page.to_string().len() <= 256);
        assert_eq!(
            page["items"][0],
            json!({"id":id,"section":"messages","truncated":true})
        );
        assert_eq!(page["next_offset"], 3);
        assert_eq!(page["omitted"], 2);
    }

    #[test]
    fn oversized_runs_keep_the_parent_idea_when_possible() {
        let run =
            json!({"id":"run","section":"results","idea_id":"parent","summary":"x".repeat(800)});
        let page = pack(1, 1, 0, 256, json!([run])).unwrap();
        assert_eq!(page["items"][0]["idea_id"], "parent");
        assert!(page.to_string().len() <= 256);
    }

    #[test]
    fn fits_exact_budget_and_keeps_complete_citations() {
        let items =
            json!([{"id":"abc","section":"handoffs","source_ids":["def","ghi"]},{"id":"efg"}]);
        let full = pack(1, 2, 0, 4000, items.clone()).unwrap();
        let len = full.to_string().len();
        assert_eq!(pack(1, 2, 0, len, items.clone()).unwrap(), full);
        // A numeric continuation cursor takes fewer bytes than null.
        let page = pack(1, 2, 0, len - 1, items.clone()).unwrap();
        assert_eq!(page["items"], json!([items[0]]));
        assert_eq!(page["next_offset"], 1);
        assert!(page.to_string().len() < len);
    }
}
