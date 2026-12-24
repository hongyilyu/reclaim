//! A plain list. The real screen takes its place soon, so it stays small.

mod rows;

use std::sync::Arc;

use gpui_kit::{
    AnyElement, Context, Div, EventEmitter, FocusHandle, IntoElement, KeyDownEvent, ListAlignment, ListOffset,
    ListState, Render, Role, SharedString, Stateful, TestSupportExt as _, Window,
    base::{Button, Scrollbar},
    colors::Colors,
    div, list,
    prelude::*,
    px,
};
use reclaim_core::{FoundUnit, Progress, Round, amount, text};

use crate::{Event, Now, Shown, View};
use rows::{Key, Row};

/// Everything on the disk by size, or the parts of an opened unit.
pub struct List {
    shown: Shown,
    /// The key of the unit that is open.
    open: Option<Key>,
    rows: Vec<Row>,
    /// The row that keys start from.
    current: Option<Key>,
    /// Where the list of the disk was when a unit was opened.
    left_at: ListOffset,
    list: ListState,
    focus: FocusHandle,
}

impl EventEmitter<Event> for List {}

impl View for List {
    fn new(shown: Shown, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle().tab_stop(true);
        focus.focus(window, cx);
        let list = ListState::new(0, ListAlignment::Top, px(200.));
        let mut view =
            Self { shown, open: None, rows: Vec::new(), current: None, left_at: ListOffset::default(), list, focus };
        view.fill();
        view
    }

    fn show(&mut self, shown: Shown, _: &mut Window, cx: &mut Context<Self>) {
        let is_same = match (&self.shown.last, &shown.last) {
            (Some(before), Some(now)) => Arc::ptr_eq(before, now),
            (before, now) => before.is_none() && now.is_none(),
        };
        self.shown = shown;
        if !is_same {
            let top = self.list.logical_scroll_top();
            let first = self.rows.get(top.item_ix).filter(|_| top.item_ix > 0).map(|row| row.key.clone());
            self.fill();
            // The same row stays at the top, unless that is the start of the list.
            if let Some(at) = first.and_then(|first| self.find(&first)) {
                self.list.scroll_to(ListOffset { item_ix: at, ..top });
            }
        }
        cx.notify();
    }
}

impl List {
    fn opened(&self) -> Option<&FoundUnit> {
        let Some(Key::Unit(kind, key)) = &self.open else { return None };
        self.shown.last.as_ref()?.scan.units.iter().find(|found| found.kind == *kind && found.unit.key == *key)
    }

    /// Makes the rows. A unit that isn't on the disk anymore closes.
    fn fill(&mut self) {
        let rows = match (&self.shown.last, self.opened()) {
            (Some(last), Some(found)) => rows::of_unit(found, &last.scan),
            (Some(last), None) => rows::of_disk(&last.scan),
            (None, _) => Vec::new(),
        };
        if self.opened().is_none() {
            self.open = None;
        }
        self.rows = rows;
        self.list.reset(self.rows.len());
    }

    fn find(&self, key: &Key) -> Option<usize> {
        self.rows.iter().position(|row| row.key == *key)
    }

