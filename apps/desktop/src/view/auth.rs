use super::{BOLD, Button, El, Icon, SERIF, style, tool};
use crate::{Board, Msg};
use iced::{
    Fill,
    Length::FillPortion,
    Point, Theme,
    alignment::Vertical,
    widget::{
        button, canvas, column, container, responsive, row, rule, scrollable, space, stack, text,
        text_input,
    },
};

impl Board {
    pub(super) fn login(&self) -> El<'_> {
        responsive(move |size| {
            let compact = size.height < 730.;
            let hero_width = size.width * 0.46;
            let inset = (hero_width * 0.10).min(76.);
            let brand = column![
                text("PANTA RHEI LABS").size(14).font(iced::Font::MONOSPACE),
                text("Collaboration\nBoard")
                    .size((hero_width * 0.097).min(size.height * 0.076).min(66.))
                    .line_height(1.04)
                    .font(SERIF)
            ]
            .spacing(16)
            .padding(iced::padding::left(inset).top((size.height * 0.10).min(104.)));
            let scene = stack![canvas(super::Meadow::Cover).width(Fill).height(Fill), brand]
                .width(FillPortion(46))
                .height(Fill);
            let form = container(scrollable(self.login_panel(compact)).width(428))
                .center_y(Fill)
                .center_x(FillPortion(54));
            row![scene, rule::vertical(1).style(style::divider), form].into()
        })
        .into()
    }

    fn login_panel(&self, compact: bool) -> El<'_> {
        let heading = if self.pending_login.is_some() {
            "Confirm account"
        } else if self.browser_task.is_some() {
            "Browser sign-in"
        } else if self.loading {
            "Connecting…"
        } else if matches!(self.provider, Some(Err(_))) {
            "Check your setup"
        } else if self.login.create {
            "Create account"
        } else {
            "Sign in"
        };
        let mut panel = column![
            row![
                text(heading)
                    .font(SERIF)
                    .size(if compact { 28 } else { 32 }),
                space().width(Fill),
                tool(
                    Icon::Theme,
                    if self.dark { "Light" } else { "Dark" },
                    Msg::Theme
                )
                .style(Button::Outlined.style()),
            ]
            .align_y(Vertical::Center)
        ]
        .width(Fill)
        .padding([if compact { 9 } else { 16 }, 20])
        .spacing(if compact { 7 } else { 18 });
        if !self.error.is_empty() {
            panel = panel.push(
                container(text(&self.error).size(14))
                    .width(Fill)
                    .padding(10)
                    .style(style::panel),
            );
        }

        if let Some(pending) = &self.pending_login {
            return panel
                .push(text(
                    "Use your invitation to join the team with this account?",
                ))
                .push(text(pending.email()).font(BOLD))
                .push(primary("Join workspace", Msg::ConfirmSocial))
                .push(cancel())
                .into();
        }
        if self.browser_task.is_some() {
            return panel
                .push(text("Finish signing in with GitHub in your browser."))
                .push(cancel())
                .into();
        }

        if self.loading {
            return panel
                .push(text("Opening your workspace…").style(style::muted))
                .into();
        }
        let field = |hint: &str, value: &str, msg: fn(String) -> Msg| {
            text_input(hint, value)
                .on_input(msg)
                .on_submit(Msg::Connect)
                .padding([if compact { 7 } else { 11 }, 12])
                .size(15)
                .style(style::input)
        };
        match &self.provider {
            Some(Err(error)) => return panel.push(text(error).size(15)).into(),
            None => {
                return panel
                    .push(
                        text("Use your personal access token to open a standalone workspace.")
                            .size(15)
                            .style(style::muted),
                    )
                    .push(
                        column![
                            caption("Server address"),
                            field("https://board.example.org", &self.origin, Msg::Origin)
                        ]
                        .spacing(6),
                    )
                    .push(
                        column![
                            caption("Access token"),
                            field("Member or owner token", &self.token, Msg::Token).secure(true)
                        ]
                        .spacing(6),
                    )
                    .push(primary("Open workspace", Msg::Connect))
                    .into();
            }
            Some(Ok(_)) => {}
        }

        let login = &self.login;
        let separator = || rule::horizontal(1).style(style::divider);
        panel = panel
            .push(self.github_button(compact))
            .push(
                row![
                    separator(),
                    text("or use email").size(13).style(style::muted),
                    separator()
                ]
                .spacing(12)
                .align_y(Vertical::Center),
            )
            .push(
                column![
                    caption("Email address"),
                    field("you@example.com", &login.email, Msg::Email)
                ]
                .spacing(5),
            )
            .push(
                column![
                    row![
                        caption("Password"),
                        space().width(Fill),
                        link(
                            if self.show_password { "Hide" } else { "Show" },
                            Msg::TogglePassword
                        )
                    ]
                    .align_y(Vertical::Center),
                    field(
                        if login.create {
                            "At least 10 characters"
                        } else {
                            "Enter your password"
                        },
                        &login.password,
                        Msg::Password
                    )
                    .secure(!self.show_password)
                ]
                .spacing(5),
            );

        if login.create {
            panel = panel.push(
                column![
                    caption("Display name (optional)"),
                    field("Your name", &login.name, Msg::Name)
                ]
                .spacing(5),
            );
        }
        let invitation: El<'_> = if self.show_invitation {
            column![
                row![
                    caption("Team invitation"),
                    space().width(Fill),
                    link("Remove invitation", Msg::ToggleInvitation)
                ]
                .align_y(Vertical::Center),
                field(
                    "Paste the invitation code",
                    &login.invitation,
                    Msg::Invitation
                )
                .secure(true)
            ]
            .spacing(5)
            .into()
        } else {
            tool(Icon::Plus, "Use a team invitation", Msg::ToggleInvitation)
                .padding([4, 0])
                .into()
        };
        panel = panel.push(
            column![
                invitation,
                text("First sign-in creates a workspace unless you use an invitation.")
                    .size(12)
                    .style(style::muted)
            ]
            .spacing(4),
        );
        let (prompt, action) = if login.create {
            ("Already have an account?", "Sign in")
        } else {
            ("New to Collaboration Board?", "Create account")
        };
        panel
            .push(primary(heading, Msg::Connect))
            .push(
                container(
                    row![
                        text(prompt).size(14).style(style::muted),
                        link(action, Msg::ToggleSignup)
                    ]
                    .spacing(4)
                    .align_y(Vertical::Center),
                )
                .center_x(Fill),
            )
            .into()
    }

    fn github_button(&self, compact: bool) -> El<'_> {
        let mut content = row![
            canvas(GitHubMark).width(20).height(20),
            text("Continue with GitHub").font(BOLD).size(15),
        ]
        .align_y(Vertical::Center)
        .spacing(10);
        let status = match &self.github_enabled {
            None => Some("Checking…"),
            Some(Err(_)) => Some("Retry connection"),
            Some(Ok(false)) => Some("Setup needed"),
            Some(Ok(_)) => None,
        };
        if let Some(status) = status {
            content = content.push(text(status).size(12).style(style::muted));
        }
        style::raised(
            button(container(content).center_x(Fill))
                .style(Button::Outlined.style())
                .width(Fill)
                .padding(if compact { 7 } else { 11 })
                .on_press_maybe(self.github_enabled.is_some().then_some(Msg::GitHub)),
        )
    }
}

