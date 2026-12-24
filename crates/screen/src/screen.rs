//! The window's content, and what happens when the user does something.

use std::{collections::HashMap, rc::Rc, time::Duration};

use gpui_kit::{
    AnyElement, App, Context, EventEmitter, FocusHandle, FontWeight, IntoElement, KeyDownEvent, Pixels, Point, Render,
    Role, SharedString, Subscription, TestSupportExt as _, Window, div, prelude::*, px, relative,
};

use crate::{
    data::{Action, Answers, Disk, Event, Freed, Plan, Progress, RequestId, Run, UnitId, View},
    pages::{Page, Row, Stop},
    ring::{Camera, Glide, Hit, Level, MOVE, Ring},
    rows::{Go, Kept, Rows},
    shown::{Group, Shown},
    stage::{Labels, NOTE, NOTICE, Room},
    state::{Back, Place, Stage, State},
    text,
    theme::{Appearance, SANS, Theme, fade},
    widgets,
};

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
    appearance: Appearance,

    pub(crate) ring: Ring,
    pub(crate) labels: Labels,
    /// Where the ring was drawn last, if it is on the screen. The next movement starts there.
    pub(crate) drawn: Option<Camera>,
    pub(crate) ring_focus: FocusHandle,
    /// The bubble the keyboard is on.
    pub(crate) cursor: Option<UnitId>,
    /// What the pointer is on, on the ring or in the list.
    pub(crate) hot: Option<Hit>,
    /// Where the pointer is on the stage.
    pub(crate) pointer: Option<Point<Pixels>>,

    /// The rows of the list, or of the opened unit.
    pub(crate) page: Rows<Row, Stop>,
    /// The rows of the plan or the result, when there is one.
    pub(crate) dialog: Rows<Row, Stop>,
    on_page: Page,
    kept: HashMap<Page, Kept<Stop>>,
    /// How far the page has appeared, and from how far on the right it comes.
    pub(crate) appears: Glide,
    pub(crate) appears_from: f32,
    /// What can be done with what is selected.
    pub(crate) offered: Option<Offered>,

    focus: FocusHandle,
    _appearance: Subscription,
}

/// What the app says about the selection.
pub(crate) struct Offered {
    pub frees: Freed,
    pub actions: Vec<Action>,
}

impl EventEmitter<Event> for Screen {}

impl Screen {
    /// Shows a disk, starting with the view the user picked last.
    pub fn new(disk: Disk, answers: Rc<dyn Answers>, view: View, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let now = cx.background_executor().now();
        let ring_focus = cx.focus_handle().tab_stop(true);
        let mut screen = Self {
            shown: Rc::new(Shown::new(disk)),
            answers,
            state: State::new(),
            view,
            appearance: Appearance::default(),
            ring: Ring::new(now),
            labels: Labels::default(),
            drawn: None,
            ring_focus,
            cursor: None,
            hot: None,
            pointer: None,
            page: Rows::new(cx),
            dialog: Rows::new(cx),
            on_page: Page::Items(None),
            kept: HashMap::new(),
            appears: Glide::new(1., 1., now, Duration::ZERO),
            appears_from: 0.,
            offered: None,
            focus: cx.focus_handle(),
            _appearance: cx.observe_window_appearance(window, |_, _, cx| cx.notify()),
        };
        screen.aim(cx);
        screen.fill_page(cx);
        screen.appear(0., cx);
        screen.enter(window, cx);
        screen
    }

    /// Shows newer data. What is open, selected and focused stays, as far as it still exists.
    pub fn show(&mut self, disk: Disk, answers: Rc<dyn Answers>, window: &mut Window, cx: &mut Context<Self>) {
        let before = (self.has_dialog(), Page::of(&self.state));
        let old = std::mem::replace(&mut self.shown, Rc::new(Shown::new(disk)));
        self.answers = answers;
        self.state.follow(&old, &self.shown, &*self.answers);
        self.ask();
        self.hot = None;
        self.aim(cx);
        self.fill_page(cx);
        self.fill_dialog(cx);
        // What had the focus can be gone.
        if before != (self.has_dialog(), Page::of(&self.state)) || window.focused(cx).is_none() {
            self.enter(window, cx);
        }
        cx.notify();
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
        if self.state.planned(request, plan) {
            self.stage_changed(window, cx);
        }
    }

