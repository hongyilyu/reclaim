//! What the ring and its bubbles look like at any moment, and what is under the pointer.
//!
//! Everything is a function of the time. A new target starts from what is on the screen right now, so a click in the
//! middle of a movement can't leave anything behind.

use std::{
    collections::HashMap,
    f32::consts::TAU,
    ops::Range,
    time::{Duration, Instant},
};

use gpui_kit::SharedString;

use crate::{
    data::UnitId,
    pack::{Circle, Wish, pack},
    shown::{Group, Item, Shown, group_of},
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
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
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
    group: Option<Group>,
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
    /// `None` for a part that stays.
    pub group: Option<Group>,
    /// How far the part has its own color, from 0 to 1.
    pub tone: f32,
    /// How far it stands out, from 0 to 1.
    pub pop: f32,
}

/// What is at a point. It has names instead of positions, because newer data can move everything.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Hit {
    Bubble(UnitId),
    /// The one bubble of the opened unit.
    Opened,
    Slice(UnitId),
    /// A part of the opened unit.
    Part(SharedString),
}

pub(crate) struct Ring {
    pub level: Level,
    /// Whether an opened unit is next to it, so that it has less space.
    pub is_beside: bool,
    clock: Glide,
    /// One for each item.
    spans: Vec<Way<Span>>,
    bubbles: Vec<Bubble>,
    divided: Vec<Divided>,
    camera_from: Option<Camera>,
    /// The units that the numbers stand for.
    ids: Vec<UnitId>,
    /// [`Shown::version`] of the data it shows. `None` as long as it hasn't appeared.
    version: Option<u64>,
    /// The bubbles of each level as they were packed last. That takes the most time when the ring goes somewhere.
    packed: HashMap<Level, Packed>,
}

/// What was packed, and where everything went.
struct Packed {
    wishes: Vec<Wish>,
    whole: u64,
    taken: Option<Circle>,
    circles: Vec<Circle>,
}

impl Ring {
    /// A ring that hasn't appeared yet. [`Ring::aim`] makes it appear.
    pub(crate) fn new(now: Instant) -> Self {
        Self {
            level: Level::Disk,
            is_beside: false,
            clock: Glide::new(1., 1., now, Duration::ZERO),
            spans: Vec::new(),
            bubbles: Vec::new(),
            divided: Vec::new(),
            camera_from: None,
            ids: Vec::new(),
            version: None,
            packed: HashMap::new(),
        }
    }

    /// Whether it hasn't appeared yet.
    pub(crate) fn is_new(&self) -> bool {
        self.version.is_none()
    }

    /// Whether this is what the ring shows, or what it is on its way to.
    pub(crate) fn shows(&self, shown: &Shown, level: Level, is_beside: bool) -> bool {
        (self.version, self.level, self.is_beside) == (Some(shown.version), level, is_beside)
    }

    /// Starts moving to another level or to new data, from whatever the ring looks like now.
    pub(crate) fn aim(
        &mut self,
        shown: &Shown,
        (level, is_beside): (Level, bool),
        camera: Option<Camera>,
        still: bool,
        now: Instant,
    ) {
        let first = self.is_new();
        let targets = spans(shown, level);
        let circles = self.circles(shown, level, &targets);
        if !self.travels(now) {
            let level = self.level;
            self.divided.retain(|divided| level == Level::Item(divided.item));
        }
        let was: HashMap<&UnitId, usize> = self.ids.iter().enumerate().map(|(at, id)| (id, at)).collect();
        let old = |item: usize| was.get(&shown.items[item].id).copied();

        let starts = (0..targets.len()).map(|item| match old(item) {
            Some(old) => Some(self.span(old, now)),
            None => first.then(Span::default),
        });
        let spans = ways(starts, &targets);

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
        let bubbles: Vec<Bubble> = bubbles.collect();

        let mut divided = Vec::new();
        for item in 0..shown.items.len() {
            let before = old(item).and_then(|old| self.divided.iter().find(|divided| divided.item == old));
            let unit = &shown.items[item];
            let has_slices = unit.size > 0 && !unit.parts().is_empty();
            let opened = level == Level::Item(item) && has_slices;
            if opened || (before.is_some() && has_slices) {
                divided.push(divide(shown, item, before, self.progress(now), opened, now));
            }
        }

        // Newer data is often the same. Then everything goes on as it was, also if it is on its way.
        let goals = |parts: &[Divided]| -> Vec<(SharedString, Option<Group>, Span)> {
            let opened = parts.iter().filter(|divided| level == Level::Item(divided.item));
            opened
                .flat_map(|divided| &divided.parts)
                .map(|part| (part.key.clone(), part.group, part.share.to))
                .collect()
        };
        let is_same = !first
            && (self.level, self.is_beside) == (level, is_beside)
            && self.ids.iter().eq(shown.items.iter().map(|item| &item.id))
            && self.spans.iter().map(|way| way.to).eq(targets)
            && (0..circles.len()).all(|item| self.goal(item) == circles[item].filter(|circle| circle.r > 0.))
            && goals(&self.divided) == goals(&divided);
        if is_same {
            self.version = Some(shown.version);
            return;
        }

        self.camera_from = if first { None } else { camera };
        self.is_beside = is_beside;
        self.level = level;
        self.version = Some(shown.version);
        self.ids = shown.items.iter().map(|item| item.id.clone()).collect();
        (self.spans, self.bubbles, self.divided) = (spans, bubbles, divided);
        let lasts = match (still, first) {
            (true, _) => Duration::ZERO,
            (_, true) => ARRIVE,
            _ => MOVE,
        };
        self.clock = Glide::new(0., 1., now, lasts);
    }

