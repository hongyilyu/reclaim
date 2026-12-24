//! What the ring and its bubbles look like at any moment, and what is under the pointer.
//!
//! Everything is a function of the time. A new target starts from what is on the screen right now, so a click in the
//! middle of a movement can't leave anything behind.

use std::{
    collections::HashMap,
    f32::consts::TAU,
    rc::{Rc, Weak},
    time::{Duration, Instant},
};

use gpui_kit::SharedString;

use crate::{
    data::UnitId,
    pack::{Circle, Wish, pack},
    shown::{Group, Shown, group_of},
};

/// The outer edge of the ring. Its inner edge is at 1.
pub(crate) const OUTER: f32 = 1.12;
/// The radius of the one bubble of an opened unit.
const OPENED: f32 = 0.74;
/// The share of the ring's inside that bubbles cover when they stand for all of it.
const FILL: f32 = 0.583;
pub(crate) const MOVE: Duration = Duration::from_millis(620);
const ARRIVE: Duration = Duration::from_millis(1100);
const POP: Duration = Duration::from_millis(120);

/// What the ring stands for. The numbers are positions in [`Shown`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Level {
    Disk,
    Section(usize),
    Item(usize),
}

/// A value on its way from one number to another.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Glide {
    from: f32,
    to: f32,
    start: Instant,
    lasts: Duration,
}

impl Glide {
    pub(crate) fn new(from: f32, to: f32, start: Instant, lasts: Duration) -> Self {
        Self { from, to, start, lasts }
    }

    pub(crate) fn at(&self, now: Instant) -> f32 {
        if !self.moves(now) {
            return self.to;
        }
        let part = now.saturating_duration_since(self.start).as_secs_f32() / self.lasts.as_secs_f32();
        lerp(self.from, self.to, part)
    }

    pub(crate) fn moves(&self, now: Instant) -> bool {
        now < self.start + self.lasts
    }

    fn turn(&mut self, to: f32, now: Instant, lasts: Duration) {
        if self.to != to {
            *self = Self::new(self.at(now), to, now, lasts);
        }
    }
}

/// The start and end of a slice, clockwise from the top in radians.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Span {
    pub start: f32,
    pub end: f32,
}

/// Something that moves with the clock of the whole ring.
#[derive(Clone, Copy, Debug)]
struct Way<T> {
    from: T,
    to: T,
}

/// The place and size of the ring in the window, in pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Camera {
    pub x: f32,
    pub y: f32,
    pub r: f32,
}

struct Bubble {
    way: Way<Circle>,
    /// The part of the movement in which this bubble moves, from 0 to 1.
    during: Span,
}

/// A unit whose slice is divided into its parts.
struct Divided {
    item: usize,
    parts: Vec<Piece>,
    /// How far its parts have their own colors, from 0 to 1.
    tone: Way<f32>,
}

struct Piece {
    key: SharedString,
    group: Group,
    /// Its share of the unit's slice, from 0 to 1.
    share: Way<Span>,
    pop: Glide,
}

/// A slice to draw.
#[derive(Clone, Debug)]
pub(crate) struct Slice {
    pub span: Span,
    pub item: usize,
    pub part: Option<PartSlice>,
}

/// What is special about the slice of a part.
#[derive(Clone, Debug)]
pub(crate) struct PartSlice {
    pub key: SharedString,
    pub group: Group,
    /// How far the part has its own color, from 0 to 1.
    pub tone: f32,
    /// How far it stands out, from 0 to 1.
    pub pop: f32,
}

/// What is at a point.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Hit {
    Bubble(usize),
    Slice(usize),
    Part(SharedString),
}

pub(crate) struct Ring {
    pub level: Level,
    clock: Glide,
    /// One for each item.
    spans: Vec<Way<Span>>,
    bubbles: Vec<Bubble>,
    divided: Vec<Divided>,
    camera_from: Option<Camera>,
    /// The units that the numbers stand for.
    ids: Vec<UnitId>,
    shown: Weak<Shown>,
}

impl Ring {
    /// A ring that hasn't appeared yet. [`Ring::aim`] makes it appear.
    pub(crate) fn new(now: Instant) -> Self {
        Self {
            level: Level::Disk,
            clock: Glide::new(1., 1., now, Duration::ZERO),
            spans: Vec::new(),
            bubbles: Vec::new(),
            divided: Vec::new(),
            camera_from: None,
            ids: Vec::new(),
            shown: Weak::new(),
        }
    }

