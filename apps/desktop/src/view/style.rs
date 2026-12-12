use iced::{
    Border, Color, Theme, color,
    widget::{button, container, rule, text, text_input},
};

fn tone(theme: &Theme, light: Color, dark: Color) -> Color {
    if theme.extended_palette().is_dark {
        dark
    } else {
        light
    }
}

pub(super) fn muted(theme: &Theme) -> text::Style {
    text::Style {
        color: Some(tone(theme, color!(0x606060), color!(0xbdbdbd))),
    }
}

// Repaint the full history when tiny-skia replaces a scrolled list or switches tabs.
pub(super) fn paper(theme: &Theme) -> container::Style {
    container::background(theme.palette().background)
}

pub(super) fn rail(theme: &Theme) -> container::Style {
    container::background(tone(theme, color!(0xf2f2f2), color!(0x181818)))
}

pub(super) fn line(theme: &Theme) -> Color {
    tone(theme, color!(0xd1d1d1), color!(0x494949))
}

pub(super) fn divider(theme: &Theme) -> rule::Style {
    rule::Style {
        color: tone(theme, color!(0xbfbfbf), color!(0x606060)),
        ..rule::default(theme)
    }
}

pub(super) fn panel(theme: &Theme) -> container::Style {
    container::background(theme.palette().background)
        .border(Border::default().width(1).color(line(theme)).rounded(9))
}

// A shallow second surface clips correctly on partial tiny-skia repaints.
pub(super) fn raised<'a>(content: impl Into<super::El<'a>>) -> super::El<'a> {
    container(content)
        .padding(iced::padding::bottom(2))
        .style(|theme: &Theme| {
            container::background(
                Color::BLACK.scale_alpha(if theme.extended_palette().is_dark {
                    0.23
                } else {
                    0.07
                }),
            )
            .border(Border::default().rounded(9))
        })
        .into()
}

#[derive(Clone, Copy)]
pub(super) enum Button {
    Primary,
    Outlined,
    Ghost,
}

impl Button {
    pub(super) fn style(self) -> impl Fn(&Theme, button::Status) -> button::Style {
        move |theme, status| {
            let p = theme.palette();
            let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
            let soft = tone(theme, color!(0xe5e5e5), color!(0x393939));
            let mut style = button::Style {
                text_color: p.text,
                border: Border::default().rounded(6),
                ..Default::default()
            };
            match self {
                Self::Primary => {
                    style.text_color = p.background;
                    style.background = Some(
                        if hover {
                            tone(theme, color!(0x363636), color!(0xcdcdcd))
                        } else {
                            p.text
                        }
                        .into(),
                    );
                }
                Self::Outlined => {
                    style.background = Some(if hover { soft } else { p.background }.into());
                    style.border = style.border.width(1).color(line(theme));
                }
                Self::Ghost if hover => style.background = Some(soft.into()),
                Self::Ghost => {}
            }
            if status == button::Status::Disabled {
                style.background = Some(tone(theme, color!(0x9c9c9c), color!(0x858585)).into());
            }
            style
        }
    }
}

pub(super) fn input(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let mut style = text_input::default(theme, status);
    style.border = style.border.rounded(7);
    style.selection = theme.palette().text.scale_alpha(0.24);
    style.placeholder = muted(theme).color.unwrap_or(theme.palette().text);
    style
}
