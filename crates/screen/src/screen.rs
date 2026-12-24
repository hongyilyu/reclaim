//! The window's content, and what happens when the user does something.

use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
    time::Duration,
};

use gpui_kit::{
    AnyElement, App, Context, EventEmitter, FocusHandle, FontWeight, IntoElement, KeyDownEvent, Pixels, Point, Render,
    Role, ScrollHandle, SharedString, Size, Subscription, Window, div, point, prelude::*, px, relative,
};

use crate::{
    data::{Action, Answers, Disk, Event, Freed, News, Plan, RequestId, Run, Selection, UnitId, View},
    news,
    pages::{self, Page, Row, Stop},
    panel::Which,
    ring::{Camera, Glide, Hit, Level, MOVE, Ring},
    rows::{self, Go, Kept, Rows},
    shown::{Group, Item, Shown},
    stage::{Labels, NOTE, NOTICE, Room},
    state::{Back, Open, Place, Stage, State},
    text,
    theme::{Appearance, SANS, Theme, fade},
    widgets::{self, ControlExt as _},
};

/// The smallest window that everything fits into. Don't let the user make it smaller.
pub const SMALLEST: Size<Pixels> = Size { width: px(560.), height: px(600.) };
/// How high the bar at the top is.
pub(crate) const TITLE: f32 = 44.;
const FADE: Duration = Duration::from_millis(240);

/// Shows what takes the space on a disk, and lets the user pick what to remove.
///
/// It reports what the user wants as [`Event`]s, so subscribe to it.
pub struct Screen {
    pub(crate) shown: Rc<Shown>,
    pub(crate) answers: Rc<dyn Answers>,
    pub(crate) state: State,
    pub(crate) view: View,
    news: News,
    /// Of the button that starts and stops a scan.
    scan_focus: FocusHandle,
    appearance: Appearance,

    pub(crate) ring: Ring,
    pub(crate) labels: Labels,
    /// Where the ring was drawn last, if it is on the screen. The next movement starts there.
    pub(crate) drawn: Option<Camera>,
    pub(crate) ring_focus: FocusHandle,
    /// Whether the ring had the keyboard in the last frame.
    ring_had_focus: bool,
    /// The bubble the keyboard is on.
    pub(crate) cursor: Option<UnitId>,
    /// Where the pointer is on the stage, and what is there.
    pub(crate) over_ring: Option<(Point<Pixels>, Option<Hit>)>,
    /// The part whose row the pointer is on.
    pub(crate) over_row: Option<SharedString>,
    /// What the mouse button went down on, if that was on the stage. By the time it goes up, the ring can have moved.
    pub(crate) pressed: Option<Option<Hit>>,

    /// The rows of the list, or of the opened unit.
    pub(crate) page: Rows,
    /// The rows of the plan or the result, when there is one.
    pub(crate) dialog: Rows,
    on_page: Page,
    /// [`Shown::version`] of the data in the lists.
    filled: u64,
    kept: HashMap<Page, Kept>,
    /// How far the page has appeared, and from how far on the right it comes.
    pub(crate) appears: Glide,
    pub(crate) appears_from: f32,
    /// What can be done with what is selected.
    pub(crate) offered: Option<Offered>,

    focus: FocusHandle,
    _subscriptions: [Subscription; 2],
}

/// What the app says about the selection.
pub(crate) struct Offered {
    /// What it was asked about, and with which data.
    asked: (u64, Selection),
    pub frees: Freed,
    pub actions: Vec<(Action, FocusHandle)>,
    pub scroll: ScrollHandle,
    /// The action that had the keyboard in the last frame.
    had_focus: Option<usize>,
    /// How far the actions were scrolled, and their space, when they were laid out last.
    pub place: Option<(Pixels, Size<Pixels>)>,
}

impl Offered {
    fn focused(&self, window: &Window) -> Option<usize> {
        self.actions.iter().position(|(_, focus)| focus.is_focused(window))
    }

    /// How far the actions are scrolled, and their space.
    pub(crate) fn place_of(scroll: &ScrollHandle) -> (Pixels, Size<Pixels>) {
        (scroll.offset().y, scroll.bounds().size)
    }
}

impl EventEmitter<Event> for Screen {}