    /// Whether this is what the ring shows, or what it is on its way to.
    pub(crate) fn shows(&self, shown: &Rc<Shown>, level: Level) -> bool {
        self.level == level && std::ptr::eq(self.shown.as_ptr(), Rc::as_ptr(shown))
    }

    /// Starts moving to another level or to new data, from whatever the ring looks like now.
    pub(crate) fn aim(&mut self, shown: &Rc<Shown>, level: Level, camera: Option<Camera>, still: bool, now: Instant) {
        let first = self.ids.is_empty();
        if !self.travels(now) {
            let level = self.level;
            self.divided.retain(|divided| level == Level::Item(divided.item));
        }
        let was: HashMap<&UnitId, usize> = self.ids.iter().enumerate().map(|(at, id)| (id, at)).collect();
        let old = |item: usize| was.get(&shown.items[item].id).copied();

        let targets = spans(shown, level);
        let spans = targets.iter().enumerate().map(|(item, &to)| {
            let from = match old(item) {
                Some(old) => self.span(old, now),
                None if first => Span::default(),
                None => Span { start: to.start, end: to.start },
            };
            Way { from, to }
        });
        let spans = spans.collect();

        let circles = circles(shown, level, &targets);
        let visible = circles.iter().flatten().count();
        let mut nth = 0;
        let bubbles = circles.iter().enumerate().map(|(item, to)| {
            let from = old(item).map(|old| self.circle(old, now));
            let to = to.unwrap_or_else(|| Circle { r: 0., ..from.unwrap_or_default() });
            // A bubble that appears grows where it will stay.
            let from = from.filter(|from| from.r > 0.).unwrap_or(Circle { r: 0., ..to });
            // At first they appear one after the other.
            let begins = if first { 0.2 + 0.4 * nth as f32 / visible.max(1) as f32 } else { 0. };
            nth += usize::from(to.r > 0.);
            Bubble { way: Way { from, to }, during: Span { start: begins, end: if first { begins + 0.4 } else { 1. } } }
        });
        let bubbles = bubbles.collect();

        let mut divided = Vec::new();
        for item in 0..shown.items.len() {
            let before = old(item).and_then(|old| self.divided.iter().find(|divided| divided.item == old));
            let opened = level == Level::Item(item) && !shown.items[item].unit.parts().is_empty();
            if opened || before.is_some() {
                divided.push(divide(shown, item, before, self.progress(now), opened, now));
            }
        }

        self.camera_from = if first { None } else { camera };
        self.level = level;
        self.shown = Rc::downgrade(shown);
        self.ids = shown.items.iter().map(|item| item.id.clone()).collect();
        (self.spans, self.bubbles, self.divided) = (spans, bubbles, divided);
        let lasts = match (still, first) {
            (true, _) => Duration::ZERO,
            (_, true) => ARRIVE,
            _ => MOVE,
        };
        self.clock = Glide::new(0., 1., now, lasts);
    }

    /// Whether anything still moves.
    pub(crate) fn moves(&self, now: Instant) -> bool {
        self.clock.moves(now) || self.divided.iter().flat_map(|divided| &divided.parts).any(|part| part.pop.moves(now))
    }

    /// Whether the ring is on its way to another level or to new data.
    pub(crate) fn travels(&self, now: Instant) -> bool {
        self.clock.moves(now)
    }

    /// How far the movement is, from 0 to 1.
    pub(crate) fn progress(&self, now: Instant) -> f32 {
        self.clock.at(now)
    }

    /// Where the ring is, on its way to where the window wants it.
    pub(crate) fn camera(&self, to: Camera, now: Instant) -> Camera {
        let Some(from) = self.camera_from else { return to };
        let part = ease(self.progress(now));
        Camera { x: lerp(from.x, to.x, part), y: lerp(from.y, to.y, part), r: lerp(from.r, to.r, part) }
    }

    fn span(&self, item: usize, now: Instant) -> Span {
        self.spans[item].at(ease(self.progress(now)))
    }

    /// Where a bubble is now. Its radius is 0 if it isn't there.
    pub(crate) fn circle(&self, item: usize, now: Instant) -> Circle {
        let bubble = &self.bubbles[item];
        let Span { start, end } = bubble.during;
        let part = ease(((self.progress(now) - start) / (end - start)).clamp(0., 1.));
        let Way { from, to } = bubble.way;
        Circle { x: lerp(from.x, to.x, part), y: lerp(from.y, to.y, part), r: lerp(from.r, to.r, part) }
    }

