//! Paints a finished picture of the ring. Nothing here decides anything.

use std::f32::consts::TAU;

use gpui_kit::{
    App, Background, BorderStyle, Bounds, FontWeight, Hsla, Path, PathBuilder, Pixels, Point, Rgba, ShapedLine,
    SharedString, TextAlign, TextRun, Window, pattern_slash, point, px, quad, size,
};

use crate::{
    label::Label,
    pack::Circle,
    ring::{Camera, OUTER, Span},
    shown::Group,
    theme::{Shades, Theme, fade, mix, narrow},
};

/// The ring with everything on it.
pub(crate) struct Picture {
    pub camera: Camera,
    pub bands: Vec<Band>,
    /// The slice of the bubble under the pointer. It is drawn on top and never too thin to see.
    pub lifted: Option<Band>,
    pub balls: Vec<Ball>,
    pub faint: Rgba,
    pub air: Rgba,
    pub ink: Rgba,
    /// Device pixels per pixel.
    pub scale: f32,
}

/// A slice of the ring.
#[derive(Clone)]
pub(crate) struct Band {
    pub span: Span,
    pub fill: Fill,
    /// How far it stands out, from 0 to 1.
    pub pop: f32,
    pub is_selected: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Fill {
    pub color: Rgba,
    /// Stripes on top of it.
    pub stripes: Option<Hsla>,
}

pub(crate) struct Ball {
    pub circle: Circle,
    pub fill: Rgba,
    /// A line along its edge.
    pub edge: Option<Rgba>,
    /// A line around it, this wide.
    pub outline: Option<f32>,
}

/// The label of a bubble, around a point in the stage.
pub(crate) struct Caption {
    pub x: f32,
    pub y: f32,
    pub label: Label,
    pub color: Hsla,
}

/// Slices thinner than this are drawn together.
const THIN: f32 = 1.2;

impl Fill {
    /// The color of a slice. A part gets its own look as its unit is opened, which is what `tone` says from 0 to 1.
    pub(crate) fn new(shades: Shades, part: Option<(Option<Group>, f32)>, is_unread: bool, theme: &Theme) -> Self {
        let Shades { full, soft, .. } = shades;
        match part {
            None if is_unread => Self { color: soft, stripes: Some(full.into()) },
            None | Some((Some(Group::Suggested), _)) => Self { color: full, stripes: None },
            Some((Some(Group::GrowsBack), tone)) => Self { color: mix(full, soft, tone), stripes: None },
            Some((None, tone)) => Self { color: mix(full, theme.faint, tone), stripes: None },
            Some((Some(Group::YourCall), tone)) => {
                Self { color: mix(full, soft, tone), stripes: Some(fade(full, tone)) }
            }
        }
    }
}

impl Picture {
    pub(crate) fn paint(&self, origin: Point<Pixels>, window: &mut Window) {
        let ring = Compass { camera: self.camera, origin };
        let Camera { r, .. } = self.camera;
        paint(window, ring.disc(0., 0., OUTER * r + 1.), self.faint);
        paint(window, ring.disc(0., 0., r), self.air);

        let mut thin: Option<Band> = None;
        for band in &self.bands {
            let width = (band.span.end - band.span.start) * r;
            if width >= THIN || band.is_selected {
                self.flush(&ring, thin.take(), window);
                self.band(&ring, band, window);
                continue;
            }
            match &mut thin {
                Some(thin) if thin.fill == band.fill => thin.span.end = band.span.end,
                _ => {
                    self.flush(&ring, thin.replace(band.clone()), window);
                }
            }
        }
        self.flush(&ring, thin, window);

        if let Some(lifted) = &self.lifted {
            let middle = (lifted.span.start + lifted.span.end) / 2.;
            let half = ((lifted.span.end - lifted.span.start) / 2.).max(3. / r);
            let span = Span { start: middle - half, end: middle + half };
            self.fill(ring.sector(0.97 * r, OUTER * r + 7., span, 0.), lifted.fill, window);
            paint(window, ring.sector_line(0.97 * r, OUTER * r + 7., span, 0., 2.), self.ink);
        }
        for ball in &self.balls {
            self.ball(&ring, ball, window);
        }
    }

    /// Many thin slices next to each other look a little lighter, as if there were gaps between them.
    fn flush(&self, ring: &Compass, thin: Option<Band>, window: &mut Window) {
        if let Some(mut thin) = thin {
            thin.fill.color = mix(thin.fill.color, self.faint, 0.2);
            self.band(ring, &thin, window);
        }
    }

    fn band(&self, ring: &Compass, band: &Band, window: &mut Window) {
        let r = self.camera.r;
        let angle = band.span.end - band.span.start;
        // A slice that is the whole ring has no neighbor to keep a distance from.
        let gap = if angle > TAU - 1e-4 { 0. } else { (angle * r * 0.2).clamp(0., 2.) };
        let outer = OUTER * r + 7. * band.pop;
        self.fill(ring.sector(1.005 * r, outer, band.span, gap), band.fill, window);
        if band.is_selected && band.pop > 0.1 {
            paint(window, ring.sector_line(1.005 * r, outer, band.span, gap, 2.5 * band.pop), self.ink);
        }
    }

    fn fill(&self, path: Option<Path>, fill: Fill, window: &mut Window) {
        if let Some(stripes) = fill.stripes {
            paint(window, path.clone(), fill.color);
            paint(window, path, pattern_slash(stripes, 7. * self.scale, 8. * self.scale));
        } else {
            paint(window, path, fill.color);
        }
    }

