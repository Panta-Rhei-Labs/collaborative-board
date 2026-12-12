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

pub(super) fn inset(theme: &Theme) -> container::Style {
    container::background(tone(theme, color!(0xededed), color!(0x151515)))
        .border(Border::default().rounded(9))
}

#[derive(Clone, Copy)]
pub(super) enum Button {
    Primary,
    Outlined,
    Selected,
    Ghost,
}

impl Button {
    pub(super) fn style(self) -> impl Fn(&Theme, button::Status) -> button::Style {
        use button::Status::*;
        move |theme, status| {
            let p = theme.palette();
            let edge = Border::default().rounded(8).width(1).color(line(theme));
            let mut style = button::Style {
                text_color: p.text,
                border: edge,
                ..Default::default()
            };
            if status == Disabled {
                style.text_color = tone(theme, color!(0x595959), color!(0xbdbdbd));
                return style.with_background(tone(theme, color!(0xeaeaea), color!(0x383838)));
            }
            let hover = tone(theme, color!(0xf0f0f0), color!(0x393939));
            let pressed = tone(theme, color!(0xe2e2e2), color!(0x484848));
            let fill = match self {
                Self::Primary => {
                    style.text_color = p.background;
                    style.border.width = 0.;
                    match status {
                        Hovered => tone(theme, color!(0x363636), color!(0xd8d8d8)),
                        Pressed => tone(theme, color!(0x505050), color!(0xc5c5c5)),
                        _ => p.text,
                    }
                }
                Self::Ghost => {
                    style.border.width = 0.;
                    match status {
                        Hovered => hover,
                        Pressed => pressed,
                        _ => return style,
                    }
                }
                Self::Outlined | Self::Selected => {
                    if matches!(self, Self::Selected) {
                        style.border.color = p.text;
                    } else if status != Active {
                        style.border.color = tone(theme, color!(0xababab), color!(0x777777));
                    }
                    match status {
                        Hovered => hover,
                        Pressed => pressed,
                        _ => tone(theme, Color::WHITE, color!(0x2b2b2b)),
                    }
                }
            };
            style.with_background(fill)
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

#[cfg(test)]
mod tests {
    use super::*;
    use button::Status::{Active, Disabled, Hovered, Pressed};

    #[test]
    fn actions_keep_visible_boundaries_and_feedback_in_both_themes() {
        for theme in [Theme::Light, Theme::Dark] {
            let secondary = Button::Outlined.style();
            let idle = secondary(&theme, Active);
            assert!(idle.border.width > 0.);
            assert_ne!(
                idle.border.color,
                Button::Selected.style()(&theme, Active).border.color
            );
            assert_eq!(Button::Ghost.style()(&theme, Active).background, None);
            for role in [Button::Primary, Button::Outlined] {
                let style = role.style();
                let fill = |state| style(&theme, state).background;
                assert_ne!(fill(Active), fill(Hovered));
                assert_ne!(fill(Hovered), fill(Pressed));
                assert_ne!(fill(Active), fill(Disabled));
            }
        }
    }
}