    /// The bubble of each item once the ring has arrived at a level.
    fn circles(&mut self, shown: &Shown, level: Level, spans: &[Span]) -> Vec<Option<Circle>> {
        let mut circles = vec![None; shown.items.len()];
        let (items, whole, taken) = match level {
            Level::Disk => {
                let taken = shown.free_share().and_then(crate::around::free_inside);
                (0..shown.items.len(), shown.total, taken)
            }
            Level::Section(section) => (shown.sections[section].items.clone(), shown.sections[section].size, None),
            Level::Item(item) => {
                circles[item] = Some(Circle { x: 0., y: 0., r: OPENED });
                return circles;
            }
        };
        let wish = |&item: &usize| {
            let angle = (spans[item].start + spans[item].end) / 2.;
            Wish { size: shown.items[item].size, angle }
        };
        let items: Vec<usize> = items.filter(|&item| shown.items[item].is_listed).collect();
        let wishes: Vec<_> = items.iter().map(wish).collect();
        let is_same = |was: &&Packed| (&was.wishes, was.whole, was.taken) == (&wishes, whole, taken);
        if self.packed.get(&level).filter(is_same).is_none() {
            let circles = pack(&wishes, whole, FILL, taken);
            self.packed.insert(level, Packed { wishes, whole, taken, circles });
        }
        for (item, circle) in items.into_iter().zip(&self.packed[&level].circles) {
            circles[item] = Some(*circle);
        }
        circles
    }

    /// Whether anything still moves.
    pub(crate) fn moves(&self, now: Instant) -> bool {
        self.clock.moves(now) || self.divided.iter().flat_map(|divided| &divided.parts).any(|part| part.pop.moves(now))
    }

    /// Whether the ring is on its way to another level or to new data.
    pub(crate) fn travels(&self, now: Instant) -> bool {
        self.clock.moves(now)
    }

    /// The clock of the movement to another level or to new data.
    pub(crate) fn clock(&self) -> Glide {
        self.clock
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

    /// The arc of the ring that some items will share, next to each other.
    pub(crate) fn arc(&self, items: Range<usize>) -> Span {
        let ways = &self.spans[items];
        let ends = ways.first().zip(ways.last());
        ends.map_or(Span::default(), |(first, last)| Span { start: first.to.start, end: last.to.end })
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
        for divided in &mut self.divided {
            // The parts of a unit that is closing can have the same keys.
            let is_open = self.level == Level::Item(divided.item);
            for piece in &mut divided.parts {
                let to = if is_open && stands_out(&piece.key) { 1. } else { 0. };
                piece.pop.turn(to, now, if still { Duration::ZERO } else { POP });
            }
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
                Some(part) if self.level == Level::Item(slice.item) => Hit::Part(part.key),
                _ => Hit::Slice(self.ids[slice.item].clone()),
            });
        }
        if let Level::Item(item) = self.level {
            let circle = self.circle(item, now);
            return ((circle.x - x).hypot(circle.y - y) < circle.r).then_some(Hit::Opened);
        }
        // A bubble of a pixel couldn't be hit. Around it, the nearest one counts.
        let reach = 5. / camera.r;
        let hits = (0..self.bubbles.len()).filter(|&item| self.goal(item).is_some()).filter_map(|item| {
            let circle = self.circle(item, now);
            let distance = (circle.x - x).hypot(circle.y - y);
            (distance < circle.r.max(reach)).then_some((distance - circle.r, item))
        });
        hits.min_by(|(a, _), (b, _)| a.total_cmp(b)).map(|(_, item)| Hit::Bubble(self.ids[item].clone()))
    }
}