    /// Shows how far a confirmed plan is. Once it has a result, the user can go back to the unit.
    pub fn show_run(&mut self, run: Run, window: &mut Window, cx: &mut Context<Self>) {
        let finished = run.result.is_some();
        if !self.state.ran(run) {
            return;
        }
        self.fill_dialog(cx);
        if finished {
            self.selection_changed(cx);
            self.enter(window, cx);
        } else {
            self.dialog.reveal_row(|row| matches!(row, Row::Step(_, _, Progress::Now)));
        }
        cx.notify();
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

    pub(crate) fn has_dialog(&self) -> bool {
        self.state.open().is_some_and(|open| !matches!(open.stage, Stage::Choosing))
    }

    // What the user can do

    pub(crate) fn set_view(&mut self, view: View, cx: &mut Context<Self>) {
        if self.view == view {
            return;
        }
        self.view = view;
        self.hot = None;
        self.pointer = None;
        self.drawn = None;
        self.appear(0., cx);
        cx.emit(Event::ViewChanged(view));
        cx.notify();
    }

    pub(crate) fn go_to_disk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.state.go_to_disk();
        self.moved(None, window, cx);
    }

    pub(crate) fn go_to_section(&mut self, section: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.shown.sections[section].is_kind() {
            self.state.go_to_section(&self.shown, section);
            self.moved(None, window, cx);
        } else {
            self.go_to_item(self.shown.sections[section].items.start, window, cx);
        }
    }

    pub(crate) fn go_to_item(&mut self, item: usize, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.shown.items[item].id.clone();
        self.page.choose(&Stop::Item(id.clone()));
        self.cursor = Some(id);
        self.state.go_to_unit(&self.shown, item, &*self.answers);
        self.moved(None, window, cx);
    }

