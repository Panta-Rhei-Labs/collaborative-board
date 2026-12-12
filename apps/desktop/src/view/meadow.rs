//! Pollination in two compositions. The cover reserves its upper third for
//! the wordmark. The sidebar uses a smaller pair of bees and flowers.
use crate::Msg;
use iced::{Color, Point, Size, Theme, widget::canvas};
use std::f32::consts::TAU;

pub(super) enum Meadow {
    Cover,
    Banner,
}

impl canvas::Program<Msg> for Meadow {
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
        vec![cache.draw(renderer, bounds.size(), |frame| {
            let mut art = Art::new(frame.width(), frame.height(), self);
            match self {
                Self::Cover => art.cover(),
                Self::Banner => art.banner(),
            }
            art.paint(frame, dark);
        })]
    }
}

// Pixel coordinates are local to the artwork below the wordmark. The palette
// separates distant silhouettes from the ink and paper of the foreground.
type Pos = (f32, f32);
const INK: u8 = 5;
const PAPER: u8 = 11;
const FILAMENT: u8 = 12;
struct Art {
    width: usize,
    height: usize,
    pixels: Vec<u8>,
}

impl Art {
    fn new(width: f32, height: f32, scene: &Meadow) -> Self {
        let unit = match scene {
            Meadow::Cover => (width / 180.).min(height / 234.),
            Meadow::Banner => 1.,
        }
        .max(1.);
        let width = (width / unit).ceil().min(480.) as usize;
        let height = (height / unit).ceil().min(640.) as usize;
        Self {
            width,
            height,
            pixels: vec![0; width * height],
        }
    }

    fn paint(&self, frame: &mut canvas::Frame, dark: bool) {
        let tones = if dark {
            [42, 57, 74, 90, 117, 8, 31, 64, 104, 148, 195, 237, 145]
        } else {
            [240, 225, 209, 186, 154, 24, 49, 83, 122, 166, 211, 255, 28]
        };
        if self.width == 0 || self.height == 0 {
            return;
        }
        let size = frame.size();
        let x = |i: usize| (i as f32 * size.width / self.width as f32).round();
        let y = |i: usize| (i as f32 * size.height / self.height as f32).round();
        // Snap adjacent edges to the same pixel, including at fractional sizes.
        for (index, gray) in tones.into_iter().enumerate() {
            let path = canvas::Path::new(|path| {
                for (j, row) in self.pixels.chunks_exact(self.width).enumerate() {
                    let mut i = 0;
                    for run in row.chunk_by(|a, b| a == b) {
                        let start = i;
                        i += run.len();
                        if index == run[0] as usize {
                            path.rectangle(
                                Point::new(x(start), y(j)),
                                Size::new(x(i) - x(start), y(j + 1) - y(j)),
                            );
                        }
                    }
                }
            });
            frame.fill(&path, Color::from_rgb8(gray, gray, gray));
        }
    }

    fn dot(&mut self, (x, y): Pos, shade: u8) {
        let (x, y) = (x.round() as i32, y.round() as i32);
        if (0..self.width as i32).contains(&x) && (0..self.height as i32).contains(&y) {
            self.pixels[y as usize * self.width + x as usize] = shade;
        }
    }

