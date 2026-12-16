mod agent_setup;
mod agent_tools;
mod agents;
mod auth;
mod meadow;
use meadow::Meadow;
mod pickers;
pub(crate) use pickers::Sources;
use pickers::{OptionRow, RELATIONS, dropdown};
mod sidebar;
mod style;
mod thread;
pub(crate) use thread::StatusPicker;

use crate::icons::{Icon, avatar, icon, inverted_icon};
use crate::{Board, Form, Msg, Tab, graph::Graph};
use collaborative_board_desktop::api::{File, Idea, Post};
use iced::{
    Color, Element, Fill, Font, Theme,
    alignment::Vertical,
    font,
    theme::Palette,
    widget::{
        Text, button, canvas, column, container, row, rule, scrollable, space, text, text_input,
    },
};
use style::Button;

const THREAD_WIDTH: u32 = 326;
type El<'a> = Element<'a, Msg>;
const SERIF: Font = Font {
    family: font::Family::Serif,
    weight: font::Weight::Bold,
    ..Font::DEFAULT
};
const BOLD: Font = Font {
    weight: font::Weight::Bold,
    ..Font::DEFAULT
};
fn label<'a>(s: impl Into<String>) -> Text<'a> {
    text(s.into())
        .font(Font::MONOSPACE)
        .size(12)
        .style(style::muted)
}
fn title<'a>(s: &'a str) -> Text<'a> {
    text(s).font(SERIF).size(25)
}
fn action<'a>(
    s: impl Into<String>,
    msg: impl Into<Option<Msg>>,
    role: Button,
) -> button::Button<'a, Msg> {
    button(text(s.into()).size(14))
        .on_press_maybe(msg.into())
        .padding([8, 12])
        .style(role.style())
}

fn tool<'a>(kind: Icon, name: &'static str, msg: Msg) -> button::Button<'a, Msg> {
    icon_button(kind, name, msg, Button::Outlined)
}

fn icon_button<'a>(
    kind: Icon,
    name: &'static str,
    msg: Msg,
    role: Button,
) -> button::Button<'a, Msg> {
    let glyph = if matches!(role, Button::Primary) {
        inverted_icon(kind)
    } else {
        icon(kind)
    };
    button(
        row![glyph, text(name).size(14)]
            .spacing(6)
            .align_y(Vertical::Center),
    )
    .on_press(msg)
    .padding([8, 10])
    .style(role.style())
}

fn choice<'a>(name: impl Into<String>, msg: Msg, selected: bool) -> button::Button<'a, Msg> {
    let mut content = row![
        text(name.into())
            .wrapping(text::Wrapping::WordOrGlyph)
            .size(14)
            .width(Fill)
    ]
    .spacing(6)
    .align_y(Vertical::Center);
    let role = if selected {
        content = content.push(icon(Icon::Check));
        Button::Selected
    } else {
        Button::Outlined
    };
    button(content)
        .width(Fill)
        .padding([8, 11])
        .style(role.style())
        .on_press(msg)
}

fn segments<'a>(options: impl IntoIterator<Item = (&'static str, Msg, bool)>) -> El<'a> {
    let items = options.into_iter().map(|(name, msg, selected)| {
        let role = if selected {
            Button::Outlined
        } else {
            Button::Ghost
        };
        action(name, msg, role).padding([6, 8]).into()
    });
    container(row(items).spacing(2))
        .padding(3)
        .style(style::inset)
        .into()
}

fn clip(s: &str, max: usize) -> String {
    let mut t = s.chars().take(max).collect::<String>();
    if t.len() < s.len() {
        t.push('…')
    }
    t
}

impl Board {
    pub fn theme(&self) -> Theme {
        let (background, ink) = if self.dark {
            (iced::color!(0x222222), iced::color!(0xf2f2f2))
        } else {
            (Color::WHITE, iced::color!(0x1b1b1b))
        };
        Theme::custom(
            "Paper",
            Palette {
                background,
                text: ink,
                primary: ink,
                success: ink,
                warning: ink,
                danger: ink,
            },
        )
    }

