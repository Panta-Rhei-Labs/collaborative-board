//! Execute within the caller's authorized channel transaction. All writers acquire
//! the same channel lock before inspecting revision, graph or handoff state.

use crate::{Actor, App, Db, Error, Result, required};
use serde_json::{Value, json};

mod evidence;
mod ideas;
mod retrieval;

pub async fn run(
    _app: &App,
    db: &mut Db,
    actor: &Actor,
    channel_id: &str,
    op: &str,
    args: &Value,
) -> Result<Value> {
    let scope = Scope {
        channel: channel_id,
        actor,
    };
    match op {
        "create_idea" => ideas::create(db, &scope, args).await,
        "get_idea" => ideas::get(db, channel_id, required(args, "idea_id", 64)?).await,
        "update_idea" => ideas::update(db, channel_id, args).await,
        "link_ideas" => ideas::link(db, &scope, args).await,
        "list_ideas" => ideas::list(db, channel_id, args).await,
        "post_message" => evidence::post(db, &scope, args).await,
        "list_messages" => evidence::messages(db, channel_id, args).await,
        "record_experiment" => evidence::experiment(db, &scope, args).await,
        "handoff" => evidence::handoff(db, &scope, args).await,
        "search" => retrieval::search(db, channel_id, args).await,
        "get_context" => retrieval::context(db, channel_id, args).await,
        _ => Err(Error::not_found()),
    }
}

struct Scope<'a> {
    channel: &'a str,
    actor: &'a Actor,
}

fn optional<'a>(args: &'a Value, key: &str, max: usize) -> Result<Option<&'a str>> {
    if args[key].is_null() {
        return Ok(None);
    }
    required(args, key, max).map(Some)
}

fn integer(args: &Value, key: &str, default: i64, min: i64, max: i64) -> Result<i64> {
    let n = match &args[key] {
        Value::Null => Some(default),
        Value::String(s) => s.parse().ok(),
        n => n.as_i64(),
    };
    n.filter(|n| (min..=max).contains(n))
        .ok_or_else(|| Error::bad("invalid_number"))
}

fn revision(args: &Value) -> Result<i64> {
    integer(args, "expected_revision", 0, 1, i64::MAX)
}

struct Page {
    limit: i64,
    offset: i64,
}

impl Page {
    fn parse(args: &Value) -> Result<Self> {
        Ok(Self {
            limit: integer(args, "limit", 100, 1, 200)?,
            offset: integer(args, "offset", 0, 0, i32::MAX as i64)?,
        })
    }

    fn finish(&self, mut items: Vec<Value>) -> Value {
        let more = items.len() > self.limit as usize;
        items.truncate(self.limit as usize);
        json!({"items":items, "next_offset":more.then_some(self.offset+self.limit)})
    }
}

async fn check_idea(db: &mut Db, channel: &str, idea: &str) -> Result<()> {
    sqlx::query("SELECT 1 FROM ideas WHERE channel_id=$1 AND id=$2")
        .bind(channel)
        .bind(idea)
        .fetch_optional(db)
        .await?
        .map(|_| ())
        .ok_or_else(Error::not_found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pagination_accepts_rest_and_mcp_and_removes_lookahead() {
        let page = Page::parse(&json!({"limit":"1","offset":2})).unwrap();
        assert_eq!(
            page.finish(vec![json!(1), json!(2)]),
            json!({"items":[1],"next_offset":3})
        );
        assert_eq!(
            page.finish(vec![json!(1)]),
            json!({"items":[1],"next_offset":null})
        );
        for input in [
            json!({"limit":0}),
            json!({"offset":-1}),
            json!({"limit":"201"}),
        ] {
            assert!(Page::parse(&input).is_err());
        }
        assert!(revision(&json!({})).is_err());
    }
}
