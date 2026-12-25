//! A long list where only visible rows exist, and which is a single stop for the Tab key.
//!
//! Arrow keys move through all rows, also those that only say something. The row they are on has the focus, so screen
//! readers read it. The Tab key leads to one that can be used, if there is one.
//!
//! What has the keyboard can always be seen. That needs the place of each row, so [`Rows::laid_out`] takes care of it
//! after every layout that moved something, whatever moved it.

use std::{cell::Cell, collections::HashMap, rc::Rc};

use gpui_kit::{
    App, Bounds, FocusHandle, ListAlignment, ListOffset, ListState, Pixels, Point, Size, Window, base::ScrollbarHandle,
    px, size,
};

use crate::{
    data::Progress,
    pages::{Row, Stop},
};

/// A list of rows.
pub(crate) struct Rows {
    rows: Vec<Row>,
    /// What each row is for the keyboard.
    stops: Vec<(Stop, FocusHandle)>,
    /// The row the Tab key leads to.
    current: Option<Stop>,
    pub list: ListState,
    /// The list as a whole. It has the focus when the row that had it was scrolled out of view, and above a plan at first.
    pub focus: FocusHandle,
    /// Where the list was when it was laid out last.
    place: Option<Place>,
    /// A row to scroll to once the list is laid out.
    wanted: Option<usize>,
    /// Whether the Tab key leads to a row. If none is in view, it leads to the list as a whole.
    leads_to_row: bool,
    /// Whether the list goes along with the steps of a run. It stops when the user scrolls away from the last one that
    /// started, and goes on when they come back to it.
    follows: bool,
    /// The width at which rows that were never drawn got a height, see [`Rows::guess`].
    guessed: Option<Pixels>,
    /// What the scrollbar showed last.
    bar: Rc<Cell<Option<Length>>>,
}

/// How far a list is scrolled, and how high all of its rows are.
#[derive(Clone, Copy)]
struct Length {
    offset: Point<Pixels>,
    height: Pixels,
}

/// A list for its scrollbar. In the frame that gives the list another width, nobody knows how long it is, see
/// [`Rows::guess`]. The bar then stays as it was, or isn't there yet.
#[derive(Clone)]
pub(crate) struct Bar {
    list: ListState,
    guessed: Option<Pixels>,
    last: Rc<Cell<Option<Length>>>,
}

impl Bar {
    fn length(&self) -> Option<Length> {
        if self.guessed == Some(self.list.viewport_bounds().size.width) {
            let height = self.list.content_size().height;
            self.last.set(Some(Length { offset: self.list.offset(), height }));
        }
        self.last.get()
    }
}

impl ScrollbarHandle for Bar {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.list.viewport_bounds()
    }

    fn offset(&self) -> Point<Pixels> {
        self.length().map_or_else(Point::default, |length| length.offset)
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        self.list.set_offset(offset);
    }

    fn content_size(&self) -> Size<Pixels> {
        let view = self.list.viewport_bounds().size;
        size(view.width, self.length().map_or(view.height, |length| length.height))
    }

    fn start_drag(&self) {
        self.list.start_drag();
    }

    fn end_drag(&self) {
        self.list.end_drag();
    }
}

/// Where a list is in its rows, and its size.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Place {
    row: usize,
    offset: Pixels,
    size: Size<Pixels>,
}

impl Place {
    pub(crate) fn of(list: &ListState) -> Self {
        let top = list.logical_scroll_top();
        Self { row: top.item_ix, offset: top.offset_in_item, size: list.viewport_bounds().size }
    }
}

/// What a list looked like when it was left.
#[derive(Clone)]
pub(crate) struct Kept {
    scroll: ListOffset,
    /// The row at the top. Newer data can have it at another place.
    top: Option<Stop>,
    /// The row the Tab key led to, and its place.
    current: Option<(usize, Stop)>,
    /// Whether any row could be used.
    had_use: bool,
}

/// Where a key leads.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Go {
    Up,
    Down,
    PageUp,
    PageDown,
    First,
    Last,
}

impl Go {
    pub(crate) fn from_key(key: &str) -> Option<Self> {
        Some(match key {
            "up" => Self::Up,
            "down" => Self::Down,
            "pageup" => Self::PageUp,
            "pagedown" => Self::PageDown,
            "home" => Self::First,
            "end" => Self::Last,
            _ => return None,
        })
    }

