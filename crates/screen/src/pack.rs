//! Where the bubbles go: as near to their slice as they fit, without touching, and with areas that compare.
//!
//! Lengths are in ring units. The center of the ring is at 0, and its inner edge is at a distance of 1.

use std::ops::RangeInclusive;

/// A circle, with y pointing down.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Circle {
    pub x: f32,
    pub y: f32,
    pub r: f32,
}

/// Something that wants a bubble next to its slice.
#[derive(Clone, Copy, Debug, PartialEq)]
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
/// The square around the ring is divided in two this many times, across and down.
const LEVELS: usize = 9;
/// Cells along one side of it.
const CELLS: usize = 1 << LEVELS;
const CELL: f32 = 2. / CELLS as f32;

/// Places a circle for each wish. A circle for all of `whole` would cover this share of the ring's inside: `fill`.
///
/// Every circle uses the same scale. If they don't fit at the scale that `fill` asks for, all of them shrink. None of
/// them covers what is `taken`. Only dots that find no room among thousands of others cover something.
pub(crate) fn pack(wishes: &[Wish], whole: u64, fill: f32, taken: Option<Circle>) -> Vec<Circle> {
    let mut order: Vec<usize> = (0..wishes.len()).collect();
    order.sort_by_key(|&at| std::cmp::Reverse(wishes[at].size));
    let mut scale = (fill / whole.max(1) as f32).sqrt();
    let room = Room::new(taken);
    loop {
        let fitted = match place(wishes, &order, scale, room.clone()) {
            Ok(circles) => return circles,
            Err(fitted) => fitted,
        };
        // Many small ones fill about the same space at any scale, so what fitted this time tells how much smaller they
        // have to be. A few big ones fit in other ways once they are smaller, so those are tried step by step.
        let area = |of: &[usize]| of.iter().map(|&at| wishes[at].size as f32).sum::<f32>();
        let steps = match fitted {
            ..MANY => 1.,
            _ => ((area(&order[..fitted]) / area(&order)).ln() / 2. / STEP.ln()).round(),
        };
        scale *= STEP.powf(steps.max(1.));
    }
}

/// How much smaller everything gets if it doesn't fit.
const STEP: f32 = 0.96;
/// With this many circles, one of them takes about a hundredth of the space, and how they fit doesn't depend on it.
const MANY: usize = 100;

/// Places the biggest first, each in the free spot nearest to where it wants to be. If one doesn't fit, this says how
/// many did.
fn place(wishes: &[Wish], order: &[usize], scale: f32, mut room: Room) -> Result<Vec<Circle>, usize> {
    let mut circles = vec![Circle::default(); wishes.len()];
    for (nth, &at) in order.iter().enumerate() {
        let Wish { size, angle } = wishes[at];
        let r = ((size as f32).sqrt() * scale).max(SMALLEST);
        let reach = (0.9 - r).max(0.);
        let (x, y) = (reach * angle.sin(), -reach * angle.cos());
        // Making everything smaller wouldn't make a dot smaller, so it can't wait for that.
        let circle = room.nearest(x, y, r).or_else(|| (r <= SMALLEST).then_some(Circle { x, y, r })).ok_or(nth)?;
        room.take(circle);
        circles[at] = circle;
    }
    Ok(circles)
}

/// The space that is left.
#[derive(Clone)]
struct Room {
    /// First the cells, and for the middle of each, how big a circle around it could still be. Then squares of four
    /// cells, of 16 and so on up to the whole square, each with the most that fits in it. So a search can leave out
    /// every square that is full.
    levels: Vec<Vec<f32>>,
}

/// What is searched for, and the best that was found.
struct Search {
    x: f32,
    y: f32,
    r: f32,
    best: Option<(f32, f32)>,
    distance: f32,
}

impl Room {
    fn new(taken: Option<Circle>) -> Self {
        let free = |at| {
            let (x, y) = (middle(at % CELLS), middle(at / CELLS));
            let inside = EDGE - x.hypot(y);
            taken.map_or(inside, |taken| inside.min((x - taken.x).hypot(y - taken.y) - taken.r))
        };
        let mut levels = vec![(0..CELLS * CELLS).map(free).collect()];
        levels.extend((1..=LEVELS).map(|level| vec![0.; (CELLS >> level).pow(2)]));
        let mut room = Self { levels };
        room.sum_up(0..=CELLS - 1, 0..=CELLS - 1);
        room
    }

    /// Works out what fits in the bigger squares after these cells changed.
    fn sum_up(&mut self, columns: RangeInclusive<usize>, rows: RangeInclusive<usize>) {
        for level in 1..=LEVELS {
            let side = CELLS >> level;
            let (smaller, bigger) = self.levels.split_at_mut(level);
            let (smaller, bigger) = (&smaller[level - 1], &mut bigger[0]);
            for row in rows.start() >> level..=rows.end() >> level {
                for column in columns.start() >> level..=columns.end() >> level {
                    let first = row * 4 * side + column * 2;
                    let (above, below) = (&smaller[first..first + 2], &smaller[first + 2 * side..first + 2 * side + 2]);
                    bigger[row * side + column] = above[0].max(above[1]).max(below[0].max(below[1]));
                }
            }
        }
    }

    /// Finds the free spot for a circle that is nearest to a point.
    fn nearest(&self, x: f32, y: f32, r: f32) -> Option<Circle> {
        let mut search = Search { x, y, r, best: None, distance: f32::INFINITY };
        self.look(LEVELS, 0, 0, &mut search);
        search.best.map(|(x, y)| Circle { x, y, r })
    }

    /// Looks into a square, unless nothing fits in it or something nearer was found already.
    fn look(&self, level: usize, column: usize, row: usize, search: &mut Search) {
        if self.levels[level][row * (CELLS >> level) + column] < search.r {
            return;
        }
        // From the first to the last middle of a cell in it.
        let ends = |at: usize| (middle(at << level), middle(((at + 1) << level) - 1));
        let ((left, right), (top, bottom)) = (ends(column), ends(row));
        let across = (left - search.x).max(search.x - right).max(0.);
        let down = (top - search.y).max(search.y - bottom).max(0.);
        let distance = across.hypot(down);
        if distance >= search.distance {
            return;
        }
        if level == 0 {
            (search.best, search.distance) = (Some((left, top)), distance);
            return;
        }
        // The nearest quarter comes first, because that leaves out the most.
        let near_column = usize::from(search.x > (left + right) / 2.);
        let near_row = usize::from(search.y > (top + bottom) / 2.);
        for (other_column, other_row) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let (column, row) = (column * 2 + (near_column ^ other_column), row * 2 + (near_row ^ other_row));
            self.look(level - 1, column, row, search);
        }
    }

    /// Takes the space of a circle. What is placed later is never bigger, so only points near it change.
    fn take(&mut self, circle: Circle) {
        let near = circle.r * 2. + GAP;
        let cells = |at: f32| cell(at - near)..=cell(at + near);
        let (columns, rows) = (cells(circle.x), cells(circle.y));
        for row in rows.clone() {
            for column in columns.clone() {
                let free = (middle(column) - circle.x).hypot(middle(row) - circle.y) - circle.r - GAP;
                let room = &mut self.levels[0][row * CELLS + column];
                *room = room.min(free);
            }
        }
        self.sum_up(columns, rows);
    }
}

fn middle(cell: usize) -> f32 {
    (cell as f32 + 0.5) * CELL - 1.
}

/// The cell that something is in, or the nearest one.
fn cell(at: f32) -> usize {
    (((at + 1.) / CELL).max(0.) as usize).min(CELLS - 1)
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
