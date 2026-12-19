//! Generate HTTP operation and compatibility request schemas from the MCP catalog.

use axum::{body::Bytes, http::header::CONTENT_TYPE, response::IntoResponse};
use serde_json::{Value, json};
use std::sync::LazyLock;

pub(super) async fn serve() -> impl IntoResponse {
    static BODY: LazyLock<Bytes> = LazyLock::new(|| Bytes::from(document().to_string()));
    ([(CONTENT_TYPE, "application/json")], BODY.clone())
}

const COMPATIBILITY: &[(&str, &str, &str)] = &[
    ("get", "/v1/channels", "list_channels"),
    ("get", "/v1/principals", "list_principals"),
    ("get", "/v1/channels/{channel_id}/changes", "get_changes"),
    ("get", "/v1/channels/{channel_id}/context", "get_context"),
    ("get", "/v1/channels/{channel_id}/search", "search"),
    ("get", "/v1/channels/{channel_id}/messages", "list_messages"),
    ("post", "/v1/channels/{channel_id}/messages", "post_message"),
    ("get", "/v1/channels/{channel_id}/ideas", "list_ideas"),
    ("post", "/v1/channels/{channel_id}/ideas", "create_idea"),
    ("get", "/v1/ideas/{idea_id}", "get_idea"),
    ("patch", "/v1/ideas/{idea_id}", "update_idea"),
    ("post", "/v1/ideas/{idea_id}/links", "link_ideas"),
    (
        "post",
        "/v1/ideas/{idea_id}/experiments",
        "record_experiment",
    ),
    ("post", "/v1/ideas/{idea_id}/handoffs", "handoff"),
    (
        "get",
        "/v1/channels/{channel_id}/artifacts",
        "list_artifacts",
    ),
    (
        "post",
        "/v1/channels/{channel_id}/artifacts",
        "upload_artifact",
    ),
    ("get", "/v1/artifacts/{artifact_id}", "get_artifact"),
    (
        "post",
        "/v1/artifacts/{artifact_id}/finalize",
        "finalize_artifact",
    ),
];

fn document() -> Value {
    let mut paths = json!({});
    let mut catalog = Vec::new();
    for tool in crate::mcp::tools() {
        let name = tool.name.as_ref();
        let path = format!("/v1/operations/{name}");
        let mut schema = tool.schema_as_json_value();
        inline_definitions(
            &mut schema,
            tool.input_schema.get("$defs").unwrap_or(&Value::Null),
        );
        catalog.push(json!({
            "name":name, "description":tool.description, "inputSchema":schema,
            "annotations":tool.annotations,
            "permission":crate::identity::minimum_permission(name),
            "rest":format!("POST {path}"),
        }));
        paths[path]["post"] = json!({
            "operationId":format!("invoke_{name}"),
            "summary":tool.description,
            "requestBody":{"required":true,"content":{"application/json":{"schema":schema}}},
            "responses":{
                "200":{"description":"OK","content":{"application/json":{"schema":{"type":"object"}}}},
                "default":{"$ref":"#/components/responses/Failure"}
            }
        });
        if let Some(&(method, path, _)) = COMPATIBILITY.iter().find(|(_, _, op)| *op == name) {
            paths[path][method] = operation(
                name,
                tool.description.as_deref().unwrap_or(name),
                method,
                path,
                schema,
            );
        }
    }
    administration(&mut paths);
    transfers(&mut paths);
    for (path, name, media, kind) in [
        ("/healthz", "health", "text/plain", "string"),
        ("/openapi.json", "openapi", "application/json", "object"),
    ] {
        paths[path]["get"] = json!({"operationId":name,"security":[],
            "responses":{"200":{"description":"OK","content":{media:{"schema":{"type":kind}}}}}});
    }
    json!({
        "openapi":"3.1.1",
        "info":{"title":"Collaboration Board","version":env!("CARGO_PKG_VERSION"),
            "description":"The /v1 endpoints require a database-backed server. Use a principal token except when provisioning a workspace."},
        "security":[{"principal":[]}],
        "components":{
            "securitySchemes":{
                "principal":{"type":"http","scheme":"bearer","description":"Workspace owner, member or scoped agent token"},
                "provisioning":{"type":"http","scheme":"bearer","description":"Server provisioning token"}
            },
            "responses":{"Failure":{"description":"Request rejected. Application errors carry a stable error code.",
                "content":{"application/json":{"schema":{"type":"object","required":["error"],"properties":{"error":{"type":"string"}}}},
                    "text/plain":{"schema":{"type":"string"}}}}}
        },
        "x-mcp-tools":catalog,
        "paths":paths
    })
}