impl Way<Span> {
    fn at(&self, part: f32) -> Span {
        Span { start: lerp(self.from.start, self.to.start, part), end: lerp(self.from.end, self.to.end, part) }
    }
}

/// How slices get to their new places. `from` has where each of them is now, and a new one opens between its neighbors.
/// If some trade places they would slide over each other, so then all of them take their new places at once.
fn ways(from: impl Iterator<Item = Option<Span>>, to: &[Span]) -> Vec<Way<Span>> {
    let mut edge = 0.;
    let ways = from.zip(to).map(|(from, &to)| {
        let from = from.unwrap_or(Span { start: edge, end: edge });
        edge = from.end;
        Way { from, to }
    });
    let ways: Vec<_> = ways.collect();
    let in_order = ways.windows(2).all(|pair| pair[0].from.end <= pair[1].from.start + 1e-4);
    if in_order { ways } else { to.iter().map(|&to| Way { from: to, to }).collect() }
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
    let span = |(at, item): (usize, &Item)| {
        let there = match level {
            Level::Disk => true,
            Level::Section(section) => item.section == section,
            Level::Item(item) => item == at,
        };
        if whole == 0 && level == Level::Item(at) {
            // Something of 0 bytes is all there is to see too.
            return Span { start: 0., end: TAU };
        }
        let start = before;
        before += if there { item.size } else { 0 };
        let angle = |bytes: u64| (bytes as f64 / whole.max(1) as f64) as f32 * TAU;
        Span { start: angle(start), end: angle(before) }
    };
    let mut spans: Vec<_> = shown.items.iter().enumerate().map(span).collect();
    if let (0, Level::Item(item)) = (whole, level) {
        // Those after it wait at the end.
        spans[item + 1..].fill(Span { start: TAU, end: TAU });
    }
    spans
}

