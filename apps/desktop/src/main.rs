#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod agents;
use agents::AgentPage;
mod community;
mod graph;
mod icons;
mod view;

use collaborative_board_desktop::api::{
    self, Api, Directory, File, Idea, Person, Project, Snapshot,
};
use iced::{Subscription, Task, keyboard, widget::operation};
use reqwest::Method;
use serde_json::{Value, json};
use std::time::Duration;

fn main() -> iced::Result {
    iced::application(Board::boot, Board::update, Board::view)
        .title("Collaboration Board")
        .window(iced::window::Settings {
            size: iced::Size::new(1300., 820.),
            min_size: Some(iced::Size::new(1020., 600.)),
            icon: icons::window_icon(),
            #[cfg(target_os = "linux")]
            platform_specific: iced::window::settings::PlatformSpecific {
                application_id: "collaboration-board".into(),
                ..Default::default()
            },
            ..Default::default()
        })
        .theme(Board::theme)
        .subscription(Board::subscription)
        .run()
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Tab {
    #[default]
    Chat,
    Inbox,
    Direct,
    Find,
    Ideas,
    Graph,
    Files,
    Agents,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Form {
    #[default]
    None,
    Channel,
    DeleteProject,
    Idea,
    Child,
    Experiment,
    Handoff,
    Link,
    Invite,
    Revoke,
}

#[derive(Clone)]
enum Msg {
    Community(community::Action),
    Summary(String),
    Metric(usize, usize, String),
    AddMetric,
    RemoveMetric(usize),
    Origin(String),
    Token(String),
    Connect,
    Account,
    SignOut,
    Theme,
    Reload,
    Poll,
    Loaded(u64, Box<api::Result<Option<Snapshot>>>),
    Written(u64, api::Result<Value>),
    Detail(u64, Box<api::Result<Idea>>),
    Channel(String),
    Tab(Tab),
    Select(String),
    Page(usize),
    Search(String),
    ToggleOverlay,
    ToggleContext,
    Open(Form),
    Field(usize, String),
    Submit,
    CloseStatus,
    Status(String),
    Compose(String),
    Reply(String),
    Send(bool),
    Upload(Option<String>, Option<String>),
    AttachUpload(bool),
    Download(File),
    Agents(AgentPage),
    AgentSubmit,
    SetupFormat(String),
    CopyConfig(String),
    CheckAgent(String),
    AgentChecked(u64, api::Result<usize>),
    AgentData(u64, api::Result<Vec<Value>>),
    ToolQuery(String),
    ToolOpen(String),
    ToolFilter(String),
    CopyToken,
    DismissError,
    Dismiss,
    Keyboard(keyboard::Event),
}

// The default derived Debug implementation would print login tokens and messages.
impl std::fmt::Debug for Msg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", std::mem::discriminant(self))
    }
}

#[derive(Default)]
struct Board {
    community: community::Community,
    community_epoch: u64,
    summary: String,
    metrics: Vec<[String; 3]>,
    origin: String,
    token: String,
    api: Option<Api>,
    directory: Directory,
    people: Vec<Person>,
    channel: String,
    selected: String,
    project: Project,
    graph: graph::Layout,
    offset: usize,
    tab: Tab,
    query: String,
    dark: bool,
    account_open: bool,
    status_picker: view::StatusPicker,
    sources: view::Sources,
    focus_link: Option<(String, String)>,
    hide_evidence: bool,
    context_open: bool,
    generation: u64,
    loading: bool,
    poll: Option<tokio::sync::oneshot::Sender<()>>,
    saving: bool,
    transfer: Option<iced::task::Handle>,
    error: String,
    notice: String,
    invite: String,
    invite_agent: String,
    agent_page: AgentPage,
    agent_epoch: u64,
    agent_check: String,
    agent_busy: bool,
    setup_format: String,
    agent_tools: Vec<Value>,
    agent_activity: Vec<Value>,
    tool_query: String,
    tool_open: String,
    tool_filter: String,
    form: Form,
    fields: [String; 3],
    form_revision: Option<i64>,
    compose: String,
    reply: String,
}