// MCP schemas are standalone. These finite nested types must keep resolving
// after moving them into a query parameter or a request body.
fn inline_definitions(schema: &mut Value, definitions: &Value) {
    if let Some(key) = schema["$ref"]
        .as_str()
        .and_then(|v| v.strip_prefix("#/$defs/"))
    {
        *schema = definitions[key].clone();
    }
    match schema {
        Value::Object(object) => {
            object.remove("$defs");
            object.remove("$schema");
            for value in object.values_mut() {
                inline_definitions(value, definitions);
            }
        }
        Value::Array(values) => {
            for value in values {
                inline_definitions(value, definitions);
            }
        }
        _ => {}
    }
}

fn operation(name: &str, summary: &str, method: &str, path: &str, mut schema: Value) -> Value {
    let mut parameters = Vec::new();
    let mut required = schema["required"].as_array().cloned().unwrap_or_default();
    let mut fields = schema["properties"]
        .as_object()
        .cloned()
        .unwrap_or_default();
    for key in path
        .split('/')
        .filter_map(|p| p.strip_prefix('{')?.strip_suffix('}'))
    {
        parameters.push(json!({"name":key,"in":"path","required":true,"schema":{"type":"string"}}));
        fields.remove(key);
        required.retain(|name| name != key);
    }
    if fields.remove("idempotency_key").is_some() {
        parameters.push(
            json!({"name":"Idempotency-Key","in":"header","required":true,
            "schema":{"type":"string","minLength":1,"maxLength":160}}),
        );
        required.retain(|name| name != "idempotency_key");
    }
    let mut op = json!({"operationId":name,"summary":summary,
        "responses":{"200":{"description":"OK","content":{"application/json":{"schema":{"type":"object"}}}},
            "default":{"$ref":"#/components/responses/Failure"}}});
    if method == "get" {
        for (field, mut ty) in fields {
            match field.as_str() {
                "limit" => ty = json!({"type":"integer","minimum":1,"maximum":200,"default":100}),
                "offset" => {
                    ty = json!({"type":"integer","minimum":0,"maximum":i32::MAX,"default":0})
                }
                "max_tokens" => {
                    ty = json!({"type":"integer","minimum":256,"maximum":65536,"default":4000})
                }
                "sections" => ty = json!({"type":"array","items":{"type":"string"},"maxItems":16}),
                _ => {}
            }
            let mut parameter = json!({"name":field,"in":"query","required":required.iter().any(|n|n==&field),"schema":ty});
            if field == "sections" {
                parameter["explode"] = json!(false);
            }
            parameters.push(parameter);
        }
    } else if matches!(method, "post" | "patch" | "put") || name == "delete_project" {
        schema["properties"] = Value::Object(fields);
        schema["required"] = Value::Array(required);
        match name {
            "upload_artifact" => {
                schema["if"] = json!({"required":["external_uri"],"properties":{"external_uri":{"type":"string"}}});
                schema["else"] = json!({"required":["size","sha256"],"properties":{
                    "size":{"type":"integer","minimum":0,"maximum":16777216},
                    "sha256":{"type":"string","pattern":"^[0-9a-fA-F]{64}$"}}});
                schema["dependentRequired"] = json!({"experiment_id":["idea_id"]});
            }
            "update_idea" => {
                schema["anyOf"] = json!([{"required":["status"]},{"required":["hypothesis"]}])
            }
            "handoff" => {
                schema["properties"]["source_ids"]["minItems"] = json!(1);
                schema["properties"]["source_ids"]["maxItems"] = json!(32);
            }
            _ => {}
        }
        op["requestBody"] =
            json!({"required":true,"content":{"application/json":{"schema":schema}}});
    }
    op["parameters"] = Value::Array(parameters);
    op
}

