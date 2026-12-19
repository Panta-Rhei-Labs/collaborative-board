//! Agent setup never sends the human credential to the MCP endpoint.
use super::{Api, Result, Value, body, decode, json, origin_url};

pub fn mcp_endpoint(origin: &str) -> Result<String> {
    Ok(format!("{}mcp", origin_url(origin)?))
}

impl Api {
    pub async fn agent_tools(&self) -> Result<Vec<Value>> {
        let origin = self.base.trim_end_matches("/v1");
        let mut document: Value = decode(self.client.get(format!("{origin}/openapi.json"))).await?;
        serde_json::from_value(document["x-mcp-tools"].take())
            .map_err(|_| "Tool catalog unavailable. Update the board server.".into())
    }

    pub async fn activity(&self, channel: &str, agent: &str) -> Result<Vec<Value>> {
        // Sample the channel head on open. The next page can include later commits.
        let directory: super::Directory = self.operation("list_channels", &json!({})).await?;
        let cursor = directory
            .items
            .iter()
            .find(|item| item.id == channel)
            .ok_or("Project no longer available.")?
            .cursor;
        let after = cursor.saturating_sub(50).max(0);
        let page: super::Page<Value> = self
            .operation("get_changes", &json!({"channel_id":channel,"after":after}))
            .await?;
        Ok(recent_writes(page.items, cursor, agent))
    }

    /// A read-only handshake proves token validity, discovery and project scope.
    pub async fn check_agent(
        &self,
        token: String,
        agent: String,
        project: String,
    ) -> Result<usize> {
        let endpoint = mcp_endpoint(self.base.trim_end_matches("/v1"))?;
        let request = |params: Value| {
            self.client
                .post(&endpoint)
                .bearer_auth(&token)
                .header("Accept", "application/json, text/event-stream")
                .json(&params)
        };
        let init: Value = decode(request(json!({
            "jsonrpc":"2.0", "id":1, "method":"initialize",
            "params":{
                "protocolVersion":"2025-06-18",
                "capabilities":{},
                "clientInfo":{"name":"board-desktop","version":env!("CARGO_PKG_VERSION")}
            }
        })))
        .await?;
        let version = init["result"]["protocolVersion"]
            .as_str()
            .ok_or("MCP initialization failed.")?;
        let rpc = |params| request(params).header("MCP-Protocol-Version", version);
        body(
            rpc(json!({"jsonrpc":"2.0","method":"notifications/initialized"})),
            1024,
        )
        .await?;
        let catalog: Value = decode(rpc(
            json!({"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}),
        ))
        .await?;
        let tools = catalog["result"]["tools"]
            .as_array()
            .filter(|t| !t.is_empty())
            .ok_or("No MCP tools were returned.")?;
        let response: Value = decode(rpc(json!({
            "jsonrpc":"2.0", "id":3, "method":"tools/call",
            "params":{"name":"list_channels","arguments":{}}
        })))
        .await?;
        check_scope(&response["result"]["structuredContent"], &agent, &project)?;
        Ok(tools.len())
    }
}

fn recent_writes(items: Vec<Value>, head: i64, agent: &str) -> Vec<Value> {
    items
        .into_iter()
        .rev()
        .filter(|e| {
            e["cursor"]
                .as_i64()
                .is_some_and(|c| c <= head && c > head.saturating_sub(50))
                && e["actor_id"] == agent
        })
        .collect()
}

fn check_scope(data: &Value, agent: &str, project: &str) -> Result<()> {
    if data["actor"]["role"] == "agent"
        && data["actor"]["id"] == agent
        && data["items"]
            .as_array()
            .is_some_and(|items| items.iter().any(|item| item["id"] == project))
    {
        Ok(())
    } else {
        Err("Agent identity or project scope does not match.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn activity_uses_the_last_fifty_project_changes_at_open() {
        let events = (1..=120)
            .map(|i| json!({"actor_id":if i%2==0{"other"}else{"a"},"cursor":i}))
            .collect();
        let recent = recent_writes(events, 100, "a");
        assert_eq!(recent.len(), 25);
        assert_eq!(recent[0]["cursor"], 99);
        assert_eq!(recent[24]["cursor"], 51);
    }

    #[test]
    fn check_requires_expected_project_and_agent() {
        let mut data = json!({"actor":{"id":"a","role":"agent"},"items":[{"id":"p"}]});
        assert!(check_scope(&data, "a", "p").is_ok());
        assert!(check_scope(&data, "b", "p").is_err());
        assert!(check_scope(&data, "a", "other").is_err());
        data["items"] = json!([{"id":"p"},{"id":"other"}]);
        assert!(check_scope(&data, "a", "p").is_ok());
        assert!(check_scope(&data, "a", "other").is_ok());
    }
}
