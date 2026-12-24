//! Where the bubbles go: as near to their slice as they fit, without touching, and with areas that compare.
//!
//! Lengths are in ring units. The center of the ring is at 0, and its inner edge is at a distance of 1.

/// A circle, with y pointing down.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Circle {
    pub x: f32,
    pub y: f32,
    pub r: f32,
}

/// Something that wants a bubble next to its slice.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Wish {
    pub size: u64,
    /// The middle of its slice, clockwise from the top, in radians.
    pub angle: f32,
}

/// Bubbles stay inside this.
const EDGE: f32 = 0.95;
/// Between two bubbles.
const GAP: f32 = 0.005;
/// Anything smaller couldn't be seen. It is about one pixel.
pub(crate) const SMALLEST: f32 = 0.0045;
/// Cells along one side of the square around the ring.
const CELLS: usize = 400;
const CELL: f32 = 2. / CELLS as f32;

/// Places a circle for each wish. A circle for all of `whole` would cover this share of the ring's inside: `fill`.
///
/// Every circle uses the same scale. If they don't fit at the scale that `fill` asks for, all of them shrink. None of
/// them covers what is `taken`. Only dots that find no room among thousands of others cover something.
pub(crate) fn pack(wishes: &[Wish], whole: u64, fill: f32, taken: Option<Circle>) -> Vec<Circle> {
    let mut order: Vec<usize> = (0..wishes.len()).collect();
    order.sort_by_key(|&at| std::cmp::Reverse(wishes[at].size));
    let mut scale = (fill / whole.max(1) as f32).sqrt();
    loop {
        if let Some(circles) = place(wishes, &order, scale, taken) {
            return circles;
        }
        scale *= 0.96;
    }
}

/// Places the biggest first, each in the free spot nearest to where it wants to be. `None` if one doesn't fit.
fn place(wishes: &[Wish], order: &[usize], scale: f32, taken: Option<Circle>) -> Option<Vec<Circle>> {
    let mut room = Room::new(taken);
    let mut circles = vec![Circle::default(); wishes.len()];
    for &at in order {
        let Wish { size, angle } = wishes[at];
        let r = ((size as f32).sqrt() * scale).max(SMALLEST);
        let reach = (0.9 - r).max(0.);
        let (x, y) = (reach * angle.sin(), -reach * angle.cos());
        // Making everything smaller wouldn't make a dot smaller, so it can't wait for that.
        let circle = room.nearest(x, y, r).or_else(|| (r <= SMALLEST).then_some(Circle { x, y, r }))?;
        room.take(circle);
        circles[at] = circle;
    }
    Some(circles)
}

/// The space that is left.
struct Room {
    /// For each point of a grid, how big a circle around it could still be.
    free: Vec<f32>,
    /// The size that the last searches were for.
    need: f32,
    /// Where they started, and how far from there nothing of that size fits anymore.
    full: Vec<(f32, f32, f32)>,
}

impl Room {
    fn new(taken: Option<Circle>) -> Self {
        let free = |at| {
            let (x, y) = (middle(at % CELLS), middle(at / CELLS));
            let inside = EDGE - x.hypot(y);
            taken.map_or(inside, |taken| inside.min((x - taken.x).hypot(y - taken.y) - taken.r))
        };
        Self { free: (0..CELLS * CELLS).map(free).collect(), need: 0., full: Vec::new() }
    }

    /// Finds the free spot for a circle that is nearest to a point.
    fn nearest(&mut self, x: f32, y: f32, r: f32) -> Option<Circle> {
        let need = needed(r);
        if need != self.need {
            self.need = need;
            self.full.clear();
        }
        // Space only gets less, so what was full for this size still is.
        let full = self.full.iter().map(|&(from_x, from_y, far)| far - (from_x - x).hypot(from_y - y));
        let full = full.fold(0., f32::max) / CELL - 2.;

        let (column, row) = (cell(x), cell(y));
        let mut best = None;
        let mut best_distance = f32::INFINITY;
        // Squares around the point, each one cell bigger. Nothing in a later square is nearer than its side.
        for ring in ((full / 2_f32.sqrt()).max(0.) as isize)..CELLS as isize {
            if best_distance <= (ring - 1) as f32 * CELL {
                break;
            }
            // Only what is farther than what was full, and nearer than the best so far.
            let along = |distance: f32| (distance * distance - (ring * ring) as f32).max(0.).sqrt();
            let farthest = along(best_distance / CELL + 1.).min(ring as f32);
            let mut look = |column: isize, row: isize| {
                let inside = 0..CELLS as isize;
                if !inside.contains(&column) || !inside.contains(&row) {
                    return;
                }
                let (column, row) = (column as usize, row as usize);
                let distance = (middle(column) - x).hypot(middle(row) - y);
                if distance < best_distance && self.free[row * CELLS + column] >= need {
                    best_distance = distance;
                    best = Some(Circle { x: middle(column), y: middle(row), r });
                }
            };
            for along in along(full) as isize..=farthest as isize {
                for along in [along, -along] {
                    look(column + along, row - ring);
                    look(column + along, row + ring);
                    look(column - ring, row + along);
                    look(column + ring, row + along);
                }
            }
        }
        self.full.push((x, y, best_distance));
        best
    }