impl Screen {
    /// Shows a disk, starting with the view the user picked last.
    pub fn new(
        disk: Disk,
        answers: Rc<dyn Answers>,
        news: News,
        view: View,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let now = cx.background_executor().now();
        let ring_focus = cx.focus_handle().tab_stop(true);
        let subscriptions = [
            cx.observe_window_appearance(window, |_, _, cx| cx.notify()),
            // What had it is gone, such as a link that did its work.
            cx.on_focus_lost(window, Self::enter),
        ];
        let shown = Rc::new(Shown::new(disk));
        let mut screen = Self {
            filled: shown.version,
            shown,
            answers,
            state: State::new(),
            view,
            news,
            scan_focus: cx.focus_handle().tab_stop(true),
            appearance: Appearance::default(),
            ring: Ring::new(now),
            labels: Labels::default(),
            drawn: None,
            ring_focus,
            ring_had_focus: false,
            cursor: None,
            over_ring: None,
            over_row: None,
            pressed: None,
            page: Rows::new(cx),
            dialog: Rows::new(cx),
            on_page: Page::Items(None),
            kept: HashMap::new(),
            appears: Glide::new(1., 1., now, Duration::ZERO),
            appears_from: 0.,
            offered: None,
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        screen.page.fill(screen.page_rows(), None, cx);
        screen.refresh(cx);
        screen.appear(0., cx);
        screen.enter(window, cx);
        screen
    }

    /// Shows newer data. What is open, selected and focused stays, as far as it still exists.
    ///
    /// If a plan is on the screen, this asks for it again with [`Event::Prepare`], and nothing can be confirmed until
    /// that is answered.
    pub fn show(&mut self, disk: Disk, answers: Rc<dyn Answers>, window: &mut Window, cx: &mut Context<Self>) {
        let before = (self.has_dialog(), Page::of(&self.state));
        let old = std::mem::replace(&mut self.shown, Rc::new(Shown::new(disk)));
        self.answers = answers;
        let request = self.state.follow(&old, &self.shown, &*self.answers);
        self.labels.forget_widths();
        self.refresh(cx);
        if before != (self.has_dialog(), Page::of(&self.state)) {
            self.enter(window, cx);
        } else if window.last_input_was_keyboard() {
            // The row with the keyboard can be somewhere else now.
            self.page.want_focused(window);
        }
        if self.ring_focus.is_focused(window) {
            self.put_cursor(window);
        }
        if let Some(request) = request {
            cx.emit(Event::Prepare(request));
        }
    }

    /// Shows something newer about the scans, such as how far one is.
    pub fn tell(&mut self, news: News, cx: &mut Context<Self>) {
        if self.news != news {
            self.news = news;
            cx.notify();
        }
    }

    /// Shows the exact steps of what the user asked for, or why they couldn't be worked out. An answer the user no
    /// longer waits for is ignored.
    pub fn show_plan(
        &mut self,
        request: RequestId,
        plan: Result<Plan, SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let was_checking = self.is_checking();
        if self.state.planned(request, plan) {
            self.refresh(cx);
            // A plan that is still the same has kept the keyboard.
            if !was_checking || !self.has_dialog() {
                self.enter(window, cx);
            }
        }
    }

    /// Shows how far a confirmed plan is. Once it has a result, the user can go back to the unit.
    pub fn show_run(&mut self, run: Run, window: &mut Window, cx: &mut Context<Self>) {
        let finished = run.result.is_some();
        if !self.state.ran(run) {
            return;
        }
        self.refresh(cx);
        if finished {
            self.enter(window, cx);
        } else {
            self.dialog.follow_steps();
        }
    }

    /// Uses light or dark colors, or follows the system.
    pub fn set_appearance(&mut self, appearance: Appearance, cx: &mut Context<Self>) {
        self.appearance = appearance;
        cx.notify();
    }

    pub(crate) fn theme(&self, window: &Window) -> Theme {
        Theme::new(self.appearance, window.appearance())
    }

    /// Whether the ring is on the screen.
    pub(crate) fn has_stage(&self) -> bool {
        self.view == View::Bubbles
    }

    fn is_checking(&self) -> bool {
        self.state.open().is_some_and(|open| matches!(open.stage, Stage::Checking(..)))
    }

    pub(crate) fn has_dialog(&self) -> bool {
        self.state.open().is_some_and(|open| !matches!(open.stage, Stage::Choosing))
    }

    // What the user can do

    pub(crate) fn set_view(&mut self, view: View, cx: &mut Context<Self>) {
        if self.view == view {
            return;
        }
        self.view = view;
        (self.over_ring, self.over_row) = (None, None);
        self.drawn = None;
        self.refresh(cx);
        self.appear(0., cx);
        cx.emit(Event::ViewChanged(view));
    }

    pub(crate) fn go_to_disk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.state.go_to_disk();
        self.moved(None, window, cx);
    }

    pub(crate) fn go_to_section(&mut self, key: &SharedString, window: &mut Window, cx: &mut Context<Self>) {
        let Some(section) = self.shown.section(key).map(|at| &self.shown.sections[at]) else { return };
        if section.is_kind() {
            self.state.go_to_section(key);
            self.moved(None, window, cx);
        } else {
            self.go_to_item(&self.shown.items[section.items.start].id.clone(), window, cx);
        }
    }

    pub(crate) fn go_to_item(&mut self, id: &UnitId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.shown.item(id).filter(|_| !self.state.is_open(id)) else { return };
        self.state.go_to_unit(item, &*self.answers);
        self.page.choose(&Stop::Item(id.clone()));
        self.cursor = Some(id.clone());
        self.moved(None, window, cx);
    }