    fn ball(&self, ring: &Compass, ball: &Ball, window: &mut Window) {
        let r = self.camera.r;
        let (x, y) = (ball.circle.x * r, ball.circle.y * r);
        // Something smaller than a pixel would disappear.
        let radius = (ball.circle.r * r).max(1.);
        if radius < 12. {
            // Boxes cost less than paths, and at this size nobody sees that they snap to whole pixels.
            let bounds = Bounds::centered_at(ring.at(x, y), size(px(2. * radius), px(2. * radius)));
            let edge = ball.edge.unwrap_or(ball.fill);
            let width = if ball.edge.is_some() { px(1.5) } else { px(0.) };
            window.paint_quad(quad(bounds, px(radius), ball.fill, width, edge, BorderStyle::Solid));
        } else {
            paint(window, ring.disc(x, y, radius), ball.fill);
            if let Some(edge) = ball.edge {
                paint(window, ring.circle_line(x, y, radius - 0.75, 1.5), edge);
            }
        }
        if let Some(width) = ball.outline {
            paint(window, ring.circle_line(x, y, radius + 2.5, width), self.ink);
        }
    }
}

impl Caption {
    pub(crate) fn paint(&self, origin: Point<Pixels>, window: &mut Window, cx: &mut App) {
        let label = &self.label;
        let mut top = self.y - label.height() / 2.;
        let name = label.name.iter().map(|line| (line, label.font_size, FontWeight::BOLD, label.line()));
        let below = label.below.iter().map(|line| (line, label.below_size(), FontWeight::NORMAL, label.below_line()));
        for (line, font_size, weight, height) in name.chain(below) {
            let line = shape(window, line.clone().into(), font_size, weight, self.color);
            let left = px(self.x) - line.width() / 2.;
            // The only way this fails is a font that is gone, and then the other lines are still worth painting.
            let _ = line.paint(origin + point(left, px(top)), px(height), TextAlign::Left, None, window, cx);
            top += height;
        }
    }
}

/// Lays out one line in the font of the labels.
pub(crate) fn shape(window: &Window, text: SharedString, size: f32, weight: FontWeight, color: Hsla) -> ShapedLine {
    let run = TextRun {
        len: text.len(),
        font: narrow(weight),
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window.text_system().shape_line(text, px(size), &[run], None)
}

/// Draws around the center of the ring. Lengths are in pixels, and angles go clockwise from the top.
struct Compass {
    camera: Camera,
    origin: Point<Pixels>,
}

impl Compass {
    fn at(&self, x: f32, y: f32) -> Point<Pixels> {
        self.origin + point(px(self.camera.x + x), px(self.camera.y + y))
    }

    fn on_circle(&self, r: f32, angle: f32) -> Point<Pixels> {
        self.at(r * angle.sin(), -r * angle.cos())
    }

    fn disc(&self, x: f32, y: f32, r: f32) -> Option<Path> {
        let mut path = PathBuilder::fill();
        self.circle(&mut path, x, y, r);
        path.build().ok()
    }

    fn circle_line(&self, x: f32, y: f32, r: f32, width: f32) -> Option<Path> {
        let mut path = PathBuilder::stroke(px(width));
        self.circle(&mut path, x, y, r);
        path.build().ok()
    }

    fn circle(&self, path: &mut PathBuilder, x: f32, y: f32, r: f32) {
        let around = Self { camera: Camera { x: self.camera.x + x, y: self.camera.y + y, r }, origin: self.origin };
        path.move_to(around.on_circle(r, 0.));
        around.arc(path, r, 0., TAU);
        path.close();
    }

    /// Follows a circle. The curves are short, because long ones bulge.
    fn arc(&self, path: &mut PathBuilder, r: f32, from: f32, to: f32) {
        let steps = ((to - from).abs() / 0.3).ceil().max(1.);
        let step = (to - from) / steps;
        for at in 0..steps as usize {
            let start = from + step * at as f32;
            let control = self.on_circle(r / (step / 2.).cos(), start + step / 2.);
            path.curve_to(self.on_circle(r, start + step), control);
        }
    }

    fn sector(&self, inner: f32, outer: f32, span: Span, gap: f32) -> Option<Path> {
        let mut path = PathBuilder::fill();
        self.edge(&mut path, inner, outer, span, gap);
        path.build().ok()
    }

    fn sector_line(&self, inner: f32, outer: f32, span: Span, gap: f32, width: f32) -> Option<Path> {
        let mut path = PathBuilder::stroke(px(width));
        self.edge(&mut path, inner, outer, span, gap);
        path.build().ok()
    }

    /// The outline of a slice, with half of a gap at each end. The gap is as wide outside as inside.
    fn edge(&self, path: &mut PathBuilder, inner: f32, outer: f32, span: Span, gap: f32) {
        let (inside, outside) = (gap / 2. / inner, gap / 2. / outer);
        path.move_to(self.on_circle(outer, span.start + outside));
        self.arc(path, outer, span.start + outside, span.end - outside);
        path.line_to(self.on_circle(inner, span.end - inside));
        self.arc(path, inner, span.end - inside, span.start + inside);
        path.close();
    }
}

/// A shape without an inside gives no path, and then there is nothing to paint.
fn paint(window: &mut Window, path: Option<Path>, color: impl Into<Background>) {
    if let Some(path) = path {
        window.paint_path(path, color);
    }
}
