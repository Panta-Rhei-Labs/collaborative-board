use super::column;
use super::*;
use crate::{AgentPage, api::Person};

pub(super) fn access(person: &Person, channel: &str) -> &'static str {
    match person
        .grant(channel)
        .map(|g| g.permission.as_str())
        .or(person.permission.as_deref())
    {
        Some("read_only") => "Read only",
        Some("contributor") => "Contributor",
        Some("researcher") => "Researcher",
        _ => "Unknown access",
    }
}

fn stamp(raw: Option<&str>) -> String {
    raw.map(|t| {
        format!(
            "{} UTC",
            t.chars().take(16).collect::<String>().replace('T', " ")
        )
    })
    .unwrap_or_else(|| "No MCP activity".into())
}

fn back<'a>() -> button::Button<'a, Msg> {
    action(
        "All agents",
        Msg::Agents(AgentPage::Directory),
        Button::Outlined,
    )
}

impl Board {
    pub(super) fn agents(&self) -> El<'_> {
        let mut controls = row![].spacing(8).align_y(Vertical::Center);
        let heading = match &self.agent_page {
            AgentPage::Directory => {
                controls = controls.push(action(
                    "Explore tools",
                    Msg::Agents(AgentPage::Tools),
                    Button::Outlined,
                ));
                if self.directory.actor.role == "owner" {
                    if self.people.iter().any(|p| self.reusable(p)) {
                        controls = controls.push(tool(
                            Icon::Link,
                            "Use existing",
                            Msg::Agents(AgentPage::Reuse),
                        ));
                    }
                    controls = controls.push(icon_button(
                        Icon::Plus,
                        "Connect agent",
                        Msg::Agents(AgentPage::Create),
                        Button::Primary,
                    ));
                }
                "Project agents"
            }
            AgentPage::Create => "Connect an agent",
            AgentPage::Reuse => "Use an existing connection",
            AgentPage::Edit(_) => "Edit project access",
            AgentPage::Remove(_) => "Remove project access",
            AgentPage::Setup(_) => "Connection setup",
            AgentPage::Tools => "MCP tools",
            AgentPage::Activity(_) => "Recent activity",
            AgentPage::Rotate(_) => "Rotate token",
            AgentPage::Revoke(_) => "Revoke access",
        };
        if self.agent_page != AgentPage::Directory {
            controls = controls.push(back());
        }
        let header = row![title(heading).width(Fill), controls].align_y(Vertical::Center);
        let body = match &self.agent_page {
            AgentPage::Directory => self.agent_list(),
            AgentPage::Create | AgentPage::Reuse => self.agent_create(),
            AgentPage::Edit(id) if self.project_agent(id).is_some() => self.agent_create(),
            AgentPage::Edit(_) => text("This connection is no longer available.").into(),
            AgentPage::Tools if !self.agent_busy => agent_tools::explorer(self),
            _ if self.agent_busy && self.agent_check.is_empty() => {
                container(text("Loading…")).center(Fill).into()
            }
            AgentPage::Setup(id)
            | AgentPage::Remove(id)
            | AgentPage::Rotate(id)
            | AgentPage::Revoke(id)
            | AgentPage::Activity(id) => match self.project_agent(id) {
                Some(agent) if matches!(self.agent_page, AgentPage::Setup(_)) => {
                    agent_setup::setup(self, agent)
                }
                Some(agent) if matches!(self.agent_page, AgentPage::Activity(_)) => {
                    self.activity_list(agent)
                }
                Some(agent) => self.confirm_agent(agent),
                None => text(if self.loading {
                    "Loading agent…"
                } else {
                    "This agent is no longer available."
                })
                .into(),
            },
            AgentPage::Tools => text("Loading…").into(),
        };
        column![header, body]
            .spacing(19)
            .padding(22)
            .height(Fill)
            .width(Fill)
            .into()
    }

    fn agent_list(&self) -> El<'_> {
        let mut list = column![]
            .spacing(11)
            .padding(iced::padding::right(12))
            .width(Fill);
        let owner = self.directory.actor.role == "owner";
        let mut empty = true;
        for person in self
            .people
            .iter()
            .filter(|p| p.role == "agent" && p.in_project(&self.channel))
        {
            empty = false;
            let id = &person.id;
            let sponsor = self
                .people
                .iter()
                .find(|p| Some(&p.id) == person.sponsor_id.as_ref())
                .map_or("Unknown", |p| p.name.as_str());
            let mut controls = row![
                tool(
                    Icon::Activity,
                    "Activity",
                    Msg::Agents(AgentPage::Activity(id.clone()))
                ),
                tool(
                    Icon::Setup,
                    "Setup",
                    Msg::Agents(AgentPage::Setup(id.clone()))
                ),
            ]
            .align_y(Vertical::Center)
            .spacing(8);
            if owner {
                if !person.grants.is_empty() {
                    controls = controls.push(tool(
                        Icon::Layers,
                        "Access",
                        Msg::Agents(AgentPage::Edit(id.clone())),
                    ));
                }
                controls = controls
                    .push(tool(
                        Icon::Refresh,
                        "Rotate token",
                        Msg::Agents(AgentPage::Rotate(id.clone())),
                    ))
                    .push(
                        container(rule::vertical(1).style(style::divider))
                            .height(20)
                            .padding([0, 4]),
                    )
                    .push(tool(
                        Icon::Revoke,
                        "Revoke",
                        Msg::Agents(AgentPage::Revoke(id.clone())),
                    ));
            }
            let role = container(text(access(person, &self.channel)).size(12))
                .padding([3, 8])
                .style(style::inset);
            let identity = row![
                text(
                    match person.grant(&self.channel).and_then(|g| g.alias.as_deref()) {
                        Some(alias) => format!("{alias} · {}", person.name),
                        None => person.name.clone(),
                    }
                )
                .wrapping(text::Wrapping::WordOrGlyph)
                .font(BOLD)
                .size(16),
                role
            ]
            .align_y(Vertical::Center)
            .spacing(8)
            .wrap();
            let details = format!(
                "Sponsored by {}  ·  {}",
                clip(sponsor, 34),
                stamp(person.last_seen_at.as_deref())
            );
            let card = column![
                row![
                    avatar("agent", 36.),
                    column![
                        identity,
                        text(details)
                            .wrapping(text::Wrapping::WordOrGlyph)
                            .size(13)
                            .style(style::muted)
                    ]
                    .spacing(5)
                    .width(Fill),
                ]
                .align_y(Vertical::Center)
                .spacing(12),
                controls.wrap()
            ]
            .spacing(12);
            list = list.push(style::raised(
                container(card).padding([18, 16]).style(style::panel),
            ));
        }
        if empty {
            let guide=column![
                avatar("agent",42.),
                text("No agents in this project").size(21).font(SERIF),
                text(if owner {"Create a connection for Codex, Claude Code or another MCP client. You can also reuse a connection if its sponsor has access here."} else {"Ask your workspace owner to connect an agent to this project."}).size(15).style(style::muted)
            ].spacing(13).max_width(445);
            list = list.push(style::raised(
                container(guide).padding(30).width(Fill).style(style::panel),
            ));
        }
        column![
            text("Access applies to this project. Rotation and revocation affect every project on a connection.").size(14).style(style::muted),
            scrollable(list).height(Fill)
        ].spacing(15).into()
    }

    fn agent_create(&self) -> El<'_> {
        let [name, level, selected_id] = &self.fields;
        let creating = self.agent_page == AgentPage::Create;
        let (left, ready) = if creating {
            let sponsors: Vec<_> = self
                .people
                .iter()
                .filter(|p| {
                    matches!(p.role.as_str(), "owner" | "member")
                        && !p.pending
                        && p.channel_id.as_ref().is_none_or(|c| c == &self.channel)
                })
                .map(|p| OptionRow::new(&p.id, &p.name))
                .collect();
            let ready = !name.trim().is_empty() && sponsors.iter().any(|p| p.id == *selected_id);
            let left = column![
                label("AGENT NAME"),
                text_input("e.g. Research assistant", name)
                    .on_input(|v| Msg::Field(0, v))
                    .padding(10)
                    .size(14)
                    .style(style::input),
                space().height(6),
                label("HUMAN SPONSOR"),
                dropdown(sponsors, selected_id, 2),
                text("Removing the sponsor revokes this agent’s access.")
                    .size(13)
                    .style(style::muted)
            ]
            .spacing(10)
            .width(Fill);
            (left, ready)
        } else {
            let mut left = column![label("MCP CONNECTION")].spacing(10).width(Fill);
            let ready = if let AgentPage::Edit(id) = &self.agent_page {
                let agent = self.project_agent(id).expect("selected project agent");
                left = left.push(text(&agent.name).font(BOLD));
                true
            } else {
                let choices: Vec<_> = self
                    .people
                    .iter()
                    .filter(|p| self.reusable(p))
                    .map(|p| OptionRow::new(&p.id, &p.name))
                    .collect();
                let selected = choices.iter().any(|p| p.id == *selected_id);
                left = left.push(dropdown(choices, selected_id, 2));
                selected
            };
            let alias = text_input("Use connection name", name)
                .on_input(|v| Msg::Field(0, v))
                .padding(10)
                .size(14)
                .style(style::input);
            let hint = text(
                "The alias appears in this project. The connection keeps its token and sponsor.",
            )
            .size(13)
            .style(style::muted);
            left = left
                .push(space().height(6))
                .push(label("PROJECT ALIAS (OPTIONAL)"))
                .push(alias)
                .push(hint);
            if let AgentPage::Edit(id) = &self.agent_page
                && self.project_agent(id).is_some_and(|p| p.grants.len() > 1)
            {
                left = left.push(action(
                    "Remove from project",
                    Msg::Agents(AgentPage::Remove(id.clone())),
                    Button::Outlined,
                ));
            }
            (left, ready)
        };
        let options = [
            ("read_only", "Read only"),
            ("contributor", "Contributor"),
            ("researcher", "Researcher"),
        ];
        let mut right = column![
            label("PROJECT ACCESS"),
            dropdown(
                options.map(|(id, name)| OptionRow::new(id, name)).to_vec(),
                level,
                1
            ),
            text("Access applies only to this project.")
                .size(13)
                .style(style::muted),
            space().height(5)
        ]
        .width(Fill)
        .spacing(10);
        for (allowed, description) in [
            (true, "Read discussions, results and files"),
            (
                matches!(level.as_str(), "contributor" | "researcher"),
                "Post messages and create, edit or link ideas",
            ),
            (
                level == "researcher",
                "Record experiments, publish files and hand off work",
            ),
        ] {
            let line = text(description).size(14).width(Fill);
            right = right.push(
                row![
                    icon(if allowed { Icon::Check } else { Icon::Close }),
                    if allowed {
                        line
                    } else {
                        line.style(style::muted)
                    }
                ]
                .spacing(8)
                .align_y(Vertical::Center),
            );
        }
        let submit = action(
            if creating {
                "Create token and continue"
            } else {
                "Save project access"
            },
            ready.then_some(Msg::AgentSubmit),
            Button::Primary,
        )
        .padding([10, 14]);
        let form = column![
            row![left, right].spacing(36),
            rule::horizontal(1),
            row![
                text(if creating {
                    "Save the token on the next screen."
                } else {
                    "Changes take effect immediately."
                })
                .size(13)
                .style(style::muted)
                .width(Fill),
                submit
            ]
            .align_y(Vertical::Center)
        ]
        .spacing(20);
        scrollable(column![style::raised(
            container(form).width(Fill).padding(22).style(style::panel),
        )])
        .height(Fill)
        .into()
    }

    fn confirm_agent<'a>(&'a self, agent: &'a Person) -> El<'a> {
        let (what, hint) = if matches!(self.agent_page, AgentPage::Remove(_)) {
            (
                "Remove from project",
                "The connection will lose access to this project. Its token will keep working in other projects.",
            )
        } else if matches!(self.agent_page, AgentPage::Rotate(_)) {
            (
                "Rotate token",
                "The old token will stop working in every project. Update the client with the new token to keep this agent’s identity and history.",
            )
        } else {
            (
                "Revoke access",
                "This connection will lose access to every project immediately. Its earlier posts and results will stay in the project.",
            )
        };
        let confirm = column![
            text(&agent.name)
                .wrapping(text::Wrapping::WordOrGlyph)
                .font(BOLD)
                .size(18),
            text(hint).size(15),
            row![
                action(what, Msg::AgentSubmit, Button::Primary),
                action(
                    "Cancel",
                    Msg::Agents(AgentPage::Directory),
                    Button::Outlined
                )
            ]
            .spacing(10)
        ]
        .spacing(16);
        container(confirm)
            .padding(22)
            .max_width(580)
            .style(style::panel)
            .into()
    }

    fn activity_list<'a>(&'a self, agent: &'a Person) -> El<'a> {
        let mut list = column![
            text(&agent.name)
                .wrapping(text::Wrapping::WordOrGlyph)
                .font(BOLD)
                .size(17),
            text("Writes by this agent among the 50 most recent project changes.")
                .size(14)
                .style(style::muted)
        ]
        .spacing(14);
        if self.agent_activity.is_empty() {
            list = list.push(text("No recent changes by this agent."));
        }
        for event in &self.agent_activity {
            let op = event["operation"]
                .as_str()
                .unwrap_or("change")
                .replace('_', " ");
            let op = match event["project_alias"].as_str() {
                Some(alias) => format!("{op} · {alias}"),
                None => op,
            };
            let op = match event["reported_subagent"].as_str() {
                Some(name) => format!("{op} · {name} (self-reported)"),
                None => op,
            };
            list = list
                .push(
                    row![
                        text(op).width(Fill),
                        label(stamp(event["created_at"].as_str()))
                    ]
                    .align_y(Vertical::Center),
                )
                .push(rule::horizontal(1));
        }
        scrollable(list).height(Fill).into()
    }
}
