//! Where the names of the sections and the free space go around the ring.

use crate::{
    pack::Circle,
    ring::{Camera, OUTER, Span, lerp},
};

/// The height of a name with its size below it.
pub(crate) const HEIGHT: f32 = 40.;
/// Between two names, and between a name and the ring.
const GAP: f32 = 4.;
const BESIDE: f32 = 14.;
/// The height of the free space above the ring.
const ABOVE: f32 = 32.;

/// Where a name goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Spot {
    pub top: f32,
    /// The side of the name that is next to the ring.
    pub x: f32,
    /// Whether the name is on the right side of the ring, and starts at `x`.
    pub is_right: bool,
}

/// Finds a place for a name next to each slice. Names never cover the ring or each other.
pub(crate) fn spots(slices: &[Span], camera: Camera, height: f32, is_free_above: bool) -> Vec<Spot> {
    let outer = camera.r * OUTER;
    let middle = |span: &Span| (span.start + span.end) / 2.;
    let mut spots: Vec<_> = slices
        .iter()
        .map(|span| {
            let angle = middle(span);
            let top = camera.y - angle.cos() * (outer + 16.) - 16.;
            Spot { top, x: angle.sin() * (outer + BESIDE), is_right: angle.sin() >= 0. }
        })
        .collect();

    for is_right in [true, false] {
        let mut side: Vec<usize> = (0..spots.len()).filter(|&at| spots[at].is_right == is_right).collect();
        side.sort_by(|&a, &b| spots[a].top.total_cmp(&spots[b].top));
        let mut top = if is_free_above && !is_right { camera.y - outer + GAP } else { GAP };
        for &at in &side {
            spots[at].top = spots[at].top.max(top);
            top = spots[at].top + HEIGHT + GAP;
        }
        let mut bottom = height - GAP;
        for &at in side.iter().rev() {
            spots[at].top = spots[at].top.min(bottom - HEIGHT);
            bottom = spots[at].top - GAP;
        }
    }
    for spot in &mut spots {
        let (above, below) = (camera.y - (spot.top + HEIGHT), spot.top - camera.y);
        // How far the nearest line of the name is above or below the center.
        let distance = above.max(below).max(0.);
        let beside = (outer * outer - distance * distance).max(0.).sqrt();
        let x = if beside > 0. { beside + BESIDE } else { spot.x.abs().max(8.) };
        spot.x = camera.x + if spot.is_right { x } else { -x };
    }
    spots
}

/// The space inside the ring that the free space is written in, in ring units. `None` if there is too little of it,
/// and then it is written above the ring. Bubbles stay out of it.
pub(crate) fn free_inside(share: f32) -> Option<Circle> {
    (share > 0.14).then(|| {
        let distance = lerp(0.7, 0.3, ((share - 0.14) / 0.4).min(1.));
        let angle = -share * std::f32::consts::PI;
        Circle { x: distance * angle.sin(), y: -distance * angle.cos(), r: (share * 1.05).clamp(0.17, 0.37) }
    })
}

/// The free space above the ring: the middle of its slice, and the line its text stands on.
pub(crate) fn free_above(share: f32, camera: Camera) -> (f32, f32) {
    let outer = camera.r * OUTER;
    (camera.x - (share * std::f32::consts::PI).sin() * outer, camera.y - outer - ABOVE)
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;

    use super::*;

    fn check(shares: &[f32], free: f32) {
        for (width, height) in [(560., 636.), (900., 636.), (1300., 780.), (1300., 420.)] {
            let r = ((width / 2. - 136.0_f32).min(height / 2. - 34.)) / 1.13;
            let camera = Camera { x: width / 2., y: height / 2., r };
            let mut before = 0.;
            let slice = |share: &f32| {
                let start = before;
                before += share * TAU;
                Span { start, end: before }
            };
            let slices: Vec<_> = shares.iter().map(slice).collect();
            let spots = spots(&slices, camera, height, free_inside(free).is_none());
            for (at, a) in spots.iter().enumerate() {
                assert!(a.top >= 0. && a.top + HEIGHT <= height, "{a:?} is outside of {height}");
                let nearest_y = camera.y.clamp(a.top, a.top + HEIGHT);
                let distance = (a.x - camera.x).hypot(nearest_y - camera.y);
                assert!(distance >= r * OUTER, "{a:?} covers the ring in {width}x{height}");
                for b in &spots[at + 1..] {
                    assert!(a.is_right != b.is_right || (a.top - b.top).abs() >= HEIGHT, "{a:?} covers {b:?}");
                }
            }
        }
    }

    #[test]
    fn names_never_cover_the_ring_or_each_other() {
        check(&[0.31, 0.13, 0.05, 0.12, 0.06], 0.33);
        check(&[0.38, 0.34, 0.09, 0.18, 0.005], 0.005);
        check(&[0.001, 0.001, 0.001, 0.001, 0.001], 0.995);
        check(&[0.9, 0.025, 0.025, 0.025, 0.025], 0.);
        check(&[0.46, 0.01, 0.01, 0.01, 0.01], 0.5);
    }
}
