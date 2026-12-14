//! Layered DAG layout. The graph only recomputes when a snapshot is replaced.
use crate::{
    Board, Msg,
    icons::{draw_avatar, draw_status},
};
use collaborative_board_desktop::api::Idea;
use iced::{
    Color, Font, Point, Rectangle, Renderer, Size, Theme, Vector, font, mouse,
    widget::canvas::{self, Action, Event, Frame, Geometry, Path, Stroke, Text},
};
use std::cell::Cell;
use std::collections::{HashMap, VecDeque};

const WIDTH: f32 = 218.;
const HEIGHT: f32 = 124.;
const TOP: f32 = 26.;
const GAP: f32 = 48.;
const THREE_ROWS: f32 = TOP + HEIGHT * 3. + GAP * 2. + 12.;
const RADIUS: f32 = 9.;
const DETAIL_ZOOM: f32 = 0.78;
const BOLD: Font = Font {
    weight: font::Weight::Bold,
    ..Font::DEFAULT
};

#[derive(Default)]
pub struct Layout {
    nodes: Vec<Point>,
    edges: Vec<(usize, usize, bool)>,
    focus: Option<(Point, Point)>,
    background: canvas::Cache,
    last_view: Cell<Option<(Vector, f32, Color, bool)>>,
}

impl Layout {
    pub fn focus(&mut self, ideas: &[Idea], source: &str, target: &str) {
        let point = |id: &str| ideas.iter().position(|i| i.id == id).map(|i| self.nodes[i]);
        self.focus = point(source).zip(point(target));
    }

    pub fn new(ideas: &[Idea]) -> Self {
        let ids: HashMap<_, _> = ideas
            .iter()
            .enumerate()
            .map(|(i, item)| (&item.id, i))
            .collect();
        let mut incoming = vec![0; ideas.len()];
        let mut children = vec![Vec::new(); ideas.len()];
        let mut edges = Vec::new();
        for (child, item) in ideas.iter().enumerate() {
            for link in &item.links {
                let Some(&parent) = ids.get(&link.object_id) else {
                    continue;
                };
                let lineage = matches!(
                    link.relation.as_str(),
                    "derived_from" | "inspired_by" | "combines"
                );
                edges.push((parent, child, lineage));
                if lineage {
                    incoming[child] += 1;
                    children[parent].push(child);
                }
            }
        }
        let mut queue: VecDeque<usize> = (0..ideas.len())
            .filter(|&index| incoming[index] == 0)
            .collect();
        let mut ranks = vec![0; ideas.len()];
        while let Some(i) = queue.pop_front() {
            for &child in &children[i] {
                ranks[child] = ranks[child].max(ranks[i] + 1);
                incoming[child] -= 1;
                if incoming[child] == 0 {
                    queue.push_back(child)
                }
            }
        }
        let mut counts = vec![0; ideas.len()];
        for &rank in &ranks {
            counts[rank] += 1;
        }
        let mut placed = vec![0; ideas.len()];
        let nodes = ranks
            .into_iter()
            .map(|rank| {
                let col = placed[rank] as f32 - (counts[rank] - 1) as f32 / 2.;
                placed[rank] += 1;
                Point::new(
                    col * (WIDTH + 28.) - WIDTH / 2.,
                    TOP + rank as f32 * (HEIGHT + GAP),
                )
            })
            .collect();
        Self {
            nodes,
            edges,
            ..Self::default()
        }
    }
}

#[derive(Clone, Copy)]
pub struct Camera {
    focused: Option<(Point, Point)>,
    delta: Vector,
    zoom: f32,
    drag: Option<Point>,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            focused: None,
            delta: Vector::ZERO,
            zoom: 1.,
            drag: None,
        }
    }
}

impl Camera {
    fn fit_link(&mut self, focus: Option<(Point, Point)>, bounds: Size) {
        if self.focused == focus {
            return;
        }
        self.focused = focus;
        let Some((a, b)) = focus else { return };
        let span = Size::new(
            (a.x - b.x).abs() + WIDTH + 40.,
            (a.y - b.y).abs() + HEIGHT + GAP,
        );
        let center = Point::new((a.x + b.x + WIDTH) / 2., (a.y + b.y + HEIGHT) / 2.);
        self.zoom = 1.;
        let fit = (bounds.width / span.width).min(bounds.height / span.height);
        self.zoom = (fit / self.scale(bounds)).clamp(0.02, 1.);
        self.delta = Point::new(bounds.width / 2., bounds.height / 2.)
            - Self::origin(bounds)
            - Vector::new(center.x, center.y) * self.scale(bounds);
        self.drag = None;
    }