/// Divides a slice into the parts of its unit, starting from how it is divided now.
fn divide(shown: &Shown, item: usize, before: Option<&Divided>, progress: f32, opened: bool, now: Instant) -> Divided {
    let part_way = ease(progress);
    let old = |key: &SharedString| before.and_then(|before| before.parts.iter().find(|piece| piece.key == *key));
    let parts = shown.items[item].parts();
    let share = |bytes: u64| (bytes as f64 / shown.items[item].size.max(1) as f64) as f32;
    let mut sum = 0;
    let to = parts.iter().map(|part| {
        let start = share(sum);
        sum += part.size.unwrap_or(0);
        Span { start, end: share(sum) }
    });
    let to: Vec<_> = to.collect();
    let from = parts.iter().zip(&to).map(|(part, &to)| match old(&part.key) {
        Some(old) => Some(old.share.at(part_way)),
        // The parts of a unit that wasn't divided yet only change their color.
        None => before.is_none().then_some(to),
    });
    let parts = parts.iter().zip(ways(from, &to)).map(|(part, share)| Piece {
        key: part.key.clone(),
        group: group_of(part),
        share,
        pop: old(&part.key).map_or(Glide::new(0., 0., now, Duration::ZERO), |old| old.pop),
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
        data::{Contents, Finding},
        shown::tests::{disk, part},
    };

    const CAMERA: Camera = Camera { x: 450., y: 320., r: 250. };

    /// A disk of 1,000 with 400 free. Its first unit has two parts.
    fn shown() -> Shown {
        let mut disk = disk(1_000, 400, &[&[200, 100, 50], &[150, 60], &[40]]);
        let parts = vec![part("tree", 150, Some(Finding::GrowsBack)), part("history", 50, None)];
        disk.sections[0].units[0].contents = Contents::Parts(parts);
        Shown::new(disk)
    }

    #[test]
    fn numbers_that_make_no_sense_still_make_a_ring() {
        let start = Instant::now();
        let mut disk = disk(1_000, u64::MAX, &[&[u64::MAX, 1]]);
        disk.sections[0].units[0].contents =
            Contents::Parts(vec![part("a", u64::MAX, None), part("b", u64::MAX, None)]);
        let shown = Shown::new(disk);
        for level in [Level::Disk, Level::Section(0), Level::Item(0)] {
            let mut ring = Ring::new(start);
            ring.aim(&shown, (level, false), None, true, start);
            assert!(ring.slices(start).iter().all(|slice| slice.span.end <= TAU + 1e-3), "{level:?}");
        }
    }

    #[test]
    fn a_slice_of_a_unit_that_is_closing_is_not_a_part_of_the_opened_one() {
        let start = Instant::now();
        let mut disk = disk(100, 0, &[&[50, 50]]);
        for (unit, key) in disk.sections[0].units.iter_mut().zip(["a", "b"]) {
            unit.key = key.into();
            unit.contents = Contents::Parts(vec![part("output", 50, Some(Finding::GrowsBack))]);
        }
        let shown = Shown::new(disk);
        let mut ring = Ring::new(start);
        ring.aim(&shown, (Level::Item(0), false), None, true, start);
        ring.aim(&shown, (Level::Item(1), false), Some(CAMERA), false, start);
        // Both can be seen halfway, with the one that leaves on the right.
        let now = after(start, 310);
        let at = |x: f32| ring.hit(CAMERA.x + x * CAMERA.r, CAMERA.y, CAMERA, now);
        assert_eq!(at(1.05), Some(Hit::Slice(shown.items[0].id.clone())));
        assert_eq!(at(-1.05), Some(Hit::Part("output".into())));

        ring.pop(|key| key == "output", true, now);
        let pops: Vec<f32> =
            ring.slices(now).iter().filter_map(|slice| slice.part.as_ref()).map(|part| part.pop).collect();
        assert_eq!(pops, [0., 1.]);
    }

    #[test]
    fn newer_data_that_is_the_same_moves_nothing() {
        let start = Instant::now();
        let mut ring = Ring::new(start);
        let data = || Shown::new(disk(100, 50, &[&[30, 20]]));
        ring.aim(&data(), (Level::Disk, false), None, true, start);
        ring.aim(&data(), (Level::Disk, false), Some(CAMERA), false, start);
        assert!(!ring.moves(start));
        // On its way it doesn't start again either.
        ring.aim(&data(), (Level::Section(0), false), Some(CAMERA), false, start);
        ring.aim(&data(), (Level::Section(0), false), Some(CAMERA), false, after(start, 300));
        assert!(!ring.moves(after(start, 620)));
        // With something open next to it, it has to go to another place.
        ring.aim(&data(), (Level::Disk, true), Some(CAMERA), false, start);
        assert!(ring.moves(start));
    }

    #[test]
    fn an_open_unit_that_gets_to_0_bytes_keeps_its_ring() {
        let start = Instant::now();
        let mut ring = Ring::new(start);
        let data = |size| {
            let mut disk = disk(100, 50, &[&[1]]);
            disk.sections[0].units[0].contents = Contents::Parts(vec![part("a", size, Some(Finding::GrowsBack))]);
            Shown::new(disk)
        };
        ring.aim(&data(50), (Level::Item(0), true), None, true, start);
        ring.aim(&data(0), (Level::Item(0), true), Some(CAMERA), false, start);
        assert_eq!(bytes(&ring, 100., after(start, 700)), [100.]);
    }

    #[test]
    fn a_unit_of_0_bytes_fills_the_ring_once_it_is_open() {
        let start = Instant::now();
        let shown = Shown::new(disk(100, 50, &[&[50, 0]]));
        let mut ring = Ring::new(start);
        ring.aim(&shown, (Level::Disk, false), None, true, start);
        ring.aim(&shown, (Level::Item(1), false), None, true, start);
        let slices = ring.slices(start);
        assert_eq!((slices.len(), slices[0].item, slices[0].span), (1, 1, Span { start: 0., end: TAU }));
    }

    fn after(start: Instant, ms: u64) -> Instant {
        start + Duration::from_millis(ms)
    }

    fn ring(shown: &Shown, now: Instant) -> Ring {
        let mut ring = Ring::new(now);
        ring.aim(shown, (Level::Disk, false), None, true, now);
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
        ring.aim(&shown, (Level::Item(0), false), Some(CAMERA), false, start);
        // At first its parts share its slice, in its color.
        assert_eq!(bytes(&ring, 1_000., start), [150., 50., 100., 50., 150., 60., 40.]);
        assert!(ring.slices(start)[..2].iter().all(|slice| slice.part.as_ref().is_some_and(|part| part.tone == 0.)));

        let open = after(start, 1_000);
        assert_eq!(bytes(&ring, 200., open), [150., 50.]);
        assert!(ring.slices(open).iter().all(|slice| slice.part.as_ref().is_some_and(|part| part.tone == 1.)));
        assert!((1..6).all(|item| ring.circle(item, open).r == 0.), "the other bubbles are gone");
        assert!(!ring.moves(open));

        ring.aim(&shown, (Level::Disk, false), Some(CAMERA), false, open);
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
            ring.aim(&shown, (level, false), Some(CAMERA), false, now);
            for (before, after) in before.iter().zip(look(&ring)) {
                assert!((before.0.start - after.0.start).abs() + (before.0.end - after.0.end).abs() < 1e-3);
                assert!((before.1 - after.1).abs() < 1e-3, "a bubble jumps from {} to {}", before.1, after.1);
            }
            now = after(now, pause);
        }
        ring.aim(&shown, (Level::Disk, false), Some(CAMERA), false, now);
        now = after(now, 1_000);
        assert_eq!(bytes(&ring, 1_000., now), [200., 100., 50., 150., 60., 40.]);
        assert!(ring.slices(now).iter().all(|slice| slice.part.is_none()));
        assert!(!ring.moves(now));
    }

    #[test]
    fn slices_that_trade_places_in_newer_data_never_overlap() {
        let start = Instant::now();
        let mut ring = Ring::new(start);
        let data = |a, b| {
            let mut disk = disk(100, 0, &[&[a, b]]);
            disk.sections[0].units.iter_mut().zip(["a", "b"]).for_each(|(unit, key)| unit.key = key.into());
            Shown::new(disk)
        };
        ring.aim(&data(60, 40), (Level::Disk, false), None, true, start);
        ring.aim(&data(40, 60), (Level::Disk, false), Some(CAMERA), false, start);
        for ms in (0..700).step_by(50) {
            assert_eq!(bytes(&ring, 100., after(start, ms)), [60., 40.]);
        }
    }

    #[test]
    fn something_new_opens_between_its_neighbors() {
        let start = Instant::now();
        let mut ring = Ring::new(start);
        let data = |sizes: &[u64], keys: &[&'static str]| {
            let mut disk = disk(100, 0, &[sizes]);
            disk.sections[0].units.iter_mut().zip(keys).for_each(|(unit, &key)| unit.key = key.into());
            Shown::new(disk)
        };
        ring.aim(&data(&[60, 40], &["a", "b"]), (Level::Disk, false), None, true, start);
        ring.aim(&data(&[50, 30, 20], &["a", "new", "b"]), (Level::Disk, false), Some(CAMERA), false, start);
        assert_eq!(bytes(&ring, 100., start), [60., 40.], "it starts from what was there");
        assert_eq!(bytes(&ring, 100., after(start, 310)), [55., 15., 30.]);
        assert_eq!(bytes(&ring, 100., after(start, 700)), [50., 30., 20.]);
    }

    #[test]
    fn the_pointer_finds_slices_and_bubbles_but_not_free_space() {
        let (shown, now) = (shown(), Instant::now());
        let ring = ring(&shown, now);
        let on_ring = |share: f32| {
            let (angle, r) = (share * TAU, 1.06 * CAMERA.r);
            ring.hit(CAMERA.x + r * angle.sin(), CAMERA.y - r * angle.cos(), CAMERA, now)
        };
        let id = |item: usize| shown.items[item].id.clone();
        assert_eq!(on_ring(0.1), Some(Hit::Slice(id(0))));
        assert_eq!(on_ring(0.29), Some(Hit::Slice(id(1))));
        assert_eq!(on_ring(0.58), Some(Hit::Slice(id(5))));
        assert_eq!(on_ring(0.8), None);
        for item in 0..6 {
            let circle = ring.circle(item, now);
            let (x, y) = (CAMERA.x + circle.x * CAMERA.r, CAMERA.y + circle.y * CAMERA.r);
            assert_eq!(ring.hit(x, y, CAMERA, now), Some(Hit::Bubble(id(item))));
        }
    }
}
