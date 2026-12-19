//! Application icon and monochrome controls, independent of system fonts.
use crate::Msg;
use iced::{
    Color, Element, Point, Rectangle, Renderer, Size, Theme, Vector, mouse,
    widget::canvas::{self, Frame, LineCap, LineJoin, Path, Stroke, path::Builder},
};

pub(crate) fn window_icon() -> Option<iced::window::Icon> {
    let png = include_bytes!("../assets/collaboration-board.png");
    let mut reader = png::Decoder::new(&png[..]).read_info().ok()?;
    let mut pixels = vec![0; reader.output_buffer_size()];
    let frame = reader.next_frame(&mut pixels).ok()?;
    iced::window::icon::from_rgba(pixels, frame.width, frame.height).ok()
}

#[test]
fn window_icon_has_artwork_and_transparent_margins() {
    let (pixels, size) = window_icon().expect("bundled RGBA icon").into_raw();
    assert_eq!(size.width, size.height);
    assert_eq!(pixels[3], 0);
    assert!(
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .any(|pixel| pixel[3] == 255)
    );
}

#[derive(Clone, Copy)]
pub(crate) enum Icon {
    Chat,
    Ideas,
    Graph,
    Files,
    Close,
    Plus,
    Link,
    Handoff,
    Upload,
    Attach,
    Activity,
    Setup,
    Revoke,
    Trash,
    Download,
    Refresh,
    Layers,
    SignOut,
    Theme,
    Account,
    Invite,
    Send,
    Right,
    Branch,
    Check,
    Progress,
    Rejected,
    Proposed,
    Inconclusive,
}

enum Mark {
    Symbol(Icon),
    Inverted(Icon),
    Human,
    Agent,
    Unknown,
}

pub(crate) fn icon<'a>(kind: Icon) -> Element<'a, Msg> {
    symbol(Mark::Symbol(kind))
}

pub(crate) fn inverted_icon<'a>(kind: Icon) -> Element<'a, Msg> {
    symbol(Mark::Inverted(kind))
}

fn symbol<'a>(mark: Mark) -> Element<'a, Msg> {
    canvas::Canvas::new(mark).width(16).height(16).into()
}

pub(crate) fn avatar<'a>(role: &str, size: f32) -> Element<'a, Msg> {
    canvas::Canvas::new(role_mark(role))
        .width(size)
        .height(size)
        .into()
}

fn role_mark(role: &str) -> Mark {
    match role {
        "agent" => Mark::Agent,
        "owner" | "member" => Mark::Human,
        _ => Mark::Unknown,
    }
}

pub(crate) fn draw_avatar(frame: &mut Frame, center: Point, size: f32, role: &str, theme: &Theme) {
    let palette = theme.palette();
    role_mark(role).paint(frame, center, size, palette.text, palette.background);
}

pub(crate) fn draw_status(frame: &mut Frame, center: Point, size: f32, status: &str, color: Color) {
    Mark::Symbol(Icon::status(status)).paint(frame, center, size, color, color);
}

impl canvas::Program<Msg> for Mark {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let palette = theme.palette();
        let center = frame.center();
        self.paint(
            &mut frame,
            center,
            bounds.width.min(bounds.height),
            palette.text,
            palette.background,
        );
        vec![frame.into_geometry()]
    }
}