    fn line(&mut self, a: Pos, b: Pos, shade: u8) {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let steps = dx.abs().max(dy.abs()).ceil().max(1.) as i32;
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            self.dot((a.0 + dx * t, a.1 + dy * t), shade);
        }
    }

    fn oval(&mut self, (x, y): Pos, rx: f32, ry: f32, angle: f32, shade: u8) {
        let (s, c) = angle.sin_cos();
        let r = rx.max(ry).ceil() as i32;
        for j in -r..=r {
            for i in -r..=r {
                let (u, v) = (i as f32, j as f32);
                if ((u * c + v * s) / rx).powi(2) + ((v * c - u * s) / ry).powi(2) <= 1. {
                    self.dot((x + u, y + v), shade);
                }
            }
        }
    }

    fn bee(&mut self, (x, y): Pos, scale: f32, facing_left: bool) {
        let side = if facing_left { 1. } else { -1. };
        let at = |u: f32, v: f32| (x + u * scale * side, y + v * scale);
        let mut stroke = |a: Pos, b: Pos| self.line(at(a.0, a.1), at(b.0, b.1), FILAMENT);
        // Antennae and folded legs.
        for (a, b, c) in [
            ((-14., -1.), (-20., -8.), (-24., -7.)),
            ((-11., -2.), (-12., -10.), (-16., -13.)),
            ((-9., 8.), (-11., 13.), (-16., 14.)),
            ((-5., 8.), (-2., 14.), (-5., 18.)),
            ((1., 7.), (10., 11.), (10., 16.)),
            ((8., 5.), (17., 7.), (20., 11.)),
        ] {
            stroke(a, b);
            stroke(b, c);
        }
        let mut spot = |u, v, rx: f32, ry: f32, angle: f32, shade| {
            self.oval(at(u, v), rx * scale, ry * scale, angle * side, shade)
        };
        // Two translucent wings, with a dark rim and fine veins.
        for (u, v, rx, ry, angle) in [(-4., -17., 14., 6., 1.32), (9., -18., 19., 8., -0.84)] {
            spot(u, v, rx + 1.4, ry + 1.4, angle, INK);
            spot(u, v, rx, ry, angle, 9);
            spot(u, v - 1., rx - 1., ry - 1., angle, PAPER);
        }
        for (u, v) in [(-5., -25.), (17., -26.), (20., -19.), (8., -26.)] {
            self.line(at(-2., -5.), at(u, v), 10);
        }
        // The thorax overlaps the striped, tapered abdomen.
        self.line(at(16., -4.), at(25., -8.), FILAMENT);
        if scale > 0.8 {
            self.line(at(-18., 9.), at(-23., 18.), INK);
        }
        for (u, v, rx, ry, shade) in [
            (10., -2., 13., 9., INK),
            (9., -3., 12., 8., 10),
            (14., -4., 6., 7., INK),
            (11., -4., 5., 7., PAPER),
            (7., -2., 6., 8., INK),
            (4., -2., 5., 8., 10),
            (-4., 1., 10., 10., INK),
            (-5., 0., 9., 8., 9),
            (-5., -2., 8., 6., 11),
            (-14., 4., 8., 8., INK),
            (-14., 2., 6., 5., 7),
            (-17., 3., 3., 4., INK),
            (-18., 1., 1.45, 1.45, PAPER),
            (-12., -1., 2., 1., 8),
            (8., 11., 4., 4., INK),
            (8., 11., 3., 3., 9),
            (7., 10., 1., 1., PAPER),
        ] {
            self.oval(at(u, v), rx * scale, ry * scale, -0.38 * side, shade);
        }
        for i in 0..10 {
            self.dot(at(-6. + i as f32, 4. - (i % 3) as f32), 10);
        }
    }

    fn flower(&mut self, (x, y): Pos, radius: f32, tilt: f32) {
        let (s, c) = tilt.sin_cos();
        let at = |u: f32, v: f32| (x + radius * (u * c - v * s), y + radius * (u * s + v * c));
        let bottom = self.height as f32;
        for j in 0..(bottom - y).ceil() as i32 {
            let v = j as f32;
            let stem = x - tilt * v + 0.002 * v * v;
            self.line(
                (stem - radius * 0.065, y + v),
                (stem + radius * 0.065, y + v),
                INK,
            );
            self.dot((stem + radius * 0.025, y + v), 8);
        }
        for (k, side) in [(1.10, 1.), (1.43, -1.)] {
            let v = k * radius;
            let stem = x - tilt * v + 0.002 * v * v;
            self.leaf(
                (stem, y + v),
                (side * radius * 0.83, -radius * 0.39),
                radius * 0.21,
                INK,
            );
            self.leaf(
                (stem, y + v),
                (side * radius * 0.7, -radius * 0.37),
                radius * 0.11,
                7,
            );
        }
        for i in 0..14 {
            let (dy, dx) = (TAU * i as f32 / 14.).sin_cos();
            let center = at(dx * 0.59, dy * 0.33);
            let angle = tilt + (dy * 0.53).atan2(dx);
            let length = radius * (0.215 + 0.215 * dx.abs());
            let width = radius * (0.125 + 0.045 * dy.abs());
            self.oval(center, length + 1.2, width + 1.2, angle, INK);
            self.oval(center, length, width, angle, 10);
            self.oval(
                (center.0, center.1 - 1.),
                length * 0.91,
                width * 0.76,
                angle,
                PAPER,
            );
            self.line(at(dx * 0.23, dy * 0.14), at(dx * 0.56, dy * 0.29), 10);
        }
        let disc = at(0., -0.075);
        self.oval(disc, radius * 0.36, radius * 0.225, tilt, INK);
        self.oval(at(0., -0.115), radius * 0.31, radius * 0.15, tilt, 7);
        for i in 0..(radius * 1.7) as i32 {
            let angle = i as f32 * 2.4;
            let distance = (i as f32 / (radius * 1.7)).sqrt();
            self.dot(
                at(
                    0.30 * angle.cos() * distance,
                    -0.12 + 0.15 * angle.sin() * distance,
                ),
                if i % 3 == 0 { PAPER } else { 9 },
            );
        }
    }

    // Draw a blade along a bent axis, with a lit edge and a tapered tip.
    fn leaf(&mut self, (x, y): Pos, (dx, dy): Pos, width: f32, shade: u8) {
        let steps = (dx.abs() + dy.abs()).ceil().max(1.) as i32;
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let arch = (t * TAU / 2.).sin();
            let u = x + t * dx;
            let v = y + t * dy - 0.65 * width * arch;
            let blade = width * arch * (1.25 - 0.60 * t);
            self.line((u, v - blade), (u, v + blade), shade);
            if shade >= INK && i > 0 && i * 5 < steps * 4 {
                self.dot((u, v - blade), shade + 2);
            }
        }
    }

    fn meadow(&mut self) {
        let (w, h) = (self.width as f32, self.height as f32);
        let depth = (h * 0.54).min(142.);
        // Overlapping grasses and button flowers at three distances.
        for plane in 1..=3 {
            for i in 0..self.width / 6 {
                let n = (i * 59 + plane * 101) as f32;
                let x = i as f32 * 6.;
                let edge = (2. * x / w - 1.).abs();
                let lift = depth * (0.64 + 0.29 * edge + 0.14 * n.sin() - 0.15 * plane as f32);
                let bend = (n * 0.8).cos() * lift * 0.29;
                let tone = plane as u8;
                let tip = (x + bend, h - lift);
                self.line((x, h), tip, tone);
                if i % 4 == 0 {
                    for petal in 0..6 {
                        let (s, c) = (TAU * petal as f32 / 6.).sin_cos();
                        self.oval((tip.0 + 3. * c, tip.1 + 2. * s), 2.3, 1.5, s.atan2(c), tone);
                    }
                    self.oval(tip, 1.8, 1., 0., tone + 1);
                }
                for side in [-1., 1.] {
                    let k = if side < 0. { 0.54 } else { 0.72 };
                    self.leaf(
                        (x + bend * k, h - lift * k),
                        (side * lift * 0.13, -lift * 0.16),
                        lift * 0.033,
                        tone,
                    );
                }
            }
        }
        // Pollen suspended between the flowers.
        for i in 1..=30 {
            let x = w * ((i * 71) % 103) as f32 / 103.;
            let y = h - depth * ((i * 43) % 97) as f32 / 97. - depth * 0.21;
            if i % 6 == 0 {
                self.line((x - 1., y), (x + 1., y), 4);
                self.line((x, y - 1.), (x, y + 1.), 4);
            } else {
                self.dot((x, y), 3);
            }
        }
    }

    fn foreground(&mut self) {
        let h = self.height as f32;
        for i in 0..self.width / 6 {
            let n = i as f32;
            let left = if i % 2 == 0 { 1. } else { -1. };
            let height = (h * 0.28).min(34.)
                * (0.23 + 0.35 * (n * 13.8).sin().abs() + 0.24 * (n * 1.48).cos());
            self.leaf(
                (n * 6., h + 1.),
                (left * height * 0.48, -height),
                height * 0.095,
                if i % 3 == 0 { 7 } else { INK },
            );
        }
    }

    fn cover(&mut self) {
        let (w, h) = (self.width as f32, self.height as f32);
        self.meadow();
        let bloom = (w * 0.46, h * 0.672);
        self.flower((w * 0.93, h * 0.81), 32., -0.34);
        self.flower((w * 0.055, h * 0.81), 25., 0.30);
        self.flower(bloom, 44., 0.15);
        self.bee((bloom.0 + 25., bloom.1 - 30.), 1., true);
        self.bee((bloom.0 - 35., bloom.1 - 45.), 0.70, false);
        self.foreground();
    }

    fn banner(&mut self) {
        let (w, h) = (self.width as f32, self.height as f32);
        self.meadow();
        self.flower((w * 0.25, h * 0.63), 20., 0.19);
        self.flower((w * 0.81, h * 0.72), 18., -0.25);
        self.bee((w * 0.35, h * 0.37), 0.52, true);
        self.bee((w * 0.71, h * 0.38), 0.47, false);
        self.foreground();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cover_keeps_the_wordmark_clear() {
        for (width, height) in [(1020., 600.), (1300., 820.), (3440., 720.), (1020., 1920.)] {
            let mut art = Art::new(width * 0.46, height, &Meadow::Cover);
            art.cover();
            let title = art.width * (art.height / 3);
            assert!(art.pixels[..title].iter().all(|&shade| shade == 0));
            assert!(art.pixels[title..].contains(&PAPER));
        }
    }
}
