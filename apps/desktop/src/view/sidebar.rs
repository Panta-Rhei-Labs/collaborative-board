use super::column;
use super::*;
use iced::widget::{
    mouse_area, opaque,
    scrollable::{Direction, Scrollbar},
    stack,
};

const WIDTH: u32 = 204;

impl Board {
    pub(super) fn sidebar(&self) -> El<'_> {
        let section = |name| container(label(name)).padding([4, 8]);
        let mut list = column![section("PROJECTS")].spacing(4).padding(3);
        for channel in &self.directory.items {
            let active = self.channel == channel.id;
            let item = row![
                text("#").font(Font::MONOSPACE).size(16),
                text(clip(&channel.name, 20))
                    .wrapping(text::Wrapping::WordOrGlyph)
                    .size(14)
                    .font(if active { BOLD } else { Font::DEFAULT })
            ]
            .align_y(Vertical::Center)
            .spacing(9);
            let channel = button(item)
                .on_press(Msg::Channel(channel.id.clone()))
                .padding([7, 9])
                .width(Fill);
            list = if active {
                list.push(style::raised(channel.style(Button::Outlined.style())))
            } else {
                list.push(channel.style(Button::Ghost.style()))
            };
        }
        let owner = self.directory.actor.role == "owner";
        if owner {
            list = list.push(tool(Icon::Plus, "New channel", Msg::Open(Form::Channel)).width(Fill));
        }
        list = list
            .push(space().height(13))
            .push(section("PEOPLE & AGENTS"));
        for person in self
            .people
            .iter()
            .filter(|p| p.channel_id.as_ref().is_none_or(|c| c == &self.channel))
        {
            list = list.push(
                row![
                    avatar(&person.role, 22.),
                    text(clip(&person.name, 19))
                        .wrapping(text::Wrapping::WordOrGlyph)
                        .size(14)
                ]
                .align_y(Vertical::Center)
                .spacing(9)
                .padding([6, 8]),
            );
        }
        if owner && self.project.channel.is_some() {
            list = list.push(tool(Icon::Invite, "Invite", Msg::Open(Form::Invite)).width(Fill));
        }
        let status = if self.saving {
            "Saving…"
        } else if !self.error.is_empty() {
            "Attention"
        } else if self.loading {
            "Syncing…"
        } else if !self.notice.is_empty() {
            self.notice.as_str()
        } else {
            "Connected"
        };
        let actor = &self.directory.actor;
        let profile = button(
            row![
                avatar(&actor.role, 32.),
                column![
                    text(clip(&actor.name, 15))
                        .wrapping(text::Wrapping::WordOrGlyph)
                        .font(BOLD)
                        .size(14),
                    text(format!("●  {status}")).style(style::muted).size(12)
                ]
                .spacing(2)
                .width(Fill),
                icon(Icon::Account)
            ]
            .align_y(Vertical::Center)
            .spacing(9),
        )
        .padding(7)
        .width(Fill)
        .style(Button::Ghost.style())
        .on_press(Msg::Account);

        let rail = column![
            column![
                canvas(Meadow::Banner).width(Fill).height(51),
                container(text("Collaboration Board").font(SERIF).size(15)).center_x(Fill)
            ]
            .spacing(9)
            .padding([4, 3]),
            scrollable(list)
                .direction(Direction::Vertical(
                    Scrollbar::new().width(5).scroller_width(4).spacing(0)
                ))
                .height(Fill),
            column![rule::horizontal(1), profile].spacing(8)
        ]
        .spacing(17)
        .padding(10)
        .height(Fill)
        .width(WIDTH);
        container(rail).style(style::rail).into()
    }

    pub(super) fn with_account<'a>(&self, body: El<'a>) -> El<'a> {
        let mut layers = stack![body];
        if self.account_open {
            let mut menu = column![
                tool(
                    Icon::Theme,
                    if self.dark {
                        "Light theme"
                    } else {
                        "Dark theme"
                    },
                    Msg::Theme
                )
                .style(Button::Ghost.style())
                .width(Fill)
            ]
            .spacing(4);
            if self.directory.actor.role == "owner" && self.project.channel.is_some() {
                menu = menu.push(
                    tool(Icon::Revoke, "Revoke access", Msg::Open(Form::Revoke))
                        .style(Button::Ghost.style())
                        .width(Fill),
                );
            }
            let menu = menu.push(rule::horizontal(1)).push(
                tool(Icon::SignOut, "Sign out", Msg::SignOut)
                    .style(Button::Ghost.style())
                    .width(Fill),
            );
            let popover = container(menu)
                .width(WIDTH - 20)
                .padding(6)
                .style(style::panel);
            layers = layers
                .push(mouse_area(space().width(Fill).height(Fill)).on_press(Msg::Account))
                .push(
                    container(opaque(style::raised(popover)))
                        .padding(iced::padding::left(10).bottom(68))
                        .align_bottom(Fill),
                );
        }
        layers.into()
    }
}
