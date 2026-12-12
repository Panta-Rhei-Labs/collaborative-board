mod sidebar;
mod style;
mod thread;
pub(crate) use thread::StatusPicker;

use crate::icons::{Icon, avatar, icon};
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
fn action<'a>(s: impl Into<String>, msg: Msg, active: bool) -> button::Button<'a, Msg> {
    button(text(s.into()).size(14))
        .on_press(msg)
        .padding([7, 10])
        .style(
            if active {
                Button::Primary
            } else {
                Button::Ghost
            }
            .style(),
        )
}

fn tool<'a>(kind: Icon, name: &'static str, msg: Msg) -> button::Button<'a, Msg> {
    button(
        row![icon(kind), text(name).size(13)]
            .spacing(6)
            .align_y(Vertical::Center),
    )
    .on_press(msg)
    .padding([7, 8])
    .style(Button::Ghost.style())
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
        } else if let Some(idea) = &self.project.detail {
            body = body
                .push(rule::vertical(1).style(style::divider))
                .push(self.inspector(idea));
        }
        let mut screen = column![self.with_account(body.into())];
        let mut notice = row![]
            .align_y(Vertical::Center)
            .spacing(10)
            .padding([6, 16]);
        if !self.invite.is_empty() {
            notice = notice
                .push(text("Token created. Copy before dismissing.").size(14))
                .push(action("Copy token", Msg::CopyToken, true));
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
            Msg::Dismiss,
            false,
        )));
        screen.into()
    }

    fn login(&self) -> El<'_> {
        let human = self.provider.is_some();
        let mut panel = column![
            row![
                label("PANTA RHEI LABS"),
                space().width(Fill),
                action(if self.dark { "Light" } else { "Dark" }, Msg::Theme, false)
            ]
            .align_y(Vertical::Center),
            rule::horizontal(1),
            canvas(Landscape)
                .width(Fill)
                .height(if human { 74 } else { 118 }),
            text("Collaborative Board").font(SERIF).size(37)
        ]
        .width(460)
        .spacing(if human { 10 } else { 12 });
        match &self.provider {
            Some(Err(error)) => panel = panel.push(text(error).size(15)),
            Some(Ok(_)) => {
                let login = &self.login;
                let field = |hint, value: &'_ str, msg: fn(String) -> Msg| {
                    text_input(hint, value)
                        .on_input(msg)
                        .on_submit(Msg::Connect)
                        .padding(9)
                        .size(15)
                        .style(style::input)
                };
                panel = panel
                    .push(label(if login.create {
                        "CREATE ACCOUNT"
                    } else {
                        "SIGN IN"
                    }))
                    .push(field("Email address", &login.email, Msg::Email))
                    .push(
                        field(
                            if login.create {
                                "Password (at least 10 characters)"
                            } else {
                                "Password"
                            },
                            &login.password,
                            Msg::Password,
                        )
                        .secure(true),
                    );
                if login.create {
                    panel = panel.push(field("Display name (optional)", &login.name, Msg::Name));
                }
                let (primary, secondary) = if login.create {
                    ("Create account", "Sign in instead")
                } else {
                    ("Sign in", "Create account")
                };
                panel = panel
                    .push(field("Member invitation (optional)", &login.invitation, Msg::Invitation).secure(true))
                    .push(text("Join a team with an invitation. Leave it blank to start your own workspace on first sign-in.").size(14).style(style::muted))
                    .push(row![
                        action(if self.loading { "Connecting..." } else { primary }, Msg::Connect, true),
                        action(secondary, Msg::ToggleSignup, false)
                    ].spacing(8));
            }
            None => {
                panel = panel
                    .push(text("Sign in to a workspace with your personal access token.").size(15))
                    .push(label("SERVER"))
                    .push(
                        text_input("https://board.example.org", &self.origin)
                            .on_input(Msg::Origin)
                            .padding(10)
                            .style(style::input),
                    )
                    .push(label("ACCESS TOKEN"))
                    .push(
                        text_input("Paste your member or owner token", &self.token)
                            .secure(true)
                            .on_input(Msg::Token)
                            .on_submit(Msg::Connect)
                            .padding(10)
                            .style(style::input),
                    )
                    .push(action(
                        if self.loading {
                            "Connecting..."
                        } else {
                            "Open workspace  →"
                        },
                        Msg::Connect,
                        true,
                    ));
            }
        }
        if !self.error.is_empty() {
            panel = panel.push(text(&self.error).size(14));
        }
        let card = container(panel).padding(24).style(style::panel);
        container(style::raised(card))
            .center(Fill)
            .style(style::rail)
            .into()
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
        let tabs = row([
            ("Chat", Tab::Chat, Icon::Chat),
            ("Ideas", Tab::Ideas, Icon::Ideas),
            ("Graph", Tab::Graph, Icon::Graph),
            ("Files", Tab::Files, Icon::Files),
        ]
        .into_iter()
        .map(|(name, tab, kind)| {
            let active = self.tab == tab;
            let link = button(
                row![
                    icon(kind),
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
        .spacing(14);
        let head = column![
            row![
                title(&channel.name).width(Fill),
                action("+ New idea", Msg::Open(Form::Idea), true)
            ]
            .spacing(8)
            .align_y(Vertical::Center),
            text(clip(&channel.context, 160))
                .size(14)
                .style(style::muted),
            row![
                tabs,
                space().width(Fill),
                tool(Icon::Refresh, "Refresh", Msg::Reload)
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
                    if self.evidence {
                        "Hide evidence"
                    } else {
                        "Evidence"
                    },
                    Msg::ToggleOverlay,
                )
                .style(Button::Outlined.style());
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
                history = history.push(self.idea_button(idea))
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
            button(icon(Icon::Send))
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
            text_input("Filter by title, status or owner", &self.query)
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
                    self.idea_button(idea),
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
            Form::Invite if self.provider.is_some() && b == "member" => "Create member invitation",
            Form::Invite => "Create access token",
            Form::Handoff => "Hand off",
            _ => "Save",
        };
        let ready = !a.trim().is_empty() && (self.form != Form::Handoff || !c.trim().is_empty());
        if ready {
            form = form.push(action(confirm, Msg::Submit, true));
        }
        scrollable(form).width(THREAD_WIDTH).height(Fill).into()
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
        let shades = if theme.extended_palette().is_dark {
            [0.07, 0.28, 0.47, 0.72]
        } else {
            [0.045, 0.33, 0.7, 0.95]
        };
        for (layer, alpha) in layers.into_iter().zip(shades) {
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