    /// The place this leads to from another one, among so many.
    pub(crate) fn from(self, at: usize, count: usize, page: usize) -> usize {
        let last = count.saturating_sub(1);
        match self {
            Self::Up => at.saturating_sub(1),
            Self::Down => at + 1,
            Self::PageUp => at.saturating_sub(page),
            Self::PageDown => at + page,
            Self::First => 0,
            Self::Last => last,
        }
        .min(last)
    }
}

/// A guess for rows that were never drawn.
const ROW: f32 = 34.;
const PAGE: usize = 10;

impl Rows {
    pub(crate) fn new(cx: &App) -> Self {
        Self {
            rows: Vec::new(),
            stops: Vec::new(),
            current: None,
            list: ListState::new(0, ListAlignment::Top, px(200.)),
            focus: cx.focus_handle(),
            place: None,
            wanted: None,
            leads_to_row: false,
            follows: true,
            guessed: None,
            bar: Rc::default(),
        }
    }

    pub(crate) fn bar(&self) -> Bar {
        Bar { list: self.list.clone(), guessed: self.guessed, last: self.bar.clone() }
    }

    /// Shows the same list with rows that changed, such as a step that is done. It doesn't move.
    pub(crate) fn update(&mut self, rows: Vec<Row>, cx: &App) {
        let stops = self.stops.iter().map(|(stop, _)| stop.clone());
        if rows.iter().enumerate().map(|(at, row)| row.stop(at)).eq(stops) {
            let changed = (0..rows.len()).filter(|&at| rows[at] != self.rows[at]);
            changed.for_each(|at| self.list.remeasure_items(at..at + 1));
            self.rows = rows;
        } else {
            self.refill(rows, cx);
        }
    }

    /// Replaces all rows of the same list. It stays where it is.
    pub(crate) fn refill(&mut self, rows: Vec<Row>, cx: &App) {
        let bar = self.bar.get();
        self.fill(rows, Some(self.kept()), cx);
        self.bar.set(bar);
    }

    /// Replaces all rows. Rows that are still there keep the focus.
    pub(crate) fn fill(&mut self, rows: Vec<Row>, kept: Option<Kept>, cx: &App) {
        let mut old: HashMap<Stop, FocusHandle> = std::mem::take(&mut self.stops).into_iter().collect();
        let stops = rows.iter().enumerate().map(|(at, row)| {
            let stop = row.stop(at);
            let focus = old.remove(&stop).unwrap_or_else(|| cx.focus_handle());
            (stop, focus)
        });
        self.stops = stops.collect();
        self.rows = rows;

        let focus = self.stops.iter().map(|(_, focus)| Some(focus.clone()));
        self.list = ListState::new(0, ListAlignment::Top, px(200.));
        self.list.splice_focusable(0..0, focus);
        (self.guessed, self.bar) = (None, Rc::default());
        let mut current = None;
        if let Some(Kept { mut scroll, top, current: was, had_use }) = kept {
            scroll.item_ix = top.and_then(|top| self.find(&top)).unwrap_or(scroll.item_ix);
            self.list.scroll_to(scroll);
            current = was.and_then(|(at, stop)| match self.find(&stop) {
                // The first rows that can be used can have come now, such as those of a plan. The Tab key leads there then.
                Some(at) => (had_use || !self.rows.iter().any(Row::can_be_used)).then_some(at),
                // It is gone, so the keyboard goes to what took its place.
                None => {
                    let at = at.min(self.rows.len());
                    self.best((at..self.rows.len()).chain((0..at).rev()))
                }
            });
        }
        let current = current.or_else(|| self.best(0..self.rows.len()));
        self.current = current.map(|at| self.stops[at].0.clone());
        (self.place, self.wanted, self.leads_to_row) = (None, None, self.current.is_some());
        self.follows = true;
    }

    pub(crate) fn kept(&self) -> Kept {
        let scroll = self.list.logical_scroll_top();
        let top = self.stops.get(scroll.item_ix).map(|(stop, _)| stop.clone());
        let current = self.current.as_ref().and_then(|stop| Some((self.find(stop)?, stop.clone())));
        Kept { scroll, top, current, had_use: self.rows.iter().any(Row::can_be_used) }
    }