    // Fit a fork and merge on short displays without shrinking large graphs to fit.
    fn scale(&self, bounds: Size) -> f32 {
        self.zoom * (bounds.height / THREE_ROWS).clamp(0.85, 1.)
    }

    fn origin(bounds: Size) -> Point {
        let margin = ((bounds.height - THREE_ROWS) / 2.).clamp(0., 68.);
        Point::new(bounds.width / 2., margin)
    }

    fn rect(&self, point: Point, bounds: Size) -> Rectangle {
        let zoom = self.scale(bounds);
        Rectangle::new(
            Self::origin(bounds) + Vector::new(point.x, point.y) * zoom + self.delta,
            Size::new(WIDTH * zoom, HEIGHT * zoom),
        )
    }
}

// Canvas text does not ellipsize. Reserve two columns for wide characters
// and strip control characters so remote labels stay on a single line.
fn short(value: &str, columns: usize) -> String {
    let mut text = String::new();
    let mut left = columns;
    for c in value.chars() {
        let width = if c.is_ascii() && !matches!(c, 'W' | 'M' | 'm' | 'w') {
            1
        } else {
            2
        };
        if left < width {
            text.push('…');
            break;
        }
        left -= width;
        text.push(if c.is_control() { ' ' } else { c });
    }
    text
}

fn label(frame: &mut Frame, content: String, position: Point, size: f32, font: Font, color: Color) {
    frame.fill_text(Text {
        content,
        position,
        color,
        size: size.into(),
        font,
        ..Default::default()
    });
}

fn shape(rect: Rectangle, zoom: f32) -> Path {
    Path::rounded_rectangle(rect.position(), rect.size(), (RADIUS * zoom).into())
}

fn card(frame: &mut Frame, rect: Rectangle, zoom: f32, idea: &Idea, theme: &Theme) {
    let p = theme.palette();
    let muted = p.text.scale_alpha(0.72);
    let outline = shape(rect, zoom);
    if zoom >= DETAIL_ZOOM {
        // Cache a few translucent contours instead of blurring each card on hover.
        for (spread, opacity) in [(4., 0.018), (2., 0.03), (1., 0.05), (0., 0.06)] {
            let mut shadow = rect.expand(spread * zoom);
            shadow.y += 2. * zoom;
            frame.fill(&shape(shadow, zoom), Color::BLACK.scale_alpha(opacity));
        }
    }
    frame.fill(&outline, p.background);
    frame.stroke(
        &outline,
        Stroke::default().with_color(p.text.scale_alpha(0.32)),
    );
    let at = |x, y| rect.position() + Vector::new(x, y) * zoom;
    if zoom < DETAIL_ZOOM {
        let size = (18. * zoom).max(10.);
        let columns = ((WIDTH - 24.) * zoom / (size * 0.65)) as usize;
        label(
            frame,
            short(&idea.title, columns.saturating_sub(1)),
            Point::new(rect.x + 12. * zoom, rect.center_y() - size * 0.6),
            size,
            Font::MONOSPACE,
            p.text,
        );
        return;
    }
    draw_status(frame, at(20., 20.), 14. * zoom, &idea.status, muted);
    let mut status = idea.status.replace('_', " ");
    if let Some(first) = status.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    label(
        frame,
        short(&status, 22),
        at(33., 13.),
        11. * zoom,
        Font::MONOSPACE,
        muted,
    );
    label(
        frame,
        short(&idea.title, 20),
        at(13., 34.),
        14. * zoom,
        BOLD,
        p.text,
    );
    frame.fill_rectangle(
        at(13., 87.),
        Size::new((WIDTH - 26.) * zoom, 1.),
        p.text.scale_alpha(0.13),
    );
    let (summary, font, color) = match idea.latest_result.as_deref() {
        Some(value) => (
            short(value, 22),
            Font {
                weight: font::Weight::Bold,
                ..Font::MONOSPACE
            },
            p.text,
        ),
        None => (String::from("Awaiting results"), Font::DEFAULT, muted),
    };
    label(frame, summary, at(13., 96.), 13. * zoom, font, color);
}

pub struct Graph<'a>(pub &'a Board);