fn administration(paths: &mut Value) {
    let path = "/v1/directory";
    let mut directory = operation(
        "get_directory",
        "Read visible channels and principals together. Wait only if the supplied ETag matches.",
        "get",
        path,
        json!({"properties":{"wait":{"type":"integer","minimum":0,"maximum":crate::streams::MAX_WAIT,"default":0,"description":"Maximum wait in seconds"}}}),
    );
    directory["parameters"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name":"If-None-Match","in":"header","schema":{"type":"string"}}));
    let tag = json!({"ETag":{"schema":{"type":"string"}}});
    directory["responses"]["200"]["headers"] = tag.clone();
    directory["responses"]["200"]["content"]["application/json"]["schema"] = json!({
        "type":"object","required":["channels","principals"],
        "properties":{"channels":{"type":"object"},"principals":{"type":"object"}}
    });
    directory["responses"]["304"] = json!({"description":"Directory unchanged","headers":tag});
    paths[path]["get"] = directory;

    let text = json!({"type":"string","minLength":1});
    let workspace = "/v1/workspaces";
    let mut provision = operation(
        "create_workspace",
        "Provision a workspace and return its owner token.",
        "post",
        workspace,
        json!({"type":"object","required":["name","owner"],"properties":{"name":text,"owner":text}}),
    );
    provision["security"] = json!([{"provisioning":[]}]);
    paths[workspace]["post"] = provision;
    paths["/v1/channels"]["post"] = operation(
        "create_channel",
        "Create a project as workspace owner.",
        "post",
        "/v1/channels",
        json!({"type":"object","required":["name"],"properties":{"name":text,"context":{"type":"string"}}}),
    );
    let channel = "/v1/channels/{channel_id}";
    paths[channel]["delete"] = operation(
        "delete_project",
        "Permanently delete a project as owner and queue its stored files for removal.",
        "delete",
        channel,
        json!({"type":"object","additionalProperties":false,"required":["confirm_name","expected_cursor"],
            "properties":{"confirm_name":text,"expected_cursor":{"type":"integer","minimum":0}}}),
    );
    paths[channel]["patch"] = operation(
        "update_channel",
        "Update project context as owner at the expected cursor.",
        "patch",
        channel,
        json!({"type":"object","required":["context","expected_cursor"],"properties":{"context":text,"expected_cursor":{"type":"integer","minimum":0},"idempotency_key":text}}),
    );
    paths["/v1/principals"]["post"] = operation(
        "invite",
        "Issue a member or agent token as workspace owner.",
        "post",
        "/v1/principals",
        json!({"type":"object","required":["name","role"],"properties":{"name":text,"role":{"enum":["agent","member"]},"channel_id":text,
                "alias":{"type":"string","minLength":1,"maxLength":100},
                "sponsor_id":{"type":"string","description":"Active human responsible for this agent. Defaults to the issuing owner."},
                "permission":{"enum":["read_only","contributor","researcher"],"default":"researcher"}},
            "if":{"properties":{"role":{"const":"agent"}}},"then":{"required":["channel_id"]},
            "else":{"not":{"anyOf":[{"required":["permission"]},{"required":["sponsor_id"]},{"required":["alias"]}]}}}),
    );
    let project = "/v1/principals/{id}/projects/{channel_id}";
    paths[project]["put"] = operation(
        "set_agent_project",
        "Grant or replace project access and an optional alias as workspace owner.",
        "put",
        project,
        json!({"type":"object","additionalProperties":false,"required":["permission"],"properties":{
            "permission":{"enum":["read_only","contributor","researcher"]},
            "alias":{"type":["string","null"],"minLength":1,"maxLength":100}}}),
    );
    paths[project]["delete"] = operation(
        "remove_agent_project",
        "Remove this project only. Revoke the connection to remove its last project.",
        "delete",
        project,
        json!({}),
    );
    let rotation = "/v1/principals/{id}/rotate";
    paths[rotation]["post"] = operation(
        "rotate_agent_token",
        "Replace the agent token as owner. The old token stops working immediately.",
        "post",
        rotation,
        json!({"type":"object","properties":{}}),
    );
    let principal = "/v1/principals/{id}";
    paths[principal]["delete"] = operation(
        "revoke",
        "Revoke a non-owner principal and any agents they sponsor.",
        "delete",
        principal,
        json!({}),
    );
}

fn transfers(paths: &mut Value) {
    let file = "/v1/artifacts/{artifact_id}/content";
    let bytes = json!({"application/octet-stream":{"schema":{"type":"string","format":"binary"}}});
    let mut download = operation(
        "download_content",
        "Read verified bytes.",
        "get",
        file,
        json!({}),
    );
    download["responses"]["200"]["content"] = bytes.clone();
    paths[file]["get"] = download;
    let mut upload = operation(
        "upload_content",
        "Upload reserved bytes before finalization.",
        "put",
        file,
        json!({}),
    );
    upload["requestBody"] = json!({"required":true,"content":bytes});
    paths[file]["put"] = upload;
    let events = "/v1/channels/{channel_id}/events";
    let mut stream = operation(
        "events",
        "Stream changes. Last-Event-ID overrides after.",
        "get",
        events,
        json!({"properties":{"after":{"type":"integer","minimum":0,"default":0}}}),
    );
    stream["parameters"].as_array_mut().unwrap().push(
        json!({"name":"Last-Event-ID","in":"header","schema":{"type":"integer","minimum":0}}),
    );
    stream["responses"]["200"]["content"] =
        json!({"text/event-stream":{"schema":{"type":"string"}}});
    paths[events]["get"] = stream;
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use std::collections::BTreeSet;
    use tower::ServiceExt;

    #[tokio::test]
    async fn public_document_covers_shared_commands_and_resolves_references() {
        let request = Request::get("/openapi.json").body(Body::empty()).unwrap();
        let response = crate::router(None).oneshot(request).await.unwrap();
        assert_eq!(response.status(), 200);
        assert_eq!(response.headers()[CONTENT_TYPE], "application/json");
        let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
        let doc: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(doc["openapi"], "3.1.1");
        let mut operations = BTreeSet::new();
        for (path, methods) in doc["paths"].as_object().unwrap() {
            for op in methods.as_object().unwrap().values() {
                assert!(operations.insert(op["operationId"].as_str().unwrap()));
                for id in path.split('/').filter(|s| s.starts_with('{')) {
                    assert!(
                        op["parameters"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .any(|p| p["name"] == id[1..id.len() - 1]
                                && p["in"] == "path"
                                && p["required"] == true)
                    );
                }
            }
        }
        for tool in crate::mcp::tools() {
            let path = format!("/v1/operations/{}", tool.name);
            let request = &doc["paths"][path]["post"]["requestBody"];
            let body = &request["content"]["application/json"]["schema"];
            let entry = doc["x-mcp-tools"]
                .as_array()
                .unwrap()
                .iter()
                .find(|entry| entry["name"] == tool.name.as_ref())
                .unwrap();
            assert_eq!(body, &entry["inputSchema"]);
        }
        for &(_, _, name) in COMPATIBILITY {
            assert!(operations.contains(name));
        }
        assert_eq!(operations.len(), 33 + crate::mcp::tools().count());
        let access = &doc["paths"]["/v1/principals/{id}/projects/{channel_id}"];
        assert_eq!(
            access["put"]["requestBody"]["content"]["application/json"]["schema"]["required"],
            json!(["permission"])
        );
        assert!(access["delete"].get("requestBody").is_none());
        assert!(operations.contains("delete_project"));
        assert!(crate::mcp::tools().all(|t| t.name != "delete_project"));
        assert_eq!(
            doc["x-mcp-tools"].as_array().unwrap().len(),
            crate::mcp::tools().count()
        );
        for tool in doc["x-mcp-tools"].as_array().unwrap() {
            assert_eq!(tool["inputSchema"]["type"], "object");
            assert!(tool["permission"].is_string());
        }

        fn check_refs(root: &Value, node: &Value) {
            if let Some(path) = node["$ref"].as_str() {
                assert!(
                    root.pointer(path.strip_prefix('#').unwrap()).is_some(),
                    "{path}"
                );
            }
            match node {
                Value::Object(map) => map.values().for_each(|v| check_refs(root, v)),
                Value::Array(arr) => arr.iter().for_each(|v| check_refs(root, v)),
                _ => {}
            }
        }
        check_refs(&doc, &doc);
    }

    #[test]
    fn commands_use_http_locations_and_real_content_types() {
        let paths = &document()["paths"];
        let command = &paths["/v1/ideas/{idea_id}/experiments"]["post"];
        let body = &command["requestBody"]["content"]["application/json"]["schema"];
        assert_eq!(
            body["properties"]["metrics"]["items"]["properties"]["unit"]["type"],
            "string"
        );
        for key in ["idea_id", "idempotency_key"] {
            assert!(body["properties"].get(key).is_none());
            assert!(!body["required"].as_array().unwrap().contains(&json!(key)));
        }
        assert!(
            command["parameters"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["name"] == "Idempotency-Key"
                    && p["in"] == "header"
                    && p["required"] == true)
        );
        let search = &paths["/v1/channels/{channel_id}/search"]["get"];
        assert!(
            search["parameters"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["name"] == "relation" && p["in"] == "query" && p["required"] == false)
        );
        let directory = &paths["/v1/directory"]["get"];
        assert!(directory["responses"]["200"]["headers"]["ETag"].is_object());
        assert!(directory["responses"]["304"].is_object());
        let events = &paths["/v1/channels/{channel_id}/events"]["get"];
        assert!(events["responses"]["200"]["content"]["text/event-stream"].is_object());
        let bytes = &paths["/v1/artifacts/{artifact_id}/content"];
        assert!(bytes["put"]["requestBody"]["content"]["application/octet-stream"].is_object());
        assert!(
            bytes["get"]["responses"]["200"]["content"]["application/octet-stream"].is_object()
        );
        assert_eq!(
            paths["/v1/workspaces"]["post"]["security"],
            json!([{"provisioning":[]}])
        );
    }
}
