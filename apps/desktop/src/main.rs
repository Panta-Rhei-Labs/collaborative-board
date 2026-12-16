#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod agents;
use agents::AgentPage;
mod graph;
mod icons;
mod sign_in;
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
    Origin(String),
    Token(String),
    Email(String),
    Password(String),
    Name(String),
    Invitation(String),
    ToggleSignup,
    ToggleInvitation,
    TogglePassword,
    GitHubEnabled(api::Result<bool>),
    GitHub,
    BrowserReturned(u64, Box<api::Result<api::PendingLogin>>),
    ConfirmSocial,
    CancelSocial,
    Connect,
    Connected(u64, Box<api::Result<Api>>),
    SignedOut(u64, api::Result<()>),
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
    Open(Form),
    Field(usize, String),
    Submit,
    CloseStatus,
    Status(String),
    Compose(String),
    Reply(String),
    Send(bool),
    Upload(Option<String>, Option<String>),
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
    origin: String,
    token: String,
    provider: Option<api::Result<api::Supabase>>,
    login: api::Login,
    show_password: bool,
    show_invitation: bool,
    github_enabled: Option<api::Result<bool>>,
    browser_task: Option<iced::task::Handle>,
    pending_login: Option<api::PendingLogin>,
    invitation_email: Option<String>,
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

// Never mix a self-hosted URL or token with the release's sign-in provider.
fn use_bundled_settings(is_set: impl Fn(&str) -> bool) -> bool {
    ![
        "BOARD_URL",
        "BOARD_TOKEN",
        "BOARD_SUPABASE_URL",
        "BOARD_SUPABASE_PUBLISHABLE_KEY",
    ]
    .into_iter()
    .any(is_set)
}

