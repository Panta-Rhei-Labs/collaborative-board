use super::column;
use super::*;
use crate::community::{Action, Data};
use iced::widget::pick_list;

fn timestamp(raw: &str) -> String {
    raw.chars().take(16).collect::<String>().replace('T', " ")
}

fn activity(kind: &str) -> &str {
    match kind {
        "dm" => "sent a direct message",
        "mention" => "mentioned you",
        "reaction" => "reacted to your message",
        "post_message" => "posted a message",
        "create_idea" => "proposed an idea",
        "update_idea" => "updated an idea",
        "link_ideas" => "linked ideas",
        "handoff" => "recorded a handoff",
        "record_experiment" => "recorded an experiment",
        "finalize_artifact" => "published a file",
        _ => kind,
    }
}

fn compact<'a>(name: impl Into<String>, action: Action, selected: bool) -> button::Button<'a, Msg> {
    button(text(name.into()).size(12))
        .on_press(action.into())
        .padding([4, 7])
        .style(
            if selected {
                Button::Selected
            } else {
                Button::Outlined
            }
            .style(),
        )
}

impl Board {
    pub(super) fn reference_picker(&self, thread: bool) -> El<'_> {
        let refs = &self.community.references[thread as usize];
        let mut people = vec![OptionRow::new("", "No mention")];
        people.extend(
            self.people
                .iter()
                .filter(|p| p.id != self.directory.actor.id && p.in_project(&self.channel))
                .map(|p| OptionRow::new(&p.id, &clip(p.project_name(&self.channel), 16))),
        );
        let mut files = vec![OptionRow::new("", "No file")];
        files.extend(
            self.project
                .files
                .iter()
                .filter(|f| {
                    f.idea_id.is_none()
                        || (thread && f.idea_id.as_deref() == Some(self.selected.as_str()))
                })
                .map(|f| OptionRow::new(&f.id, &clip(&f.filename, 18))),
        );
        let person = people
            .iter()
            .find(|o| !refs.mention.is_empty() && o.id == refs.mention)
            .cloned();
        let file = files
            .iter()
            .find(|o| !refs.attachment.is_empty() && o.id == refs.attachment)
            .cloned();
        row![
            (people.len() > 1).then(|| pick_list(people, person, move |p| Action::Mention(
                thread, p.id
            )
            .into())
            .style(pickers::dropdown_style)
            .text_size(12)
            .padding([5, 7])
            .width(108)
            .placeholder("@ Mention")),
            (files.len() > 1).then(|| pick_list(files, file, move |f| Action::Attach(
                thread, f.id
            )
            .into())
            .style(pickers::dropdown_style)
            .text_size(12)
            .padding([5, 7])
            .width(109)
            .placeholder("Link file")),
            button(icon(Icon::Attach))
                .style(Button::Ghost.style())
                .padding(4)
                .on_press(Msg::AttachUpload(thread))
        ]
        .align_y(Vertical::Center)
        .spacing(6)
        .into()
    }

    pub(super) fn post_links<'a>(&'a self, post: &'a Post) -> El<'a> {
        let mut links = column![].spacing(4);
        for id in &post.mention_ids {
            let tag = format!("@{}", self.person(id));
            if !post.body.contains(&tag) {
                links = links.push(text(tag).font(BOLD).size(13));
            }
        }
        for id in &post.artifact_ids {
            if let Some(file) = self
                .project
                .files
                .iter()
                .chain(self.project.detail.iter().flat_map(|i| i.files.iter()))
                .find(|f| &f.id == id)
            {
                links = links.push(self.file(file))
            } else {
                links = links.push(label(format!("File {}", clip(id, 12))))
            }
        }
        let mut reactions = std::collections::BTreeMap::new();
        for r in &post.reactions {
            let entry = reactions.entry(r.reaction.as_str()).or_insert((0, false));
            entry.0 += 1;
            entry.1 |= r.actor_id == self.directory.actor.id;
        }
        let mut buttons = row![].spacing(5);
        for (name, (count, mine)) in reactions {
            buttons = buttons.push(compact(
                format!("{name} {count}"),
                Action::React(post.id.clone(), name.into(), !mine),
                mine,
            ));
        }
        let choices = ["agree", "like", "question"]
            .into_iter()
            .filter(|name| !post.reactions.iter().any(|r| r.reaction == *name))
            .collect::<Vec<_>>();
        if !choices.is_empty() {
            buttons = buttons.push(
                pick_list(choices, None::<&str>, move |name: &str| {
                    Action::React(post.id.clone(), name.into(), true).into()
                })
                .style(pickers::dropdown_style)
                .text_size(12)
                .padding([4, 7])
                .placeholder("+ React"),
            )
        }
        links.push(buttons.wrap()).into()
    }

    pub(super) fn community_view(&self) -> El<'_> {
        let state = &self.community;
        let mut head = column![].spacing(9);
        let mut body = column![].spacing(10).padding(18).width(Fill);
        let mut footer = column![].spacing(8);
        match self.tab {
            Tab::Direct => {
                head = head.push(
                    row![
                        self.avatar_for(&state.peer),
                        text(self.person(&state.peer)).font(BOLD),
                        label("DIRECT MESSAGE")
                    ]
                    .spacing(9)
                    .align_y(Vertical::Center),
                );
                let send = (!self.saving && !state.draft.trim().is_empty())
                    .then(|| Msg::from(Action::Send));
                footer = footer.push(
                    row![
                        text_input("Private message", &state.draft)
                            .on_input(|s| Action::Draft(s).into())
                            .on_submit_maybe(send.clone())
                            .padding(9)
                            .style(style::input),
                        action("Send", send, Button::Primary)
                    ]
                    .spacing(8),
                );
            }
            Tab::Inbox => {
                head = head.push(
                    row![
                        text("Activity inbox").font(BOLD).width(Fill),
                        segments([
                            ("All", Action::Filter(false).into(), !state.unread),
                            ("Unread", Action::Filter(true).into(), state.unread)
                        ]),
                        action(
                            "Mark all read",
                            Msg::from(Action::Mark(None)),
                            Button::Outlined
                        )
                    ]
                    .spacing(10)
                    .align_y(Vertical::Center),
                );
            }
            _ => {
                let mut options = vec![OptionRow::new("", "Any relation")];
                options.extend(RELATIONS.map(|(id, name)| OptionRow::new(id, name)));
                let selected = options.iter().find(|r| r.id == state.relation).cloned();
                head = head.push(
                    row![
                        text_input(
                            "Search ideas, messages, experiments and handoffs",
                            &state.term
                        )
                        .on_input(|s| Action::Term(s).into())
                        .on_submit(Action::Find.into())
                        .padding(9)
                        .size(14)
                        .style(style::input),
                        pick_list(options, selected, |r| Action::Relation(r.id).into())
                            .style(pickers::dropdown_style)
                            .text_size(14)
                            .padding(9),
                        action("Search", Msg::from(Action::Find), Button::Primary)
                    ]
                    .spacing(10),
                );
            }
        }
        let next = match &state.items {
            Some(Data::Conversation(page)) => {
                if page.items.is_empty() {
                    body = body.push(label("No direct messages yet."))
                }
                for message in page.items.iter().rev() {
                    body = body.push(
                        column![
                            row![
                                text(self.person(&message.actor_id)).font(BOLD).size(14),
                                label(timestamp(&message.created_at))
                            ]
                            .spacing(12),
                            text(&message.body).size(15)
                        ]
                        .spacing(4),
                    );
                }
                page.next_offset
            }
            Some(Data::Results(page)) => {
                if page.items.is_empty() {
                    body = body.push(label("No matching evidence."))
                }
                for hit in &page.items {
                    let target = hit
                        .idea_id
                        .as_ref()
                        .map(|id| compact("Open thread", Action::OpenIdea(id.clone()), false));
                    body = body
                        .push(
                            row![
                                label(hit.kind.to_uppercase()).width(100),
                                text(&hit.text).width(Fill).size(15),
                                target
                            ]
                            .spacing(10),
                        )
                        .push(rule::horizontal(1));
                }
                page.next_offset
            }
            Some(Data::Inbox(page, subscriptions)) => {
                let project = subscriptions.iter().any(|f| f.idea_id.is_none());
                body = body.push(
                    row![
                        label("SUBSCRIPTIONS").width(Fill),
                        compact(
                            if project {
                                "Unfollow project"
                            } else {
                                "Follow project"
                            },
                            Action::Follow(None, !project),
                            project
                        )
                    ]
                    .align_y(Vertical::Center),
                );
                for id in subscriptions.iter().filter_map(|s| s.idea_id.as_ref()) {
                    let title = self
                        .project
                        .ideas
                        .iter()
                        .find(|i| &i.id == id)
                        .map_or(id.as_str(), |i| &i.title);
                    body = body.push(row![
                        compact(clip(title, 58), Action::OpenIdea(id.clone()), false),
                        space().width(Fill),
                        compact("Unfollow", Action::Follow(Some(id.clone()), false), false)
                    ]);
                }
                body = body.push(rule::horizontal(1));
                if page.items.is_empty() {
                    body = body.push(label("No activity to show."))
                }
                for item in &page.items {
                    let link = if item.kind == "dm" {
                        Action::Peer(item.actor_id.clone())
                    } else if let Some(id) = &item.idea_id {
                        Action::OpenIdea(id.clone())
                    } else {
                        Action::OpenIdea(String::new())
                    };
                    let title = self
                        .project
                        .ideas
                        .iter()
                        .find(|i| Some(&i.id) == item.idea_id.as_ref())
                        .map_or("", |i| &i.title);
                    body = body.push(
                        row![
                            self.avatar_for(&item.actor_id),
                            column![
                                text(format!(
                                    "{} {}",
                                    self.person(&item.actor_id),
                                    activity(&item.kind)
                                ))
                                .font(if item.read { Font::DEFAULT } else { BOLD })
                                .size(15),
                                label(format!(
                                    "{}  {}",
                                    timestamp(&item.created_at),
                                    clip(title, 48)
                                ))
                            ]
                            .spacing(4)
                            .width(Fill),
                            compact("Open", link, false),
                            (!item.read).then(|| compact(
                                "Mark read",
                                Action::Mark(Some(item.id.clone())),
                                false
                            ))
                        ]
                        .spacing(9)
                        .align_y(Vertical::Center),
                    );
                }
                page.next_offset
            }
            None => {
                body = body.push(label(if state.busy {
                    "Loading…"
                } else if self.tab == Tab::Find {
                    "Enter a phrase or choose a graph relation."
                } else {
                    "Refresh to load this view."
                }));
                None
            }
        };
        if state.offset > 0 || next.is_some() {
            footer = footer.push(
                row![
                    (state.offset > 0).then(|| compact(
                        "Previous",
                        Action::Page(state.offset.saturating_sub(50)),
                        false
                    )),
                    next.map(|n| compact("Next", Action::Page(n), false))
                ]
                .spacing(8),
            );
        }
        let list = scrollable(container(body).style(style::paper)).height(Fill);
        column![
            head.padding(16),
            rule::horizontal(1),
            if self.tab == Tab::Direct {
                list.anchor_bottom()
            } else {
                list
            },
            footer.padding(14)
        ]
        .height(Fill)
        .into()
    }
}
