use super::*;

#[derive(Clone, Default, PartialEq)]
pub(crate) enum AgentPage {
    #[default]
    Directory,
    Create,
    Reuse,
    Edit(String),
    Remove(String),
    Setup(String),
    Tools,
    Activity(String),
    Rotate(String),
    Revoke(String),
}

impl Board {
    pub(crate) fn project_agent(&self, id: &str) -> Option<&Person> {
        self.people
            .iter()
            .find(|p| p.id == id && p.role == "agent" && p.in_project(&self.channel))
    }

    pub(crate) fn reusable(&self, agent: &Person) -> bool {
        agent.role == "agent"
            && !agent.grants.is_empty()
            && !agent.in_project(&self.channel)
            && self
                .people
                .iter()
                .any(|p| Some(&p.id) == agent.sponsor_id.as_ref() && p.in_project(&self.channel))
    }

    pub(crate) fn clear_agent_token(&mut self) {
        self.agent_epoch += 1;
        self.agent_busy = false;
        self.agent_check.clear();
        self.invite.clear();
        self.invite_agent.clear();
    }

    pub(crate) fn leave_agents(&mut self) {
        if self.tab == Tab::Agents {
            self.clear_agent_token();
            self.agent_page = AgentPage::Directory;
            self.agent_activity.clear();
            self.fields = Default::default();
        }
    }

    pub(crate) fn show_agents(&mut self, page: AgentPage) -> Task<Msg> {
        let Some(api) = self.api.clone() else {
            return Task::none();
        };
        if self.project.channel.is_none() {
            return Task::none();
        }
        self.clear_agent_token();
        self.tab = Tab::Agents;
        self.account_open = false;
        self.form = Form::None;
        self.error.clear();
        self.agent_activity.clear();
        self.fields = Default::default();
        self.agent_page = page;
        let epoch = self.agent_epoch;
        match &self.agent_page {
            AgentPage::Create => {
                self.fields[1] = "read_only".into();
                self.fields[2] = self.directory.actor.id.clone();
            }
            AgentPage::Reuse => self.fields[1] = "read_only".into(),
            AgentPage::Edit(id) => {
                if let Some(grant) = self.project_agent(id).and_then(|p| p.grant(&self.channel)) {
                    self.fields = [
                        grant.alias.clone().unwrap_or_default(),
                        grant.permission.clone(),
                        id.clone(),
                    ];
                }
            }
            AgentPage::Tools => {
                self.tool_open.clear();
                self.tool_query.clear();
                self.tool_filter.clear();
                self.agent_busy = true;
                self.agent_tools.clear();
                return Task::perform(async move { api.agent_tools().await }, move |r| {
                    Msg::AgentData(epoch, r)
                });
            }
            AgentPage::Activity(id) => {
                let channel = self.channel.clone();
                let id = id.clone();
                self.agent_busy = true;
                return Task::perform(async move { api.activity(&channel, &id).await }, move |r| {
                    Msg::AgentData(epoch, r)
                });
            }
            _ => {}
        }
        Task::none()
    }

    pub(crate) fn submit_agent(&mut self) -> Task<Msg> {
        if self.tab != Tab::Agents || self.directory.actor.role != "owner" {
            return Task::none();
        }
        let Some(api) = self.api.clone() else {
            return Task::none();
        };
        let [name, permission, selected] = &self.fields;
        let project_path = |id: &str| format!("principals/{id}/projects/{}", self.channel);
        let save_grant = |id: &str| {
            let alias = name.trim();
            (
                Method::PUT,
                project_path(id),
                json!({"alias":(!alias.is_empty()).then_some(alias),"permission":permission}),
            )
        };
        let (method, path, payload) = match &self.agent_page {
            AgentPage::Create if !name.trim().is_empty() && !selected.is_empty() => (
                Method::POST,
                "principals".into(),
                json!({"name":name.trim(),"role":"agent","channel_id":self.channel,"permission":permission,"sponsor_id":selected}),
            ),
            AgentPage::Reuse
                if self
                    .people
                    .iter()
                    .any(|p| p.id == *selected && self.reusable(p)) =>
            {
                save_grant(selected)
            }
            AgentPage::Edit(id) if self.project_agent(id).is_some() => save_grant(id),
            AgentPage::Remove(id) if self.project_agent(id).is_some_and(|p| p.grants.len() > 1) => {
                (Method::DELETE, project_path(id), json!({}))
            }
            AgentPage::Rotate(id) if self.project_agent(id).is_some() => {
                (Method::POST, format!("principals/{id}/rotate"), json!({}))
            }
            AgentPage::Revoke(id) if self.project_agent(id).is_some() => {
                (Method::DELETE, format!("principals/{id}"), json!({}))
            }
            _ => return Task::none(),
        };
        self.save(async move {
            // Earlier servers ignore permission fields and would silently grant full access.
            if path == "principals" {
                let catalog = api.agent_tools().await?;
                if !catalog
                    .iter()
                    .any(|t| t["permission"] == payload["permission"])
                {
                    return Err(
                        "This server does not support the selected agent permission.".into(),
                    );
                }
            }
            api.write(method, &path, payload).await
        })
    }

