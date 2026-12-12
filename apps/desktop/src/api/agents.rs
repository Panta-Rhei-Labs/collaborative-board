//! Agent setup never sends the human credential to the MCP endpoint.
use super::{Api, Result, Value, body, decode, json, origin_url};

pub fn mcp_endpoint(origin: &str) -> Result<String> {
    Ok(format!("{}mcp", origin_url(origin, false)?))
}

impl Api {
    pub async fn agent_tools(&self) -> Result<Vec<Value>> {
        let origin = self.base.trim_end_matches("/v1");
        let mut document: Value = decode(self.client.get(format!("{origin}/openapi.json"))).await?;
        serde_json::from_value(document["x-mcp-tools"].take())
            .map_err(|_| "Tool catalog unavailable. Update the board server.".into())
    }

    pub async fn activity(&self, channel: &str, cursor: i64, agent: &str) -> Result<Vec<Value>> {
        let after = cursor.saturating_sub(50).max(0);
        let page: super::Page<Value> = self
            .get(&format!("channels/{channel}/changes?after={after}"))
            .await?;
        Ok(page
            .items
            .into_iter()
            .rev()
            .filter(|event| event["actor_id"] == agent)
            .collect())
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

fn check_scope(data: &Value, agent: &str, project: &str) -> Result<()> {
    if data["actor"]["role"] == "agent"
        && data["actor"]["id"] == agent
        && data["items"]
            .as_array()
            .is_some_and(|items| items.len() == 1 && items[0]["id"] == project)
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
    fn check_requires_one_expected_project_and_agent() {
        let mut data = json!({"actor":{"id":"a","role":"agent"},"items":[{"id":"p"}]});
        assert!(check_scope(&data, "a", "p").is_ok());
        assert!(check_scope(&data, "b", "p").is_err());
        assert!(check_scope(&data, "a", "other").is_err());
        data["items"] = json!([{"id":"p"},{"id":"other"}]);
        assert!(check_scope(&data, "a", "p").is_err());
    }
}