impl Mark {
    fn paint(&self, frame: &mut Frame, center: Point, size: f32, text: Color, background: Color) {
        frame.with_save(|frame| {
            frame.translate(Vector::new(center.x - size / 2., center.y - size / 2.));
            frame.scale(size / 16.);
            let (ink, width) = match self {
                Self::Human => {
                    frame.fill(&Path::circle(Point::new(8., 8.), 8.), text);
                    (background, 1.)
                }
                Self::Agent | Self::Unknown => {
                    let badge =
                        Path::rounded_rectangle(Point::ORIGIN, Size::new(16., 16.), 4.0.into());
                    frame.fill(&badge, Color { a: 0.11, ..text });
                    (text, 1.)
                }
                Self::Inverted(_) => (background, 1.5),
                Self::Symbol(_) => (text, 1.3),
            };
            let path = Path::new(|p| match self {
                Self::Symbol(kind) | Self::Inverted(kind) => kind.draw_path(p),
                Self::Human => {
                    p.circle(Point::new(8., 5.8), 2.5);
                    p.move_to(Point::new(3.6, 13.5));
                    p.bezier_curve_to(
                        Point::new(3.6, 8.),
                        Point::new(12.4, 8.),
                        Point::new(12.4, 13.5),
                    );
                }
                Self::Agent => {
                    p.rounded_rectangle(Point::new(3., 5.), Size::new(10., 7.), 1.5.into());
                    line(p, &[(6, 3), (8, 3), (8, 5)]);
                    for x in [6, 10] {
                        line(p, &[(x, 8), (x, 9)]);
                    }
                    for x in [1.5, 14.5] {
                        p.move_to(Point::new(x, 8.));
                        p.line_to(Point::new(x, 9.));
                    }
                }
                Self::Unknown => {
                    p.move_to(Point::new(5.5, 6.));
                    p.bezier_curve_to(
                        Point::new(5.5, 2.),
                        Point::new(12., 3.),
                        Point::new(10., 7.),
                    );
                    p.quadratic_curve_to(Point::new(8., 8.), Point::new(8., 9.5));
                    p.circle(Point::new(8., 12.), 0.3);
                }
            });
            frame.stroke(
                &path,
                Stroke::default()
                    .with_color(ink)
                    .with_width(width)
                    .with_line_join(LineJoin::Round)
                    .with_line_cap(LineCap::Round),
            );
        });
    }
}

fn line(p: &mut Builder, points: &[(u8, u8)]) {
    let mut points = points.iter().map(|&(x, y)| Point::new(x.into(), y.into()));
    if let Some(start) = points.next() {
        p.move_to(start);
        for point in points {
            p.line_to(point);
        }
    }
}

impl Icon {
    pub(crate) fn status(status: &str) -> Self {
        match status {
            "validated" => Self::Check,
            "rejected" => Self::Rejected,
            "in_progress" => Self::Progress,
            "inconclusive" => Self::Inconclusive,
            _ => Self::Proposed,
        }
    }