    pub(crate) fn issued_agent(&mut self, id: String, data: &Value) {
        self.clear_agent_token();
        self.fields = Default::default();
        if let Some(token) = data["token"].as_str() {
            self.invite = token.to_owned();
            self.invite_agent = id.clone();
            self.agent_page = AgentPage::Setup(id);
        } else {
            self.agent_page = AgentPage::Directory;
        }
    }

    pub(crate) fn check_agent(&mut self, id: String) -> Task<Msg> {
        if self.invite_agent != id || self.invite.is_empty() || self.agent_busy {
            return Task::none();
        }
        let Some(api) = self.api.clone() else {
            return Task::none();
        };
        self.agent_busy = true;
        self.agent_check = "Checking MCP access…".into();
        let epoch = self.agent_epoch;
        let project = self.channel.clone();
        let token = self.invite.clone();
        Task::perform(
            async move { api.check_agent(token, id, project).await },
            move |r| Msg::AgentChecked(epoch, r),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_access_follows_the_connection_and_sponsor() {
        let mut board = Board {
            channel: "first".into(),
            api: Some(Api::new("http://127.0.0.1:3000", "fixture").unwrap()),
            ..Board::default()
        };
        board.project.channel = Some(api::Channel {
            id: "first".into(),
            name: "First".into(),
            context: String::new(),
            cursor: 0,
        });
        let agent: Person = serde_json::from_value(json!({
            "role":"agent","name":"Codex","id":"a","sponsor_id":"human",
            "grants":[{"channel_id":"first","alias":"Reviewer","permission":"contributor"},
                      {"channel_id":"second","alias":null,"permission":"read_only"}]
        }))
        .unwrap();
        board.people = vec![
            agent.clone(),
            Person {
                id: "human".into(),
                role: "member".into(),
                ..Default::default()
            },
        ];
        assert!(!board.reusable(&agent));
        assert_eq!(board.person("a"), "Reviewer");
        let _ = board.show_agents(AgentPage::Edit("a".into()));
        assert_eq!(board.fields, ["Reviewer", "contributor", "a"]);
        assert_eq!(agent.project_name("second"), "Codex");
        board.channel = "third".into();
        assert!(board.project_agent("a").is_none());
        assert!(board.reusable(&agent));
        board.people[1].channel_id = Some("first".into());
        assert!(!board.reusable(&agent));
    }

    #[test]
    fn dismissing_a_load_failure_preserves_the_new_token() {
        let mut board = Board {
            tab: Tab::Agents,
            ..Board::default()
        };
        board.issued_agent("a".into(), &json!({"token":"synthetic"}));
        board.error = api::OFFLINE.into();
        let _ = board.update(Msg::DismissError);
        assert!(board.error.is_empty());
        assert_eq!(board.invite, "synthetic");
        assert_eq!(board.invite_agent, "a");
        let _ = board.update(Msg::Dismiss);
        assert!(board.invite.is_empty());
    }

    #[test]
    fn leaving_setup_discards_the_secret_and_ignores_a_late_check() {
        for msg in [
            Msg::Channel("next".into()),
            Msg::Tab(Tab::Graph),
            Msg::SignOut,
            Msg::Dismiss,
            Msg::Open(Form::Idea),
        ] {
            let mut board = Board {
                tab: Tab::Agents,
                ..Board::default()
            };
            board.issued_agent("observer".into(), &json!({"token":"synthetic"}));
            let epoch = board.agent_epoch;
            assert!(!board.invite.is_empty());
            let _ = board.update(msg);
            let _ = board.update(Msg::AgentChecked(epoch, Ok(10)));
            assert!(
                board.invite.is_empty()
                    && board.invite_agent.is_empty()
                    && board.agent_check.is_empty()
            );
        }
    }
}