    pub fn view(&self) -> El<'_> {
        if self.directory.actor.id.is_empty() {
            return self.login();
        }
        let mut body = row![
            self.sidebar(),
            rule::vertical(1).style(style::divider),
            self.center()
        ]
        .height(Fill);
        if self.form != Form::None {
            body = body
                .push(rule::vertical(1).style(style::divider))
                .push(self.form_view());
        } else if self.tab != Tab::Agents
            && let Some(idea) = &self.project.detail
        {
            body = body
                .push(rule::vertical(1).style(style::divider))
                .push(self.inspector(idea));
        }
        let mut screen = column![self.with_account(body.into())];
        let mut notice = row![]
            .align_y(Vertical::Center)
            .spacing(10)
            .padding([6, 16]);
        let member_token = !self.invite.is_empty() && self.invite_agent.is_empty();
        if member_token {
            notice = notice
                .push(text("Token created. Copy before dismissing.").size(14))
                .push(action("Copy token", Msg::CopyToken, Button::Primary));
        } else if !self.error.is_empty() {
            notice = notice.push(text(&self.error).size(14)).push(tool(
                Icon::Refresh,
                "Refresh",
                Msg::Reload,
            ));
        } else {
            return screen.into();
        }
        screen = screen.push(rule::horizontal(1)).push(notice.push(action(
            "Dismiss",
            if member_token {
                Msg::Dismiss
            } else {
                Msg::DismissError
            },
            Button::Outlined,
        )));
        screen.into()
    }

    fn center(&self) -> El<'_> {
        let Some(channel) = &self.project.channel else {
            let mut empty = column![title(if self.loading {
                "Loading projects..."
            } else {
                "No projects yet"
            })]
            .spacing(18);
            if self.directory.actor.role == "owner" && !self.loading {
                empty = empty.push(icon_button(
                    Icon::Plus,
                    "Create your first channel",
                    Msg::Open(Form::Channel),
                    Button::Primary,
                ))
            }
            return container(empty).center(Fill).style(style::paper).into();
        };
        let compact =
            self.form != Form::None || (self.tab != Tab::Agents && self.project.detail.is_some());
        let tabs = row([
            ("Chat", Tab::Chat, Icon::Chat),
            ("Ideas", Tab::Ideas, Icon::Ideas),
            ("Graph", Tab::Graph, Icon::Graph),
            ("Files", Tab::Files, Icon::Files),
            ("Agents", Tab::Agents, Icon::Invite),
        ]
        .into_iter()
        .map(|(name, tab, kind)| {
            let active = self.tab == tab;
            let link = button(
                row![
                    if tab == Tab::Agents {
                        avatar("agent", 16.)
                    } else {
                        icon(kind)
                    },
                    text(name)
                        .size(14)
                        .font(if active { BOLD } else { Font::DEFAULT })
                ]
                .spacing(6)
                .align_y(Vertical::Center),
            )
            .on_press(Msg::Tab(tab))
            .padding([9, 5])
            .style(Button::Ghost.style());
            let underline = rule::horizontal(2).style(move |theme: &Theme| rule::Style {
                color: if active {
                    theme.palette().text
                } else {
                    Color::TRANSPARENT
                },
                ..rule::default(theme)
            });
            column![link, underline].width(iced::Shrink).into()
        }))
        .spacing(if compact { 5 } else { 14 });
        let head = column![
            row![
                title(&channel.name).width(Fill),
                (self.directory.actor.role == "owner").then(|| iced::widget::tooltip(
                    button(icon(Icon::Trash))
                        .padding(9)
                        .style(Button::Ghost.style())
                        .on_press(Msg::Open(Form::DeleteProject)),
                    text("Delete project").size(13),
                    iced::widget::tooltip::Position::Bottom
                )
                .style(style::panel)
                .padding(7)),
                icon_button(
                    Icon::Plus,
                    "New idea",
                    Msg::Open(Form::Idea),
                    if matches!(self.tab, Tab::Agents | Tab::Files) || self.form != Form::None {
                        Button::Outlined
                    } else {
                        Button::Primary
                    }
                )
            ]
            .spacing(8)
            .align_y(Vertical::Center),
            text(clip(&channel.context, 160))
                .size(14)
                .style(style::muted),
            row![
                tabs,
                space().width(Fill),
                if compact {
                    button(icon(Icon::Refresh))
                        .padding(7)
                        .on_press(Msg::Reload)
                        .style(Button::Outlined.style())
                } else {
                    tool(Icon::Refresh, "Refresh", Msg::Reload)
                }
            ]
            .align_y(Vertical::Center),
        ]
        .spacing(7)
        .padding(iced::padding::horizontal(19).top(16));
        let body = match self.tab {
            Tab::Chat => self.chat(),
            Tab::Ideas => self.ideas(),
            Tab::Graph => {
                let graph: El<'_> = if self.project.ideas.is_empty() {
                    container(text("Create an idea to begin the graph."))
                        .center(Fill)
                        .into()
                } else {
                    canvas(Graph(self)).width(Fill).height(Fill).into()
                };
                let evidence = tool(
                    Icon::Layers,
                    if !self.hide_evidence {
                        "Hide evidence"
                    } else {
                        "Show evidence"
                    },
                    Msg::ToggleOverlay,
                );
                let controls = row![
                    evidence,
                    space().width(Fill),
                    text("Drag to pan · Scroll to zoom")
                        .size(12)
                        .style(style::muted)
                ]
                .align_y(Vertical::Center)
                .padding([8, 14]);
                column![graph, container(controls).style(style::rail)].into()
            }
            Tab::Files => self.files(),
            Tab::Agents => self.agents(),
        };
        column![head, rule::horizontal(1), body]
            .width(Fill)
            .height(Fill)
            .into()
    }

    fn chat(&self) -> El<'_> {
        let mut history = column![].spacing(14).padding(20).width(Fill);
        if let Some(offset) = self.project.older {
            history = history.push(action("Older posts", Msg::Page(offset), Button::Outlined))
        }
        if self.project.posts.is_empty() {
            history = history.push(text("Start the project conversation below."));
        }
        for post in &self.project.posts {
            history = history.push(self.post(post));
        }
        if self.offset != 0 {
            history = history.push(action("Latest posts", Msg::Page(0), Button::Outlined));
        }
        if !self.project.ideas.is_empty() {
            history = history
                .push(rule::horizontal(1))
                .push(label("RECENT IDEAS"));
            for idea in self.project.ideas.iter().take(4) {
                history = history.push(self.idea_button(idea));
                if let Some(attribution) = self.attribution(idea) {
                    history = history.push(attribution);
                }
            }
        }
        column![
            scrollable(container(history).style(style::paper))
                .anchor_bottom()
                .height(Fill),
            rule::horizontal(1),
            self.composer(false)
        ]
        .into()
    }

    fn attribution<'a>(&self, idea: &Idea) -> Option<Text<'a>> {
        let label = idea.reported_subagent.as_deref()?;
        let author = self.person(idea.creator_id.as_deref()?);
        Some(
            text(format!("Created by {author} · {label} (self-reported)"))
                .size(13)
                .style(style::muted),
        )
    }

    fn post<'a>(&'a self, post: &'a Post) -> El<'a> {
        column![
            row![
                self.avatar_for(&post.actor_id),
                text(self.person(&post.actor_id)).font(BOLD).size(14),
                space().width(Fill),
                label(
                    post.created_at
                        .chars()
                        .take(16)
                        .collect::<String>()
                        .replace('T', " ")
                )
            ]
            .align_y(Vertical::Center)
            .spacing(8),
            post.reported_subagent.as_deref().map(|name| text(format!(
                "Sub-agent · {name} (self-reported)"
            ))
            .size(13)
            .style(style::muted)),
            text(&post.body).size(15)
        ]
        .spacing(5)
        .into()
    }

    fn avatar_for(&self, id: &str) -> El<'static> {
        avatar(
            self.people
                .iter()
                .find(|p| p.id == id)
                .map_or("unknown", |p| p.role.as_str()),
            21.,
        )
    }

    fn composer(&self, reply: bool) -> El<'_> {
        let editor = if reply {
            text_input("Reply in thread", &self.reply).on_input(Msg::Reply)
        } else {
            text_input("Post to this channel", &self.compose).on_input(Msg::Compose)
        };
        let value = if reply { &self.reply } else { &self.compose };
        let send = (!value.trim().is_empty() && !self.saving).then_some(Msg::Send(reply));
        let editor = editor
            .padding(6)
            .size(15)
            .on_submit_maybe(send.clone())
            .style(|theme, status| {
                let mut input = style::input(theme, status);
                if !matches!(status, text_input::Status::Focused { .. }) {
                    input.border.width = 0.;
                }
                input
            });
        let composer = row![
            editor,
            button(if send.is_some() {
                inverted_icon(Icon::Send)
            } else {
                icon(Icon::Send)
            })
            .on_press_maybe(send)
            .padding(7)
            .style(Button::Primary.style())
        ]
        .spacing(6)
        .align_y(Vertical::Center);
        container(style::raised(
            container(composer).padding(7).style(style::panel),
        ))
        .padding(14)
        .into()
    }

    fn idea_button<'a>(&self, idea: &'a Idea) -> El<'a> {
        let selected = idea.id == self.selected;
        button(
            row![
                icon(Icon::status(&idea.status)),
                text(&idea.title).size(15).font(BOLD).width(Fill),
                icon(Icon::Right)
            ]
            .spacing(8)
            .align_y(Vertical::Center),
        )
        .on_press(Msg::Select(idea.id.clone()))
        .padding([7, 8])
        .width(Fill)
        .style(
            if selected {
                Button::Outlined
            } else {
                Button::Ghost
            }
            .style(),
        )
        .into()
    }

    fn ideas(&self) -> El<'_> {
        let mut list = column![
            text_input("Filter by title, status, owner or sub-agent", &self.query)
                .on_input(Msg::Search)
                .padding(9)
                .style(style::input)
        ]
        .padding(18)
        .spacing(12);
        let query = self.query.to_lowercase();
        if self.project.more_ideas {
            list = list.push(label("Showing the latest 1,000 ideas."))
        }
        let mut count = 0;
        for idea in &self.project.ideas {
            let owner = self.person(&idea.owner_id);
            if !format!(
                "{} {} {} {}",
                idea.title,
                idea.status.replace('_', " "),
                owner,
                idea.reported_subagent.as_deref().unwrap_or_default()
            )
            .to_lowercase()
            .contains(&query)
            {
                continue;
            }
            count += 1;
            list = list.push(
                column![
                    row![
                        label(idea.status.to_uppercase().replace('_', " ")),
                        space().width(Fill),
                        label(clip(owner, 18))
                    ],
                    self.idea_button(idea),
                    self.attribution(idea),
                    text(clip(&idea.hypothesis, 150)).size(14),
                    rule::horizontal(1)
                ]
                .spacing(6),
            );
        }
        if count == 0 {
            list = list.push(text("No matching ideas."));
        }
        scrollable(container(list).style(style::paper))
            .height(Fill)
            .into()
    }

    fn files(&self) -> El<'_> {
        let mut list = column![icon_button(
            Icon::Upload,
            "Upload shared file",
            Msg::Upload(None, None),
            Button::Primary
        )]
        .padding(18)
        .spacing(12);
        if self.project.more_files {
            list = list.push(label(
                "Latest 100 files. Open a specific idea for its own files.",
            ));
        }
        for (heading, shared) in [("PROJECT FILES", true), ("IDEA FILES", false)] {
            list = list.push(rule::horizontal(1)).push(label(heading));
            for file in self
                .project
                .files
                .iter()
                .filter(|file| file.idea_id.is_none() == shared)
            {
                if let Some(id) = &file.idea_id {
                    let title = self
                        .project
                        .ideas
                        .iter()
                        .find(|i| i.id == *id)
                        .map_or("Open idea", |idea| idea.title.as_str());
                    list = list.push(thread::link_row(title, id));
                }
                list = list.push(self.file(file));
            }
        }
        scrollable(container(list).style(style::paper))
            .height(Fill)
            .into()
    }

    fn file<'a>(&self, file: &'a File) -> El<'a> {
        if let Some(uri) = &file.external_uri {
            return column![
                text(&file.filename)
                    .wrapping(text::Wrapping::WordOrGlyph)
                    .size(14),
                label("EXTERNAL REFERENCE"),
                text(uri).size(13)
            ]
            .into();
        }
        let run = file
            .experiment_id
            .as_ref()
            .map_or(String::new(), |id| format!(" · run {}", clip(id, 8)));
        row![
            column![
                text(&file.filename)
                    .wrapping(text::Wrapping::WordOrGlyph)
                    .size(14),
                label(format!(
                    "{} B · {}{}",
                    file.size.unwrap_or_default(),
                    clip(file.sha256.as_deref().unwrap_or_default(), 8),
                    run
                ))
            ]
            .width(Fill),
            tool(Icon::Download, "Save", Msg::Download(file.clone()))
        ]
        .align_y(Vertical::Center)
        .spacing(6)
        .into()
    }

    fn form_view(&self) -> El<'_> {
        let [a, b, c] = &self.fields;
        let input = |index: usize, placeholder: &'static str| {
            text_input(placeholder, &self.fields[index])
                .on_input(move |value| Msg::Field(index, value))
                .padding(9)
                .style(style::input)
                .size(14)
        };
        let mut form = column![
            row![
                label("WORKSPACE"),
                space().width(Fill),
                action("Cancel", Msg::Open(Form::None), Button::Outlined)
            ]
            .align_y(Vertical::Center)
        ]
        .spacing(14)
        .padding(18)
        .width(Fill);
        match self.form {
            Form::DeleteProject => {
                if let Some(project) = &self.project.channel {
                    let warning = "This permanently deletes the channel for everyone, including \
                                   ideas, discussions, experiments and stored files. It revokes project access.";
                    let note =
                        "External files stay at their original locations. This cannot be undone.";
                    form = form
                        .push(title("Delete project?"))
                        .push(text(&project.name).font(BOLD).size(16))
                        .push(text(warning).size(14))
                        .push(text(note).style(style::muted).size(13));
                    if self.form_revision != Some(project.cursor) {
                        form = form.push(
                            text("The project changed. Cancel and review it before deleting.")
                                .size(14),
                        );
                    } else {
                        form = form
                            .push(label("TYPE THE PROJECT NAME TO CONFIRM"))
                            .push(input(0, "Exact project name"));
                    }
                }
            }
            Form::Channel => {
                form = form
                    .push(title("New channel"))
                    .push(input(0, "Project name"))
                    .push(input(1, "Objective and baseline"))
            }
            Form::Idea | Form::Child => {
                form = form
                    .push(title(if self.form == Form::Child {
                        "New child idea"
                    } else {
                        "New idea"
                    }))
                    .push(input(0, "Idea title"))
                    .push(input(1, "Hypothesis"))
            }
            Form::Experiment => {
                form = form
                    .push(title("Record experiment"))
                    .push(input(0, "Result summary"))
                    .push(segments([
                        (
                            "Completed",
                            Msg::Field(1, "completed".into()),
                            b == "completed",
                        ),
                        ("Failed", Msg::Field(1, "failed".into()), b == "failed"),
                    ]))
            }
            Form::Invite => {
                form = form
                    .push(title("Invite a member"))
                    .push(input(0, "Display name"))
                    .push(
                        text("Members can work across the workspace.")
                            .size(14)
                            .style(style::muted),
                    )
                    .push(action(
                        "Connect a project agent",
                        Msg::Agents(crate::AgentPage::Create),
                        Button::Outlined,
                    ))
            }
            Form::Handoff | Form::Revoke => {
                let handoff = self.form == Form::Handoff;
                if handoff {
                    form = form
                        .push(title("Hand off idea"))
                        .push(input(1, "Open question"))
                        .push(input(2, "Suggested next action"))
                        .push(text("Includes the idea and latest experiment as sources.").size(14));
                } else {
                    form = form.push(title("Revoke access")).push(
                        text("Removing a member also revokes the agents they sponsor.").size(14),
                    );
                }
                for person in self.people.iter().filter(|p| {
                    p.id != self.directory.actor.id
                        && if handoff {
                            p.in_project(&self.channel)
                        } else {
                            p.role != "owner"
                        }
                }) {
                    form = form.push(choice(
                        format!(
                            "{} · {}",
                            if handoff {
                                person.project_name(&self.channel)
                            } else {
                                &person.name
                            },
                            person.role
                        ),
                        Msg::Field(0, person.id.clone()),
                        a == &person.id,
                    ));
                }
            }
            Form::Link => {
                form = form.push(title("Link ideas"));
                if let Some(idea) = self.project.detail.as_ref() {
                    form = form
                        .push(label("THIS IDEA"))
                        .push(text(&idea.title).size(16).font(BOLD));
                }
                let options = RELATIONS
                    .map(|(id, name)| OptionRow::new(id, name))
                    .to_vec();
                form = form
                    .push(label("RELATIONSHIP"))
                    .push(dropdown(options, b, 1))
                    .push(label("SOURCE IDEA"));
                if self.project.ideas.iter().any(|i| i.id != self.selected) {
                    form = form.push(self.sources.picker(a));
                } else {
                    form = form.push(text("Create another idea before linking.").size(14));
                }
                if let Some(source) = self.project.ideas.iter().find(|idea| idea.id == *a) {
                    let hint = if matches!(b.as_str(), "derived_from" | "inspired_by" | "combines")
                    {
                        "A solid arrow will point from the source to this idea."
                    } else {
                        "A dashed evidence line will connect these ideas."
                    };
                    form = form
                        .push(text(&source.title).size(14))
                        .push(text(hint).size(13).style(style::muted));
                }
            }
            Form::None => {}
        }
        let confirm = match self.form {
            Form::DeleteProject => "Delete permanently",
            Form::Link => "Link and view graph",
            Form::Revoke => "Revoke access",
            Form::Invite if self.provider.is_some() => "Create member invitation",
            Form::Invite => "Create access token",
            Form::Handoff => "Hand off",
            _ => "Save",
        };
        let ready = match self.form {
            Form::DeleteProject => self.can_delete_project(),
            Form::Link => self
                .project
                .ideas
                .iter()
                .any(|i| i.id == *a && i.id != self.selected),
            _ => !a.trim().is_empty() && (self.form != Form::Handoff || !c.trim().is_empty()),
        };
        form = form.push(action(
            confirm,
            ready.then_some(Msg::Submit),
            Button::Primary,
        ));
        scrollable(form).width(THREAD_WIDTH).height(Fill).into()
    }
}