    pub(crate) fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.state.back(&self.shown) {
            Back::Stayed => {}
            Back::ToTheParts => {
                self.refresh(cx);
                self.enter(window, cx);
            }
            Back::Closed(unit) => self.moved(unit, window, cx),
        }
    }

    pub(crate) fn toggle_part(&mut self, part: &SharedString, cx: &mut Context<Self>) {
        self.state.toggle(part);
        self.page.choose(&Stop::Part(part.clone()));
        self.refresh(cx);
        // It can be out of view after a click on the ring, or because the actions take space from the list.
        self.page.want(|row| matches!(row, Row::Part(key, _) if key == part));
    }

    pub(crate) fn toggle_group(&mut self, group: Group, cx: &mut Context<Self>) {
        self.state.toggle_group(&self.shown, group);
        self.refresh(cx);
    }

    pub(crate) fn clear_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.state.clear_selection();
        self.refresh(cx);
        self.enter(window, cx);
    }

    pub(crate) fn pick(&mut self, action: &Action, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(request) = self.state.pick(&self.shown, action, &*self.answers) {
            cx.emit(Event::Prepare(request));
            // The plan takes the place of the parts, so the row under the pointer can't say that it was left.
            self.over_row = None;
            self.refresh(cx);
            self.enter(window, cx);
        }
    }

    pub(crate) fn toggle_recovery(&mut self, cx: &mut Context<Self>) {
        self.state.toggle_recovery();
        self.refresh(cx);
    }

    pub(crate) fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(confirmed) = self.state.confirm() {
            cx.emit(Event::Run(confirmed));
            self.refresh(cx);
            self.enter(window, cx);
        }
    }

    /// Follows a layout that moved something in a list.
    pub(crate) fn laid_out(&mut self, which: Which, place: rows::Place, window: &mut Window, cx: &mut Context<Self>) {
        let rows = if which == Which::Page { &mut self.page } else { &mut self.dialog };
        if rows.laid_out(place, window, cx) {
            cx.notify();
        }
        // A row that was scrolled away from under the pointer isn't drawn anymore, so it can't say that it was left.
        let is_it = |row: &Row| matches!(row, Row::Part(key, _) if self.over_row.as_ref() == Some(key));
        if self.over_row.is_some() && !self.page.has_in_view(is_it) {
            self.over_row = None;
            self.pointed(cx);
        }
    }

    /// After the pointer moved to something else.
    pub(crate) fn pointed(&mut self, cx: &mut Context<Self>) {
        self.stand_out(cx);
        cx.notify();
    }

    /// Whether the pointer is on a part, on the ring or in the list.
    pub(crate) fn is_pointed_at(&self, part: &SharedString) -> bool {
        let on_ring = matches!(&self.over_ring, Some((_, Some(Hit::Part(key)))) if key == part);
        on_ring || self.over_row.as_ref() == Some(part)
    }

    /// The unit that is open, if it is still on the disk.
    pub(crate) fn opened(&self) -> Option<(&Open, &Item)> {
        let open = self.state.open()?;
        Some((open, self.shown.item(&open.id)?))
    }

    // What follows from it

    /// After opening something else or going back from `closed`.
    fn moved(&mut self, closed: Option<UnitId>, window: &mut Window, cx: &mut Context<Self>) {
        (self.over_ring, self.over_row, self.pressed) = (None, None, None);
        self.refresh(cx);
        if let Some(closed) = closed {
            self.page.choose(&Stop::Item(closed.clone()));
            self.cursor = Some(closed);
        }
        self.enter(window, cx);
    }

    /// Brings everything on the screen in line with the data, with what is open and with the view.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.ask(cx);
        self.aim(cx);
        self.fill_page(cx);
        self.fill_dialog(cx);
        self.stand_out(cx);
        cx.notify();
    }

    /// Puts the keyboard where the user will want it next.
    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.has_dialog() {
            // Not on a button, so that a key held a moment too long confirms nothing.
            self.dialog.focus.focus(window, cx);
        } else if self.ring_has_keys() {
            self.ring_focus.focus(window, cx);
            self.put_cursor(window);
        } else if self.has_stage() && self.state.open().is_none() {
            // An empty kind has nothing to move to, but the Escape key still has to get here.
            self.focus.focus(window, cx);
        } else {
            self.page.enter(window, cx);
        }
    }

    /// Puts the keyboard on the first bubble, unless it is on one already or isn't used.
    fn put_cursor(&mut self, window: &Window) {
        if window.last_input_was_keyboard() && self.cursor_item().is_none() {
            let first = self.bubbles().next();
            self.cursor = first.map(|item| self.shown.items[item].id.clone());
        }
    }

    /// Scrolls to an action when the keyboard comes to it.
    pub(crate) fn reveal_action(&mut self, window: &Window) {
        let Some(offered) = &mut self.offered else { return };
        let focused = offered.focused(window);
        if let Some(at) = focused.filter(|_| focused != offered.had_focus && window.last_input_was_keyboard()) {
            offered.scroll.scroll_to_item(at);
        }
        offered.had_focus = focused;
    }

    /// Follows a layout that moved the actions. One that the user scrolled out of view gives the keyboard to the list,
    /// like a row does.
    pub(crate) fn actions_laid_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(offered) = &mut self.offered else { return };
        let place = Offered::place_of(&offered.scroll);
        // Other actions can be there now, so an unknown place counts like a new size.
        let is_resized = offered.place.replace(place).is_none_or(|before| before.1 != place.1);
        let Some(at) = offered.focused(window) else { return };
        // GPUI has the place of an action as if nothing was scrolled.
        let action = offered.scroll.bounds_for_item(at).map(|action| action + point(px(0.), place.0));
        if action.is_none_or(|action| rows::is_in_view(action, offered.scroll.bounds())) {
            return;
        }
        if is_resized {
            offered.scroll.scroll_to_item(at);
        } else {
            self.page.focus.focus(window, cx);
        }
        cx.notify();
    }

    /// Moves the ring to what is open now, unless it is on its way there already. A ring that isn't on the screen stays
    /// as it is until it is, because finding a place for every bubble takes time.
    fn aim(&mut self, cx: &App) {
        let now = cx.background_executor().now();
        let (level, is_beside) = (self.state.level(&self.shown), self.state.open().is_some());
        if !self.has_stage() || self.ring.shows(&self.shown, level, is_beside) {
            return;
        }
        // It moves from where it was drawn last. If it wasn't, there is nothing to move from.
        let is_still = cx.reduce_motion() || (self.drawn.is_none() && !self.ring.is_new());
        self.ring.aim(&self.shown, (level, is_beside), self.drawn, is_still, now);
    }

    /// Asks what can be done with the selection. The answer stays until the selection or the data changes.
    fn ask(&mut self, cx: &App) {
        let selection = self.state.open().and_then(|open| open.selection(&self.shown));
        let asked = selection.map(|selection| (self.shown.version, selection));
        if self.offered.as_ref().map(|offered| &offered.asked) == asked.as_ref() {
            return;
        }
        let old = self.offered.take();
        self.offered = asked.map(|asked| {
            // What is still there keeps the keyboard and its place.
            let (scroll, old) = old.map_or_else(Default::default, |old| (old.scroll, old.actions));
            let actions = self.answers.actions(&asked.1).into_iter().map(|action| {
                let focus = old.iter().find(|(old, _)| old.key == action.key).map(|(_, focus)| focus.clone());
                (action, focus.unwrap_or_else(|| cx.focus_handle().tab_stop(true)))
            });
            Offered {
                frees: self.answers.frees(&asked.1),
                actions: actions.collect(),
                scroll,
                had_focus: None,
                place: None,
                asked,
            }
        });
    }

    /// Lifts the slices of the selected parts, and of the one the pointer is on.
    fn stand_out(&mut self, cx: &App) {
        let mut lifted = self.state.open().map_or_else(HashSet::new, |open| open.selected.clone());
        lifted.extend(self.over_row.clone());
        if let Some((_, Some(Hit::Part(part)))) = &self.over_ring {
            lifted.insert(part.clone());
        }
        self.ring.pop(|part| lifted.contains(part), cx.reduce_motion(), cx.background_executor().now());
    }

    /// Lets the page come in, from how far on the right.
    fn appear(&mut self, from: f32, cx: &App) {
        let lasts = match self.view {
            _ if cx.reduce_motion() => Duration::ZERO,
            View::Bubbles => MOVE,
            View::List => FADE,
        };
        self.appears = Glide::new(0., 1., cx.background_executor().now(), lasts);
        self.appears_from = from;
    }

    fn page_rows(&self) -> Vec<Row> {
        pages::rows(&self.shown, &self.state)
    }

    /// Fills the list with what is open. It comes back as it was left.
    fn fill_page(&mut self, cx: &mut Context<Self>) {
        let page = Page::of(&self.state);
        let rows = self.page_rows();
        let has_newer_data = std::mem::replace(&mut self.filled, self.shown.version) != self.shown.version;
        let left = std::mem::replace(&mut self.on_page, page.clone());
        if left == page {
            if has_newer_data {
                self.page.refill(rows, cx);
            } else {
                self.page.update(rows, cx);
            }
            return;
        }
        // An opened unit starts at its top.
        if matches!(left, Page::Items(_)) {
            self.kept.insert(left, self.page.kept());
        }
        self.page.fill(rows, self.kept.get(&page).cloned(), cx);
        // Going in comes from the right, and going back from the left.
        self.appear(if matches!(page, Page::Unit(_)) { 28. } else { -28. }, cx);
    }

    fn fill_dialog(&mut self, cx: &mut Context<Self>) {
        let rows = pages::dialog_rows(&self.shown, &self.state);
        if self.dialog.row(0) == rows.first() {
            self.dialog.update(rows, cx);
        } else {
            self.dialog.fill(rows, None, cx);
        }
    }

    pub(crate) fn room(&self, window: &Window) -> Room {
        let size = window.viewport_size();
        let has_note = self.shown.notes() > 0 && self.state.level(&self.shown) == Level::Disk;
        let below = if has_note { NOTE } else { 0. } + if self.state.notice.is_some() { NOTICE } else { 0. };
        let (width, height) = (f32::from(size.width), f32::from(size.height));
        Room::new(width, height - self.bar_height(window), self.state.open().is_some(), below)
    }

    pub(crate) fn bar_height(&self, window: &Window) -> f32 {
        news::height(&self.news, window.viewport_size().width.into(), window)
    }

    /// The role of something on the page. While a plan covers the page, screen readers don't find it.
    pub(crate) fn role(&self, which: Which, role: Role) -> Option<Role> {
        (which == Which::Dialog || !self.has_dialog()).then_some(role)
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key == "escape" && !event.is_held {
            self.go_back(window, cx);
            cx.stop_propagation();
        }
    }

    pub(crate) fn on_page_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(go) = Go::from_key(&event.keystroke.key).filter(|_| !event.keystroke.modifiers.modified()) {
            let rows = if self.has_dialog() { &mut self.dialog } else { &mut self.page };
            rows.go(go, window, cx);
            cx.notify();
            cx.stop_propagation();
        }
    }

    // The bar at the top

    fn title(&self, theme: &Theme, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let width = window.viewport_size().width;
        // Each name with the section it leads to. Without one it leads to the disk.
        let mut crumbs = vec![(self.shown.disk.name.clone(), None)];
        let section = match &self.state.place {
            Place::Disk => None,
            Place::Section(key) => Some(key),
            Place::Unit(open) => open.from_section.then_some(&open.id.section),
        };
        let section = section.and_then(|key| self.shown.section(key)).map(|at| &self.shown.sections[at]);
        crumbs.extend(section.map(|section| (section.name.clone(), Some(section.key.clone()))));
        crumbs.extend(self.opened().map(|(_, item)| (item.name.clone(), None)));
        // A narrow window only has room for the last step back.
        if width <= px(760.) {
            crumbs.drain(..crumbs.len().saturating_sub(2));
        }

        let count = crumbs.len();
        let locked = self.state.is_locked();
        let crumbs = crumbs.into_iter().enumerate().map(|(at, (name, leads_to))| {
            let is_last = at + 1 == count;
            let crumb = if is_last || locked {
                widgets::told(("here", at), Role::Label, name.clone())
                    .px(px(7.))
                    .when(is_last, |crumb| crumb.font_weight(FontWeight::BOLD))
            } else {
                let ink = theme.ink;
                let id = leads_to.as_ref().map_or("disk".to_owned(), |section| format!("crumb {section}"));
                widgets::button(id, name.clone(), theme)
                    .px(px(5.))
                    .rounded(px(6.))
                    .text_color(theme.ink2)
                    .hover(move |style| style.bg(fade(ink, 0.1)).text_color(ink))
                    .on_press(cx, move |screen, window, cx| match &leads_to {
                        Some(section) => screen.go_to_section(section, window, cx),
                        None => screen.go_to_disk(window, cx),
                    })
            };
            let crumb = crumb.min_w_0().overflow_hidden().child(div().truncate().child(name));
            let dot = (at > 0).then(|| div().size(px(5.)).flex_none().rounded_full().bg(fade(theme.ink2, 0.55)));
            let crumb = div().flex().items_center().gap(px(6.)).children(dot).child(crumb);
            // A long name in front leaves room for the ones after it.
            if is_last { crumb.flex_1().min_w_0() } else { crumb.flex_none().max_w(relative(1.2 / count as f32)) }
        });

        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(px(TITLE))
            .px(px(16.))
            .flex()
            .items_center()
            .gap(px(12.))
            .bg(theme.ground)
            .child(div().flex_1().min_w_0().flex().items_center().gap(px(6.)).overflow_hidden().children(crumbs))
            .child(self.view_toggle(theme, cx))
            .child(self.free_space(theme, width > px(620.)))
            .into_any_element()
    }

    fn view_toggle(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let choice = |view: View, name: &'static str, cx: &mut Context<Self>| {
            let picked = self.view == view;
            widgets::button(name, name, theme)
                .aria_toggled(widgets::toggled(picked))
                .px(px(10.))
                .py(px(1.))
                .rounded_full()
                .text_color(theme.ink2)
                .when(picked, |choice| choice.bg(theme.toggle).text_color(theme.ink).font_weight(FontWeight::SEMIBOLD))
                .child(name)
                .on_press(cx, move |screen, _, cx| screen.set_view(view, cx))
        };
        div()
            .id("view")
            .role(Role::Group)
            .aria_label("View")
            .flex()
            .flex_none()
            .p(px(2.))
            .rounded_full()
            .bg(theme.track)
            .child(choice(View::Bubbles, "Bubbles", cx))
            .child(choice(View::List, "List", cx))
    }

    /// The free space, and what it would be after removing what is selected.
    fn free_space(&self, theme: &Theme, wide: bool) -> impl IntoElement + use<> {
        // Newer data comes a bit later than the result of a removal.
        let free = match self.state.open().map(|open| &open.stage) {
            Some(Stage::Finished(_, _, result)) => result.free,
            _ => self.shown.disk.free,
        };
        let now = text::size(free);
        let after = self.would_free().filter(|freed| freed.at_most > 0).map(|freed| text::free_after(free, freed));
        let of = format!("free of {}", text::size(self.shown.disk.size));
        let says = match &after {
            Some(after) => format!("{now} free, {after} after this"),
            None => format!("{now} {of}"),
        };
        let bold = |text: String| div().font_weight(FontWeight::BOLD).text_color(theme.ink).child(text);
        let line = widgets::told("free", Role::Status, says);
        let line = line.flex().flex_none().gap(px(4.)).text_color(theme.ink2).child(bold(now));
        match after {
            Some(after) => line.child("free,").child(bold(after)).child("after this"),
            None => line.child(if wide { of } else { "free".to_owned() }),
        }
    }

    /// What the selection or the plan on the screen would free.
    pub(crate) fn would_free(&self) -> Option<Freed> {
        let open = self.state.open()?;
        match &open.stage {
            Stage::Confirming(confirmed) | Stage::Checking(confirmed, _) => Some(confirmed.plan.frees),
            Stage::Choosing | Stage::Preparing(_) if !open.selected.is_empty() => {
                self.offered.as_ref().map(|offered| offered.frees)
            }
            _ => None,
        }
    }
}