impl Board {
    fn from_settings(setting: impl Fn(&str) -> Result<String, std::env::VarError>) -> Self {
        let origin = setting("BOARD_URL");
        // A token inherited from another session must never go to the default endpoint.
        let token = if origin.is_ok() {
            setting("BOARD_TOKEN").unwrap_or_default()
        } else {
            String::new()
        };
        Self {
            origin: origin.unwrap_or_else(|_| "http://127.0.0.1:3300".into()),
            token,
            ..Default::default()
        }
    }

    fn boot() -> (Self, Task<Msg>) {
        let mut app = Self::from_settings(|name| std::env::var(name));
        let task = if app.token.is_empty() {
            Task::none()
        } else {
            app.update(Msg::Connect)
        };
        (app, task)
    }

    fn subscription(&self) -> Subscription<Msg> {
        let keyboard = keyboard::listen().map(Msg::Keyboard);
        if self.api.is_some() {
            Subscription::batch([
                keyboard,
                iced::time::every(Duration::from_secs(4)).map(|_| Msg::Poll),
            ])
        } else {
            keyboard
        }
    }

    fn reload(&mut self, incremental: bool) -> Task<Msg> {
        let Some(api) = self.api.clone() else {
            return Task::none();
        };
        self.poll = None;
        let poll = if incremental {
            self.directory.etag.clone().map(|tag| {
                let (poll, cancel) = api::Poll::new(tag);
                self.poll = Some(cancel);
                poll
            })
        } else {
            self.directory.etag = None;
            None
        };
        self.loading = poll.is_none();
        self.generation += 1;
        let generation = self.generation;
        let cursor = self
            .project
            .channel
            .as_ref()
            .filter(|_| incremental)
            .map(|c| c.cursor);
        Task::perform(
            api.refresh(
                self.channel.clone(),
                self.selected.clone(),
                cursor,
                self.offset,
                poll,
            ),
            move |r| Msg::Loaded(generation, Box::new(r)),
        )
    }

    fn save(
        &mut self,
        action: impl Future<Output = api::Result<Value>> + Send + 'static,
    ) -> Task<Msg> {
        self.generation += 1;
        let generation = self.generation;
        self.poll = None;
        self.loading = false;
        self.saving = true;
        self.error.clear();
        self.notice.clear();
        let (task, handle) =
            Task::perform(action, move |r| Msg::Written(generation, r)).abortable();
        self.transfer = Some(handle.abort_on_drop());
        task
    }

    fn can_delete_project(&self) -> bool {
        self.directory.actor.role == "owner"
            && self.project.channel.as_ref().is_some_and(|project| {
                project.id == self.channel
                    && self.fields[0] == project.name
                    && self.form_revision == Some(project.cursor)
            })
    }

    fn clear_project(&mut self) {
        self.reset_community();
        self.context_open = false;
        self.summary.clear();
        self.metrics.clear();
        self.leave_agents();
        self.invite.clear();
        self.selected.clear();
        self.reply.clear();
        self.compose.clear();
        self.form = Form::None;
        self.fields = Default::default();
        self.project = Project::default();
        self.graph = graph::Layout::default();
        self.sources = view::Sources::default();
        self.focus_link = None;
        self.hide_evidence = false;
        self.offset = 0;
        self.query.clear();
        self.tab = Tab::Chat;
    }

