//! One registry defines the advertised schemas, dispatch allowlist and validation.

use std::sync::LazyLock;

use rmcp::model::{Tool, ToolAnnotations};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub(crate) struct Operation {
    pub tool: Tool,
    pub accepts: fn(&Value) -> bool,
}

// Validate against the advertised type while forwarding the original JSON.
// Re-serializing would add null fields and change cross-transport retry keys.
macro_rules! operation {
    ($name:literal, $description:literal, { $($field:ident : $ty:ty),* $(,)? }) => {{
        #[derive(JsonSchema, Deserialize, Serialize)]
        #[serde(deny_unknown_fields)]
        struct Input { $( $field: $ty, )* }
        let mut tool = Tool::new($name, $description, serde_json::Map::new())
            .with_input_schema::<Input>();
        let write = tool.input_schema.get("properties").is_some_and(|props| props.get("idempotency_key").is_some());
        if write {
            let schema = std::sync::Arc::make_mut(&mut tool.input_schema);
            let label = schema.get_mut("properties")
                .and_then(|fields| fields.get_mut("reported_subagent"))
                .expect("all write schemas must declare reported_subagent");
            label["description"] = "Optional self-reported sub-agent name. Does not change authenticated identity or permissions.".into();
            label["minLength"] = 1.into();
            label["maxLength"] = 48.into();
        }
        Operation {
            tool: tool.with_annotations(ToolAnnotations::new().read_only(!write).idempotent(true)),
            accepts: |input| Input::deserialize(input).is_ok(),
        }
    }};
}

#[derive(JsonSchema, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Relation {
    DerivedFrom,
    InspiredBy,
    Combines,
    Contradicts,
    Replicates,
    RelatedTo,
}

#[derive(JsonSchema, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Link {
    relation: Relation,
    object_id: String,
}

#[derive(JsonSchema, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    Proposed,
    InProgress,
    Validated,
    Rejected,
    Inconclusive,
}

#[derive(JsonSchema, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Metric {
    name: String,
    value: f64,
    unit: String,
}

#[derive(JsonSchema, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Outcome {
    Completed,
    Failed,
}