impl Render for Screen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = cx.background_executor().now();
        if self.appears.moves(now) || (self.has_stage() && self.ring.moves(now)) {
            window.request_animation_frame();
        }
        // The Tab key leads here. The first bubble shows that it did.
        let ring_has_focus = self.ring_focus.is_focused(window);
        if ring_has_focus && !self.ring_had_focus {
            self.put_cursor(window);
        }
        self.ring_had_focus = ring_has_focus;
        let theme = self.theme(window);
        let stage = self.has_stage().then(|| self.stage(&theme, window, cx));
        let panel = self.panel(&theme, window, cx);
        let title = self.title(&theme, window, cx);
        let tip = self.tip(&theme, window, cx);
        let bar = self.bar_height(window);
        div()
            .id("screen")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            // A click on something that can't use the keyboard leaves it where it is.
            .on_any_mouse_down(|_, window, _| window.prevent_default())
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(theme.ground)
            .text_color(theme.ink)
            .font_family(SANS)
            .text_size(px(15.))
            .line_height(relative(1.35))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .bottom(px(bar))
                    .overflow_hidden()
                    .child(title)
                    .children(stage)
                    .children(panel),
            )
            .child(news::bar(&self.news, bar, &self.scan_focus, &theme, cx))
            .children(tip)
    }
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "a failed step must stop the test")]
mod tests {
    use gpui_kit::{
        MouseMoveEvent, PlatformInput, TestAppContext, VisualTestContext, base::ScrollbarHandle, point, size,
    };

