use crate::{Board, Form, Msg, Tab, graph::Graph};
use collaborative_board_desktop::api::{File, Idea, Post};
use iced::{
    Background, Border, Color, Element, Fill, Font, Theme,
    alignment::Vertical,
    font,
    theme::Palette,
    widget::{
        Row, Text, button, canvas, column, container, row, rule, scrollable, space, text,
        text_input,
    },
};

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
    text(s.into()).font(Font::MONOSPACE).size(12)
}
fn title<'a>(s: &'a str) -> Text<'a> {
    text(s).font(SERIF).size(25)
}
fn action<'a>(s: impl Into<String>, msg: Msg, active: bool) -> button::Button<'a, Msg> {
    button(text(s.into()).size(14))
        .on_press(msg)
        .padding([7, 10])
        .style(move |theme: &Theme, status| {
            let p = theme.palette();
            let selected = active || matches!(status, button::Status::Pressed);
            let hover = matches!(status, button::Status::Hovered);
            button::Style {
                background: if selected {
                    Some(p.text.into())
                } else if hover {
                    Some(Color { a: 0.1, ..p.text }.into())
                } else {
                    None
                },
                text_color: if selected { p.background } else { p.text },
                border: Border::default(),
                ..Default::default()
            }
        })
}
fn faint(theme: &Theme) -> container::Style {
    let fill = Color {
        a: 0.045,
        ..theme.palette().text
    };
    container::Style {
        background: Some(Background::Color(fill)),
        ..Default::default()
    }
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
            (iced::color!(0x0f0f0f), iced::color!(0xf5f5f5))
        } else {
            (Color::WHITE, iced::color!(0x151515))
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
        let mut body = row![self.sidebar(), rule::vertical(1), self.center()].height(Fill);
        if self.form != Form::None {
            body = body.push(rule::vertical(1)).push(self.form_view());
        } else if let Some(idea) = &self.project.detail {
            body = body.push(rule::vertical(1)).push(self.inspector(idea));
        }
        let status = if self.saving {
            "Saving..."
        } else if self.loading {
            "Syncing..."
        } else if !self.error.is_empty() {
            "Attention"
        } else {
            "Connected"
        };
        let mut footer = row![label(status), space().width(Fill)]
            .align_y(Vertical::Center)
            .spacing(12);
        if !self.invite.is_empty() {
            footer = footer
                .push(label("Token created. Copy before dismissing."))
                .push(action("Copy token", Msg::CopyToken, true))
                .push(action("Dismiss", Msg::Dismiss, false));
        } else if !self.error.is_empty() {
            footer = footer.push(text(&self.error).size(13)).push(action(
                "Dismiss",
                Msg::Dismiss,
                false,
            ));
        } else {
            footer = footer.push(label(&self.notice))
        }
        footer = footer
            .push(action("Refresh", Msg::Reload, false))
            .push(action(
                if self.dark { "Light" } else { "Dark" },
                Msg::Theme,
                false,
            ));
        column![body, rule::horizontal(1), footer.padding([4, 16])].into()
    }

    fn login(&self) -> El<'_> {
        let mut panel = column![
            row![
                label("PANTA RHEI LABS"),
                space().width(Fill),
                action(if self.dark { "Light" } else { "Dark" }, Msg::Theme, false)
            ]
            .align_y(Vertical::Center),
            rule::horizontal(1),
            canvas(Landscape).width(Fill).height(118),
            text("Collaborative Board").font(SERIF).size(37),
            text("Sign in to a workspace with your personal access token.").size(15),
            label("SERVER"),
            text_input("https://board.example.org", &self.origin)
                .on_input(Msg::Origin)
                .padding(10),
            label("ACCESS TOKEN"),
            text_input("Paste your member or owner token", &self.token)
                .secure(true)
                .on_input(Msg::Token)
                .on_submit(Msg::Connect)
                .padding(10),
            action(
                if self.loading {
                    "Connecting..."
                } else {
                    "Open workspace  →"
                },
                Msg::Connect,
                true
            )
        ]
        .width(460)
        .spacing(12);
        if !self.error.is_empty() {
            panel = panel.push(text(&self.error).size(14));
        }
        container(panel).center(Fill).into()
    }

    fn sidebar(&self) -> El<'_> {
        let mut list = column![label("PROJECTS")].spacing(5);
        for channel in &self.directory.items {
            list = list.push(
                action(
                    format!("#  {}", clip(&channel.name, 18)),
                    Msg::Channel(channel.id.clone()),
                    self.channel == channel.id,
                )
                .width(Fill),
            );
        }
        let owner = self.directory.actor.role == "owner";
        if owner {
            list = list.push(action("+ New channel", Msg::Open(Form::Channel), false));
        }
        list = list.push(space().height(16)).push(label("PEOPLE & AGENTS"));
        for person in &self.people {
            let mark = if person.role == "agent" { "[A]" } else { "[H]" };
            list = list.push(
                row![label(mark), text(clip(&person.name, 17)).size(14)]
                    .spacing(9)
                    .padding([4, 0]),
            );
        }
        if owner && self.project.channel.is_some() {
            list = list.push(row![
                action("+ Invite", Msg::Open(Form::Invite), false),
                action("Revoke", Msg::Open(Form::Revoke), false)
            ]);
        }
        let rail = column![
            column![
                canvas(Landscape).width(Fill).height(52),
                text("Collaborative Board").font(SERIF).size(16)
            ]
            .spacing(8),
            rule::horizontal(1),
            scrollable(list).height(Fill),
            rule::horizontal(1),
            column![
                label(self.directory.actor.role.to_uppercase()),
                text(clip(&self.directory.actor.name, 22)).font(BOLD),
                action("Sign out", Msg::SignOut, false)
            ]
            .spacing(4)
        ]
        .spacing(16)
        .padding(16)
        .height(Fill)
        .width(222);
        container(rail).style(faint).into()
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
                empty = empty.push(action(
                    "+ Create your first channel",
                    Msg::Open(Form::Channel),
                    true,
                ))
            }
            return container(empty).center(Fill).into();
        };
        let head = column![
            row![
                title(&channel.name),
                space().width(Fill),
                action("+ New idea", Msg::Open(Form::Idea), true)
            ]
            .align_y(Vertical::Center),
            text(clip(&channel.context, 160)).size(14),
            row([
                ("Chat", Tab::Chat),
                ("Ideas", Tab::Ideas),
                ("Graph", Tab::Graph),
                ("Files", Tab::Files)
            ]
            .into_iter()
            .map(|(name, tab)| action(name, Msg::Tab(tab), self.tab == tab).into()))
            .spacing(6)
        ]
        .padding(18)
        .spacing(10);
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
                column![
                    row![
                        label("Drag to pan · Scroll to zoom"),
                        space().width(Fill),
                        action("Evidence", Msg::ToggleOverlay, self.evidence)
                    ]
                    .align_y(Vertical::Center)
                    .padding([5, 16]),
                    graph
                ]
                .into()
            }
            Tab::Files => self.files(),
        };
        column![head, rule::horizontal(1), body]
            .width(Fill)
            .height(Fill)
            .into()
    }

    fn chat(&self) -> El<'_> {
        let mut history = column![].spacing(14).padding(20).width(Fill);
        if let Some(offset) = self.project.older {
            history = history.push(action("Older posts", Msg::Page(offset), false))
        }
        if self.project.posts.is_empty() {
            history = history.push(text("Start the project conversation below."));
        }
        for post in &self.project.posts {
            history = history.push(self.post(post));
        }
        if self.offset != 0 {
            history = history.push(action("Latest posts", Msg::Page(0), false));
        }
        if !self.project.ideas.is_empty() {
            history = history
                .push(rule::horizontal(1))
                .push(label("RECENT IDEAS"));
            for idea in self.project.ideas.iter().take(4) {
                history = history.push(action(
                    format!("→  {}", idea.title),
                    Msg::Select(idea.id.clone()),
                    idea.id == self.selected,
                ))
            }
        }
        column![
            scrollable(history).anchor_bottom().height(Fill),
            rule::horizontal(1),
            self.composer(false)
        ]
        .into()
    }

    fn post<'a>(&'a self, post: &'a Post) -> El<'a> {
        let marker = match self.people.iter().find(|p| p.id == post.actor_id) {
            Some(person) if person.role == "agent" => "[A]",
            Some(_) => "[H]",
            None => "[?]",
        };
        column![
            row![
                label(marker),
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
            text(&post.body).size(15)
        ]
        .spacing(5)
        .into()
    }

    fn composer(&self, reply: bool) -> El<'_> {
        let editor = if reply {
            text_input("Reply in thread", &self.reply).on_input(Msg::Reply)
        } else {
            text_input("Post to this channel", &self.compose).on_input(Msg::Compose)
        };
        row![
            editor.padding(9).size(15).on_submit(Msg::Send(reply)),
            action("Send", Msg::Send(reply), true)
        ]
        .padding(14)
        .spacing(8)
        .align_y(Vertical::Center)
        .into()
    }

    fn ideas(&self) -> El<'_> {
        let mut list = column![
            text_input("Filter by title, status or owner", &self.query)
                .on_input(Msg::Search)
                .padding(9)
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
            if !format!("{} {} {}", idea.title, idea.status.replace('_', " "), owner)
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
                    action(
                        &idea.title,
                        Msg::Select(idea.id.clone()),
                        idea.id == self.selected
                    )
                    .width(Fill),
                    text(clip(&idea.hypothesis, 150)).size(14),
                    rule::horizontal(1)
                ]
                .spacing(6),
            );
        }
        if count == 0 {
            list = list.push(text("No matching ideas."));
        }
        scrollable(list).height(Fill).into()
    }

    fn files(&self) -> El<'_> {
        let mut list = column![action(
            "+ Upload shared file",
            Msg::Upload(None, None),
            true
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
                    list = list.push(action(title, Msg::Select(id.clone()), false));
                }
                list = list.push(self.file(file));
            }
        }
        scrollable(list).height(Fill).into()
    }

    fn file<'a>(&self, file: &'a File) -> El<'a> {
        if let Some(uri) = &file.external_uri {
            return column![
                text(&file.filename).size(14),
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
                text(&file.filename).size(14),
                label(format!(
                    "{} B · {}{}",
                    file.size.unwrap_or_default(),
                    clip(file.sha256.as_deref().unwrap_or_default(), 8),
                    run
                ))
            ]
            .width(Fill),
            action("Save", Msg::Download(file.clone()), false)
        ]
        .align_y(Vertical::Center)
        .spacing(6)
        .into()
    }

    fn inspector<'a>(&'a self, idea: &'a Idea) -> El<'a> {
        let mut content = column![
            row![
                label("IDEA THREAD"),
                space().width(Fill),
                action("Close", Msg::Select(String::new()), false)
            ]
            .align_y(Vertical::Center),
            title(&idea.title),
            label(format!(
                "{} · {}",
                idea.status.to_uppercase(),
                self.person(&idea.owner_id)
            )),
            text(&idea.hypothesis).size(15),
            row![
                action("+ Child", Msg::Open(Form::Child), true),
                action("Link", Msg::Open(Form::Link), false),
                action("Hand off", Msg::Open(Form::Handoff), false)
            ]
            .spacing(8),
            rule::horizontal(1),
            label("STATUS"),
        ]
        .padding(16)
        .spacing(10)
        .width(Fill);
        for slice in [
            "proposed",
            "in_progress",
            "validated",
            "rejected",
            "inconclusive",
        ]
        .chunks(3)
        {
            let mut buttons = Row::new().spacing(3);
            for &state in slice {
                buttons = buttons.push(action(
                    state.replace('_', " "),
                    Msg::Status(state.into()),
                    state == idea.status,
                ));
            }
            content = content.push(buttons)
        }
        for link in &idea.links {
            let target = self
                .project
                .ideas
                .iter()
                .find(|i| i.id == link.object_id)
                .map_or("Open source", |i| &i.title);
            content = content
                .push(label(link.relation.replace('_', " ")))
                .push(action(target, Msg::Select(link.object_id.clone()), false));
        }
        for other in &self.project.ideas {
            for link in other.links.iter().filter(|l| l.object_id == idea.id) {
                content = content.push(action(
                    format!("{}  ·  {}", other.title, link.relation.replace('_', " ")),
                    Msg::Select(other.id.clone()),
                    false,
                ));
            }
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
                .push(text(&handoff.question))
                .push(text(&handoff.next_action));
        }
        content = content.push(rule::horizontal(1)).push(
            row![
                label("EXPERIMENTS"),
                space().width(Fill),
                action("+ Record", Msg::Open(Form::Experiment), false)
            ]
            .align_y(Vertical::Center),
        );
        for run in &idea.experiments {
            content = content
                .push(label(format!("{} · {}", clip(&run.id, 8), run.outcome)))
                .push(text(&run.summary).size(15));
            for metric in &run.metrics {
                content = content.push(label(format!(
                    "{}   {} {}",
                    metric["name"].as_str().unwrap_or("Metric"),
                    metric["value"],
                    metric["unit"].as_str().unwrap_or("")
                )));
            }
            content = content.push(action(
                "+ Attach run file",
                Msg::Upload(Some(idea.id.clone()), Some(run.id.clone())),
                false,
            ))
        }
        content = content.push(rule::horizontal(1)).push(
            row![
                label("ARTIFACTS"),
                space().width(Fill),
                action("+ Upload", Msg::Upload(Some(idea.id.clone()), None), false)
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
            scrollable(content).height(Fill),
            rule::horizontal(1),
            self.composer(true)
        ]
        .width(358)
        .into()
    }

    fn form_view(&self) -> El<'_> {
        let [a, b, c] = &self.fields;
        let input = |index: usize, placeholder: &'static str| {
            text_input(placeholder, &self.fields[index])
                .on_input(move |value| Msg::Field(index, value))
                .padding(9)
                .size(14)
        };
        let mut form = column![
            row![
                label("WORKSPACE"),
                space().width(Fill),
                action("Cancel", Msg::Open(Form::None), false)
            ]
            .align_y(Vertical::Center)
        ]
        .spacing(14)
        .padding(18)
        .width(Fill);
        match self.form {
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
                    .push(row![
                        action(
                            "Completed",
                            Msg::Field(1, "completed".into()),
                            b == "completed"
                        ),
                        action("Failed", Msg::Field(1, "failed".into()), b == "failed")
                    ])
            }
            Form::Invite => {
                form = form
                    .push(title("Invite to workspace"))
                    .push(input(0, "Display name"))
                    .push(row![
                        action("Channel agent", Msg::Field(1, "agent".into()), b == "agent"),
                        action("Member", Msg::Field(1, "member".into()), b == "member")
                    ])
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
                    form = form
                        .push(title("Revoke access"))
                        .push(text("This will disable the selected credential.").size(14));
                }
                for person in self.people.iter().filter(|p| {
                    p.id != self.directory.actor.id
                        && if handoff {
                            p.channel_id
                                .as_ref()
                                .is_none_or(|channel| channel == &self.channel)
                        } else {
                            p.role != "owner"
                        }
                }) {
                    form = form.push(action(
                        format!("{} · {}", person.name, person.role),
                        Msg::Field(0, person.id.clone()),
                        a == &person.id,
                    ));
                }
            }
            Form::Link => {
                form = form.push(title("Link idea")).push(label("THIS IDEA ..."));
                for relation in [
                    "derived_from",
                    "inspired_by",
                    "combines",
                    "contradicts",
                    "replicates",
                    "related_to",
                ] {
                    form = form.push(action(
                        relation.replace('_', " "),
                        Msg::Field(1, relation.into()),
                        b == relation,
                    ));
                }
                form = form.push(label("SOURCE IDEA"));
                for idea in self.project.ideas.iter().filter(|i| i.id != self.selected) {
                    form = form.push(action(
                        &idea.title,
                        Msg::Field(0, idea.id.clone()),
                        a == &idea.id,
                    ));
                }
            }
            Form::None => {}
        }
        let confirm = match self.form {
            Form::Revoke => "Revoke access",
            Form::Invite => "Create access token",
            Form::Handoff => "Hand off",
            _ => "Save",
        };
        let ready = !a.trim().is_empty() && (self.form != Form::Handoff || !c.trim().is_empty());
        if ready {
            form = form.push(action(confirm, Msg::Submit, true));
        }
        scrollable(form).width(358).height(Fill).into()
    }
}