impl canvas::Program<Msg> for Graph<'_> {
    type State = Cell<Camera>;

    fn update(
        &self,
        state: &mut Self::State,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<Action<Msg>> {
        let state = state.get_mut();
        if matches!(
            event,
            Event::Mouse(mouse::Event::ButtonReleased(_) | mouse::Event::CursorLeft)
        ) {
            state.drag = None;
        }
        let position = cursor.position_in(bounds)?;
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(i) = self
                    .0
                    .graph
                    .nodes
                    .iter()
                    .position(|&p| state.rect(p, bounds.size()).contains(position))
                {
                    return Some(
                        Action::publish(Msg::Select(self.0.project.ideas[i].id.clone()))
                            .and_capture(),
                    );
                }
                state.drag = Some(position);
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.drag.is_some() => {
                if let Some(previous) = state.drag.replace(position) {
                    state.delta += position - previous
                }
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                let ticks = match delta {
                    mouse::ScrollDelta::Lines { y, .. } => *y,
                    mouse::ScrollDelta::Pixels { y, .. } => y / 40.,
                };
                let scale = (state.zoom * 1.12_f32.powf(ticks)).clamp(0.2, 2.);
                let focus = position - Camera::origin(bounds.size());
                state.delta = focus - (focus - state.delta) * (scale / state.zoom);
                state.zoom = scale;
            }
            _ => return None,
        }
        Some(Action::request_redraw().and_capture())
    }

    fn mouse_interaction(
        &self,
        state: &Self::State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        let state = state.get();
        if let Some(point) = cursor.position_in(bounds) {
            if state.drag.is_some() {
                mouse::Interaction::Grabbing
            } else if self
                .0
                .graph
                .nodes
                .iter()
                .any(|&p| state.rect(p, bounds.size()).contains(point))
            {
                mouse::Interaction::Pointer
            } else {
                mouse::Interaction::Grab
            }
        } else {
            mouse::Interaction::default()
        }
    }

    fn draw(
        &self,
        state: &Self::State,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let p = theme.palette();
        // The layout owns the cache, so a new snapshot also discards its geometry.
        // Iced invalidates on resize. Owners may refresh independently of ideas.
        let graph = &self.0.graph;
        let mut camera = state.get();
        camera.fit_link(graph.focus, bounds.size());
        state.set(camera);
        let state = &camera;
        let zoom = state.scale(bounds.size());
        let visible = || {
            self.0
                .project
                .ideas
                .iter()
                .zip(&graph.nodes)
                .filter_map(|(idea, &point)| {
                    let rect = state.rect(point, bounds.size());
                    rect.intersects(&Rectangle::with_size(bounds.size()))
                        .then_some((idea, rect))
                })
        };
        let view = Some((state.delta, state.zoom, p.text, self.0.hide_evidence));
        if graph.last_view.replace(view) != view {
            graph.background.clear();
        }
        let background = graph.background.draw(renderer, bounds.size(), |frame| {
            let ground = if self.0.dark {
                iced::color!(0x101010)
            } else {
                iced::color!(0xf8f8f8)
            };
            frame.fill_rectangle(Point::ORIGIN, bounds.size(), ground);
            let grid = p.text.scale_alpha(0.15);
            let dots = Path::new(|path| {
                let mut x = state.delta.x.rem_euclid(17.);
                while x < bounds.width {
                    let mut y = state.delta.y.rem_euclid(17.);
                    while y < bounds.height {
                        path.rectangle(Point::new(x, y), Size::new(1., 1.));
                        y += 17.;
                    }
                    x += 17.;
                }
            });
            frame.fill(&dots, grid);
            for &(parent, child, lineage) in &graph.edges {
                if !lineage && self.0.hide_evidence {
                    continue;
                }
                let from = state.rect(graph.nodes[parent], bounds.size());
                let to = state.rect(graph.nodes[child], bounds.size());
                // Both orthogonal and straight connectors stay inside this envelope.
                if !from
                    .union(&to)
                    .intersects(&Rectangle::with_size(bounds.size()))
                {
                    continue;
                }
                let mut stroke = Stroke::default()
                    .with_color(if self.0.dark {
                        iced::color!(0xa6a6a6)
                    } else {
                        iced::color!(0x747474)
                    })
                    .with_width(2.);
                let edge = if lineage {
                    let mid = (from.y + from.height + to.y) / 2.;
                    Path::new(|path| {
                        path.move_to(Point::new(from.center_x(), from.y + from.height));
                        let a = Point::new(from.center_x(), mid);
                        let b = Point::new(to.center_x(), mid);
                        let tip = Point::new(to.center_x(), to.y - 1.);
                        if a != b {
                            let radius = 6. * zoom;
                            path.arc_to(a, b, radius);
                            path.arc_to(b, tip, radius);
                        }
                        path.line_to(tip);
                        let arrow = 6. * zoom.clamp(0.75, 1.25);
                        path.line_to(tip + Vector::new(-arrow, -arrow));
                        path.move_to(tip);
                        path.line_to(tip + Vector::new(arrow, -arrow));
                    })
                } else {
                    stroke.line_dash.segments = &[5., 5.];
                    // Same-row evidence must stay visible even with cards between endpoints.
                    if from.y == to.y {
                        let y = from.y + from.height;
                        let bend = y + 17. * zoom;
                        Path::new(|p| {
                            p.move_to(Point::new(from.center_x(), y));
                            p.line_to(Point::new(from.center_x(), bend));
                            p.line_to(Point::new(to.center_x(), bend));
                            p.line_to(Point::new(to.center_x(), y));
                        })
                    } else {
                        let (top, bottom) = if from.y < to.y {
                            (from, to)
                        } else {
                            (to, from)
                        };
                        Path::line(
                            Point::new(top.center_x() + 24. * zoom, top.y + top.height),
                            Point::new(bottom.center_x() + 24. * zoom, bottom.y),
                        )
                    }
                };
                frame.stroke(&edge, stroke);
            }
            for (idea, rect) in visible() {
                card(frame, rect, zoom, idea, theme);
            }
        });
        let mut frame = Frame::new(renderer, bounds.size());
        let pointer = cursor.position_in(bounds);
        for (idea, r) in visible() {
            let selected = idea.id == self.0.selected;
            let hover = pointer.is_some_and(|c| r.contains(c));
            if selected || hover {
                frame.stroke(
                    &shape(r, zoom),
                    Stroke::default()
                        .with_color(if selected {
                            p.text
                        } else {
                            p.text.scale_alpha(0.6)
                        })
                        .with_width(if selected { 2. } else { 1.5 }),
                );
            }
            if zoom >= DETAIL_ZOOM {
                let owner = self.0.people.iter().find(|p| p.id == idea.owner_id);
                let (name, role) = owner.map_or(("Former member", "unknown"), |p| {
                    (p.name.as_str(), p.role.as_str())
                });
                draw_avatar(
                    &mut frame,
                    r.position() + Vector::new(23., 69.) * zoom,
                    20. * zoom,
                    role,
                    theme,
                );
                label(
                    &mut frame,
                    short(name, 19),
                    r.position() + Vector::new(39., 62.) * zoom,
                    12. * zoom,
                    Font::DEFAULT,
                    p.text.scale_alpha(0.72),
                );
            }
        }
        vec![background, frame.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn card_labels_fit_a_single_line() {
        assert_eq!(short("A\tB\nC", 5), "A B C");
        assert_eq!(short("A実験", 3), "A実…");
        assert_eq!(short("A実験", 5), "A実験");
    }

    #[test]
    fn fit_includes_both_endpoints_even_after_panning() {
        let mut camera = Camera {
            delta: Vector::new(900., -120.),
            ..Camera::default()
        };
        let a = Point::new(-950., 26.);
        let b = Point::new(430., 714.);
        let size = Size::new(450., 380.);
        camera.fit_link(Some((a, b)), size);
        for point in [a, b] {
            assert!(
                camera
                    .rect(point, size)
                    .is_within(&Rectangle::with_size(size))
            );
        }
    }

    #[test]
    fn fork_merge_and_contradiction_have_three_depths() {
        let fixture = [
            ("A", vec![("D", "contradicts")]),
            ("B", vec![("A", "derived_from")]),
            ("C", vec![("A", "inspired_by")]),
            ("D", vec![("B", "combines"), ("C", "combines")]),
        ];
        let ideas:Vec<Idea>=fixture.into_iter().map(|(id,parents)|{
            let links:Vec<_>=parents.into_iter().map(|(object_id,relation)|json!({"object_id":object_id,"relation":relation})).collect();
            serde_json::from_value(json!({"id":id,"owner_id":"human","title":id,"status":"proposed","revision":1,"hypothesis":"H","links":links})).unwrap()
        }).collect();
        let graph = Layout::new(&ideas);
        let n = graph.nodes;
        assert!(n[0].y < n[1].y && n[1].y == n[2].y && n[2].y < n[3].y);
        assert!((n[1].x - n[2].x).abs() > WIDTH);
        assert_eq!(graph.edges.len(), 5);

        let camera = Camera::default();
        for size in [Size::new(488., 430.), Size::new(720., 600.)] {
            let viewport = Rectangle::with_size(size);
            for point in &n {
                let card = camera.rect(*point, size);
                assert!(card.is_within(&viewport));
            }
        }
    }
}