    use super::*;
    use crate::{
        data::{Contents, Finding, Offer, Part, Selection},
        shown::tests::{disk, part},
    };

    struct Nothing;

    impl Answers for Nothing {
        fn frees(&self, _: &Selection) -> Freed {
            Freed::default()
        }

        fn actions(&self, _: &Selection) -> Vec<Action> {
            Vec::new()
        }
    }

    #[gpui_kit::test]
    fn no_label_waits_once_the_ring_is_at_rest(cx: &mut TestAppContext) {
        cx.update(|cx| crate::init(cx).unwrap());
        // The second one can grow a lot once the first one is gone.
        let sizes = |first| disk(1_000, 0, &[&[first, 200, 35, 15]]);
        let screen = |window: &mut Window, cx: &mut Context<Screen>| {
            Screen::new(sizes(750), Rc::new(Nothing), News::default(), View::Bubbles, window, cx)
        };
        let window = cx.open_window(size(px(900.), px(680.)), screen);
        let screen = window.root(cx).unwrap();
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        let draw = |cx: &mut VisualTestContext| cx.update(|window, cx| window.draw(cx).clear(cx));
        let labels = |cx: &VisualTestContext| screen.read_with(cx, |screen, _| screen.labels.there_and_waiting());
        draw(&mut cx);
        cx.executor().advance_clock(Duration::from_secs(2));
        draw(&mut cx);
        assert_eq!(labels(&cx).0.len(), 3, "the smallest has no room yet");
        // Labels that fit for the first time, because the window got bigger, are there at once too. This draws one
        // frame, and another one would hide that a label waits.
        cx.simulate_resize(size(px(1_300.), px(900.)));
        let (before, waiting) = labels(&cx);
        assert!(before.len() == 4 && waiting.is_empty(), "{before:?} are there, and {waiting:?} wait at rest");

        cx.update(|window, cx| {
            screen.update(cx, |screen, cx| screen.show(sizes(1), Rc::new(Nothing), window, cx));
        });
        cx.executor().advance_clock(Duration::from_millis(100));
        draw(&mut cx);
        screen.read_with(&cx, |screen, cx| {
            assert!(screen.ring.travels(cx.background_executor().now()));
            let (there, waiting) = screen.labels.there_and_waiting();
            assert!(before.iter().any(|unit| there.contains(unit)));
            assert!(before.is_disjoint(&waiting), "{waiting:?} wait, and {before:?} were there");
        });
    }