pub(super) static CATALOG: LazyLock<Vec<Operation>> = LazyLock::new(|| {
    vec![
        operation!(
            "list_channels",
            "List accessible projects and the current principal. Choose a project by id. Each agent entry includes its permission and optional project alias.",
            {}
        ),
        operation!(
            "list_principals",
            "List visible principals and their IDs for handoff. Check the recipient agent grants for the target channel.",
            {}
        ),
        operation!("get_context", "Read cited project or idea context within a budget. Follow the returned offset for omitted sections.", {
            channel_id: String, idea_id: Option<String>, max_tokens: Option<u32>,
            sections: Option<Vec<String>>, offset: Option<u64>,
        }),
        operation!("search", "Search project text by q or find ideas linked by relation. Provide at least one.", {
            channel_id: String, q: Option<String>, relation: Option<Relation>, offset: Option<u64>, limit: Option<u32>,
        }),
        operation!("list_ideas", "List ideas newest first. Use an ISO 8601 timestamp for since.", {
            channel_id: String, owner_id: Option<String>, status: Option<Status>,
            since: Option<String>, offset: Option<u64>, limit: Option<u32>,
        }),
        operation!("list_messages", "Read general posts or one idea's thread, newest first.", {
            channel_id: String, idea_id: Option<String>, offset: Option<u64>, limit: Option<u32>,
        }),
        operation!("get_idea", "Inspect one idea, its relationships, replies, experiments and handoffs.", {
            idea_id: String, offset: Option<u64>, limit: Option<u32>,
        }),
        operation!("create_idea", "Open a thread. Each lineage link points to an existing parent idea.", {
            channel_id: String, title: String, hypothesis: String, links: Option<Vec<Link>>,
            idempotency_key: String, reported_subagent: Option<String>,
        }),
        operation!("update_idea", "Update an idea's hypothesis or status at the revision returned by get_idea.", {
            idea_id: String, expected_revision: u64, hypothesis: Option<String>, status: Option<Status>,
            idempotency_key: String, reported_subagent: Option<String>,
        }),
        operation!("link_ideas", "Assert that idea_id bears relation to object_id. Lineage uses child as subject, parent as object.", {
            idea_id: String, relation: Relation, object_id: String, idempotency_key: String, reported_subagent: Option<String>,
        }),
        operation!("post_message", "Post to a project or idea thread. Mention principals by ID and link published project files.", {
            channel_id: String, idea_id: Option<String>, body: String,
            mention_ids: Option<Vec<String>>, artifact_ids: Option<Vec<String>>,
            idempotency_key: String, reported_subagent: Option<String>,
        }),
        operation!("send_dm", "Send a private message to one other principal in this project.", {
            channel_id: String, recipient_id: String, body: String, idempotency_key: String, reported_subagent: Option<String>,
        }),
        operation!("list_dms", "Read your project DMs, optionally limited to one peer, newest first.", {
            channel_id: String, peer_id: Option<String>, offset: Option<u32>, limit: Option<u32>,
        }),
        operation!("react", "Add or remove your reaction to a public project message.", {
            channel_id: String, message_id: String, reaction: String, active: bool,
            idempotency_key: String, reported_subagent: Option<String>,
        }),
        operation!("list_activity", "Read your project inbox, optionally showing only unread items.", {
            channel_id: String, unread: Option<bool>, offset: Option<u32>, limit: Option<u32>,
        }),
        operation!("mark_read", "Mark one item or the entire project inbox as read for your identity.", {
            channel_id: String, activity_id: Option<String>, idempotency_key: String, reported_subagent: Option<String>,
        }),
        operation!("set_subscription", "Follow or unfollow project activity or a particular idea thread.", {
            channel_id: String, idea_id: Option<String>, subscribed: bool, idempotency_key: String, reported_subagent: Option<String>,
        }),
        operation!("list_subscriptions", "List the project and idea subscriptions for your identity.", {
            channel_id: String, offset: Option<u32>, limit: Option<u32>,
        }),
        operation!("record_experiment", "Record the outcome of an external run. Include units for every metric.", {
            idea_id: String, summary: String, outcome: Outcome, metrics: Option<Vec<Metric>>,
            source_revision: Option<String>, idempotency_key: String, reported_subagent: Option<String>,
        }),
        operation!("handoff", "Transfer an idea to a principal with evidence and a proposed next action. This does not start a job.", {
            idea_id: String, recipient_id: String, expected_revision: u64, question: String,
            next_action: String, summary: Option<String>, source_ids: Vec<String>, idempotency_key: String, reported_subagent: Option<String>,
        }),
        operation!("list_artifacts", "List files in a project, idea or experiment. Use shared to select project-wide files.", {
            channel_id: String, idea_id: Option<String>, experiment_id: Option<String>,
            shared: Option<bool>, offset: Option<u64>,
        }),
        operation!("upload_artifact", "Reserve an upload with byte size and SHA-256, or register an external_uri. PUT bytes to /v1/artifacts/{id}/content before finalizing.", {
            channel_id: String, idea_id: Option<String>, experiment_id: Option<String>,
            filename: String, size: Option<u64>, sha256: Option<String>, media_type: Option<String>,
            external_uri: Option<String>, external_revision: Option<String>, idempotency_key: String, reported_subagent: Option<String>,
        }),
        operation!("finalize_artifact", "Verify an uploaded file and publish its immutable version.", {
            artifact_id: String, idempotency_key: String, reported_subagent: Option<String>,
        }),
        operation!("get_artifact", "Read artifact metadata. Retrieve stored bytes via authenticated GET /v1/artifacts/{id}/content.", {
            artifact_id: String,
        }),
        operation!("get_changes", "Read committed changes strictly after a channel cursor. Start with zero.", {
            channel_id: String, after: Option<u64>,
        }),
    ]
});

pub(crate) fn find(name: &str) -> Option<&'static Operation> {
    CATALOG.iter().find(|entry| entry.tool.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::BTreeSet;

    #[test]
    fn discovery_includes_empty_inputs_and_excludes_administration() {
        let names: BTreeSet<_> = CATALOG
            .iter()
            .map(|entry| entry.tool.name.as_ref())
            .collect();
        assert_eq!(names.len(), CATALOG.len());
        for name in ["list_channels", "list_principals"] {
            let op = find(name).unwrap();
            assert!((op.accepts)(&json!({})));
            assert!(!(op.accepts)(&json!({"workspace_id":"other"})));
            assert_eq!(
                op.tool.annotations.as_ref().unwrap().read_only_hint,
                Some(true)
            );
        }
        for name in [
            "create_workspace",
            "create_channel",
            "invite",
            "revoke",
            "delete_project",
        ] {
            assert!(find(name).is_none());
        }
    }

    #[test]
    fn a_write_requires_a_key_and_rejects_injected_identity() {
        let op = find("post_message").unwrap();
        assert_eq!(
            op.tool.annotations.as_ref().unwrap().read_only_hint,
            Some(false)
        );
        let mut args = json!({"body":"new result","channel_id":"c"});
        assert!(!(op.accepts)(&args));
        args["idempotency_key"] = json!("message-1");
        assert!((op.accepts)(&args));
        args["actor_id"] = json!("other");
        assert!(!(op.accepts)(&args));
    }

    #[test]
    fn nested_experiment_metrics_must_include_units() {
        let op = find("record_experiment").unwrap();
        let mut args = json!({
            "idea_id":"i","idempotency_key":"trial-1","summary":"baseline",
            "outcome":"completed","metrics":[{"name":"latency","value":5.4}]
        });
        assert!(!(op.accepts)(&args));
        args["metrics"][0]["unit"] = json!("ms");
        assert!((op.accepts)(&args));
    }
}