    /// Takes the space of a circle. What is placed later is never bigger, so only points near it change.
    fn take(&mut self, circle: Circle) {
        let near = circle.r * 2. + GAP;
        let cells = |at: f32| cell(at - near).max(0) as usize..=(cell(at + near).max(0) as usize).min(CELLS - 1);
        for row in cells(circle.y) {
            for column in cells(circle.x) {
                let free = (middle(column) - circle.x).hypot(middle(row) - circle.y) - circle.r - GAP;
                let room = &mut self.free[row * CELLS + column];
                *room = room.min(free);
            }
        }
    }
}

/// The space that a small circle needs, in steps of 5%. Circles of about the same size need the same, so that a search
/// for one of them helps the next.
fn needed(r: f32) -> f32 {
    if r < 0.03 { 1.05_f32.powf((r.ln() / 1.05_f32.ln()).ceil()) } else { r }
}

fn middle(cell: usize) -> f32 {
    (cell as f32 + 0.5) * CELL - 1.
}

fn cell(at: f32) -> isize {
    ((at + 1.) / CELL) as isize
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;

    use super::*;

    /// Wishes around the ring for these sizes, as slices of a disk with this much free space.
    fn wishes(sizes: &[u64], free: u64) -> (Vec<Wish>, u64) {
        let whole = sizes.iter().sum::<u64>() + free;
        let mut before = 0;
        let wish = |&size: &u64| {
            let angle = (before as f32 + size as f32 / 2.) / whole as f32 * TAU;
            before += size;
            Wish { size, angle }
        };
        (sizes.iter().map(wish).collect(), whole)
    }

    fn check(sizes: &[u64], free: u64) -> Vec<Circle> {
        let (wishes, whole) = wishes(sizes, free);
        let circles = pack(&wishes, whole, 0.583, None);
        for (at, a) in circles.iter().enumerate() {
            assert!(a.x.hypot(a.y) + a.r <= EDGE + 1e-4, "{a:?} is outside");
            for b in &circles[at + 1..] {
                assert!((a.x - b.x).hypot(a.y - b.y) >= a.r + b.r, "{a:?} and {b:?} overlap");
            }
        }
        let Some(biggest) = sizes.iter().zip(&circles).max_by_key(|(size, _)| **size) else { return circles };
        for (size, circle) in sizes.iter().zip(&circles).filter(|(_, circle)| circle.r > SMALLEST) {
            let (area, share) = ((circle.r / biggest.1.r).powi(2), *size as f32 / *biggest.0 as f32);
            assert!((area - share).abs() < 0.001, "an area of {area} stands for {share}");
        }
        circles
    }

    #[test]
    fn bubbles_never_overlap_and_their_areas_compare() {
        check(&[187, 41, 28, 14, 9, 6, 41, 36, 14, 11, 21, 16, 9, 74, 22, 12], 383);
        check(&[500, 500], 0);
        check(&[1; 7], 0);
        check(&[1_000_000, 1, 1, 1], 0);
        check(&[1], 1_000);
        check(&[0, 0, 0], 10);
        check(&[], 10);
    }

    #[test]
    fn a_full_disk_with_1500_projects_fits() {
        let sizes: Vec<u64> = (1..=1_500).map(|at| 40_000_000_000 / (at * at / 40 + 1)).collect();
        check(&sizes, 0);
    }

    #[test]
    fn more_units_than_there_is_room_for_dots_still_get_a_place() {
        let mut sizes = vec![1; 20_000];
        sizes[0] = 10_000_000;
        let (wishes, whole) = wishes(&sizes, 0);
        let circles = pack(&wishes, whole, 0.583, None);
        assert_eq!(circles.len(), 20_000);
        assert!(circles[0].r > 0.7, "dots don't make the others smaller");
    }

    #[test]
    fn bubbles_stay_out_of_what_is_taken() {
        let taken = Circle { x: -0.4, y: -0.4, r: 0.3 };
        let (wishes, whole) = wishes(&[300, 200, 100, 50, 10, 5, 1], 300);
        for circle in pack(&wishes, whole, 0.583, Some(taken)) {
            assert!((circle.x - taken.x).hypot(circle.y - taken.y) >= circle.r + taken.r);
        }
    }

    #[test]
    fn a_bubble_that_has_room_sits_next_to_its_slice() {
        let circles = check(&[100, 100], 1_800);
        for (circle, turns) in circles.iter().zip([0.025_f32, 0.075]) {
            let angle = circle.x.atan2(-circle.y) / TAU;
            assert!((angle - turns).abs() < 0.03, "{angle} is far from {turns}");
            assert!(circle.x.hypot(circle.y) + circle.r > 0.85);
        }
    }
}
