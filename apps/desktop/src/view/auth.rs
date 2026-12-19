use super::{BOLD, Button, El, Icon, SERIF, style, tool};
use crate::{Board, Msg};
use iced::{
    Fill,
    Length::FillPortion,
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
        let heading = if self.loading {
            "Connecting…"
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
                ),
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
        panel
            .push(
                text("Enter the board address and your owner or member token.")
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
            .into()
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