    /// Where a bubble will be. `None` if it won't be there.
    pub(crate) fn goal(&self, item: usize) -> Option<Circle> {
        self.bubbles.get(item).map(|bubble| bubble.way.to).filter(|circle| circle.r > 0.)
    }

    /// Every slice, in order. A unit that is being opened or closed is divided into its parts.
    pub(crate) fn slices(&self, now: Instant) -> Vec<Slice> {
        let mut slices = Vec::with_capacity(self.spans.len());
        let part_way = ease(self.progress(now));
        let at_rest = !self.travels(now);
        for item in 0..self.spans.len() {
            let span = self.span(item, now);
            if span.end <= span.start {
                continue;
            }
            let opened = self.level == Level::Item(item);
            let divided = self.divided.iter().find(|divided| divided.item == item && (opened || !at_rest));
            let Some(divided) = divided else {
                slices.push(Slice { span, item, part: None });
                continue;
            };
            let tone = lerp(divided.tone.from, divided.tone.to, part_way);
            for piece in &divided.parts {
                let share = piece.share.at(part_way);
                let within = |share| lerp(span.start, span.end, share);
                let span = Span { start: within(share.start), end: within(share.end) };
                if span.end > span.start {
                    let (key, group, pop) = (piece.key.clone(), piece.group, piece.pop.at(now));
                    slices.push(Slice { span, item, part: Some(PartSlice { key, group, tone, pop }) });
                }
            }
        }
        slices
    }

    /// Makes parts stand out, such as the selected ones.
    pub(crate) fn pop(&mut self, stands_out: impl Fn(&SharedString) -> bool, still: bool, now: Instant) {
        for piece in self.divided.iter_mut().flat_map(|divided| &mut divided.parts) {
            let to = if stands_out(&piece.key) { 1. } else { 0. };
            piece.pop.turn(to, now, if still { Duration::ZERO } else { POP });
        }
    }

    /// What is at a point in the window. Bubbles that are leaving aren't there anymore.
    pub(crate) fn hit(&self, x: f32, y: f32, camera: Camera, now: Instant) -> Option<Hit> {
        let (x, y) = ((x - camera.x) / camera.r, (y - camera.y) / camera.r);
        let from_center = x.hypot(y);
        if from_center > 0.99 {
            let angle = y.atan2(x) + TAU / 4.;
            let angle = if angle < 0. { angle + TAU } else { angle };
            let mut slices = self.slices(now).into_iter();
            let slice = slices.find(|slice| (slice.span.start..slice.span.end).contains(&angle));
            return slice.filter(|_| from_center < OUTER + 0.05).map(|slice| match slice.part {
                Some(part) => Hit::Part(part.key),
                None => Hit::Slice(slice.item),
            });
        }
        if matches!(self.level, Level::Item(_)) {
            return None;
        }
        // A bubble of a pixel couldn't be hit. Around it, the nearest one counts.
        let reach = 5. / camera.r;
        let hits = (0..self.bubbles.len()).filter(|&item| self.goal(item).is_some()).filter_map(|item| {
            let circle = self.circle(item, now);
            let distance = (circle.x - x).hypot(circle.y - y);
            (distance < circle.r.max(reach)).then_some((distance - circle.r, item))
        });
        hits.min_by(|(a, _), (b, _)| a.total_cmp(b)).map(|(_, item)| Hit::Bubble(item))
    }
}

impl Way<Span> {
    fn at(&self, part: f32) -> Span {
        Span { start: lerp(self.from.start, self.to.start, part), end: lerp(self.from.end, self.to.end, part) }
    }
}

/// The slice of each item once the ring has arrived at a level. Items that aren't on it get an empty one where they
/// would come back.
fn spans(shown: &Shown, level: Level) -> Vec<Span> {
    let whole = match level {
        Level::Disk => shown.total,
        Level::Section(section) => shown.sections[section].size,
        Level::Item(item) => shown.items[item].size,
    };
    let mut before = 0;
    let span = |(at, item): (usize, &crate::shown::Item)| {
        let there = match level {
            Level::Disk => true,
            Level::Section(section) => item.section == section,
            Level::Item(item) => item == at,
        };
        let start = before;
        before += if there { item.size } else { 0 };
        let angle = |bytes: u64| (bytes as f64 / whole.max(1) as f64) as f32 * TAU;
        Span { start: angle(start), end: angle(before) }
    };
    shown.items.iter().enumerate().map(span).collect()
}