fn caption(name: &str) -> text::Text<'_> {
    text(name).font(BOLD).size(14)
}

fn primary(label: &'static str, msg: Msg) -> El<'static> {
    button(container(text(label).size(15).font(BOLD)).center_x(Fill))
        .padding(12)
        .width(Fill)
        .style(Button::Primary.style())
        .on_press(msg)
        .into()
}

fn link(label: &'static str, msg: Msg) -> El<'static> {
    button(text(label).size(14).font(BOLD))
        .padding([2, 4])
        .style(Button::Ghost.style())
        .on_press(msg)
        .into()
}

fn cancel() -> El<'static> {
    button(container(text("Cancel").size(15)).center_x(Fill))
        .width(Fill)
        .padding(10)
        .style(Button::Outlined.style())
        .on_press(Msg::CancelSocial)
        .into()
}

struct GitHubMark;

impl canvas::Program<Msg> for GitHubMark {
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
        let ink = theme.palette().text;
        let at = Point::new;
        frame.fill(
            &canvas::Path::new(|p| {
                p.move_to(at(7., 19.));
                p.bezier_curve_to(at(-3.2, 15.5), at(0., 0.7), at(10., 0.7));
                p.bezier_curve_to(at(20., 0.7), at(23.2, 15.5), at(13., 19.));
                p.line_to(at(13., 16.3));
                p.quadratic_curve_to(at(13., 15.), at(12., 14.));
                p.quadratic_curve_to(at(18., 13.4), at(15.5, 7.7));
                p.quadratic_curve_to(at(16., 6.), at(15.5, 5.));
                p.quadratic_curve_to(at(14., 5.), at(12.6, 6.2));
                p.quadratic_curve_to(at(10., 5.4), at(7.4, 6.2));
                p.quadratic_curve_to(at(6., 5.), at(4.5, 5.));
                p.quadratic_curve_to(at(4., 6.), at(4.5, 7.7));
                p.quadratic_curve_to(at(2., 13.4), at(8., 14.));
                p.line_to(at(7.2, 15.4));
                p.bezier_curve_to(at(5., 16.), at(5.6, 13.4), at(3.2, 13.9));
                p.bezier_curve_to(at(5., 14.6), at(4., 17.3), at(7., 16.8));
                p.close();
            }),
            ink,
        );
        vec![frame.into_geometry()]
    }
}
