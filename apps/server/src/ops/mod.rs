//! Execute within the caller's authorized channel transaction. All writers acquire
//! the SQLite write lock before inspecting revision, graph or handoff state.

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
        "get_idea" => ideas::get(db, channel_id, args).await,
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

pub(crate) fn optional<'a>(args: &'a Value, key: &str, max: usize) -> Result<Option<&'a str>> {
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

pub(crate) struct Page {
    pub(crate) limit: i64,
    pub(crate) offset: i64,
}

impl Page {
    pub(crate) fn parse(args: &Value) -> Result<Self> {
        Ok(Self {
            limit: integer(args, "limit", 100, 1, 200)?,
            offset: integer(args, "offset", 0, 0, i32::MAX as i64)?,
        })
    }

    pub(crate) fn finish(&self, mut items: Vec<Value>) -> Value {
        let more = items.len() > self.limit as usize;
        items.truncate(self.limit as usize);
        json!({"items":items, "next_offset":more.then_some(self.offset+self.limit)})
    }
}

pub(crate) async fn check_idea(db: &mut Db, channel: &str, idea: &str) -> Result<()> {
    sqlx::query("SELECT 1 FROM ideas WHERE channel_id=?1 AND id=?2")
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

#[cfg(test)]
mod sqlite_tests {
    use super::*;

    #[tokio::test]
    async fn graph_search_and_cited_summary_share_the_same_project() {
        let pool = collaborative_board_storage::pool("sqlite::memory:")
            .await
            .unwrap();
        collaborative_board_storage::migrate(&pool).await.unwrap();
        let mut db = pool.begin_with("BEGIN IMMEDIATE").await.unwrap();
        sqlx::raw_sql(
            "INSERT INTO workspaces(id,name) VALUES('w','Lab');
             INSERT INTO channels(id,workspace_id,name) VALUES('c','w','Project'),('other','w','Other');
             INSERT INTO principals(id,workspace_id,name,role,token_hash)
             VALUES('a','w','Alice','owner','test1'),('b','w','Bob','member','test2')"
        ).execute(&mut *db).await.unwrap();
        let actor = sqlx::query_as::<_, Actor>("SELECT * FROM principals WHERE id='a'")
            .fetch_one(&mut *db)
            .await
            .unwrap();
        let scope = Scope {
            channel: "c",
            actor: &actor,
        };
        let root = ideas::create(
            &mut db,
            &scope,
            &json!({"title":"Use Q4","hypothesis":"30%_gain"}),
        )
        .await
        .unwrap();
        let child = ideas::create(
            &mut db,
            &scope,
            &json!({
                "title":"Retain BF16","hypothesis":"Less noise",
                "links":[{"object_id":root["id"],"relation":"contradicts"}]
            }),
        )
        .await
        .unwrap();
        let run = evidence::experiment(
            &mut db,
            &scope,
            &json!({
                "idea_id":child["id"],"outcome":"completed","summary":"Clean baseline",
                "metrics":[{"name":"latency","unit":"ms","value":77}]
            }),
        )
        .await
        .unwrap();
        let payload = json!({
            "idea_id":child["id"],"recipient_id":"b","expected_revision":1,
            "question":"Can we replicate?","next_action":"Repeat",
            "source_ids":[run["id"]],"summary":"Baseline reproduced"
        });
        let handoff = evidence::handoff(&mut db, &scope, &payload).await.unwrap();
        assert_eq!(handoff["source_ids"], payload["source_ids"]);
        let snapshot = retrieval::context(&mut db, "c", &json!({})).await.unwrap();
        assert_eq!(snapshot["items"][1]["summary"], payload["summary"]);
        assert_eq!(snapshot["items"][2]["metrics"], run["metrics"]);
        let card = ideas::get(&mut db, "c", &json!({"idea_id":child["id"]}))
            .await
            .unwrap();
        assert_eq!(card["owner_id"], "b");
        assert_eq!(card["handoffs"][0], handoff);
        for (query, count) in [
            (json!({"relation":"contradicts"}), 2),
            (json!({"relation":"contradicts","q":"laten"}), 1),
            (json!({"relation":"replicates","q":"laten"}), 0),
            (json!({"q":"%_g"}), 1),
            (json!({"q":"Q4"}), 1),
            (json!({"q":"REPRODUCED"}), 1),
            (json!({"q":"a\" OR *"}), 0),
        ] {
            let hits = retrieval::search(&mut db, "c", &query).await.unwrap();
            assert_eq!(hits["items"].as_array().unwrap().len(), count, "{query}");
            let foreign = retrieval::search(&mut db, "other", &query).await.unwrap();
            assert_eq!(foreign["items"], json!([]));
        }
    }
}