/// The bubble of each item once the ring has arrived at a level.
fn circles(shown: &Shown, level: Level, spans: &[Span]) -> Vec<Option<Circle>> {
    let mut circles = vec![None; shown.items.len()];
    let (items, whole, taken) = match level {
        Level::Disk => (0..shown.items.len(), shown.total, crate::around::free_inside(shown.free_share())),
        Level::Section(section) => (shown.sections[section].items.clone(), shown.sections[section].size, None),
        Level::Item(item) => {
            circles[item] = Some(Circle { x: 0., y: 0., r: OPENED });
            return circles;
        }
    };
    let wish = |item: usize| Wish { size: shown.items[item].size, angle: (spans[item].start + spans[item].end) / 2. };
    let wishes: Vec<_> = items.clone().map(wish).collect();
    for (item, circle) in items.zip(pack(&wishes, whole, FILL, taken)) {
        circles[item] = Some(circle);
    }
    circles
}

/// Divides a slice into the parts of its unit, starting from how it is divided now.
fn divide(shown: &Shown, item: usize, before: Option<&Divided>, progress: f32, opened: bool, now: Instant) -> Divided {
    let part_way = ease(progress);
    let unit = &shown.items[item].unit;
    let mut sum = 0;
    let parts = unit.parts().iter().map(|part| {
        let share = |bytes: u64| (bytes as f64 / shown.items[item].size.max(1) as f64) as f32;
        let start = sum;
        sum += part.size.unwrap_or(0);
        let to = Span { start: share(start), end: share(sum) };
        let old = before.and_then(|before| before.parts.iter().find(|piece| piece.key == part.key));
        let gone = || if before.is_some() { Span { start: to.start, end: to.start } } else { to };
        Piece {
            key: part.key.clone(),
            group: group_of(part),
            share: Way { from: old.map_or_else(gone, |old| old.share.at(part_way)), to },
            pop: old.map_or(Glide::new(0., 0., now, Duration::ZERO), |old| old.pop),
        }
    });
    let tone = before.map_or(0., |before| lerp(before.tone.from, before.tone.to, part_way));
    Divided { item, parts: parts.collect(), tone: Way { from: tone, to: if opened { 1. } else { 0. } } }
}

pub(crate) fn lerp(from: f32, to: f32, part: f32) -> f32 {
    // At the end this is exactly `to`, so what has shrunk to nothing is gone.
    from * (1. - part) + to * part
}

