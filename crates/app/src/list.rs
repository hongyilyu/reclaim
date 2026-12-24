//! A plain list. The real screen takes its place soon, so it stays small.

mod rows;

use gpui_kit::{
    AnyElement, Context, Div, EventEmitter, FocusHandle, IntoElement, KeyDownEvent, ListAlignment, ListOffset,
    ListState, Render, Role, SharedString, Stateful, TestSupportExt as _, Window,
    base::{Button, ObservedElement, Scrollbar},
    colors::Colors,
    div, list,
    prelude::*,
    px,
};
use reclaim_core::{FoundUnit, Noun, Round, amount};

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
    /// Where the list of the disk was when a unit was opened, unless it has changed since.
    left_at: Option<ListOffset>,
    list: ListState,
    focus: FocusHandle,
}

impl EventEmitter<Event> for List {}

impl View for List {
    fn new(shown: Shown, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle().tab_stop(true);
        focus.focus(window, cx);
        let list = ListState::new(0, ListAlignment::Top, px(200.));
        let mut view = Self { shown, open: None, rows: Vec::new(), current: None, left_at: None, list, focus };
        view.fill();
        view
    }

    fn show(&mut self, shown: Shown, window: &mut Window, cx: &mut Context<Self>) {
        let made = |shown: &Shown| shown.last.as_ref().map(|scan| scan.made);
        let is_newer = made(&self.shown) != made(&shown);
        self.shown = shown;
        if is_newer {
            let top = self.list.logical_scroll_top();
            let first = self.rows.get(top.item_ix).filter(|_| top.item_ix > 0).map(|row| row.key.clone());
            let was_open = self.open.is_some();
            self.left_at = None;
            self.fill();
            // The same row stays at the top, unless that is the start of the list.
            if let Some(at) = first.and_then(|first| self.find(&first)) {
                self.list.scroll_to(ListOffset { item_ix: at, ..top });
            }
            // What had the keyboard can be gone with the unit.
            if was_open && self.open.is_none() {
                self.focus.focus(window, cx);
            }
        }
        cx.notify();
    }
}

impl List {
    fn opened(&self) -> Option<&FoundUnit> {
        let Some(Key::Unit(kind, key)) = &self.open else { return None };
        self.shown.last.as_ref()?.units.iter().find(|found| found.kind == *kind && found.unit.key == *key)
    }

    /// Makes the rows. A unit that isn't on the disk anymore closes.
    fn fill(&mut self) {
        let rows = match (&self.shown.last, self.opened()) {
            (Some(scan), Some(found)) => rows::of_unit(found, scan),
            (Some(scan), None) => rows::of_disk(scan),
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
        self.left_at = Some(self.list.logical_scroll_top());
        (self.open, self.current) = (Some(key), None);
        self.fill();
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(key) = self.open.take() {
            self.fill();
            let row = self.find(&key).map(|at| ListOffset { item_ix: at, offset_in_item: px(0.) });
            if let Some(place) = self.left_at.or(row) {
                self.list.scroll_to(place);
            }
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
            "enter" | "space" => {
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
            None => self.list.scroll_to(ListOffset { item_ix: next, offset_in_item: px(0.) }),
        }
        cx.notify();
    }

    fn row(&self, at: usize, window: &Window, cx: &Context<Self>) -> AnyElement {
        let row = &self.rows[at];
        let colors = Colors::for_appearance(window);
        let size = row.size.map(|size| amount(size, Round::Nearest)).unwrap_or_default();
        let is_current = self.current.as_ref() == Some(&row.key);
        let title =
            [row.title.as_str(), &size].into_iter().filter(|text| !text.is_empty()).collect::<Vec<_>>().join(", ");
        let label: Vec<_> = [title].into_iter().chain(row.lines.iter().cloned()).collect();
        let (key, opens) = (row.key.clone(), row.opens());
        // Without the keyboard, the row that it would go on from is only hinted at.
        let has_keyboard = self.focus.is_focused(window);
        said(format!("{key:?}"), if opens { Role::Button } else { Role::ListItem }, label.join(". "))
            .aria_position_in_set(at + 1)
            .aria_size_of_set(self.rows.len())
            .when(is_current, |row| row.aria_active_descendant())
            .w_full()
            .flex()
            .gap(px(16.))
            .px(px(16.))
            .py(px(6.))
            .when(row.is_heading, |row| row.pt(px(16.)).border_t_1().border_color(colors.separator))
            .when(is_current && !has_keyboard, |row| row.bg(colors.container))
            .when(is_current && has_keyboard, |row| row.bg(colors.selected).text_color(colors.selected_text))
            .when(opens, |row| row.cursor_pointer())
            .when(!is_current, |row| row.hover(|row| row.bg(colors.container)))
            .child(div().w(px(80.)).flex_none().text_right().child(size))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().when(row.is_heading, |title| title.text_xl()).child(row.title.clone()))
                    .children(row.lines.iter().map(|line| div().text_sm().child(line.clone()))),
            )
            .when(opens, |row| row.child("\u{203a}"))
            .on_click(cx.listener(move |view, _, window, cx| {
                view.current = Some(key.clone());
                if opens {
                    view.open(key.clone(), window, cx);
                }
                cx.notify();
            }))
            .into_any_element()
    }

    /// What is going on, and what is said at the end of a list that can be long (trap 19).
    fn news(&self) -> Vec<String> {
        let mut news = self.shown.news();
        if let Some(scan) = &self.shown.last {
            let warnings = (scan.warnings.len(), Noun::new("warning", "warnings"));
            let unreadable = (scan.unreadable.len(), Noun::new("folder", "folders"));
            let counts = [(warnings, ""), (unreadable, " that couldn't be read")];
            let counts = counts.into_iter().filter(|((count, _), _)| *count > 0);
            let counts: Vec<_> =
                counts.map(|((count, noun), more)| format!("{}{more}", noun.count(count as u64))).collect();
            if !counts.is_empty() {
                news.push(format!("The end of the list has {}.", counts.join(" and ")));
            }
        }
        news
    }
}

/// Something that screen readers and tests find by what it says.
fn said(id: impl Into<SharedString>, role: Role, says: impl Into<SharedString>) -> ObservedElement<Stateful<Div>> {
    div().id(id.into()).role(role).aria_label(says).test_support()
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
        let scan = button("scan", label).on_click(cx.listener(move |_, _, _, cx| cx.emit(event.clone())));
        let back = self.opened().map(|_| {
            button("back", "Back to the list").on_click(cx.listener(|view, _, window, cx| view.go_back(window, cx)))
        });
        let news = self.news();
        let news = said("news", Role::Status, news.join(" ")).flex_1().min_w_0().children(news);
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
                said("list", Role::List, "What takes the space")
                    .track_focus(&self.focus)
                    .border_2()
                    .border_color(colors.background)
                    .focus_visible(move |list| list.border_color(colors.selected))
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