    #[gpui_kit::test]
    fn a_part_is_lifted_however_the_pointer_gets_to_it(cx: &mut TestAppContext) {
        cx.update(|cx| crate::init(cx).unwrap());
        let mut disk = disk(10_120, 0, &[&[1]]);
        let grows = || Some(Finding::GrowsBack);
        let mut parts = vec![part("a", 6_000, grows()), part("b", 4_000, grows())];
        // Another group above these in the list, so that there is a heading between them, and enough to scroll.
        parts.push(part("c", 40, Some(Finding::YourCall(Vec::new()))));
        parts.extend((0..80).map(|at| {
            let finding = if at < 20 { Some(Finding::YourCall(Vec::new())) } else { grows() };
            Part { key: format!("small {at}").into(), ..part("", 1, finding) }
        }));
        disk.sections[0].units[0].contents = Contents::Parts(parts);
        let window = cx.open_window(size(px(900.), px(680.)), |window, cx| {
            let mut screen = Screen::new(disk, Rc::new(Nothing), News::default(), View::Bubbles, window, cx);
            cx.set_reduce_motion(true);
            screen.go_to_item(&screen.shown.items[0].id.clone(), window, cx);
            screen
        });
        let screen = window.root(cx).unwrap();
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        let lifted = |cx: &mut VisualTestContext, x, y| {
            let to = MouseMoveEvent { position: point(px(x), px(y)), ..MouseMoveEvent::default() };
            cx.update(|window, cx| {
                window.dispatch_event(PlatformInput::MouseMove(to), cx);
                window.draw(cx).clear(cx);
            });
            screen.read_with(cx, |screen, cx| {
                let slices = screen.ring.slices(cx.background_executor().now());
                let parts = slices.into_iter().filter_map(|slice| slice.part);
                parts.filter(|part| part.pop > 0.).map(|part| part.key.to_string()).collect::<Vec<_>>()
            })
        };
        let row = |cx: &VisualTestContext, part: &str| {
            screen.read_with(cx, |screen, _| {
                let is_it = |at: &usize| matches!(screen.page.row(*at), Some(Row::Part(key, _)) if key == part);
                screen.page.list.bounds_for_item((0..99).find(is_it).unwrap()).unwrap().center()
            })
        };
        let scroll = |cx: &mut VisualTestContext, by| {
            screen.read_with(cx, |screen, _| screen.page.list.scroll_by(by));
            for _ in 0..2 {
                cx.update(|window, cx| window.draw(cx).clear(cx));
            }
        };
        let c = row(&cx, "c");
        // The rows below have their real height once they were drawn.
        scroll(&mut cx, px(500.));
        let b = row(&cx, "b");
        // The ring has the 500 pixels on the left.
        assert_eq!(lifted(&mut cx, 470., 362.), ["a"]);
        assert_eq!(lifted(&mut cx, b.x.into(), b.y.into()), ["b"]);
        assert_eq!(lifted(&mut cx, 470., 362.), ["a"]);
        assert!(lifted(&mut cx, 10., 60.).is_empty());

        // The wheel takes the row far away, and the next heading comes under the pointer.
        let down = row(&cx, "a").y - c.y - px(40.);
        scroll(&mut cx, px(-500.));
        assert_eq!(lifted(&mut cx, c.x.into(), c.y.into()), ["c"]);
        scroll(&mut cx, px(500.) + down);
        assert_eq!(screen.read_with(&cx, |screen, _| screen.over_row.clone()), None);
    }