/// Starts and ends slowly.
pub(crate) fn ease(part: f32) -> f32 {
    if part < 0.5 { 4. * part.powi(3) } else { 1. - (2. - 2. * part).powi(3) / 2. }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        data::{Contents, Finding, Noun, Part},
        shown::tests::disk,
    };

    const CAMERA: Camera = Camera { x: 450., y: 320., r: 250. };

    /// A disk of 1,000 with 400 free. Its first unit has two parts.
    fn shown() -> Rc<Shown> {
        let mut disk = disk(1_000, 400, &[&[200, 100, 50], &[150, 60], &[40]]);
        let part = |key: &'static str, size, finding| Part {
            key: key.into(),
            name: key.into(),
            what: Noun::default(),
            heading: SharedString::default(),
            size: Some(size),
            finding,
            note: None,
            paths: Vec::new(),
        };
        let parts = vec![part("tree", 150, Some(Finding::GrowsBack)), part("history", 50, None)];
        disk.sections[0].units[0].contents = Contents::Parts(parts);
        Rc::new(Shown::new(disk))
    }

    fn after(start: Instant, ms: u64) -> Instant {
        start + Duration::from_millis(ms)
    }

    fn ring(shown: &Rc<Shown>, now: Instant) -> Ring {
        let mut ring = Ring::new(now);
        ring.aim(shown, Level::Disk, None, true, now);
        ring
    }

    /// How many bytes of the whole ring each slice stands for.
    fn bytes(ring: &Ring, whole: f32, now: Instant) -> Vec<f32> {
        let slices = ring.slices(now);
        for pair in slices.windows(2) {
            assert!((pair[0].span.end - pair[1].span.start).abs() < 1e-4, "there is a gap or an overlap");
        }
        slices.iter().map(|slice| ((slice.span.end - slice.span.start) / TAU * whole).round()).collect()
    }

    #[test]
    fn slices_are_exact_shares_of_the_disk() {
        let (shown, now) = (shown(), Instant::now());
        assert_eq!(bytes(&ring(&shown, now), 1_000., now), [200., 100., 50., 150., 60., 40.]);
    }

    #[test]
    fn opening_a_unit_turns_its_slice_into_the_whole_ring_and_going_back_reverses_it() {
        let (shown, start) = (shown(), Instant::now());
        let mut ring = ring(&shown, start);
        ring.aim(&shown, Level::Item(0), Some(CAMERA), false, start);
        // At first its parts share its slice, in its color.
        assert_eq!(bytes(&ring, 1_000., start), [150., 50., 100., 50., 150., 60., 40.]);
        assert!(ring.slices(start)[..2].iter().all(|slice| slice.part.as_ref().is_some_and(|part| part.tone == 0.)));

        let open = after(start, 1_000);
        assert_eq!(bytes(&ring, 200., open), [150., 50.]);
        assert!(ring.slices(open).iter().all(|slice| slice.part.as_ref().is_some_and(|part| part.tone == 1.)));
        assert!((1..6).all(|item| ring.circle(item, open).r == 0.), "the other bubbles are gone");
        assert!(!ring.moves(open));

        ring.aim(&shown, Level::Disk, Some(CAMERA), false, open);
        assert_eq!(bytes(&ring, 200., open), [150., 50.]);
        let back = after(open, 1_000);
        assert_eq!(bytes(&ring, 1_000., back), [200., 100., 50., 150., 60., 40.]);
        assert!(ring.slices(back).iter().all(|slice| slice.part.is_none()));
    }

    #[test]
    fn a_new_target_starts_from_what_is_there_and_leaves_nothing_behind() {
        let (shown, start) = (shown(), Instant::now());
        let mut ring = ring(&shown, start);
        let mut now = start;
        let levels =
            [Level::Item(0), Level::Section(1), Level::Item(3), Level::Disk, Level::Item(0), Level::Section(0)];
        for (level, pause) in levels.into_iter().cycle().zip([90, 300, 20, 610, 0, 45, 480, 130, 5, 250, 330, 70, 10]) {
            let look = |ring: &Ring| -> Vec<_> {
                (0..6).map(|item| (ring.span(item, now), ring.circle(item, now).r)).collect()
            };
            let before = look(&ring);
            ring.aim(&shown, level, Some(CAMERA), false, now);
            for (before, after) in before.iter().zip(look(&ring)) {
                assert!((before.0.start - after.0.start).abs() + (before.0.end - after.0.end).abs() < 1e-3);
                assert!((before.1 - after.1).abs() < 1e-3, "a bubble jumps from {} to {}", before.1, after.1);
            }
            now = after(now, pause);
        }
        ring.aim(&shown, Level::Disk, Some(CAMERA), false, now);
        now = after(now, 1_000);
        assert_eq!(bytes(&ring, 1_000., now), [200., 100., 50., 150., 60., 40.]);
        assert!(ring.slices(now).iter().all(|slice| slice.part.is_none()));
        assert!(!ring.moves(now));
    }

    #[test]
    fn the_pointer_finds_slices_and_bubbles_but_not_free_space() {
        let (shown, now) = (shown(), Instant::now());
        let ring = ring(&shown, now);
        let on_ring = |share: f32| {
            let (angle, r) = (share * TAU, 1.06 * CAMERA.r);
            ring.hit(CAMERA.x + r * angle.sin(), CAMERA.y - r * angle.cos(), CAMERA, now)
        };
        assert_eq!(on_ring(0.1), Some(Hit::Slice(0)));
        assert_eq!(on_ring(0.29), Some(Hit::Slice(1)));
        assert_eq!(on_ring(0.58), Some(Hit::Slice(5)));
        assert_eq!(on_ring(0.8), None);
        for item in 0..6 {
            let circle = ring.circle(item, now);
            let (x, y) = (CAMERA.x + circle.x * CAMERA.r, CAMERA.y + circle.y * CAMERA.r);
            assert_eq!(ring.hit(x, y, CAMERA, now), Some(Hit::Bubble(item)));
        }
    }
}