impl Board {
    fn boot() -> (Self, Task<Msg>) {
        let bundled = use_bundled_settings(|name| std::env::var_os(name).is_some());
        let setting = |name: &str, default: Option<&str>| {
            if bundled {
                default
                    .map(String::from)
                    .ok_or(std::env::VarError::NotPresent)
            } else {
                std::env::var(name)
            }
        };
        let origin = setting("BOARD_URL", option_env!("BOARD_RELEASE_URL"));
        let provider = match (
            setting(
                "BOARD_SUPABASE_URL",
                option_env!("BOARD_RELEASE_SUPABASE_URL"),
            ),
            setting(
                "BOARD_SUPABASE_PUBLISHABLE_KEY",
                option_env!("BOARD_RELEASE_PUBLISHABLE_KEY"),
            ),
        ) {
            (Err(std::env::VarError::NotPresent), Err(std::env::VarError::NotPresent)) => None,
            (Ok(url), Ok(key)) => Some(match &origin {
                Ok(board) => api::Supabase::new(board, &url, key),
                Err(_) => Err("Configure BOARD_URL for Supabase sign-in.".into()),
            }),
            _ => Some(Err("Set both the Supabase URL and publishable key.".into())),
        };
        let origin = origin.unwrap_or_else(|_| "http://127.0.0.1:3000".into());
        let token = if provider.is_none() {
            std::env::var("BOARD_TOKEN").unwrap_or_default()
        } else {
            String::new()
        };
        let mut app = Self {
            origin,
            provider,
            token,
            ..Default::default()
        };
        let task = if let Some(Ok(auth)) = app.provider.clone() {
            Task::perform(
                async move { auth.github_enabled().await },
                Msg::GitHubEnabled,
            )
        } else if app.token.is_empty() {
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
        let mut method = Method::POST;
        let channel = format!("channels/{}", self.channel);
        let idea = format!("ideas/{}", self.selected);
        let [a, b, c] = self.fields.clone();
        let (path, payload) = match msg {
            Msg::Submit => match self.form {
                Form::None => return Task::none(),
                Form::DeleteProject => {
                    if !self.can_delete_project() {
                        return Task::none();
                    }
                    method = Method::DELETE;
                    (
                        channel,
                        json!({"confirm_name":a,"expected_cursor":self.form_revision}),
                    )
                }
                Form::Channel => ("channels".into(), json!({"name":a,"context":b})),
                Form::Invite => ("principals".into(), json!({"name":a,"role":"member"})),
                Form::Revoke => {
                    method = Method::DELETE;
                    (format!("principals/{a}"), json!({}))
                }
                Form::Idea | Form::Child => {
                    let mut payload = json!({"title":a,"hypothesis":b});
                    if self.form == Form::Child {
                        payload["links"] =
                            json!([{"relation":"derived_from","object_id":self.selected}])
                    }
                    (format!("{channel}/ideas"), payload)
                }
                Form::Experiment => (
                    format!("{idea}/experiments"),
                    json!({"summary":a,"outcome":b,"metrics":[]}),
                ),
                Form::Link => (format!("{idea}/links"), json!({"object_id":a,"relation":b})),
                Form::Handoff => {
                    let Some(detail) = self.project.detail.as_ref() else {
                        return Task::none();
                    };
                    let mut sources = vec![detail.id.clone()];
                    if let Some(last) = detail.experiments.last() {
                        sources.push(last.id.clone())
                    }
                    (
                        format!("{idea}/handoffs"),
                        json!({"recipient_id":a,"question":b,"next_action":c,"expected_revision":self.form_revision,"source_ids":sources}),
                    )
                }
            },
            Msg::Status(status) => {
                let Some(detail) = self.project.detail.as_ref() else {
                    return Task::none();
                };
                method = Method::PATCH;
                (
                    idea,
                    json!({"status":status,"expected_revision":detail.revision}),
                )
            }
            Msg::Send(thread) => {
                let mut payload = json!({"body":if thread{&self.reply}else{&self.compose}});
                if thread {
                    payload["idea_id"] = json!(self.selected);
                }
                (format!("{channel}/messages"), payload)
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
        self.save(async move { api.write(method, &path, payload).await })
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
        if let Some(provider) = &self.provider {
            let Ok(provider) = provider else {
                return Task::none();
            };
            if self.login.email.trim().is_empty() || self.login.password.is_empty() {
                self.error = "Enter your email and password.".into();
                return Task::none();
            }
            let email = self.login.email.trim();
            if self
                .invitation_email
                .as_deref()
                .is_some_and(|bound| bound != email)
            {
                self.error =
                    "Email changed. Clear the invitation or enter it again for this account."
                        .into();
                return Task::none();
            }
            if let Err(error) = self.validate_workspace() {
                self.error = error.into();
                return Task::none();
            }
            if self.login.create && self.login.password.chars().count() < 10 {
                self.error = "Use at least 10 characters for your password.".into();
                return Task::none();
            }
            self.loading = true;
            self.error.clear();
            self.generation += 1;
            let generation = self.generation;
            self.show_password = false;
            // Keep the invitation for a retry so a failed claim cannot silently
            // turn into a personal workspace on the next sign-in.
            self.invitation_email = (!self.login.invitation.is_empty()).then(|| email.to_owned());
            let login = api::Login {
                create: self.login.create,
                email: self.login.email.clone(),
                password: std::mem::take(&mut self.login.password),
                invitation: self.login.invitation.clone(),
                name: std::mem::take(&mut self.login.name),
            };
            return Task::perform(provider.clone().connect(login), move |r| {
                Msg::Connected(generation, Box::new(r))
            });
        }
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
        if (self.loading || self.pending_login.is_some() || self.api.is_some())
            && matches!(
                msg,
                Msg::Connect
                    | Msg::Origin(_)
                    | Msg::Token(_)
                    | Msg::Email(_)
                    | Msg::Password(_)
                    | Msg::Name(_)
                    | Msg::Invitation(_)
                    | Msg::ToggleSignup
                    | Msg::ToggleInvitation
                    | Msg::TogglePassword
                    | Msg::GitHub
            )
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
            Msg::CloseStatus => {}
            Msg::Account => self.account_open = !self.account_open,
            Msg::Origin(_) | Msg::Token(_) if self.provider.is_some() => {}
            Msg::Origin(value) => {
                self.origin = value;
                self.token.clear();
            }
            Msg::Token(value) => self.token = value,
            Msg::Email(value) => self.login.email = value,
            Msg::Password(value) => self.login.password = value,
            Msg::TogglePassword => self.show_password = !self.show_password,
            Msg::ToggleInvitation => {
                self.show_invitation = !self.show_invitation;
                if !self.show_invitation {
                    self.login.invitation.clear();
                    self.invitation_email = None;
                }
                self.error.clear();
            }
            Msg::GitHubEnabled(github_enabled) => self.github_enabled = Some(github_enabled),
            Msg::GitHub => return self.start_github(),
            Msg::BrowserReturned(generation, result) => {
                return self.browser_returned(generation, *result);
            }
            Msg::ConfirmSocial => return self.finish_social(),
            Msg::CancelSocial => return self.cancel_social(),
            Msg::Invitation(value) => {
                if value.trim() != self.login.invitation.trim() {
                    self.invitation_email = None;
                }
                self.login.invitation = value;
            }
            Msg::Name(value) => self.login.name = value,
            Msg::ToggleSignup => {
                self.login.create = !self.login.create;
                self.show_password = false;
                self.login.name.clear();
                self.error.clear();
            }
            Msg::Connect => return self.connect(),
            Msg::Connected(generation, result) if generation == self.generation => {
                self.loading = false;
                self.login.create = false;
                match *result {
                    Ok(api) => {
                        self.login = api::Login::default();
                        self.show_invitation = false;
                        self.invitation_email = None;
                        self.api = Some(api);
                        return self.reload(false);
                    }
                    Err(error) => self.error = error,
                }
            }
            Msg::SignOut => {
                let api = self.api.take();
                let generation = self.generation + 1;
                *self = Self {
                    origin: self.origin.clone(),
                    agent_epoch: self.agent_epoch + 1,
                    provider: self.provider.clone(),
                    github_enabled: std::mem::take(&mut self.github_enabled),
                    generation,
                    dark: self.dark,
                    ..Default::default()
                };
                if let Some(api) = api
                    && self.provider.is_some()
                {
                    return Task::perform(api.logout(), move |r| Msg::SignedOut(generation, r));
                }
            }
            Msg::SignedOut(generation, Err(error))
                if generation == self.generation && self.error.is_empty() =>
            {
                self.error = error
            }
            Msg::Connected(..) | Msg::SignedOut(..) => {}
            Msg::Theme => self.dark = !self.dark,
            Msg::Reload => return self.reload(false),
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
                if result.is_ok()
                    && matches!(
                        self.error.as_str(),
                        api::OFFLINE | api::AUTH_BUSY | api::RATE_LIMITED
                    )
                {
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
                                self.reply.clear();
                                self.project.detail = None;
                                return self.reload(false);
                            }
                            _ => {}
                        }
                        if data["body"].is_string() {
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
            Msg::Tab(tab) => {
                self.leave_agents();
                self.tab = tab;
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
            Msg::ToggleOverlay => self.hide_evidence = !self.hide_evidence,
            Msg::Search(value) => self.query = value,
            Msg::Compose(value) => self.compose = value,
            Msg::Reply(value) => self.reply = value,
            Msg::Open(form) => {
                if self.tab == Tab::Agents && form != Form::None {
                    self.leave_agents();
                    self.tab = Tab::Chat;
                }
                if form == Form::Link {
                    self.sources = view::Sources::new(&self.project.ideas, &self.selected);
                }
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
            Msg::Submit | Msg::Status(_) | Msg::Send(_) | Msg::Upload(..) | Msg::Download(_) => {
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
                    Escape if self.browser_task.is_some() || self.pending_login.is_some() => {
                        return self.cancel_social();
                    }
                    _ if self.directory.actor.id.is_empty() => {}
                    Escape if self.form != Form::None => self.form = Form::None,
                    Escape if self.tab == crate::Tab::Agents => {
                        return self.show_agents(AgentPage::Directory);
                    }
                    _ if self.tab == crate::Tab::Agents => {}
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
    fn runtime_overrides_replace_the_entire_hosted_profile() {
        assert!(use_bundled_settings(|_| false));
        for name in [
            "BOARD_URL",
            "BOARD_TOKEN",
            "BOARD_SUPABASE_URL",
            "BOARD_SUPABASE_PUBLISHABLE_KEY",
        ] {
            assert!(!use_bundled_settings(|key| key == name));
        }
    }

    #[test]
    fn failed_invite_keeps_the_claim_available_on_sign_in() {
        let origin = "http://127.0.0.1:3300";
        let mut app = Board {
            origin: origin.into(),
            provider: Some(api::Supabase::new(
                origin,
                "http://127.0.0.1:54321",
                "sb_publishable_fixture".into(),
            )),
            ..Board::default()
        };
        let _ = app.update(Msg::Origin("https://example.org".into()));
        let _ = app.update(Msg::Token("fixture".into()));
        assert_eq!(app.origin, origin);
        assert!(app.token.is_empty());
        let _ = app.update(Msg::ToggleSignup);
        let _ = app.update(Msg::Email("test@example.org".into()));
        let _ = app.update(Msg::ToggleInvitation);
        let _ = app.update(Msg::Invitation("invite".into()));
        let _ = app.update(Msg::Password("short".into()));
        let _ = app.update(Msg::Connect);
        assert!(!app.loading);
        let _ = app.update(Msg::Password("fixture password".into()));
        let _ = app.update(Msg::Connect);
        assert!(app.loading && app.login.password.is_empty());
        let generation = app.generation;
        let _ = app.update(Msg::Connected(
            generation,
            Box::new(Err("Claim denied".into())),
        ));
        assert!(!app.loading && !app.login.create);
        assert_eq!(app.login.email, "test@example.org");
        assert_eq!(app.login.invitation, "invite");
        let _ = app.update(Msg::Email("different@example.org".into()));
        let _ = app.update(Msg::Password("fixture password".into()));
        let _ = app.update(Msg::Connect);
        assert!(!app.loading && app.error.contains("Email changed"));
        let _ = app.update(Msg::Invitation("   ".into()));
        let _ = app.update(Msg::Connect);
        assert!(!app.loading && app.error.contains("invitation"));
        let _ = app.update(Msg::ToggleInvitation);
        let _ = app.update(Msg::Connect);
        assert!(app.loading);
        let _ = app.update(Msg::SignOut);
        let _ = app.update(Msg::Connected(
            generation,
            Box::new(Api::new(origin, "stale")),
        ));
        assert!(app.api.is_none() && app.provider.is_some());
        assert!(app.login.email.is_empty() && app.login.invitation.is_empty());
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
