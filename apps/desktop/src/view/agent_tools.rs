//! Read-only explorer for the authenticated server's MCP catalogue.
use super::{Board, Button, El, Icon, Msg, icon, label, segments, style};
use iced::{
    Fill, Font,
    alignment::Vertical,
    widget::{button, column, container, row, rule, scrollable, text, text_input},
};
use serde_json::{Value, json};

fn operation(tool: &Value) -> &'static str {
    match tool["annotations"]["readOnlyHint"].as_bool() {
        Some(true) => "read",
        Some(false) => "write",
        None => match tool["permission"].as_str() {
            Some("read_only") => "read",
            Some("contributor" | "researcher") => "write",
            _ => "unknown",
        },
    }
}

fn matches_tool(tool: &Value, filter: &str, query: &str) -> bool {
    (filter.is_empty() || operation(tool) == filter)
        && (query.is_empty()
            || ["name", "description", "rest", "permission"]
                .iter()
                .any(|&key| {
                    tool[key].as_str().is_some_and(|field| {
                        let value = field.to_lowercase();
                        value.contains(query) || value.replace('_', " ").contains(query)
                    })
                }))
}

pub(super) fn explorer(board: &Board) -> El<'_> {
    let query = board.tool_query.trim().to_lowercase();
    let mut list = column![]
        .width(Fill)
        .spacing(7)
        .padding(iced::padding::right(12));
    let mut count = 0;
    for tool in &board.agent_tools {
        let Some(name) = tool["name"].as_str() else {
            continue;
        };
        if !matches_tool(tool, &board.tool_filter, &query) {
            continue;
        }
        count += 1;
        let open = board.tool_open == name;
        let permission = match tool["permission"].as_str() {
            Some("read_only") => "Read only",
            Some("contributor") => "Contributor",
            Some("researcher") => "Researcher",
            _ => "Unspecified",
        };
        let header = button(
            row![
                text(name).font(Font::MONOSPACE).size(14).width(Fill),
                label(operation(tool).to_uppercase()).width(80),
                text(permission).size(13).style(style::muted).width(134),
                if open {
                    icon(Icon::Close)
                } else {
                    icon(Icon::Right)
                }
            ]
            .align_y(Vertical::Center),
        )
        .on_press(Msg::ToolOpen(if open {
            String::new()
        } else {
            name.into()
        }))
        .padding([11, 14])
        .style(Button::Ghost.style())
        .width(Fill);
        let mut content = column![header];
        if open {
            content = content
                .push(rule::horizontal(1).style(style::divider))
                .push(details(tool));
        }
        list = list.push(container(content).style(style::panel));
    }
    if count == 0 {
        let message = if board.agent_tools.is_empty() {
            "No tools are available."
        } else {
            "No tools match. Try a different name, route or filter."
        };
        list = list.push(text(message).size(14).style(style::muted));
    }
    let controls = row![
        text_input("Search tools or routes", &board.tool_query)
            .on_input(Msg::ToolQuery)
            .style(style::input)
            .size(14)
            .padding([8, 12])
            .width(Fill),
    ]
    .spacing(6)
    .align_y(Vertical::Center);
    let filters = [("", "All"), ("read", "Read"), ("write", "Write")];
    let controls = controls.push(segments(filters.map(|(value, name)| {
        (
            name,
            Msg::ToolFilter(value.into()),
            board.tool_filter == value,
        )
    })));
    let headings = row![
        label(format!("TOOLS   {count} / {}", board.agent_tools.len())).width(Fill),
        label("ACTION").width(80),
        label("MIN. ACCESS").width(150)
    ]
    .padding(iced::padding::left(14).right(26));
    column![controls, headings, scrollable(list).height(Fill)]
        .spacing(12)
        .height(Fill)
        .into()
}

fn detail<'a>(title: &'static str, value: impl Into<String>) -> El<'a> {
    row![
        label(title).width(104),
        text(value.into())
            .size(13)
            .font(Font::MONOSPACE)
            .width(Fill)
    ]
    .into()
}

fn details(tool: &Value) -> El<'_> {
    let schema = &tool["inputSchema"];
    let required: Vec<_> = schema["required"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let optional: Vec<_> = schema["properties"]
        .as_object()
        .into_iter()
        .flat_map(|properties| properties.keys())
        .map(String::as_str)
        .filter(|key| !required.contains(key))
        .collect();
    let mut content = column![text(tool["description"].as_str().unwrap_or_default()).size(14)]
        .width(Fill)
        .spacing(9)
        .padding(14);
    if let Some(route) = tool["rest"].as_str() {
        content = content.push(detail("HTTP", route));
    }
    content = content.push(detail(
        "REQUIRED",
        if required.is_empty() {
            "None".into()
        } else {
            required.join(", ")
        },
    ));
    if !optional.is_empty() {
        content = content.push(detail("OPTIONAL", optional.join(", ")));
    }
    let example = example_args(tool, &required);
    content
        .push(detail("MCP EXAMPLE", example.to_string()))
        .into()
}

// Illustrative arguments only. Never insert workspace data or credentials.
fn example_args(tool: &Value, required: &[&str]) -> Value {
    let mut args = json!({});
    for &key in required {
        args[key] = match key {
            "expected_revision" => json!(1),
            "subscribed" | "active" => json!(true),
            "reaction" => json!("agree"),
            "source_ids" => json!(["<source_id>"]),
            "relation" => json!("derived_from"),
            "outcome" => json!("completed"),
            "q" => json!("replay"),
            "body" => json!("The baseline is ready."),
            "filename" => json!("report.txt"),
            "idempotency_key" => json!("<unique_key>"),
            _ => json!(format!("<{key}>")),
        };
    }
    match tool["name"].as_str() {
        Some("update_idea") => args["status"] = json!("in_progress"),
        Some("upload_artifact") => args["external_uri"] = json!("https://example.org/report.txt"),
        _ => {}
    }
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_intersect_search_with_operation() {
        let tool = json!({"name":"get_context", "rest":"GET /v1/channels/{id}/context",
            "annotations":{"readOnlyHint":true}, "permission":"read_only"});
        assert!(matches_tool(&tool, "read", "get context"));
        assert!(matches_tool(&tool, "", "/v1/channels"));
        assert!(!matches_tool(&tool, "write", "context"));
        assert!(!matches_tool(&tool, "read", "handoff"));
        assert!(!matches_tool(&json!({}), "read", ""));
    }

    #[test]
    fn update_example_includes_a_change_and_numeric_revision() {
        let args = example_args(
            &json!({"name":"update_idea"}),
            &["idea_id", "expected_revision", "idempotency_key"],
        );
        assert_eq!(args["status"], "in_progress");
        assert_eq!(args["expected_revision"], 1);
        assert_eq!(args["idea_id"], "<idea_id>");
    }
}
