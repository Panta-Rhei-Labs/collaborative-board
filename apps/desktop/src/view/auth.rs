use super::{BOLD, Button, El, Icon, SERIF, style, tool};
use crate::{Board, Msg, api::Social};
use iced::{
    Color, Fill,
    Length::FillPortion,
    Point, Size, Theme,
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
                text("Collaborative\nBoard")
                    .size((hero_width * 0.097).min(size.height * 0.076).min(66.))
                    .line_height(1.04)
                    .font(SERIF)
            ]
            .spacing(16)
            .padding(iced::padding::left(inset).top((size.height * 0.10).min(104.)));
            let scene = stack![canvas(Valley).width(Fill).height(Fill), brand]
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
            "Join a workspace"
        } else if self.social.is_some() {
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
        if let Some(provider) = self.social {
            let name = provider.name();
            return panel
                .push(text(format!(
                    "Finish signing in with {name} in your browser."
                )))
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

        let github = self.provider_button(Social::GitHub, compact);
        let google = self.provider_button(Social::Google, compact);
        let providers = column![github, google].spacing(if compact { 6 } else { 10 });
        let login = &self.login;
        let separator = || rule::horizontal(1).style(style::divider);
        panel = panel
            .push(providers)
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
            ("New to Collaborative Board?", "Create account")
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

    fn provider_button(&self, provider: Social, compact: bool) -> El<'_> {
        let name = provider.name();
        let mut content = row![
            canvas(ProviderMark(provider)).width(20).height(20),
            text(format!("Continue with {name}")).font(BOLD).size(15),
        ]
        .align_y(Vertical::Center)
        .spacing(10);
        let status = match &self.providers {
            None => Some("Checking…"),
            Some(Err(_)) => Some("Retry connection"),
            Some(Ok(list)) if !list.contains(&provider) => Some("Setup needed"),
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
                .on_press_maybe(self.providers.is_some().then_some(Msg::Social(provider))),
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

struct ProviderMark(Social);

impl canvas::Program<Msg> for ProviderMark {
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
        match self.0 {
            Social::Google => draw_google(&mut frame),
            Social::GitHub => frame.fill(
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
            ),
        }
        vec![frame.into_geometry()]
    }
}

// Google Identity's four paths in the original 40 px button coordinates.
// https://developers.google.com/static/identity/images/branding_guideline_sample_lt_sq_sl.svg
fn draw_google(frame: &mut canvas::Frame) {
    let at = Point::new;
    frame.translate(iced::Vector::new(-10., -10.));
    frame.fill(
        &canvas::Path::new(|p| {
            p.move_to(at(29.6, 20.2273));
            p.bezier_curve_to(
                at(29.6, 19.5182),
                at(29.5364, 18.8364),
                at(29.4182, 18.1818),
            );
            p.line_to(at(20., 18.1818));
            p.line_to(at(20., 22.05));
            p.line_to(at(25.3818, 22.05));
            p.bezier_curve_to(at(25.15, 23.3), at(24.4455, 24.3591), at(23.3864, 25.0682));
            p.line_to(at(23.3864, 27.5773));
            p.line_to(at(26.6182, 27.5773));
            p.bezier_curve_to(at(28.5091, 25.8364), at(29.6, 23.2727), at(29.6, 20.2273));
            p.close();
        }),
        iced::color!(0x4285f4),
    );
    frame.fill(
        &canvas::Path::new(|p| {
            p.move_to(at(20., 30.));
            p.bezier_curve_to(at(22.7, 30.), at(24.9636, 29.1045), at(26.6181, 27.5773));
            p.line_to(at(23.3863, 25.0682));
            p.bezier_curve_to(at(22.4909, 25.6682), at(21.3454, 26.0227), at(20., 26.0227));
            p.bezier_curve_to(
                at(17.3954, 26.0227),
                at(15.1909, 24.2636),
                at(14.4045, 21.9),
            );
            p.line_to(at(11.0636, 21.9));
            p.line_to(at(11.0636, 24.4909));
            p.bezier_curve_to(at(12.7091, 27.7591), at(16.0909, 30.), at(20., 30.));
            p.close();
        }),
        iced::color!(0x34a853),
    );
    frame.fill(
        &canvas::Path::new(|p| {
            p.move_to(at(14.4045, 21.9));
            p.bezier_curve_to(at(14.2045, 21.3), at(14.0909, 20.6591), at(14.0909, 20.));
            p.bezier_curve_to(at(14.0909, 19.3409), at(14.2045, 18.7), at(14.4045, 18.1));
            p.line_to(at(14.4045, 15.5091));
            p.line_to(at(11.0636, 15.5091));
            p.bezier_curve_to(at(10.3864, 16.8591), at(10., 18.3864), at(10., 20.));
            p.bezier_curve_to(at(10., 21.6136), at(10.3864, 23.1409), at(11.0636, 24.4909));
            p.close();
        }),
        iced::color!(0xfbbc04),
    );
    frame.fill(
        &canvas::Path::new(|p| {
            p.move_to(at(20., 13.9773));
            p.bezier_curve_to(
                at(21.4681, 13.9773),
                at(22.7863, 14.4818),
                at(23.8227, 15.4727),
            );
            p.line_to(at(26.6909, 12.6045));
            p.bezier_curve_to(at(24.9591, 10.9909), at(22.6954, 10.), at(20., 10.));
            p.bezier_curve_to(at(16.0909, 10.), at(12.7091, 12.2409), at(11.0636, 15.5091));
            p.line_to(at(14.4045, 18.1));
            p.bezier_curve_to(at(15.1909, 15.7364), at(17.3954, 13.9773), at(20., 13.9773));
            p.close();
        }),
        iced::color!(0xe94235),
    );
}

struct Valley;

impl canvas::Program<Msg> for Valley {
    // Keep the scene while editing a field. Canvas invalidates size changes.
    type State = (canvas::Cache, std::cell::Cell<bool>);

    fn draw(
        &self,
        (cache, previous): &Self::State,
        renderer: &iced::Renderer,
        theme: &Theme,
        bounds: iced::Rectangle,
        _: iced::mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let dark = theme.extended_palette().is_dark;
        if previous.replace(dark) != dark {
            cache.clear();
        }
        vec![cache.draw(renderer, bounds.size(), |frame| draw_valley(frame, dark))]
    }
}

fn draw_valley(frame: &mut canvas::Frame, dark: bool) {
    // Sky, highlights, sun, distant peaks, foothills, woods, banks, silhouette.
    let tones = if dark {
        [39, 103, 233, 81, 61, 43, 29, 15]
    } else {
        [240, 255, 38, 203, 160, 119, 73, 30]
    };
    let unit = (frame.width() / 184.)
        .min(frame.height() / 120.)
        .round()
        .max(1.);
    let w = (frame.width() / unit).ceil() as usize;
    let h = (frame.height() / unit).ceil() as usize;
    if w < 2 || h < 2 {
        return;
    }
    let horizon = h * 2 / 3;
    let mut pixels = vec![0u8; w * h];
    let sun_x = w * 7 / 10;
    let sun_y = h * 9 / 20;
    let radius = (w / 13).min(h / 12);
    let noise = |x: usize, y: usize| ((x * 313 + y * 797 + x * y * 53) % 127) as f32 / 127.;
    for x in 0..w {
        let u = x as f32 / w as f32;
        // Three broken ridges, falling towards the water.
        let ridge = |height: f32| (h as f32 * height) as usize;
        let far = ridge(
            0.43 + ((u - 0.24) * 2.3).sin().abs() * 0.13
                + 0.025 * (u * 21.).cos()
                + 0.01 * (u * 108.).sin()
                + 0.01 * noise(x, 53),
        );
        let middle =
            ridge(0.46 + 0.14 * (u * 3.15).sin() + 0.016 * (u * 27.).sin() + 0.008 * noise(x, 7));
        let near =
            ridge(0.51 + 0.14 * (u * 2.93).sin() + 0.018 * (u * 15.).cos() + 0.009 * noise(x, 19));
        for y in 0..horizon {
            let grain = noise(x, y);
            let pixel = if y >= near {
                5
            } else if y >= middle {
                4
            } else if y >= far {
                let snow = 0.50 + 0.022 * (u * 58.).sin() + 0.012 * grain;
                if y < ridge(snow) && grain > 0.18 {
                    1
                } else {
                    3
                }
            } else if sun_x.abs_diff(x).pow(2) + sun_y.abs_diff(y).pow(2) < radius.pow(2) {
                2
            } else if dark && y > h / 3 && grain > 0.985 && x % 3 == 0 {
                1
            } else {
                0
            };
            pixels[y * w + x] = pixel;
        }
    }
    for x in 0..w {
        for y in horizon..h {
            let v = (y - horizon) as f32 / (h - horizon) as f32;
            let drift = (noise(x / 6, y) * 19. * v) as usize;
            let reflected = pixels[(2 * horizon - y - 1) * w + (x + drift).min(w - 1)];
            let glint = sun_x.abs_diff(x) < radius / 2 + (v * noise(x / 4, y) * 26.) as usize;
            pixels[y * w + x] = if glint && noise(x / 5, y) > 0.52 {
                if dark { 2 } else { 1 }
            } else if noise(x / 8, y) > 0.85 {
                if dark { 1 } else { 3 }
            } else if reflected > 3 {
                reflected - 1
            } else if reflected == 3 {
                3
            } else {
                0
            };
        }
    }

    // Wind streaks and the stepped shorelines.
    for (x, y, len) in [
        (2, 39, 15),
        (10, 38, 12),
        (48, 45, 10),
        (79, 41, 13),
        (87, 40, 4),
    ] {
        let start = h * y / 100 * w + w * x / 100;
        pixels[start..start + w * len / 100].fill(if dark { 5 } else { 1 });
    }
    for (left, right, level, shade) in [
        (0.46, 0.78, 0.67, 6),
        (0.29, 0.88, 0.77, 7),
        (0.16, 0.59, 0.99, 7),
    ] {
        for x in 0..w {
            let u = x as f32 / w as f32;
            let distance = (left - u).max(u - right);
            if distance <= 0. {
                continue;
            }
            let base = ((h as f32 * (level - distance * distance * 0.52 + 0.015 * (u * 27.).cos()))
                as usize)
                .min(h - 1);
            let bottom = if level > 0.9 {
                h
            } else {
                (base + 2 + (distance * h as f32 * 0.4) as usize).min(h)
            };
            for y in base..bottom {
                pixels[y * w + x] = shade;
            }
            if x % 4 == 0 {
                let size = 3
                    + (distance * noise(x, 11) * h as f32 * if shade == 6 { 0.53 } else { 1.33 })
                        as usize;
                for dy in 0..size.min(base) {
                    let tier = (size - dy) % 9;
                    let span = ((size - dy) as f32 * (0.11 + 0.012 * tier as f32)) as usize;
                    let row = (base - dy) * w;
                    pixels[row + x.saturating_sub(span)..row + (x + span + 1).min(w)].fill(shade);
                }
            }
        }
    }
    if w > 100 && h > 100 {
        // A small sailboat on the lake and three birds above the ridge.
        let center = w * 42 / 100;
        let sail = if dark { 2 } else { 7 };
        let keel = h * 87 / 100;
        for y in 0..14 {
            let mast = (keel - y) * w + center;
            pixels[mast] = sail;
            if y > 1 {
                pixels[mast + 1..mast + 1 + (13 - y) * 2 / 3].fill(sail);
                pixels[mast - (13 - y) / 2..mast].fill(sail);
                pixels[mast - 1] = 0;
            }
        }
        for y in 0..3 {
            let x = (keel + y) * w + center;
            pixels[x - 10 + y..x + 11 - y].fill(sail);
        }
        for (x, y) in [(44, 35), (49, 33), (53, 37)] {
            let middle = h * y / 100 * w + w * x / 100;
            let shade = if dark { 1 } else { 6 };
            for dx in 0usize..4 {
                let origin = middle + (2 - dx.div_ceil(2)) * w;
                pixels[origin + dx] = shade;
                pixels[origin - dx] = shade;
            }
        }
    }
    for (index, gray) in tones.into_iter().enumerate() {
        let path = canvas::Path::new(|p| {
            for (y, row) in pixels.chunks_exact(w).enumerate() {
                let mut x = 0;
                while x < w {
                    let start = x;
                    let value = row[x];
                    while x < w && row[x] == value {
                        x += 1;
                    }
                    if value as usize == index {
                        p.rectangle(
                            Point::new(start as f32 * unit, y as f32 * unit),
                            Size::new((x - start) as f32 * unit, unit),
                        );
                    }
                }
            }
        });
        frame.fill(&path, Color::from_rgb8(gray, gray, gray));
    }
}