    fn submit(&mut self, msg: Msg) -> Task<Msg> {
        if self.form != Form::None && !matches!(msg, Msg::Submit) {
            self.error = "Save or cancel the open form first.".into();
            return Task::none();
        }
        let Some(api) = self.api.clone() else {
            return Task::none();
        };
        let channel = self.channel.clone();
        let idea = self.selected.clone();
        let [a, b, c] = self.fields.clone();
        let (op, payload) = match msg {
            Msg::Submit => match self.form {
                Form::None => return Task::none(),
                Form::DeleteProject => {
                    if !self.can_delete_project() {
                        return Task::none();
                    }
                    let payload = json!({"confirm_name":a,"expected_cursor":self.form_revision});
                    return self.save(async move {
                        api.write(Method::DELETE, &format!("channels/{channel}"), payload)
                            .await
                    });
                }
                Form::Channel => {
                    return self.save(async move {
                        api.write(Method::POST, "channels", json!({"name":a,"context":b}))
                            .await
                    });
                }
                Form::Invite => {
                    return self.save(async move {
                        api.write(
                            Method::POST,
                            "principals",
                            json!({"name":a,"role":"member"}),
                        )
                        .await
                    });
                }
                Form::Revoke => {
                    return self.save(async move {
                        api.write(Method::DELETE, &format!("principals/{a}"), json!({}))
                            .await
                    });
                }
                Form::Idea | Form::Child => {
                    let mut payload = json!({"channel_id":channel,"title":a,"hypothesis":b});
                    if self.form == Form::Child {
                        payload["links"] =
                            json!([{"relation":"derived_from","object_id":self.selected}])
                    }
                    ("create_idea", payload)
                }
                Form::Experiment => {
                    let mut metrics = Vec::new();
                    for [name, value, unit] in &self.metrics {
                        let number = value.trim().parse::<serde_json::Number>();
                        if name.trim().is_empty() || unit.trim().is_empty() || number.is_err() {
                            self.error =
                                "Each metric needs a name, a numeric value and a unit.".into();
                            return Task::none();
                        }
                        metrics.push(
                            json!({"name":name.trim(),"value":number.ok(),"unit":unit.trim()}),
                        );
                    }
                    let mut payload =
                        json!({"idea_id":idea,"summary":a,"outcome":b,"metrics":metrics});
                    if !c.trim().is_empty() {
                        payload["source_revision"] = json!(c.trim())
                    }
                    ("record_experiment", payload)
                }
                Form::Link => (
                    "link_ideas",
                    json!({"idea_id":idea,"object_id":a,"relation":b}),
                ),
                Form::Handoff => {
                    let Some(detail) = self.project.detail.as_ref() else {
                        return Task::none();
                    };
                    let mut sources = vec![detail.id.clone()];
                    if let Some(last) = detail.experiments.last() {
                        sources.push(last.id.clone())
                    }
                    let mut payload = json!({"idea_id":idea,"recipient_id":a,"question":b,"next_action":c,"expected_revision":self.form_revision,"source_ids":sources});
                    if !self.summary.trim().is_empty() {
                        payload["summary"] = json!(self.summary.trim())
                    }
                    ("handoff", payload)
                }
            },
            Msg::Status(status) => {
                let Some(detail) = self.project.detail.as_ref() else {
                    return Task::none();
                };
                (
                    "update_idea",
                    json!({"idea_id":idea,"status":status,"expected_revision":detail.revision}),
                )
            }
            Msg::Send(thread) => {
                let mut payload = json!({"body":if thread{&self.reply}else{&self.compose}});
                if thread {
                    payload["idea_id"] = json!(self.selected);
                }
                self.community.references[thread as usize].apply(&mut payload);
                payload["channel_id"] = json!(channel);
                ("post_message", payload)
            }
            Msg::AttachUpload(thread) => {
                return self.save(async move {
                    let idea_id = thread.then_some(idea);
                    let file = api.upload(&channel, json!({"idea_id":idea_id})).await?;
                    if file.is_null() {
                        return Ok(Value::Null);
                    }
                    Ok(json!({"link_upload":thread,"id":file["id"]}))
                });
            }
            Msg::Upload(idea_id, experiment_id) => {
                let id = self.channel.clone();
                return self.save(async move {
                    api.upload(
                        &id,
                        json!({"idea_id":idea_id,"experiment_id":experiment_id}),
                    )
                    .await
                });
            }
            Msg::Download(file) => return self.save(async move { api.download(&file).await }),
            _ => return Task::none(),
        };
        self.save(async move { api.command(op, payload).await })
    }

    fn session_error(&mut self, error: String) -> Task<Msg> {
        let task = if self.directory.actor.id.is_empty() || error == api::UNAUTHORIZED {
            self.update(Msg::SignOut)
        } else {
            Task::none()
        };
        self.error = error;
        task
    }

