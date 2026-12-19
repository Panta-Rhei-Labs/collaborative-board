use super::column;
use super::*;
use iced::widget::{
    combo_box,
    scrollable::{Direction, Scrollbar},
};

#[derive(Clone, Copy, PartialEq, Eq)]
struct Status(&'static str, &'static str);

impl std::fmt::Display for Status {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.1)
    }
}

const STATES: [Status; 5] = [
    Status("proposed", "Proposed"),
    Status("in_progress", "In progress"),
    Status("validated", "Validated"),
    Status("rejected", "Rejected"),
    Status("inconclusive", "Inconclusive"),
];

pub(crate) struct StatusPicker(combo_box::State<Status>);

impl Default for StatusPicker {
    fn default() -> Self {
        Self(combo_box::State::new(STATES.to_vec()))
    }
}

fn measurement(metric: &serde_json::Value) -> String {
    let name = metric["name"].as_str().unwrap_or("Metric");
    let unit = metric["unit"].as_str().unwrap_or("");
    let value = metric["value"].to_string();
    let value = value.strip_suffix(".0").unwrap_or(&value);
    let separator = if matches!(unit, "%" | "") { "" } else { " " };
    format!("{value}{separator}{unit} {name}")
}

pub(super) fn link_row<'a>(name: &'a str, id: &str) -> El<'a> {
    button(
        row![
            icon(Icon::Branch),
            text(name)
                .wrapping(text::Wrapping::WordOrGlyph)
                .width(Fill)
                .size(14),
            icon(Icon::Right)
        ]
        .align_y(Vertical::Center)
        .spacing(7),
    )
    .on_press(Msg::Select(id.to_owned()))
    .style(Button::Ghost.style())
    .padding([5, 2])
    .width(Fill)
    .into()
}

fn relation_name(relation: &str, incoming: bool) -> String {
    match (relation, incoming) {
        ("derived_from", true) => "Derived ideas",
        ("derived_from", false) => "Parent ideas",
        ("inspired_by", true) => "Inspired",
        ("combines", true) => "Combined into",
        ("replicates", true) => "Replicated by",
        _ => return relation.replace('_', " ").to_uppercase(),
    }
    .to_uppercase()
}

