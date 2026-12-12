use super::column;
use super::*;
use crate::{AgentPage, api::Person};

pub(super) fn access(person: &Person) -> &'static str {
    match person.permission.as_deref() {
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
    action("All agents", Msg::Agents(AgentPage::Directory), false).style(Button::Outlined.style())
}

impl Board {
    pub(super) fn agents(&self) -> El<'_> {
        let mut controls = row![].spacing(8).align_y(Vertical::Center);
        let heading = match &self.agent_page {
            AgentPage::Directory => {
                controls = controls.push(
                    action("Explore tools", Msg::Agents(AgentPage::Tools), false)
                        .style(Button::Outlined.style()),
                );
                if self.directory.actor.role == "owner" {
                    controls = controls.push(action(
                        "+ Connect agent",
                        Msg::Agents(AgentPage::Create),
                        true,
                    ));
                }
                "Project agents"
            }
            AgentPage::Create => "Connect an agent",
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
            AgentPage::Create => self.agent_create(),
            AgentPage::Tools if !self.agent_busy => agent_tools::explorer(self),
            _ if self.agent_busy && self.agent_check.is_empty() => {
                container(text("Loading…")).center(Fill).into()
            }
            AgentPage::Setup(id)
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
            .filter(|p| p.role == "agent" && p.channel_id.as_ref() == Some(&self.channel))
        {
            empty = false;
            let id = &person.id;
            let sponsor = self
                .people
                .iter()
                .find(|p| Some(&p.id) == person.sponsor_id.as_ref())
                .map_or("Unknown", |p| p.name.as_str());
            let details = row![
                avatar("agent", 32.),
                column![
                    text(&person.name).font(BOLD).size(16),
                    text(format!("Sponsored by {}", clip(sponsor, 34)))
                        .size(13)
                        .style(style::muted)
                ]
                .spacing(4)
                .width(Fill),
                column![
                    text(access(person)).size(14).font(BOLD),
                    text(stamp(person.last_seen_at.as_deref()))
                        .size(13)
                        .style(style::muted)
                ]
                .spacing(4)
                .width(183),
                action(
                    "Activity",
                    Msg::Agents(AgentPage::Activity(id.clone())),
                    false
                ),
                action("Setup", Msg::Agents(AgentPage::Setup(id.clone())), false)
                    .style(Button::Outlined.style())
            ]
            .align_y(Vertical::Center)
            .spacing(12);
            let mut card = column![details].spacing(9);
            if owner {
                card = card.push(
                    row![
                        space().width(Fill),
                        action(
                            "Rotate token",
                            Msg::Agents(AgentPage::Rotate(id.clone())),
                            false
                        ),
                        action("Revoke", Msg::Agents(AgentPage::Revoke(id.clone())), false)
                    ]
                    .spacing(5),
                );
            }
            list = list.push(style::raised(
                container(card).padding(15).style(style::panel),
            ));
        }
        if empty {
            let guide=column![
                avatar("agent",42.),
                text("No agents in this project").size(21).font(SERIF),
                text(if owner {"Connect Codex, Claude Code or another MCP client. Choose a sponsor and grant access to this channel only."} else {"Ask your workspace owner to connect an agent to this project."}).size(15).style(style::muted)
            ].spacing(13).max_width(445);
            list = list.push(style::raised(
                container(guide).padding(30).width(Fill).style(style::panel),
            ));
        }
        column![
            text("Each agent has its own identity and token. Last MCP use includes desktop access checks.").size(14).style(style::muted),
            scrollable(list).height(Fill)
        ].spacing(15).into()
    }

    fn agent_create(&self) -> El<'_> {
        let [name, level, sponsor] = &self.fields;
        let mut left = column![
            label("AGENT NAME"),
            text_input("e.g. Research assistant", name)
                .padding(10)
                .size(15)
                .style(style::input)
                .on_input(|v| Msg::Field(0, v)),
            space().height(6),
            label("HUMAN SPONSOR"),
            text("Removing this person also revokes their agents.")
                .size(13)
                .style(style::muted)
        ]
        .spacing(10)
        .width(Fill);
        for person in self.people.iter().filter(|p| {
            matches!(p.role.as_str(), "owner" | "member")
                && !p.pending
                && p.channel_id.as_ref().is_none_or(|c| c == &self.channel)
        }) {
            left = left.push(
                action(
                    clip(&person.name, 36),
                    Msg::Field(2, person.id.clone()),
                    sponsor == &person.id,
                )
                .width(Fill),
            );
        }
        let mut right = column![label("PROJECT ACCESS")].width(Fill).spacing(9);
        for (value, name, hint) in [
            (
                "read_only",
                "Read only",
                "Read discussions, results and files.",
            ),
            (
                "contributor",
                "Contributor",
                "Also post messages and create, edit or link ideas.",
            ),
            (
                "researcher",
                "Researcher",
                "Also record experiments, publish files and hand off work.",
            ),
        ] {
            let choice = row![
                text(name).size(14).font(BOLD).width(Fill),
                text(if value == level { "Selected" } else { "" }).size(12)
            ]
            .align_y(Vertical::Center);
            right = right
                .push(
                    button(choice)
                        .width(Fill)
                        .padding([8, 11])
                        .style(
                            if value == level {
                                Button::Primary
                            } else {
                                Button::Outlined
                            }
                            .style(),
                        )
                        .on_press(Msg::Field(1, value.into())),
                )
                .push(text(hint).size(13).style(style::muted));
        }
        let ready =
            !name.trim().is_empty() && self.people.iter().any(|p| p.id == *sponsor && !p.pending);
        let submit = button(text("Create token and continue").size(14))
            .padding([10, 14])
            .style(Button::Primary.style())
            .on_press_maybe(ready.then_some(Msg::AgentSubmit));
        let form = column![
            row![left, right].spacing(36),
            rule::horizontal(1),
            row![
                text("Save the token on the next screen.")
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
        let (what, hint) = if matches!(self.agent_page, AgentPage::Rotate(_)) {
            (
                "Rotate token",
                "The old token will stop working immediately. Update the client with the new token to keep this agent’s identity and history.",
            )
        } else {
            (
                "Revoke access",
                "This agent will lose access immediately. Its earlier posts and results will stay in the project.",
            )
        };
        let confirm = column![
            text(&agent.name).font(BOLD).size(18),
            text(hint).size(15),
            row![
                action(what, Msg::AgentSubmit, true),
                action("Cancel", Msg::Agents(AgentPage::Directory), false)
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
            text(&agent.name).font(BOLD).size(17),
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