    #[gpui_kit::test]
    fn a_plan_lets_go_of_the_row_under_the_pointer(cx: &mut TestAppContext) {
        struct Clears;
        impl Answers for Clears {
            fn frees(&self, _: &Selection) -> Freed {
                Freed::default()
            }

            fn actions(&self, _: &Selection) -> Vec<Action> {
                vec![Action { key: "clear".into(), name: "Clear".into(), offer: Offer::Frees(Freed::default()) }]
            }
        }
        cx.update(|cx| crate::init(cx).unwrap());
        let mut disk = disk(100, 0, &[&[1]]);
        let grows = || Some(Finding::GrowsBack);
        disk.sections[0].units[0].contents = Contents::Parts(vec![part("a", 60, grows()), part("b", 40, grows())]);
        let window = cx.open_window(size(px(900.), px(680.)), |window, cx| {
            let mut screen = Screen::new(disk, Rc::new(Clears), News::default(), View::Bubbles, window, cx);
            cx.set_reduce_motion(true);
            screen.go_to_item(&screen.shown.items[0].id.clone(), window, cx);
            screen
        });
        let screen = window.root(cx).unwrap();
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        let row = screen.read_with(&cx, |screen, _| {
            let is_b = |at: &usize| matches!(screen.page.row(*at), Some(Row::Part(key, _)) if key == "b");
            screen.page.list.bounds_for_item((0..9).find(is_b).unwrap()).unwrap().center()
        });
        let to = MouseMoveEvent { position: row, ..MouseMoveEvent::default() };
        cx.update(|window, cx| {
            window.dispatch_event(PlatformInput::MouseMove(to), cx);
            window.draw(cx).clear(cx);
        });
        assert_eq!(screen.read_with(&cx, |screen, _| screen.over_row.clone()).as_deref(), Some("b"));
        // The keyboard does the rest, and the pointer stays where it is.
        cx.update(|window, cx| {
            screen.update(cx, |screen, cx| {
                screen.toggle_part(&"a".into(), cx);
                let action = screen.offered.as_ref().unwrap().actions[0].0.clone();
                screen.pick(&action, window, cx);
                assert!(screen.has_dialog() && screen.over_row.is_none());
            });
        });
    }