    pub(crate) fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.state.back(&self.shown) {
            Back::Stayed => {}
            Back::ToTheParts => self.stage_changed(window, cx),
            Back::Closed(unit) => self.moved(unit, window, cx),
        }
    }

    pub(crate) fn toggle_part(&mut self, part: &SharedString, window: &mut Window, cx: &mut Context<Self>) {
        self.state.toggle(part);
        self.page.choose(&Stop::Part(part.clone()));
        self.selection_changed(cx);
        // What can be done with the selection takes space from the list, and could cover this part. That is known once
        // the next frame is laid out.
        cx.on_next_frame(window, |_, window, cx| {
            cx.on_next_frame(window, |screen, _, cx| {
                screen.page.reveal_current();
                cx.notify();
            });
            cx.notify();
        });
    }

    pub(crate) fn toggle_group(&mut self, group: Group, cx: &mut Context<Self>) {
        self.state.toggle_group(&self.shown, group);
        self.selection_changed(cx);
    }

    pub(crate) fn clear_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.state.clear_selection();
        self.selection_changed(cx);
        self.enter(window, cx);
    }

    pub(crate) fn pick(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(request) = self.state.pick(&self.shown, action) {
            cx.emit(Event::Prepare(request));
            self.stage_changed(window, cx);
        }
    }

    pub(crate) fn toggle_recovery(&mut self, cx: &mut Context<Self>) {
        self.state.toggle_recovery();
        self.fill_dialog(cx);
        cx.notify();
    }

    pub(crate) fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(confirmed) = self.state.confirm() {
            cx.emit(Event::Run(confirmed));
            self.stage_changed(window, cx);
        }
    }

    pub(crate) fn point_at(&mut self, hot: Option<Hit>, cx: &mut Context<Self>) {
        if self.hot != hot {
            self.hot = hot;
            self.stand_out(cx);
        }
    }

    // What follows from it

    /// After opening something else or going back from `closed`.
    fn moved(&mut self, closed: Option<UnitId>, window: &mut Window, cx: &mut Context<Self>) {
        self.hot = None;
        self.pointer = None;
        self.ask();
        self.aim(cx);
        self.fill_page(cx);
        self.fill_dialog(cx);
        if let Some(closed) = closed {
            self.page.choose(&Stop::Item(closed.clone()));
            self.cursor = Some(closed);
        }
        self.enter(window, cx);
        cx.notify();
    }

    /// After a plan appeared, changed or went away.
    fn stage_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.hot = None;
        self.aim(cx);
        self.fill_dialog(cx);
        self.stand_out(cx);
        self.enter(window, cx);
        cx.notify();
    }

    /// Puts the keyboard where the user will want it next.
    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.has_dialog() {
            // Not on a button, so that a key held a moment too long confirms nothing.
            self.dialog.focus.focus(window, cx);
        } else if self.has_stage() && self.state.open().is_none() {
            self.ring_focus.focus(window, cx);
        } else {
            self.page.enter(window, cx);
        }
    }

    /// Moves the ring to what is open now, unless it is on its way there already.
    fn aim(&mut self, cx: &App) {
        let now = cx.background_executor().now();
        let level = self.state.level(&self.shown);
        if self.ring.shows(&self.shown, level) {
            return;
        }
        self.ring.aim(&self.shown, level, self.drawn, cx.reduce_motion(), now);
        self.stand_out_quietly(cx);
    }

    /// Asks what can be done with the selection. The answer stays until the selection or the data changes.
    fn ask(&mut self) {
        let selection = self.state.open().and_then(|open| open.selection(&self.shown));
        self.offered = selection.map(|selection| Offered {
            frees: self.answers.frees(&selection),
            actions: self.answers.actions(&selection),
        });
    }

    fn selection_changed(&mut self, cx: &mut Context<Self>) {
        self.ask();
        self.stand_out(cx);
    }

    fn stand_out(&mut self, cx: &mut Context<Self>) {
        self.stand_out_quietly(cx);
        cx.notify();
    }

    /// Lifts the slices of the selected parts, and of the one the pointer is on.
    fn stand_out_quietly(&mut self, cx: &App) {
        let open = self.state.open();
        let hot = &self.hot;
        let selected = |key: &SharedString| open.is_some_and(|open| open.selected.contains(key));
        let pointed = |key: &SharedString| matches!(hot, Some(Hit::Part(hot)) if hot == key);
        self.ring.pop(|key| selected(key) || pointed(key), cx.reduce_motion(), cx.background_executor().now());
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

    /// Fills the list with what is open. It comes back as it was left.
    fn fill_page(&mut self, cx: &mut Context<Self>) {
        let page = Page::of(&self.state);
        let left = std::mem::replace(&mut self.on_page, page.clone());
        let same = left == page;
        self.kept.insert(left, self.page.kept());
        // An opened unit starts at its top, unless this only brings newer data.
        let kept = self.kept.get(&page).filter(|_| same || matches!(page, Page::Items(_))).cloned();
        self.page.set(crate::pages::rows(&self.shown, &self.state), Row::stop, kept, cx);
        self.follow_scrolling(cx);
        if !same {
            // Going in comes from the right, and going back from the left.
            self.appear(if matches!(self.on_page, Page::Unit(_)) { 28. } else { -28. }, cx);
        }
    }

    fn follow_scrolling(&self, cx: &Context<Self>) {
        let screen = cx.weak_entity();
        self.page.list.set_scroll_handler(move |event, window, cx| {
            let visible = event.visible_range.clone();
            let _ = screen.update(cx, |screen, _| screen.page.scrolled(visible, window));
        });
    }

    fn fill_dialog(&mut self, cx: &mut Context<Self>) {
        let rows = crate::pages::dialog_rows(&self.shown, &self.state);
        let kept = (self.dialog.row(0) == rows.first()).then(|| self.dialog.kept());
        self.dialog.set(rows, Row::stop, kept, cx);
    }

    pub(crate) fn room(&self, window: &Window) -> Room {
        let size = window.viewport_size();
        let has_note = !self.shown.disk.warnings.is_empty() && self.ring.level == Level::Disk;
        let below = if has_note { NOTE } else { 0. } + if self.state.notice.is_some() { NOTICE } else { 0. };
        Room::new(size.width.into(), size.height.into(), self.state.open().is_some(), below)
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
        let level = self.state.level(&self.shown);
        let wide = window.viewport_size().width > px(620.);
        let mut crumbs = vec![self.shown.disk.name.clone()];
        let section = match (&self.state.place, level) {
            (Place::Section(_), Level::Section(section)) => Some(section),
            (Place::Unit(open), _) if open.from_section => self.shown.section(&open.id.section),
            _ => None,
        };
        crumbs.extend(section.map(|section| self.shown.sections[section].name.clone()));
        if let (Place::Unit(_), Level::Item(item)) = (&self.state.place, level) {
            crumbs.push(self.shown.items[item].name.clone());
        }

        let last = crumbs.len() - 1;
        let locked = self.state.is_locked();
        let crumbs = crumbs.into_iter().enumerate().map(|(at, name)| {
            let is_here = at == last || locked;
            let crumb = if is_here {
                div()
                    .id(("crumb", at))
                    .role(Role::Label)
                    .aria_label(name.clone())
                    .test_support()
                    .px(px(7.))
                    .when(at == last, |crumb| crumb.font_weight(FontWeight::BOLD))
                    .truncate()
                    .child(name)
                    .into_any_element()
            } else {
                let ink = theme.ink;
                widgets::button(("crumb", at), name.clone(), theme)
                    .px(px(5.))
                    .rounded(px(6.))
                    .text_color(theme.ink2)
                    .hover(move |style| style.bg(fade(ink, 0.1)).text_color(ink))
                    .child(div().truncate().child(name))
                    .on_click(cx.listener(move |screen, _, window, cx| match section.filter(|_| at == 1) {
                        Some(section) => screen.go_to_section(section, window, cx),
                        None => screen.go_to_disk(window, cx),
                    }))
                    .into_any_element()
            };
            let dot = (at > 0).then(|| div().size(px(5.)).flex_none().rounded_full().bg(fade(theme.ink2, 0.55)));
            div().flex().items_center().gap(px(6.)).min_w_0().children(dot).child(crumb)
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
            .child(self.free_space(theme, wide))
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
                .on_click(cx.listener(move |screen, _, _, cx| screen.set_view(view, cx)))
        };
        div()
            .id("view")
            .role(Role::Group)
            .aria_label("View")
            .flex()
            .flex_none()
            .p(px(2.))
            .rounded_full()
            .bg(fade(theme.ink, 0.09))
            .child(choice(View::Bubbles, "Bubbles", cx))
            .child(choice(View::List, "List", cx))
    }

    /// The free space, and what it would be after removing what is selected.
    fn free_space(&self, theme: &Theme, wide: bool) -> impl IntoElement + use<> {
        let free = self.shown.disk.free;
        let bold = |text: String| div().font_weight(FontWeight::BOLD).text_color(theme.ink).child(text);
        let line = div()
            .id("free")
            .role(Role::Status)
            .test_support()
            .flex()
            .flex_none()
            .gap(px(4.))
            .text_color(theme.ink2)
            .child(bold(text::size(free)));
        match self.would_free().filter(|freed| freed.at_most > 0) {
            Some(freed) => {
                let after = text::size(free + freed.at_most);
                let up_to = if freed.at_least < freed.at_most { "up to " } else { "" };
                line.aria_label(format!("{} free, {up_to}{after} after this", text::size(free)))
                    .child(format!("free, {up_to}"))
                    .child(bold(after))
                    .child("after this")
            }
            None => {
                let of = format!("free of {}", text::size(self.shown.disk.size));
                line.aria_label(format!("{} {of}", text::size(free))).child(if wide { of } else { "free".to_owned() })
            }
        }
    }

    /// What the selection or the plan on the screen would free.
    pub(crate) fn would_free(&self) -> Option<Freed> {
        let open = self.state.open()?;
        match &open.stage {
            Stage::Confirming(confirmed) => Some(confirmed.plan.frees),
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
        let theme = self.theme(window);
        let stage = self.has_stage().then(|| self.stage(&theme, window, cx));
        let panel = self.panel(&theme, window, cx);
        let title = self.title(&theme, window, cx);
        let tip = self.tip(&theme, window, cx);
        div()
            .id("screen")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(theme.ground)
            .text_color(theme.ink)
            .font_family(SANS)
            .text_size(px(15.))
            .line_height(relative(1.35))
            .child(title)
            .children(stage)
            .children(panel)
            .children(tip)
    }
}
