//! A long list where only visible rows exist, and which is a single stop for the Tab key.
//!
//! Arrow keys move through what can be used in it. The row they are on has the focus, so screen readers read it.

use std::{collections::HashMap, ops::Range};

use gpui_kit::{App, FocusHandle, ListAlignment, ListOffset, ListState, Window, px};

use crate::pages::{Row, Stop};

/// A list of rows.
pub(crate) struct Rows {
    rows: Vec<Row>,
    /// For each row, what can be used in it.
    stops: Vec<Option<(Stop, FocusHandle)>>,
    /// The row the Tab key leads to.
    current: Option<Stop>,
    pub list: ListState,
    /// The list as a whole. It has the focus when nothing in it can be used, so that keys still scroll it.
    pub focus: FocusHandle,
}

/// What a list looked like when it was left.
#[derive(Clone)]
pub(crate) struct Kept {
    scroll: ListOffset,
    /// The row at the top. Newer data can have it at another place.
    top: Option<Stop>,
    /// The row the Tab key led to, and its place.
    current: Option<(usize, Stop)>,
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

/// A guess for rows that were never drawn. It only affects the scrollbar.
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
        }
    }

    /// Replaces all rows. Rows that are still there keep the focus.
    pub(crate) fn set(&mut self, rows: Vec<Row>, kept: Option<Kept>, cx: &App) {
        let mut old: HashMap<Stop, FocusHandle> = std::mem::take(&mut self.stops).into_iter().flatten().collect();
        let stops = rows.iter().map(|row| {
            let stop = row.stop()?;
            let focus = old.remove(&stop).unwrap_or_else(|| cx.focus_handle());
            Some((stop, focus))
        });
        self.stops = stops.collect();
        self.rows = rows;

        let focus = self.stops.iter().map(|stop| stop.as_ref().map(|(_, focus)| focus.clone()));
        self.list = ListState::new(0, ListAlignment::Top, px(200.));
        self.list.splice_focusable(0..0, focus);
        self.list = self.list.clone().with_uniform_item_height(px(ROW));
        let mut current = None;
        if let Some(Kept { mut scroll, top, current: was }) = kept {
            scroll.item_ix = top.and_then(|top| self.find(&top)).unwrap_or(scroll.item_ix);
            self.list.scroll_to(scroll);
            current = was.and_then(|(at, stop)| match self.find(&stop) {
                Some(_) => Some(stop),
                // It is gone, so the keyboard goes to what took its place.
                None => {
                    let (before, after) = self.stops.split_at(at.min(self.stops.len()));
                    after.iter().chain(before.iter().rev()).flatten().next().map(|(stop, _)| stop.clone())
                }
            });
        }
        self.current = current.or_else(|| self.stops.iter().flatten().next().map(|(stop, _)| stop.clone()));
    }

    pub(crate) fn kept(&self) -> Kept {
        let scroll = self.list.logical_scroll_top();
        let top = self.stops.get(scroll.item_ix).and_then(|stop| Some(stop.as_ref()?.0.clone()));
        let current = self.current.as_ref().and_then(|stop| Some((self.find(stop)?, stop.clone())));
        Kept { scroll, top, current }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Whether anything in it can be used.
    pub(crate) fn has_stops(&self) -> bool {
        self.stops.iter().any(Option::is_some)
    }

    pub(crate) fn row(&self, at: usize) -> Option<&Row> {
        self.rows.get(at)
    }

    fn find(&self, stop: &Stop) -> Option<usize> {
        self.stops.iter().position(|other| other.as_ref().is_some_and(|(other, _)| other == stop))
    }

    /// The focus of a row that can be used, and whether the Tab key leads to it.
    pub(crate) fn focus_of(&self, at: usize) -> Option<FocusHandle> {
        let (stop, focus) = self.stops.get(at)?.as_ref()?;
        Some(focus.clone().tab_stop(self.current.as_ref() == Some(stop)))
    }

    /// Makes a row the one the Tab key leads to.
    pub(crate) fn choose(&mut self, stop: &Stop) {
        if self.find(stop).is_some() {
            self.current = Some(stop.clone());
        }
    }

    /// Focuses the row the Tab key leads to, or the whole list if nothing in it can be used.
    pub(crate) fn enter(&self, window: &mut Window, cx: &mut App) {
        let current = self.current.as_ref().and_then(|stop| self.find(stop)).and_then(|at| self.stops[at].as_ref());
        current.map_or(&self.focus, |(_, focus)| focus).focus(window, cx);
    }

    /// Follows a key to another row. Without one it scrolls.
    pub(crate) fn go(&mut self, go: Go, window: &mut Window, cx: &mut App) {
        let stops: Vec<usize> = (0..self.stops.len()).filter(|&at| self.stops[at].is_some()).collect();
        let focused =
            stops.iter().position(|&at| self.stops[at].as_ref().is_some_and(|(_, focus)| focus.is_focused(window)));
        let next = match focused {
            Some(from) => Some(go.from(from, stops.len(), PAGE)).filter(|&to| to != from),
            None => (go == Go::Down || go == Go::First).then_some(0).filter(|_| !stops.is_empty()),
        };
        if let Some(next) = next {
            self.current = self.stops[stops[next]].as_ref().map(|(stop, _)| stop.clone());
            self.enter(window, cx);
            self.reveal(stops[next]);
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

    /// Scrolls to the row the Tab key leads to, if it can't be seen. What was just filled has to be laid out first.
    pub(crate) fn reveal_current(&self) {
        if let Some(at) = self.current.as_ref().and_then(|stop| self.find(stop)) {
            self.reveal(at);
        }
    }

    /// Scrolls to the first row like this.
    pub(crate) fn reveal_row(&self, is_it: impl Fn(&Row) -> bool) {
        if let Some(at) = self.rows.iter().position(is_it) {
            self.reveal(at);
        }
    }

    fn reveal(&self, at: usize) {
        let viewport = self.list.viewport_bounds();
        match self.list.bounds_for_item(at) {
            Some(row) if row.top() >= viewport.top() && row.bottom() <= viewport.bottom() => {}
            Some(_) => self.list.scroll_to_reveal_item(at),
            // It wasn't drawn yet, so its place is only a guess.
            None => self.list.scroll_to(ListOffset { item_ix: at, offset_in_item: px(0.) }),
        }
    }

    /// After scrolling with the pointer, the Tab key leads to a row that can be seen.
    pub(crate) fn scrolled(&mut self, visible: Range<usize>, window: &Window) {
        let Some(at) = self.current.as_ref().and_then(|stop| self.find(stop)) else { return };
        let focused = self.stops[at].as_ref().is_some_and(|(_, focus)| focus.is_focused(window));
        if focused || visible.contains(&at) {
            return;
        }
        let first = visible.into_iter().filter_map(|at| self.stops.get(at)?.as_ref()).next();
        self.current = first.map(|(stop, _)| stop.clone()).or(self.current.take());
    }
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