    #[gpui_kit::test]
    fn the_scrollbar_stays_as_it_is_while_nobody_knows_how_long_the_list_is(cx: &mut TestAppContext) {
        cx.update(|cx| crate::init(cx).unwrap());
        let grows = |at: usize| Part { key: format!("part {at}").into(), ..part("", 1, Some(Finding::GrowsBack)) };
        let made = move || {
            let mut disk = disk(1_000, 0, &[&[1]]);
            disk.sections[0].units[0].contents = Contents::Parts((0..400).map(grows).collect());
            disk
        };
        let window = cx.open_window(size(px(900.), px(680.)), |window, cx| {
            let mut screen = Screen::new(made(), Rc::new(Nothing), News::default(), View::List, window, cx);
            screen.go_to_item(&screen.shown.items[0].id.clone(), window, cx);
            screen
        });
        let screen = window.root(cx).unwrap();
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        let settle = |cx: &mut VisualTestContext| {
            (0..3).for_each(|_| cx.update(|window, cx| window.draw(cx).clear(cx)));
        };
        settle(&mut cx);
        screen.read_with(&cx, |screen, _| screen.page.list.scroll_by(px(5_000.)));
        settle(&mut cx);
        // How far it is scrolled and how long it is, as the bar has it and as GPUI has it.
        let both = |screen: &Screen| {
            let of = |of: &dyn ScrollbarHandle| (f32::from(-of.offset().y), f32::from(of.content_size().height));
            (of(&screen.page.bar()), of(&screen.page.list))
        };
        let (before, real) = screen.read_with(&cx, |screen, _| both(screen));
        assert_eq!(before, real);
        assert!(before.0 > 4_000. && before.1 > 12_000., "{before:?}");

        // Each of these draws one frame, and nothing can follow from it before the next one.
        let change = |cx: &mut VisualTestContext, change: &dyn Fn(&mut Screen, &mut Window, &mut Context<Screen>)| {
            let (bar, real) = cx.update(|window, cx| {
                screen.update(cx, |screen, cx| change(screen, window, cx));
                window.draw(cx).clear(cx);
                both(screen.read(cx))
            });
            assert!(real.1 < before.1 / 2., "this isn't the frame in which GPUI has forgotten it: {real:?}");
            settle(cx);
            let (settled, real) = screen.read_with(cx, |screen, _| both(screen));
            assert_eq!(settled, real);
            bar
        };
        assert_eq!(change(&mut cx, &|screen, _, cx| screen.set_view(View::Bubbles, cx)), before, "another width");
        let before = screen.read_with(&cx, |screen, _| both(screen).0);
        assert_eq!(change(&mut cx, &|screen, window, cx| screen.show(made(), Rc::new(Nothing), window, cx)), before);
    }
}