impl Board {
    pub(super) fn inspector<'a>(&'a self, idea: &'a Idea) -> El<'a> {
        let selected = STATES.into_iter().find(|state| state.0 == idea.status);
        let status = combo_box(
            &self.status_picker.0,
            "Status",
            selected.as_ref(),
            |state| Msg::Status(state.0.into()),
        )
        .on_close(Msg::CloseStatus)
        .icon(text_input::Icon {
            font: Font::DEFAULT,
            code_point: '▾',
            size: Some(13.into()),
            spacing: 4.,
            side: text_input::Side::Right,
        })
        .width(118)
        .padding([6, 8])
        .size(13)
        .input_style(|theme: &Theme, state| {
            let mut input = style::input(theme, state);
            if state == text_input::Status::Active {
                input.border = input.border.color(style::line(theme));
                input.background = theme.palette().text.scale_alpha(0.06).into();
            }
            input
        });
        let header = row![
            label("IDEA THREAD"),
            action(
                "Follow",
                Msg::from(crate::community::Action::Follow(
                    Some(idea.id.clone()),
                    true
                )),
                Button::Ghost
            ),
            space().width(Fill),
            button(icon(Icon::Close))
                .padding(6)
                .on_press(Msg::Select(String::new()))
                .style(Button::Ghost.style())
        ]
        .align_y(Vertical::Center)
        .padding(iced::padding::horizontal(17).top(13).bottom(8));
        let mut content = column![
            title(&idea.title),
            row![
                icon(Icon::status(&idea.status)),
                status,
                space().width(Fill),
                self.avatar_for(&idea.owner_id),
                text(clip(self.person(&idea.owner_id), 14)).size(13)
            ]
            .align_y(Vertical::Center)
            .spacing(6),
            self.attribution(idea),
            text(&idea.hypothesis).size(15),
            row![
                tool(Icon::Plus, "Child", Msg::Open(Form::Child)),
                tool(Icon::Link, "Link", Msg::Open(Form::Link)),
                tool(Icon::Handoff, "Hand off", Msg::Open(Form::Handoff))
            ]
            .spacing(7),
        ]
        .padding(iced::padding::horizontal(17).bottom(12))
        .spacing(9)
        .width(Fill);
        let mut relations = std::collections::BTreeMap::<String, Vec<El<'a>>>::new();
        for link in &idea.links {
            let target = self
                .project
                .ideas
                .iter()
                .find(|i| i.id == link.object_id)
                .map_or("Open source", |i| &i.title);
            relations
                .entry(relation_name(&link.relation, false))
                .or_default()
                .push(link_row(target, &link.object_id));
        }
        for other in &self.project.ideas {
            for link in other.links.iter().filter(|l| l.object_id == idea.id) {
                relations
                    .entry(relation_name(&link.relation, true))
                    .or_default()
                    .push(link_row(&other.title, &other.id));
            }
        }
        for (group, links) in relations {
            content = content
                .push(rule::horizontal(1))
                .push(label(group))
                .push(column(links).spacing(2));
        }
        if idea.next_offset.is_some() {
            content = content.push(label(
                "Recent handoffs, experiments and replies. Older pages are available via the API.",
            ));
        }
        for handoff in &idea.handoffs {
            content = content
                .push(rule::horizontal(1))
                .push(label(format!(
                    "HANDOFF TO {}",
                    self.person(&handoff.recipient_id)
                )))
                .push(handoff.summary.as_ref().map(|s| text(s).font(BOLD)))
                .push(text(&handoff.question))
                .push(text(&handoff.next_action));
        }
        content = content.push(rule::horizontal(1)).push(
            row![
                label("EXPERIMENTS"),
                space().width(Fill),
                tool(Icon::Plus, "Record", Msg::Open(Form::Experiment))
            ]
            .align_y(Vertical::Center),
        );
        for run in &idea.experiments {
            let mut result = column![text(&run.summary).font(BOLD).size(17)].spacing(8);
            if let Some(rev) = &run.source_revision {
                result = result.push(label(format!("Revision {rev}")));
            }
            for metric in &run.metrics {
                let measurement = measurement(metric);
                if measurement != run.summary {
                    result = result.push(text(measurement).font(Font::MONOSPACE).size(13));
                }
            }
            content = content.push(
                result
                    .push(label(format!("{} · {}", clip(&run.id, 8), run.outcome)))
                    .push(tool(
                        Icon::Attach,
                        "Attach run file",
                        Msg::Upload(Some(idea.id.clone()), Some(run.id.clone())),
                    )),
            );
        }
        content = content.push(rule::horizontal(1)).push(
            row![
                label("ARTIFACTS"),
                space().width(Fill),
                tool(
                    Icon::Upload,
                    "Upload",
                    Msg::Upload(Some(idea.id.clone()), None)
                )
            ]
            .align_y(Vertical::Center),
        );
        if idea.more_files {
            content = content.push(label("Latest 100 files for this idea."));
        }
        for file in &idea.files {
            content = content.push(self.file(file))
        }
        content = content.push(rule::horizontal(1)).push(label("REPLIES"));
        for post in &idea.messages {
            content = content.push(self.post(post));
        }
        column![
            header,
            // Give scrolling its own opaque surface so partial repaints include the
            // full width of each visible line, even with a second scrolling pane.
            scrollable(container(content).style(style::paper))
                .direction(Direction::Vertical(
                    Scrollbar::new().width(6).scroller_width(5)
                ))
                .height(Fill),
            self.composer(true)
        ]
        .width(THREAD_WIDTH)
        .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measurement_distinguishes_numbers_from_custom_units() {
        use serde_json::json;
        for (unit, expected) in [
            ("%", "80% retention"),
            ("percent", "80 percent retention"),
            ("10^6 tokens", "80 10^6 tokens retention"),
        ] {
            let metric = json!({"value":80.0,"name":"retention","unit":unit});
            assert_eq!(measurement(&metric), expected);
        }
    }

    #[test]
    fn relationship_headings_follow_the_selected_end_of_a_link() {
        assert_eq!(relation_name("derived_from", false), "PARENT IDEAS");
        assert_eq!(relation_name("derived_from", true), "DERIVED IDEAS");
        assert_eq!(relation_name("replicates", true), "REPLICATED BY");
        assert_eq!(relation_name("contradicts", true), "CONTRADICTS");
    }
}