struct Landscape;

impl canvas::Program<Msg> for Landscape {
    type State = ();
    fn draw(
        &self,
        _: &(),
        renderer: &iced::Renderer,
        theme: &Theme,
        bounds: iced::Rectangle,
        _: iced::mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let unit = (bounds.width / 96.).ceil().max(1.);
        let rows = (bounds.height / unit).ceil() as usize;
        let mut layers: [Vec<iced::Point>; 4] = Default::default();
        for x in 0..96 {
            let u = x as f32;
            let far = rows as f32 * (0.44 + 0.24 * (u / 13.).cos() + 0.07 * (u / 3.).sin());
            let near = rows as f32 * (0.65 + 0.21 * (u / 10. + 2.).cos() + 0.05 * u.sin());
            for y in 0..rows {
                let v = y as f32;
                let waterfall = (65..71).contains(&x) && v >= near;
                let shade = if waterfall {
                    if (x * 7 + y) % 5 == 0 { 1 } else { 0 }
                } else if v >= near {
                    if v < near + 1. || (x * 3 + y * 7) % 11 == 0 {
                        2
                    } else {
                        3
                    }
                } else if v >= far {
                    1
                } else if (u - 17.).powi(2) + (v - 5.).powi(2) < 10. {
                    3
                } else {
                    0
                };
                layers[shade].push(iced::Point::new(u * unit, v * unit));
            }
        }
        for (layer, alpha) in layers.into_iter().zip([0.045, 0.33, 0.7, 0.95]) {
            let pixels = canvas::Path::new(|path| {
                for point in layer {
                    path.rectangle(point, iced::Size::new(unit, unit))
                }
            });
            frame.fill(
                &pixels,
                Color {
                    a: alpha,
                    ..theme.palette().text
                },
            );
        }
        vec![frame.into_geometry()]
    }
}
