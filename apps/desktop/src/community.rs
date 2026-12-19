//! Project-private reads use their own sequence because a DM never advances the public cursor.
use super::*;
use serde::Deserialize;

#[derive(Clone, Deserialize)]
pub struct Activity {
    pub id: String,
    pub actor_id: String,
    pub kind: String,
    pub idea_id: Option<String>,
    pub created_at: String,
    pub read: bool,
}

#[derive(Clone, Deserialize)]
pub struct Hit {
    pub idea_id: Option<String>,
    pub kind: String,
    pub text: String,
}

#[derive(Clone, Deserialize)]
pub struct Direct {
    pub actor_id: String,
    pub body: String,
    pub created_at: String,
}

#[derive(Clone, Deserialize)]
pub struct Follow {
    pub idea_id: Option<String>,
}

#[derive(Clone, Deserialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub next_offset: Option<usize>,
}

#[derive(Clone)]
pub enum Data {
    Inbox(Page<Activity>, Vec<Follow>),
    Results(Page<Hit>),
    Conversation(Page<Direct>),
}

#[derive(Default)]
pub struct References {
    pub mention: String,
    pub attachment: String,
}

impl References {
    pub fn apply(&self, payload: &mut Value) {
        if !self.mention.is_empty() {
            payload["mention_ids"] = json!([self.mention]);
        }
        if !self.attachment.is_empty() {
            payload["artifact_ids"] = json!([self.attachment]);
        }
    }
}

#[derive(Default)]
pub struct Community {
    pub peer: String,
    pub draft: String,
    pub items: Option<Data>,
    pub term: String,
    pub relation: String,
    pub unread: bool,
    pub busy: bool,
    pub offset: usize,
    pub references: [References; 2],
}

#[derive(Clone)]
pub enum Action {
    Peer(String),
    Draft(String),
    Send,
    Mark(Option<String>),
    React(String, String, bool),
    Follow(Option<String>, bool),
    Filter(bool),
    Term(String),
    Relation(String),
    Find,
    OpenIdea(String),
    Mention(bool, String),
    Attach(bool, String),
    Page(usize),
    Loaded(u64, api::Result<Data>),
}

impl From<Action> for Msg {
    fn from(action: Action) -> Self {
        Msg::Community(action)
    }
}

impl Board {
    pub fn reset_community(&mut self) {
        self.community_epoch += 1;
        self.community = Community::default();
    }

    pub fn refresh_community(&mut self) -> Task<Msg> {
        let Some(api) = self.api.clone() else {
            return Task::none();
        };
        let tab = self.tab;
        let state = &mut self.community;
        let mut args = json!({"channel_id":self.channel,"limit":50,"offset":state.offset});
        match tab {
            Tab::Inbox => args["unread"] = json!(state.unread),
            Tab::Direct => args["peer_id"] = json!(state.peer),
            Tab::Find => {
                if state.term.trim().is_empty() && state.relation.is_empty() {
                    return Task::none();
                }
                if !state.relation.is_empty() {
                    args["relation"] = json!(state.relation)
                }
                if !state.term.trim().is_empty() {
                    args["q"] = json!(state.term.trim())
                }
            }
            _ => return Task::none(),
        }
        self.community_epoch += 1;
        let epoch = self.community_epoch;
        state.busy = true;
        Task::perform(
            async move {
                match tab {
                    Tab::Inbox => {
                        let mut query = json!({"channel_id":args["channel_id"],"limit":100});
                        let mut subscriptions = vec![];
                        loop {
                            let page: Page<Follow> =
                                api.operation("list_subscriptions", &query).await?;
                            subscriptions.extend(page.items);
                            let Some(next) = page.next_offset else { break };
                            if next <= query["offset"].as_u64().unwrap_or_default() as usize
                                || subscriptions.len() >= 1000
                            {
                                break;
                            }
                            query["offset"] = json!(next);
                        }
                        Ok(Data::Inbox(
                            api.operation("list_activity", &args).await?,
                            subscriptions,
                        ))
                    }
                    Tab::Find => Ok(Data::Results(api.operation("search", &args).await?)),
                    Tab::Direct => Ok(Data::Conversation(api.operation("list_dms", &args).await?)),
                    _ => unreachable!(),
                }
            },
            move |r| Action::Loaded(epoch, r).into(),
        )
    }