    pub(crate) fn count(&self) -> usize {
        self.rows.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub(crate) fn leads_to_row(&self) -> bool {
        self.leads_to_row
    }

    pub(crate) fn row(&self, at: usize) -> Option<&Row> {
        self.rows.get(at)
    }

    fn find(&self, stop: &Stop) -> Option<usize> {
        self.stops.iter().position(|(other, _)| other == stop)
    }

    /// The first of these rows that can be used, or just the first one.
    fn best(&self, mut rows: impl Iterator<Item = usize> + Clone) -> Option<usize> {
        rows.clone().find(|&at| self.rows[at].can_be_used()).or_else(|| rows.next())
    }

    /// The rows in view.
    fn in_view(&self) -> impl Iterator<Item = usize> + Clone {
        let rows = self.list.logical_scroll_top().item_ix..self.rows.len();
        let end = self.list.viewport_bounds().bottom();
        let is_before = move |at: &usize| self.list.bounds_for_item(*at).is_some_and(|row| row.top() < end);
        rows.take_while(is_before).filter(|&at| self.shows(at))
    }

    /// The focus of a row, and whether the Tab key leads to it.
    pub(crate) fn focus_of(&self, at: usize) -> Option<FocusHandle> {
        let (stop, focus) = self.stops.get(at)?;
        Some(focus.clone().tab_stop(self.current.as_ref() == Some(stop)))
    }

    /// Makes a row the one the Tab key leads to.
    pub(crate) fn choose(&mut self, stop: &Stop) {
        if self.find(stop).is_some() {
            self.current = Some(stop.clone());
        }
    }

    fn current_at(&self) -> Option<usize> {
        self.current.as_ref().and_then(|stop| self.find(stop))
    }

    fn focused_at(&self, window: &Window) -> Option<usize> {
        self.stops.iter().position(|(_, focus)| focus.is_focused(window))
    }

    /// Whether a row can be seen. It is only known for rows that were laid out.
    fn shows(&self, at: usize) -> bool {
        self.list.bounds_for_item(at).is_some_and(|row| is_in_view(row, self.list.viewport_bounds()))
    }

    /// Focuses the row the Tab key leads to, or the whole list if it is empty.
    pub(crate) fn enter(&mut self, window: &mut Window, cx: &mut App) {
        self.wanted = self.current_at();
        let row = self.wanted.map(|at| &self.stops[at]);
        row.map_or(&self.focus, |(_, focus)| focus).focus(window, cx);
    }

    /// Scrolls to the row with the keyboard, if one has it.
    pub(crate) fn want_focused(&mut self, window: &Window) {
        self.wanted = self.focused_at(window);
    }

    /// Scrolls to the first row like this.
    pub(crate) fn want(&mut self, is_it: impl Fn(&Row) -> bool) {
        self.wanted = self.rows.iter().position(is_it);
    }

    /// Scrolls to the step of a run that is being carried out, unless the user looks at something else.
    pub(crate) fn follow_steps(&mut self) {
        if self.follows {
            self.wanted = self.running_step();
        }
    }

    /// Whether a row like this one can be seen.
    pub(crate) fn has_in_view(&self, is_it: impl Fn(&Row) -> bool) -> bool {
        self.rows.iter().position(is_it).is_some_and(|at| self.shows(at))
    }

    fn running_step(&self) -> Option<usize> {
        self.rows.iter().position(|row| matches!(row, Row::Step(_, _, Progress::Now)))
    }

    /// The place that [`Rows::laid_out`] knows about. `None` if it has something to do in any case.
    pub(crate) fn known_place(&self) -> Option<Place> {
        self.place.filter(|_| self.wanted.is_none())
    }

    /// Follows a layout that moved something to this place. Returns whether anything changed.
    pub(crate) fn laid_out(&mut self, place: Place, window: &mut Window, cx: &mut App) -> bool {
        if place != Place::of(&self.list) {
            // It has moved on since. The next layout will tell where to.
            return false;
        }
        let has_changed = self.keep_up(place, window, cx);
        has_changed || self.guessed != Some(place.size.width)
    }

    /// Gives rows that were never drawn a height, so that the scrollbar and the wheel know how far it is to the end. GPUI
    /// forgets these whenever a list gets another width, also its first one. This belongs right before a layout, which
    /// measures the rows in view again.
    pub(crate) fn guess(&mut self) {
        let width = self.place.map(|place| place.size.width);
        if std::mem::replace(&mut self.guessed, width) != width {
            self.list = self.list.clone().with_uniform_item_height(px(ROW));
        }
    }

    fn keep_up(&mut self, place: Place, window: &mut Window, cx: &mut App) -> bool {
        let is_resized = self.place.replace(place).is_some_and(|before| before.size != place.size);
        let focused = self.focused_at(window);
        // With another size, what mattered before has to come back into view. That isn't scrolling.
        let resized = focused.or_else(|| self.running_step().filter(|_| self.follows)).filter(|_| is_resized);
        if let Some(wanted) = self.wanted.take().or(resized)
            && self.reveal(wanted)
        {
            return true;
        }
        let has_started = |row: &Row| matches!(row, Row::Step(_, _, progress) if *progress != Progress::Waiting);
        let shows_step = self.rows.iter().rposition(has_started).is_none_or(|at| self.shows(at));
        self.follows = shows_step || (is_resized && self.follows);
        let scrolled_away = focused.or_else(|| self.current_at()).filter(|&at| !self.shows(at));
        if let Some(at) = scrolled_away {
            // A key would now do something that can't be seen, and the Tab key leads nowhere, because rows out of view
            // aren't drawn.
            if focused == Some(at) {
                self.focus.focus(window, cx);
            }
            if let Some(next) = self.best(self.in_view()) {
                self.current = Some(self.stops[next].0.clone());
            }
        }
        let leads_to_row = self.current_at().is_some_and(|at| self.shows(at));
        let has_changed = std::mem::replace(&mut self.leads_to_row, leads_to_row) != leads_to_row;
        scrolled_away.is_some() || has_changed
    }

    /// Follows a key to another row. Without one it scrolls.
    pub(crate) fn go(&mut self, go: Go, window: &mut Window, cx: &mut App) {
        let next = match self.focused_at(window) {
            // The rest of a row that is higher than the list comes first.
            Some(at) if self.goes_on(at, go) => None,
            Some(at) => Some(go.from(at, self.rows.len(), PAGE)).filter(|&to| to != at),
            // The list itself has the keyboard. From there it goes to a row in view.
            None if matches!(go, Go::Up | Go::Down) => self.in_view().next(),
            None => None,
        };
        if let Some(next) = next {
            self.current = Some(self.stops[next].0.clone());
            self.enter(window, cx);
            return;
        }
        let page = self.list.viewport_bounds().size.height * 0.9;
        match go {
            Go::Up => self.list.scroll_by(px(-60.)),
            Go::Down => self.list.scroll_by(px(60.)),
            Go::PageUp => self.list.scroll_by(-page),
            Go::PageDown => self.list.scroll_by(page),
            Go::First => self.list.scroll_to(ListOffset::default()),
            Go::Last => self.list.scroll_to_end(),
        }
    }

    /// Whether a row is higher than the list, and has more in this direction.
    fn goes_on(&self, at: usize, go: Go) -> bool {
        let view = self.list.viewport_bounds();
        let high = self.list.bounds_for_item(at).filter(|row| row.size.height > view.size.height);
        high.is_some_and(|row| match go {
            Go::Up => row.top() + px(1.) < view.top(),
            Go::Down => row.bottom() > view.bottom() + px(1.),
            _ => false,
        })
    }

    /// Scrolls to a row. Returns whether it had to.
    fn reveal(&self, at: usize) -> bool {
        let view = self.list.viewport_bounds();
        match self.list.bounds_for_item(at) {
            Some(row) if row.top() >= view.top() && row.bottom() <= view.bottom() => return false,
            Some(row) if row.size.height <= view.size.height => self.list.scroll_to_reveal_item(at),
            // It is above the view, or higher than it, or it wasn't drawn yet and its place is only a guess.
            _ => self.list.scroll_to(ListOffset { item_ix: at, offset_in_item: px(0.) }),
        }
        true
    }
}

/// Whether enough of something can be seen to know that it is there.
pub(crate) fn is_in_view(it: Bounds<Pixels>, view: Bounds<Pixels>) -> bool {
    let edge = px(8.);
    it.bottom() > view.top() + edge && it.top() < view.bottom() - edge
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_stop_at_the_ends() {
        assert_eq!(Go::Up.from(0, 5, 10), 0);
        assert_eq!(Go::Down.from(4, 5, 10), 4);
        assert_eq!(Go::PageDown.from(1, 5, 10), 4);
        assert_eq!(Go::Last.from(0, 5, 10), 4);
        assert_eq!(Go::First.from(3, 5, 10), 0);
    }
}