    fn open(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) {
        self.left_at = self.list.logical_scroll_top();
        (self.open, self.current) = (Some(key), None);
        self.fill();
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(key) = self.open.take() {
            self.fill();
            self.list.scroll_to(self.left_at);
            self.current = Some(key);
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        const PAGE: usize = 10;
        let last = self.rows.len().saturating_sub(1);
        let now = self.current.as_ref().and_then(|key| self.find(key));
        let next = match event.keystroke.key.as_str() {
            "down" => now.map_or(0, |now| now + 1),
            "up" => now.map_or(0, |now| now.saturating_sub(1)),
            "pagedown" => now.unwrap_or(0) + PAGE,
            "pageup" => now.unwrap_or(0).saturating_sub(PAGE),
            "home" => 0,
            "end" => last,
            "enter" => {
                if let Some(row) = now.map(|now| &self.rows[now]).filter(|row| row.opens()) {
                    self.open(row.key.clone(), window, cx);
                }
                return;
            }
            _ => return,
        };
        let next = next.min(last);
        self.current = self.rows.get(next).map(|row| row.key.clone());
        match self.list.bounds_for_item(next) {
            Some(_) => self.list.scroll_to_reveal_item(next),
            // Its height isn't known yet, and those of the rows before it neither.
            None if next == last => self.list.scroll_to_end(),
            None => self.list.scroll_to(ListOffset { item_ix: next, offset_in_item: px(0.) }),
        }
        cx.notify();
    }

    fn row(&self, at: usize, window: &Window, cx: &Context<Self>) -> AnyElement {
        let Some(row) = self.rows.get(at) else { return div().into_any_element() };
        let colors = Colors::for_appearance(window);
        let size = row.size.map(|size| amount(size, Round::Nearest)).unwrap_or_default();
        let is_current = self.current.as_ref() == Some(&row.key);
        let title =
            [row.title.as_str(), &size].into_iter().filter(|text| !text.is_empty()).collect::<Vec<_>>().join(", ");
        let label = [title].into_iter().chain(row.lines.iter().cloned());
        let key = row.key.clone();
        said(format!("{key:?}"), if row.opens() { Role::Button } else { Role::ListItem }, label.collect::<Vec<_>>())
            .w_full()
            .flex()
            .gap(px(16.))
            .px(px(16.))
            .py(px(6.))
            .when(row.is_heading, |row| row.pt(px(16.)).border_t_1().border_color(colors.separator))
            .when(is_current, |row| row.bg(colors.selected).text_color(colors.selected_text))
            .when(row.opens(), |row| row.cursor_pointer())
            .when(!is_current, |row| row.hover(|row| row.bg(colors.container)))
            .child(div().w(px(80.)).flex_none().text_right().child(size))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().when(row.is_heading, |title| title.text_xl()).child(row.title.clone()))
                    .children(row.lines.iter().map(|line| div().text_sm().child(line.clone()))),
            )
            .on_click(cx.listener(move |view, _, window, cx| {
                let opens = matches!(key, Key::Unit(..));
                view.current = Some(key.clone());
                if opens {
                    view.open(key.clone(), window, cx);
                }
                cx.notify();
            }))
            .into_any_element()
    }

    /// What is going on, line by line.
    fn news(&self) -> Vec<String> {
        let Shown { last, now, trouble, .. } = &self.shown;
        let scan = last.as_ref().map(|last| {
            let what = if last.scan.is_whole_disk { "the disk".to_owned() } else { text(&last.scan.root) };
            match rows::date(last.made, "%-d %B %Y at %H:%M") {
                Some(when) => format!("This is {what} on {when}."),
                None => format!("This is {what}."),
            }
        });
        let now = match now {
            Now::Running(progress) => Some(doing(progress)),
            Now::Finished => None,
            Now::Stopped => Some("The scan was stopped.".to_owned()),
            Now::Failed(reason) => Some(format!("The scan didn't work: {reason}.")),
        };
        scan.into_iter().chain(now).chain(trouble.iter().map(|trouble| format!("{trouble}."))).collect()
    }
}

/// How far a scan is.
fn doing(progress: &Progress) -> String {
    let (found, measured) = (progress.found(), progress.measured());
    match progress.doing() {
        _ if progress.is_cancelled() => "Stopping the scan.".to_owned(),
        Some(doing) => format!("Scanning. {found} files and folders found. {doing}"),
        None if measured == 0 => format!("Scanning. {found} files and folders found"),
        None => format!("Scanning. {measured} of {found} files and folders measured"),
    }
}

/// Something that screen readers and tests find by what it says.
fn said(id: impl Into<SharedString>, role: Role, says: Vec<String>) -> gpui_kit::base::ObservedElement<Stateful<Div>> {
    div().id(id.into()).role(role).aria_label(says.join(". ")).test_support()
}

impl Render for List {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = Colors::for_appearance(window);
        let button = |id: &'static str, label: &'static str| {
            let focused = colors.selected;
            Button::new(id)
                .accessibility_label(label)
                .flex_none()
                .px(px(12.))
                .py(px(4.))
                .border_2()
                .border_color(colors.separator)
                .rounded(px(6.))
                .bg(colors.container)
                .focus_visible(move |button| button.border_color(focused))
                .child(label)
        };
        let (label, event) = match &self.shown.now {
            Now::Running(_) => ("Stop", Event::Stop),
            _ => ("Scan again", Event::Scan),
        };
        let scan = button("scan", label).on_click(cx.listener(move |_, _, _, cx| cx.emit(event)));
        let back = self.opened().map(|_| {
            button("back", "Back to the list").on_click(cx.listener(|view, _, window, cx| view.go_back(window, cx)))
        });
        let news = self.news();
        let news = said("news", Role::Status, news.clone()).flex_1().min_w_0().children(news);
        let head = div().flex().items_start().gap(px(12.)).p(px(16.)).border_b_1().border_color(colors.separator);

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(colors.background)
            .text_color(colors.text)
            .on_key_down(cx.listener(|view, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    view.go_back(window, cx);
                }
            }))
            .child(head.children(back).child(news).child(scan))
            .child(
                said("list", Role::List, vec!["What takes the space".to_owned()])
                    .track_focus(&self.focus)
                    .on_key_down(cx.listener(Self::on_key))
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        list(self.list.clone(), cx.processor(|view, at, window, cx| view.row(at, window, cx)))
                            .size_full(),
                    )
                    .child(Scrollbar::vertical(&self.list)),
            )
    }
}