    pub fn community_action(&mut self, action: Action) -> Task<Msg> {
        use Action::*;
        let Some(api) = self.api.clone() else {
            return Task::none();
        };
        let state = &mut self.community;
        let (op, mut payload) = match action {
            Loaded(epoch, result) => {
                if self.community_epoch == epoch {
                    state.busy = false;
                    match result {
                        Ok(data) => state.items = Some(data),
                        Err(err) => {
                            state.items = None;
                            return self.session_error(err);
                        }
                    }
                }
                return Task::none();
            }
            Peer(id) => {
                if id != state.peer {
                    state.draft.clear();
                    state.peer = id;
                }
                return self.update(Msg::Tab(Tab::Direct));
            }
            OpenIdea(id) => {
                self.tab = if id.is_empty() { Tab::Chat } else { Tab::Ideas };
                return self.update(Msg::Select(id));
            }
            Term(term) => {
                state.term = term;
                return Task::none();
            }
            Relation(relation) => {
                state.relation = relation;
                return self.community_action(Find);
            }
            Filter(unread) => {
                state.unread = unread;
                return self.community_action(Page(0));
            }
            Find => return self.community_action(Page(0)),
            Page(offset) => {
                state.offset = offset;
                state.items = None;
                self.community_epoch += 1;
                state.busy = false;
                return self.refresh_community();
            }
            Draft(text) => {
                state.draft = text;
                return Task::none();
            }
            Mention(thread, id) => {
                state.references[thread as usize].mention = id;
                return Task::none();
            }
            Attach(thread, id) => {
                state.references[thread as usize].attachment = id;
                return Task::none();
            }
            Send if self.tab == Tab::Direct
                && !state.peer.is_empty()
                && !state.draft.trim().is_empty() =>
            {
                (
                    "send_dm",
                    json!({"recipient_id":state.peer,"body":state.draft}),
                )
            }
            Send => return Task::none(),
            Mark(id) => {
                let mut args = json!({});
                if let Some(id) = id {
                    args["activity_id"] = json!(id)
                }
                ("mark_read", args)
            }
            React(id, reaction, active) => (
                "react",
                json!({"message_id":id,"reaction":reaction,"active":active}),
            ),
            Follow(id, subscribed) => {
                let mut args = json!({"subscribed":subscribed});
                if let Some(id) = id {
                    args["idea_id"] = json!(id)
                }
                ("set_subscription", args)
            }
        };
        if self.form != Form::None {
            self.error = "Save or cancel the open form first.".into();
            return Task::none();
        }
        self.community_epoch += 1;
        state.busy = false;
        payload["channel_id"] = json!(self.channel);
        self.save(async move {
            api.command(op, payload).await?;
            Ok(json!({"community_action":op}))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn changing_peer_discards_draft_and_ignores_late_private_responses() {
        let mut board = Board {
            api: Some(Api::new("http://127.0.0.1:3000", "test").unwrap()),
            ..Board::default()
        };
        let _ = board.community_action(Action::Peer("one".into()));
        let _ = board.community_action(Action::Draft("secret".into()));
        let epoch = board.community_epoch;
        let _ = board.community_action(Action::Peer("two".into()));
        let _ = board.community_action(Action::Loaded(
            epoch,
            Ok(Data::Conversation(Page {
                items: vec![],
                next_offset: None,
            })),
        ));
        assert!(board.community.draft.is_empty() && board.community.items.is_none());
        let _ = board.community_action(Action::Draft("other".into()));
        board.clear_project();
        assert!(board.community.draft.is_empty() && board.community.peer.is_empty())
    }
}