    fn connect(&mut self) -> Task<Msg> {
        match Api::new(&self.origin, &self.token) {
            Ok(api) => {
                self.api = Some(api);
                self.error.clear();
                self.token.clear();
                self.reload(false)
            }
            Err(error) => {
                self.error = error;
                Task::none()
            }
        }
    }

    fn update(&mut self, msg: Msg) -> Task<Msg> {
        if (self.loading || self.api.is_some())
            && matches!(msg, Msg::Connect | Msg::Origin(_) | Msg::Token(_))
        {
            return Task::none();
        }
        if matches!(
            msg,
            Msg::CloseStatus | Msg::Channel(_) | Msg::Select(_) | Msg::Open(_) | Msg::Status(_)
        ) {
            self.status_picker = view::StatusPicker::default();
        }
        if self.saving
            && !matches!(
                msg,
                Msg::Written(..) | Msg::SignOut | Msg::Account | Msg::Keyboard(_) | Msg::Theme
            )
        {
            return Task::none();
        }
        if matches!(msg, Msg::Theme | Msg::Open(_) | Msg::Channel(_)) {
            self.account_open = false;
        }
        match msg {
            Msg::Community(action) => return self.community_action(action),
            Msg::Summary(summary) => self.summary = summary,
            Msg::Metric(i, j, value) => {
                if let Some(field) = self.metrics.get_mut(i).and_then(|m| m.get_mut(j)) {
                    *field = value
                }
            }
            Msg::AddMetric => {
                if self.metrics.len() < 64 {
                    self.metrics.push(Default::default())
                }
            }
            Msg::RemoveMetric(i) => {
                if i < self.metrics.len() {
                    self.metrics.remove(i);
                }
            }
            Msg::CloseStatus => {}
            Msg::Account => self.account_open = !self.account_open,
            Msg::Origin(value) => {
                self.origin = value;
                self.token.clear();
            }
            Msg::Token(value) => self.token = value,
            Msg::Connect => return self.connect(),
            Msg::SignOut => {
                *self = Self {
                    generation: self.generation + 1,
                    origin: self.origin.clone(),
                    agent_epoch: self.agent_epoch + 1,
                    community_epoch: self.community_epoch + 1,
                    dark: self.dark,
                    ..Default::default()
                };
            }
            Msg::Theme => self.dark = !self.dark,
            Msg::Reload => return Task::batch([self.reload(false), self.refresh_community()]),
            Msg::Poll
                if !self.community.busy
                    && matches!(self.tab, Tab::Inbox | Tab::Direct)
                    && self.community.offset == 0 =>
            {
                let task = self.refresh_community();
                if !self.loading && self.poll.is_none() {
                    return Task::batch([task, self.reload(true)]);
                }
                return task;
            }
            Msg::Poll if !self.loading && self.poll.is_none() => {
                self.notice.clear();
                return self.reload(self.selected.is_empty() || self.project.detail.is_some());
            }
            Msg::Detail(generation, result) if generation == self.generation => {
                self.loading = false;
                match *result {
                    Ok(detail) => self.project.detail = Some(detail),
                    Err(error) => return self.session_error(error),
                }
            }
            Msg::Loaded(generation, result) if generation == self.generation => {
                self.loading = false;
                self.poll = None;
                if result.is_ok() && self.error == api::OFFLINE {
                    self.error.clear();
                }
                match *result {
                    Ok(None) => {}
                    Ok(Some(snapshot)) => {
                        self.directory = snapshot.directory;
                        self.people = snapshot.people;
                        if !self.invite_agent.is_empty()
                            && self.project_agent(&self.invite_agent).is_none()
                        {
                            self.clear_agent_token();
                        }
                        if let Some(project) = snapshot.project {
                            if !self.channel.is_empty()
                                && project
                                    .channel
                                    .as_ref()
                                    .is_none_or(|c| c.id != self.channel)
                            {
                                self.clear_project();
                                self.notice = "Project removed".into();
                            }
                            self.channel = project
                                .channel
                                .as_ref()
                                .map(|c| c.id.clone())
                                .unwrap_or_default();
                            self.selected = project
                                .detail
                                .as_ref()
                                .map(|i| i.id.clone())
                                .unwrap_or_default();
                            self.graph = graph::Layout::new(&project.ideas);
                            if let Some((source, target)) = &self.focus_link {
                                self.graph.focus(&project.ideas, source, target);
                            }
                            self.project = project;
                        }
                    }
                    Err(error) => return self.session_error(error),
                }
            }
            Msg::Written(generation, result) if generation == self.generation => {
                self.saving = false;
                self.transfer = None;
                match result {
                    Ok(data) => {
                        if data.is_null() {
                            return Task::none();
                        }
                        let id = data["id"].as_str().unwrap_or("").to_owned();
                        self.notice = "Saved".into();
                        if let Some(thread) = data["link_upload"].as_bool() {
                            self.community.references[thread as usize].attachment = id;
                            self.notice = "File linked".into();
                            return self.reload(false);
                        }
                        if let Some(op) = data["community_action"].as_str() {
                            if op == "send_dm" {
                                self.community.draft.clear();
                                self.community.offset = 0;
                            }
                            if op == "react" {
                                return self.reload(false);
                            }
                            return self.refresh_community();
                        }
                        if self.form == Form::None && self.tab == Tab::Agents {
                            self.issued_agent(id, &data);
                            return self.reload(false);
                        }
                        match self.form {
                            Form::DeleteProject => {
                                self.directory.items.retain(|c| c.id != id);
                                self.people.retain(|p| p.channel_id.as_ref() != Some(&id));
                                let task = self.update(Msg::Channel(String::new()));
                                self.notice = "Project deleted".into();
                                return task;
                            }
                            Form::Channel => {
                                self.form = Form::None;
                                return self.update(Msg::Channel(id));
                            }
                            Form::Link => {
                                self.tab = Tab::Graph;
                                self.hide_evidence = false;
                                self.focus_link =
                                    Some((self.fields[0].clone(), self.selected.clone()));
                            }
                            Form::Invite => {
                                self.invite = data["token"].as_str().unwrap_or_default().to_owned();
                            }
                            Form::Idea | Form::Child => {
                                self.form = Form::None;
                                self.selected = id;
                                self.community.references[1] = Default::default();
                                self.reply.clear();
                                self.project.detail = None;
                                return self.reload(false);
                            }
                            _ => {}
                        }
                        if data["body"].is_string() {
                            self.community.references[data["idea_id"].is_string() as usize] =
                                Default::default();
                            if data["idea_id"].is_string() {
                                self.reply.clear()
                            } else {
                                self.compose.clear();
                                self.offset = 0
                            }
                        }
                        self.form = Form::None;
                        return self.reload(false);
                    }
                    Err(error) => return self.session_error(error),
                }
            }
            Msg::Loaded(..) | Msg::Detail(..) | Msg::Written(..) | Msg::Poll => {}
            Msg::Agents(page) => return self.show_agents(page),
            Msg::AgentSubmit => return self.submit_agent(),
            Msg::SetupFormat(format) => self.setup_format = format,
            Msg::CopyConfig(value) => {
                self.notice = "Copied".into();
                return iced::clipboard::write(value);
            }
            Msg::CheckAgent(id) => return self.check_agent(id),
            Msg::AgentChecked(epoch, result) if epoch == self.agent_epoch => {
                self.agent_busy = false;
                self.agent_check = match result {
                    Ok(count) => format!("Verified · project accessible · {count} tools"),
                    Err(e) if e == api::UNAUTHORIZED => {
                        "Token rejected. Check for rotation or revocation.".into()
                    }
                    Err(_) => "Verification failed. Check the server and agent access.".into(),
                };
            }
            Msg::AgentData(epoch, result) if epoch == self.agent_epoch => {
                self.agent_busy = false;
                match result {
                    Ok(data) if self.agent_page == AgentPage::Tools => self.agent_tools = data,
                    Ok(data) => self.agent_activity = data,
                    Err(e) => return self.session_error(e),
                }
            }
            Msg::AgentData(..) | Msg::AgentChecked(..) => {}
            Msg::ToolQuery(value) => self.tool_query = value,
            Msg::ToolOpen(value) => self.tool_open = value,
            Msg::ToolFilter(value) => self.tool_filter = value,
            Msg::Tab(Tab::Agents) => return self.show_agents(AgentPage::Directory),
            Msg::Tab(Tab::Inbox | Tab::Direct | Tab::Find) if self.form != Form::None => {
                self.error = "Save or cancel the open form first.".into();
            }
            Msg::Tab(tab) => {
                self.leave_agents();
                self.community_epoch += 1;
                self.community.items = None;
                self.community.busy = false;
                self.community.offset = 0;
                self.tab = tab;
                return self.refresh_community();
            }
            Msg::Channel(id) => {
                self.clear_project();
                self.channel = id;
                return self.reload(false);
            }
            Msg::Page(offset) => {
                self.offset = offset;
                return self.reload(false);
            }
            Msg::Select(id) => {
                self.selected = id;
                self.community.references[1] = Default::default();
                self.reply.clear();
                self.project.detail = None;
                self.form = Form::None;
                self.generation += 1;
                self.poll = None;
                self.loading = false;
                if !self.selected.is_empty()
                    && let Some(api) = self.api.clone()
                {
                    let channel = self.channel.clone();
                    let selected = self.selected.clone();
                    let generation = self.generation;
                    self.loading = true;
                    return Task::perform(
                        async move { api.detail(&channel, &selected).await },
                        move |result| Msg::Detail(generation, Box::new(result)),
                    );
                }
            }
            Msg::ToggleContext => self.context_open = !self.context_open,
            Msg::ToggleOverlay => self.hide_evidence = !self.hide_evidence,
            Msg::Search(value) => self.query = value,
            Msg::Compose(value) => self.compose = value,
            Msg::Reply(value) => self.reply = value,
            Msg::Open(form) => {
                if matches!(self.tab, Tab::Agents | Tab::Direct | Tab::Find | Tab::Inbox)
                    && form != Form::None
                {
                    self.leave_agents();
                    self.tab = Tab::Chat;
                }
                if form == Form::Link {
                    self.sources = view::Sources::new(&self.project.ideas, &self.selected);
                }
                self.summary.clear();
                self.metrics.clear();
                self.form = form;
                self.form_revision = if form == Form::DeleteProject {
                    self.project.channel.as_ref().map(|c| c.cursor)
                } else {
                    self.project.detail.as_ref().map(|d| d.revision)
                };
                self.fields = Default::default();
                self.error.clear();
                self.notice.clear();
                self.fields[1] = match form {
                    Form::Experiment => "completed",
                    Form::Link => "derived_from",
                    _ => "",
                }
                .into();
            }
            Msg::Field(i, value) => self.fields[i] = value,
            Msg::Submit
            | Msg::Status(_)
            | Msg::Send(_)
            | Msg::AttachUpload(_)
            | Msg::Upload(..)
            | Msg::Download(_) => {
                return self.submit(msg);
            }
            Msg::CopyToken => {
                self.notice = "Token copied".into();
                return iced::clipboard::write(self.invite.clone());
            }
            Msg::DismissError => self.error.clear(),
            Msg::Dismiss => {
                self.clear_agent_token();
                self.notice.clear();
                self.error.clear();
            }
            Msg::Keyboard(keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(key),
                modifiers,
                ..
            }) => {
                use keyboard::key::Named::*;
                if self.account_open {
                    if key == Escape {
                        self.account_open = false;
                    }
                    return Task::none();
                }
                if self.saving {
                    return Task::none();
                }
                match key {
                    Tab if modifiers.shift() => return operation::focus_previous(),
                    Tab => return operation::focus_next(),
                    _ if self.directory.actor.id.is_empty() => {}
                    Escape if self.form != Form::None => self.form = Form::None,
                    Escape if self.tab == crate::Tab::Agents => {
                        return self.show_agents(AgentPage::Directory);
                    }
                    _ if matches!(
                        self.tab,
                        crate::Tab::Agents
                            | crate::Tab::Direct
                            | crate::Tab::Find
                            | crate::Tab::Inbox
                    ) => {}
                    Escape => return self.update(Msg::Select(String::new())),
                    ArrowDown | ArrowUp
                        if self.form == Form::None && !self.project.ideas.is_empty() =>
                    {
                        let ideas = &self.project.ideas;
                        let index =
                            ideas
                                .iter()
                                .position(|i| i.id == self.selected)
                                .map_or(0, |i| {
                                    if key == ArrowDown {
                                        (i + 1) % ideas.len()
                                    } else {
                                        (i + ideas.len() - 1) % ideas.len()
                                    }
                                });
                        return self.update(Msg::Select(ideas[index].id.clone()));
                    }
                    _ => {}
                }
            }
            Msg::Keyboard(_) => {}
        }
        Task::none()
    }

    fn person(&self, id: &str) -> &str {
        self.people
            .iter()
            .find(|p| p.id == id)
            .map_or("Former member", |p| p.project_name(&self.channel))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deletion_is_bound_to_the_owner_project_and_reviewed_cursor() {
        let mut app = Board {
            channel: "one".into(),
            ..Board::default()
        };
        app.directory.actor.role = "owner".into();
        app.project.channel = Some(api::Channel {
            id: "one".into(),
            name: "Forest".into(),
            context: String::new(),
            cursor: 3,
        });
        let _ = app.update(Msg::Open(Form::DeleteProject));
        let _ = app.update(Msg::Field(0, "forest".into()));
        assert!(!app.can_delete_project());
        let _ = app.update(Msg::Field(0, "Forest".into()));
        assert!(app.can_delete_project());
        app.directory.actor.role = "member".into();
        assert!(!app.can_delete_project());
        app.directory.actor.role = "owner".into();
        app.project.channel.as_mut().unwrap().cursor += 1;
        assert!(!app.can_delete_project());
    }

    #[test]
    fn losing_a_channel_discards_drafts_and_pending_agent_setup() {
        let mut app = Board {
            channel: "gone".into(),
            compose: "private".into(),
            reply: "draft".into(),
            offset: 100,
            tab: Tab::Agents,
            agent_page: AgentPage::Create,
            fields: ["draft".into(), "researcher".into(), "owner".into()],
            ..Board::default()
        };
        let project = Project {
            channel: Some(api::Channel {
                id: "other".into(),
                name: "Other".into(),
                context: String::new(),
                cursor: 0,
            }),
            ..Project::default()
        };
        let snapshot = Snapshot {
            directory: Directory::default(),
            people: vec![],
            project: Some(project),
        };
        let _ = app.update(Msg::Loaded(app.generation, Box::new(Ok(Some(snapshot)))));
        assert_eq!(app.channel, "other");
        assert!(app.tab == Tab::Chat && app.agent_page == AgentPage::Directory);
        assert!(
            app.compose.is_empty()
                && app.reply.is_empty()
                && app.fields.iter().all(String::is_empty)
        );
        assert_eq!(app.offset, 0);
    }

    #[test]
    fn desktop_defaults_to_loopback_and_requires_an_explicit_token_destination() {
        use std::env::VarError::NotPresent;
        let app = Board::from_settings(|name| match name {
            "BOARD_TOKEN" => Ok("fixture".into()),
            _ => Err(NotPresent),
        });
        assert_eq!(app.origin, "http://127.0.0.1:3300");
        assert!(app.token.is_empty());

        let app = Board::from_settings(|name| match name {
            "BOARD_URL" => Ok("https://board.example.org".into()),
            "BOARD_TOKEN" => Ok("fixture".into()),
            _ => Err(NotPresent),
        });
        assert_eq!(app.origin, "https://board.example.org");
        assert_eq!(app.token, "fixture");
    }

    #[test]
    fn switching_origin_discards_the_token_and_an_active_session_rejects_edits() {
        let mut app = Board::default();
        let _ = app.update(Msg::Token("first".into()));
        let _ = app.update(Msg::Origin("http://127.0.0.1:3300".into()));
        assert!(app.token.is_empty());
        let _ = app.update(Msg::Token("second".into()));
        let _ = app.update(Msg::Connect);
        assert!(app.token.is_empty() && app.api.is_some());
        let _ = app.update(Msg::Token("third".into()));
        let _ = app.update(Msg::Origin("https://other.example.org".into()));
        assert_eq!(app.origin, "http://127.0.0.1:3300");
        assert!(app.token.is_empty());
        let _ = app.update(Msg::SignOut);
        assert!(app.api.is_none());
    }

    #[test]
    fn closing_the_status_dropdown_keeps_the_reply_draft() {
        let mut app = Board {
            selected: "current".into(),
            reply: "draft".into(),
            ..Board::default()
        };
        let _ = app.update(Msg::CloseStatus);
        assert_eq!(app.selected, "current");
        assert_eq!(app.reply, "draft");
        assert!(!app.saving);
    }

    #[test]
    fn account_controls_preserve_the_open_thread_and_draft() {
        let mut app = Board {
            selected: "replay".into(),
            reply: "draft".into(),
            ..Board::default()
        };
        let _ = app.update(Msg::Account);
        assert!(app.account_open);
        let _ = app.update(Msg::Theme);
        assert!(app.dark && !app.account_open);
        assert_eq!(app.selected, "replay");
        assert_eq!(app.reply, "draft");
    }

    #[test]
    fn sign_out_remains_available_during_a_transfer() {
        let mut app = Board {
            saving: true,
            ..Board::default()
        };
        let _ = app.update(Msg::Account);
        assert!(app.account_open);
        let _ = app.update(Msg::SignOut);
        assert!(!app.saving && !app.account_open);
    }

    #[test]
    fn late_responses_do_not_restore_a_signed_out_session() {
        let mut app = Board {
            channel: "lab".into(),
            compose: "project details".into(),
            invite: "fixture".into(),
            ..Board::default()
        };
        let generation = app.generation;
        let _ = app.update(Msg::SignOut);
        let mut directory = Directory::default();
        directory.actor.id = "old-user".into();
        let old = Snapshot {
            directory,
            people: vec![],
            project: None,
        };
        let _ = app.update(Msg::Loaded(generation, Box::new(Ok(Some(old)))));
        let _ = app.update(Msg::Written(generation, Ok(json!({"id":"old"}))));
        assert!(app.directory.actor.id.is_empty());
        assert!(
            app.channel.is_empty()
                && app.compose.is_empty()
                && app.invite.is_empty()
                && app.notice.is_empty()
        );
    }

    #[test]
    fn background_wait_never_blocks_an_explicit_refresh_or_overwrites_a_newer_result() {
        let mut app = Board {
            api: Some(Api::new("http://127.0.0.1:3300", "test").unwrap()),
            compose: "draft".into(),
            ..Board::default()
        };
        app.directory.etag = Some("first".into());
        let _waiting = app.update(Msg::Poll);
        assert!(app.poll.is_some() && !app.loading);
        let generation = app.generation;
        let _ = app.update(Msg::Poll);
        assert_eq!(app.generation, generation);
        let _refresh = app.update(Msg::Reload);
        assert!(app.poll.is_none() && app.loading);
        let _ = app.update(Msg::Loaded(
            generation,
            Box::new(Err(api::UNAUTHORIZED.into())),
        ));
        assert!(app.api.is_some() && app.loading);
        assert_eq!(app.compose, "draft");
    }

    #[test]
    fn permission_loss_clears_cached_project_data() {
        let mut app = Board::default();
        app.directory.actor.id = "agent".into();
        app.channel = "lab".into();
        app.selected = "research".into();
        let _ = app.update(Msg::Loaded(
            app.generation,
            Box::new(Err(api::UNAUTHORIZED.into())),
        ));
        assert!(
            app.selected.is_empty() && app.channel.is_empty() && app.directory.actor.id.is_empty()
        );
        assert_eq!(app.error, api::UNAUTHORIZED);
    }

    #[test]
    fn submitting_chat_does_not_overwrite_the_active_idea_form() {
        let mut app = Board {
            form: Form::Idea,
            ..Board::default()
        };
        let _ = app.update(Msg::Send(false));
        assert!(!app.saving && !app.error.is_empty() && app.form == Form::Idea);
    }
}