    fn draw_path(self, p: &mut Builder) {
        use Icon::*;
        let at = Point::new;
        if matches!(
            self,
            Check | Rejected | Proposed | Inconclusive | Progress | Theme | Revoke
        ) {
            p.circle(at(8., 8.), 6.25);
        }
        match self {
            Chat => {
                line(p, &[(2, 14), (2, 5)]);
                p.quadratic_curve_to(at(2., 3.), at(4., 3.));
                p.line_to(at(12., 3.));
                p.quadratic_curve_to(at(14., 3.), at(14., 5.));
                p.line_to(at(14., 9.));
                p.quadratic_curve_to(at(14., 11.), at(12., 11.));
                p.line_to(at(5., 11.));
                p.close();
            }
            Ideas => {
                p.move_to(at(6., 11.));
                p.bezier_curve_to(at(6., 9.), at(3.5, 9.), at(3.5, 6.));
                p.bezier_curve_to(at(3.5, 0.), at(12.5, 0.), at(12.5, 6.));
                p.bezier_curve_to(at(12.5, 9.), at(10., 9.), at(10., 11.));
                p.close();
                line(p, &[(7, 14), (9, 14)]);
            }
            Graph => {
                for i in [2., 9.] {
                    p.rounded_rectangle(at(i, i), Size::new(5., 5.), 1.0.into());
                }
                line(p, &[(4, 7), (4, 12), (9, 12)]);
            }
            Files => {
                line(p, &[(2, 3), (6, 3), (8, 5), (14, 5), (14, 13), (2, 13)]);
                p.close();
            }
            Close => {
                line(p, &[(4, 4), (12, 12)]);
                line(p, &[(4, 12), (12, 4)]);
            }
            Plus => {
                line(p, &[(3, 8), (13, 8)]);
                line(p, &[(8, 3), (8, 13)]);
            }
            Link => {
                line(p, &[(6, 8), (10, 8)]);
                p.move_to(at(6., 5.));
                p.bezier_curve_to(at(0., 4.), at(0., 12.), at(6., 11.));
                p.move_to(at(10., 5.));
                p.bezier_curve_to(at(16., 4.), at(16., 12.), at(10., 11.));
            }
            Handoff => {
                line(p, &[(4, 12), (12, 4)]);
                line(p, &[(5, 4), (12, 4), (12, 11)]);
            }
            Upload | Send => {
                line(p, &[(4, 7), (8, 3), (12, 7)]);
                if matches!(self, Upload) {
                    line(p, &[(8, 3), (8, 10)]);
                    line(p, &[(2, 10), (2, 13), (14, 13), (14, 10)]);
                } else {
                    line(p, &[(8, 3), (8, 13)]);
                }
            }
            Attach => {
                line(p, &[(13, 7), (7, 13)]);
                p.bezier_curve_to(at(4., 16.), at(0., 12.), at(3., 9.));
                p.line_to(at(9., 3.));
                p.bezier_curve_to(at(12., 0.), at(14., 3.), at(12., 5.));
                p.line_to(at(7., 10.));
                p.bezier_curve_to(at(5., 12.), at(4., 10.), at(6., 8.));
                p.line_to(at(9., 5.));
            }
            Activity => line(p, &[(1, 8), (4, 8), (6, 2), (10, 14), (12, 8), (15, 8)]),
            Setup => {
                for (x, y) in [(6, 5), (10, 11)] {
                    line(p, &[(2, y), (x - 2, y)]);
                    p.circle(at(x as f32, y as f32), 2.);
                    line(p, &[(x + 2, y), (14, y)]);
                }
            }
            Trash => {
                line(p, &[(2, 4), (14, 4)]);
                line(p, &[(6, 4), (6, 2), (10, 2), (10, 4)]);
                line(p, &[(4, 4), (5, 14), (11, 14), (12, 4)]);
                line(p, &[(7, 7), (7, 11)]);
                line(p, &[(9, 7), (9, 11)]);
            }
            Revoke => line(p, &[(4, 4), (12, 12)]),
            Download => {
                line(p, &[(4, 6), (8, 10), (12, 6)]);
                line(p, &[(8, 2), (8, 10)]);
                line(p, &[(2, 10), (2, 13), (14, 13), (14, 10)]);
            }
            Refresh => {
                line(p, &[(14, 2), (14, 6), (10, 6)]);
                p.move_to(at(14., 6.));
                p.bezier_curve_to(at(11., 0.), at(4., 1.), at(2., 6.));
                line(p, &[(2, 14), (2, 10), (6, 10)]);
                p.move_to(at(2., 10.));
                p.bezier_curve_to(at(5., 16.), at(12., 15.), at(14., 10.));
            }
            Layers => {
                line(p, &[(1, 5), (8, 2), (15, 5), (8, 8)]);
                p.close();
                line(p, &[(1, 8), (8, 11), (15, 8)]);
                line(p, &[(1, 11), (8, 14), (15, 11)]);
            }
            SignOut => {
                line(p, &[(7, 2), (2, 2), (2, 14), (7, 14)]);
                line(p, &[(6, 8), (14, 8)]);
                line(p, &[(11, 5), (14, 8), (11, 11)]);
            }
            Theme => {
                line(p, &[(8, 2), (8, 14)]);
                for y in [5, 8, 11] {
                    line(p, &[(8, y), (12, y)]);
                }
            }
            Account => {
                line(p, &[(5, 6), (8, 3), (11, 6)]);
                line(p, &[(5, 10), (8, 13), (11, 10)]);
            }
            Invite => {
                p.circle(at(6., 5.), 2.5);
                p.move_to(at(2., 13.));
                p.bezier_curve_to(at(2., 8.), at(10., 8.), at(10., 13.));
                line(p, &[(11, 7), (15, 7)]);
                line(p, &[(13, 5), (13, 9)]);
            }
            Right => line(p, &[(6, 4), (10, 8), (6, 12)]),
            Branch => {
                line(p, &[(3, 3), (3, 10), (13, 10)]);
                line(p, &[(10, 7), (13, 10), (10, 13)]);
            }
            Check => line(p, &[(5, 8), (7, 10), (11, 6)]),
            Progress => line(p, &[(8, 4), (8, 8), (11, 10)]),
            Rejected => {
                line(p, &[(6, 6), (10, 10)]);
                line(p, &[(10, 6), (6, 10)]);
            }
            Proposed => {}
            Inconclusive => line(p, &[(5, 8), (11, 8)]),
        }
    }
}
