//! Layered DAG layout. The graph only recomputes when a snapshot is replaced.
use crate::{Board, Msg};
use collaborative_board_desktop::api::Idea;
use iced::{
    Color, Font, Point, Rectangle, Renderer, Size, Theme, Vector, mouse,
    widget::canvas::{self, Action, Event, Frame, Geometry, Path, Stroke, Text},
};
use std::cell::Cell;
use std::collections::{HashMap, VecDeque};

const WIDTH: f32 = 206.;
const HEIGHT: f32 = 98.;

#[derive(Default)]
pub struct Layout {
    nodes: Vec<Point>,
    edges: Vec<(usize, usize, bool)>,
    background: canvas::Cache,
    last_view: Cell<Option<(Vector, f32, Color, bool)>>,
}

impl Layout {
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
                    col * (WIDTH + 32.) - WIDTH / 2.,
                    28. + rank as f32 * (HEIGHT + 58.),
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

pub struct Camera {
    delta: Vector,
    zoom: f32,
    drag: Option<Point>,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            delta: Vector::ZERO,
            zoom: 1.,
            drag: None,
        }
    }
}

impl Camera {
    fn rect(&self, point: Point, width: f32) -> Rectangle {
        Rectangle::new(
            Point::new(width / 2. + point.x * self.zoom, point.y * self.zoom) + self.delta,
            Size::new(WIDTH * self.zoom, HEIGHT * self.zoom),
        )
    }
}

fn short(value: &str, n: usize) -> String {
    let mut text: String = value.chars().take(n).collect();
    if value.len() > text.len() {
        text.push('…')
    }
    text.replace(['\n', '\r'], " ")
}

pub struct Graph<'a>(pub &'a Board);

impl canvas::Program<Msg> for Graph<'_> {
    type State = Camera;

    fn update(
        &self,
        state: &mut Camera,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<Action<Msg>> {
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
                    .position(|&p| state.rect(p, bounds.width).contains(position))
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
                let focus = position - Point::new(bounds.width / 2., 0.);
                state.delta = focus - (focus - state.delta) * (scale / state.zoom);
                state.zoom = scale;
            }
            _ => return None,
        }
        Some(Action::request_redraw().and_capture())
    }

    fn mouse_interaction(
        &self,
        state: &Camera,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if let Some(point) = cursor.position_in(bounds) {
            if state.drag.is_some() {
                mouse::Interaction::Grabbing
            } else if self
                .0
                .graph
                .nodes
                .iter()
                .any(|&p| state.rect(p, bounds.width).contains(point))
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
        state: &Camera,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let p = theme.palette();
        // The layout owns the cache, so a new snapshot also discards its geometry.
        // Iced invalidates on resize. Hover and selection affect only the cards.
        let graph = &self.0.graph;
        let view = Some((state.delta, state.zoom, p.text, self.0.evidence));
        if graph.last_view.replace(view) != view {
            graph.background.clear();
        }
        let background = graph.background.draw(renderer, bounds.size(), |frame| {
            let grid = Color { a: 0.13, ..p.text };
            let dots = Path::new(|path| {
                let mut x = state.delta.x.rem_euclid(20.);
                while x < bounds.width {
                    let mut y = state.delta.y.rem_euclid(20.);
                    while y < bounds.height {
                        path.rectangle(Point::new(x, y), Size::new(1., 1.));
                        y += 20.;
                    }
                    x += 20.;
                }
            });
            frame.fill(&dots, grid);
            for &(parent, child, lineage) in &graph.edges {
                if !lineage && !self.0.evidence {
                    continue;
                }
                let from = state.rect(graph.nodes[parent], bounds.width);
                let to = state.rect(graph.nodes[child], bounds.width);
                // Both orthogonal and straight connectors stay inside this envelope.
                if !from
                    .union(&to)
                    .intersects(&Rectangle::with_size(bounds.size()))
                {
                    continue;
                }
                let mut stroke = Stroke::default()
                    .with_color(Color { a: 0.65, ..p.text })
                    .with_width(1.3);
                let edge = if lineage {
                    let mid = (from.y + from.height + to.y) / 2.;
                    Path::new(|path| {
                        path.move_to(Point::new(from.center_x(), from.y + from.height));
                        path.line_to(Point::new(from.center_x(), mid));
                        path.line_to(Point::new(to.center_x(), mid));
                        path.line_to(Point::new(to.center_x(), to.y));
                        path.line_to(Point::new(to.center_x() - 4., to.y - 5.));
                        path.move_to(Point::new(to.center_x(), to.y));
                        path.line_to(Point::new(to.center_x() + 4., to.y - 5.));
                    })
                } else {
                    stroke.line_dash.segments = &[5., 5.];
                    Path::line(from.center(), to.center())
                };
                frame.stroke(&edge, stroke);
            }
        });
        let mut frame = Frame::new(renderer, bounds.size());
        for (i, idea) in self.0.project.ideas.iter().enumerate() {
            let r = state.rect(graph.nodes[i], bounds.width);
            if !r.intersects(&Rectangle::with_size(bounds.size())) {
                continue;
            }
            let selected = idea.id == self.0.selected;
            let hover = cursor.position_in(bounds).is_some_and(|c| r.contains(c));
            let (ink, paper) = if selected {
                (p.background, p.text)
            } else {
                (p.text, p.background)
            };
            frame.fill_rectangle(r.position(), r.size(), paper);
            frame.stroke_rectangle(
                r.position(),
                r.size(),
                Stroke::default()
                    .with_color(p.text)
                    .with_width(if hover { 3. } else { 1. }),
            );
            let mut line = |content: String, y: f32, size: f32, font: Font| {
                frame.fill_text(Text {
                    content,
                    position: r.position() + Vector::new(12., y) * state.zoom,
                    color: ink,
                    size: (size * state.zoom).into(),
                    font,
                    ..Default::default()
                })
            };
            if state.zoom < 0.56 {
                line(short(&idea.title, 14), 28., 21., Font::MONOSPACE);
            } else {
                line(
                    idea.status.to_uppercase().replace('_', " "),
                    9.,
                    11.,
                    Font::MONOSPACE,
                );
                line(short(&idea.title, 20), 27., 14., Font::MONOSPACE);
                line(
                    short(self.0.person(&idea.owner_id), 24),
                    50.,
                    12.,
                    Font::MONOSPACE,
                );
                line(
                    short(
                        idea.latest_result.as_deref().unwrap_or("Awaiting results"),
                        25,
                    ),
                    71.,
                    11.,
                    Font::MONOSPACE,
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
    }
}
