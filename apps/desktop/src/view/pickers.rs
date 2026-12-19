use super::{El, Msg, style};
use collaborative_board_desktop::api::Idea;
use iced::widget::{combo_box, pick_list, text_input};
use iced::{Fill, Font, Theme};
use std::fmt;

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct OptionRow {
    pub id: String,
    title: String,
}

impl OptionRow {
    pub(super) fn new(id: &str, title: &str) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
        }
    }
}

impl fmt::Display for OptionRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.title)
    }
}

pub(super) fn dropdown(options: Vec<OptionRow>, current: &str, field: usize) -> El<'static> {
    let selected = options.iter().find(|o| o.id == current).cloned();
    pick_list(options, selected, move |o| Msg::Field(field, o.id))
        .placeholder("Select…")
        .width(Fill)
        .text_size(14)
        .padding([10, 12])
        .style(dropdown_style)
        .into()
}

pub(super) fn dropdown_style(theme: &Theme, state: pick_list::Status) -> pick_list::Style {
    let mut look = pick_list::default(theme, state);
    let edge = if state == pick_list::Status::Active {
        style::line(theme)
    } else {
        theme.palette().text
    };
    look.border = look.border.width(1).rounded(7).color(edge);
    look.background = theme.palette().background.into();
    look.placeholder_color = style::muted(theme).color.unwrap_or(theme.palette().text);
    look
}

pub(super) const RELATIONS: [(&str, &str); 6] = [
    ("derived_from", "Derived from"),
    ("inspired_by", "Inspired by"),
    ("combines", "Combines"),
    ("contradicts", "Contradicts"),
    ("replicates", "Replicates"),
    ("related_to", "Related to"),
];

#[derive(Default)]
pub(crate) struct Sources {
    choices: Vec<OptionRow>,
    search: combo_box::State<OptionRow>,
}

impl Sources {
    pub(crate) fn new(ideas: &[Idea], selected: &str) -> Self {
        let mut counts = std::collections::HashMap::new();
        for idea in ideas {
            *counts.entry(&idea.title).or_insert(0) += 1;
        }
        let choices: Vec<_> = ideas
            .iter()
            .filter(|idea| idea.id != selected)
            .map(|idea| {
                let mut option = OptionRow::new(&idea.id, &idea.title);
                if counts[&idea.title] > 1 {
                    option.title = format!(
                        "{} · {}",
                        idea.id.chars().take(8).collect::<String>(),
                        idea.title
                    );
                }
                option
            })
            .collect();
        Self {
            search: combo_box::State::new(choices.clone()),
            choices,
        }
    }

    pub(super) fn picker(&self, current: &str) -> El<'_> {
        let selected = self.choices.iter().find(|o| o.id == current);
        combo_box(&self.search, "Search ideas…", selected, |o| {
            Msg::Field(0, o.id)
        })
        .on_input(|_| Msg::Field(0, String::new()))
        .icon(text_input::Icon {
            font: Font::DEFAULT,
            code_point: '▾',
            size: Some(14.into()),
            spacing: 4.,
            side: text_input::Side::Right,
        })
        .padding([10, 12])
        .size(14)
        .width(Fill)
        .input_style(style::input)
        .into()
    }
}
