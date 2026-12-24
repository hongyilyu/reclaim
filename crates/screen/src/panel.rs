//! Draws the lists: all units, an opened unit next to the ring or alone, and the last look before a removal.

use gpui_kit::{
    AnyElement, ClickEvent, Context, FontWeight, IntoElement, MouseButton, Role, SharedString, TestSupportExt as _,
    Window,
    base::{Scrollbar, ScrollbarMode},
    div, list,
    prelude::*,
    px, relative,
};

use crate::{
    data::{Contents, Freed, Offer, View},
    pages,
    ring::ease,
    screen::{Screen, TITLE},
    stage::Panel,
    state::{Open, Stage},
    text,
    theme::{Theme, fade, mix},
    widgets::{self, Control},
};

/// The two lists that can be on the screen at once.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Which {
    Page,
    Dialog,
}

/// The widest that a list gets when it has the window to itself.
const WIDEST: f32 = 800.;
/// The column with percentages.
pub(crate) const SHARES: f32 = 62.;

/// Runs something for the first click of a double click only. The second one was meant for what was there before.
pub(crate) fn once(
    run: impl Fn(&mut Screen, &mut Window, &mut Context<Screen>) + 'static,
) -> impl Fn(&mut Screen, &ClickEvent, &mut Window, &mut Context<Screen>) + 'static {
    move |screen, event, window, cx| {
        if event.click_count() == 1 {
            run(screen, window, cx);
        }
    }
}

impl Screen {
    pub(crate) fn panel(&mut self, theme: &Theme, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let appears = ease(self.appears.at(cx.background_executor().now()));
        let is_open = self.state.open().is_some();
        let full = |panel: gpui_kit::Div| {
            panel.absolute().top(px(TITLE)).left_0().right_0().bottom_0().bg(theme.panel).flex().flex_col()
        };
        match (self.view, self.room(window).panel) {
            (View::Bubbles, Panel::Closed) => None,
            (View::Bubbles, place) => {
                let content = if self.has_dialog() { self.dialog(theme, cx) } else { self.unit(theme, window, cx) };
                let panel = div().absolute().right_0().bottom_0().bg(theme.panel).flex().flex_col().overflow_hidden();
                // It comes in from the edge while the ring makes room for it.
                Some(
                    match place {
                        Panel::Side(width) => {
                            panel.w(px(width)).top(px(TITLE)).right(px(-width * (1. - appears))).children(content)
                        }
                        Panel::Below(height) => panel
                            .left_0()
                            .h(px(height))
                            .bottom(px(-height * (1. - appears)))
                            .rounded_t(px(14.))
                            .children(content),
                        Panel::Closed => panel,
                    }
                    .into_any_element(),
                )
            }
            (View::List, _) => {
                let content = if is_open { self.unit(theme, window, cx) } else { self.units(theme, window, cx) };
                let page = full(div()).child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .opacity(appears)
                        .ml(px(self.appears_from * (1. - appears)))
                        .children(content),
                );
                let dialog = self.has_dialog().then(|| {
                    let content = self.dialog(theme, cx);
                    // It leaves the title free, because switching the view works at any time.
                    full(div())
                        .bg(fade(theme.ground, 0.7))
                        .id("behind")
                        .occlude()
                        .items_center()
                        .justify_center()
                        .p(px(14.))
                        .child(
                            div()
                                .w_full()
                                .max_w(px(520.))
                                .h_full()
                                .max_h(px(620.))
                                .rounded(px(14.))
                                .overflow_hidden()
                                .shadow_xl()
                                .bg(theme.panel)
                                .flex()
                                .flex_col()
                                .children(content),
                        )
                });
                Some(div().absolute().inset_0().child(page).children(dialog).into_any_element())
            }
        }
    }

    pub(crate) fn is_wide(&self) -> bool {
        self.view == View::List
    }

    /// Keeps the content of a wide list in the middle of the window.
    fn inset(&self, window: &Window) -> f32 {
        if self.is_wide() { ((f32::from(window.viewport_size().width) - WIDEST) / 2.).max(0.) } else { 0. }
    }

    // All units, or those of one section

    fn units(&self, theme: &Theme, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let shown = &self.shown;
        let section = match self.ring.level {
            crate::ring::Level::Section(section) => Some(section),
            _ => None,
        };
        let (name, about) = match section.map(|section| &shown.sections[section]) {
            Some(section) => {
                let count = text::count(section.items.len(), &section.words.unit);
                let share = text::share(section.size, shown.total);
                (section.name.clone(), format!("{} in {count}, {share} of the disk", text::size(section.size)))
            }
            None => {
                let used = shown.used();
                let share = text::share(used, shown.total);
                (shown.disk.name.clone(), format!("{} used, {share} of the disk", text::size(used)))
            }
        };
        let inset = self.inset(window);
        let kinds = shown.sections.iter().enumerate().filter(|(_, section)| section.is_kind()).map(|(at, kind)| {
            let is_picked = section == Some(at);
            let share = text::share(kind.size, shown.total);
            widgets::button(("kind", at), format!("{}, {share}", kind.name), theme)
                .aria_toggled(widgets::toggled(is_picked))
                .flex()
                .items_center()
                .gap(px(6.))
                .px(px(8.))
                .py(px(2.))
                .rounded_full()
                .text_size(px(14.))
                .bg(if is_picked { theme.ink } else { theme.hover })
                .when(is_picked, |kind| kind.text_color(theme.panel))
                .child(div().size(px(10.)).rounded_full().bg(theme.shades(kind.hue).full))
                .child(div().font_weight(FontWeight::SEMIBOLD).child(kind.name.clone()))
                .child(div().opacity(0.8).child(share))
                .on_click(cx.listener(move |screen, _, window, cx| {
                    if is_picked { screen.go_to_disk(window, cx) } else { screen.go_to_section(at, window, cx) }
                }))
        });
        let kinds = div().flex().flex_wrap().gap(px(4.)).px(px(16. + inset)).pb(px(8.)).children(kinds);
        let note = self.scan_note(theme, cx).filter(|_| section.is_none());
        let mut content = vec![
            self.head(theme, inset, name, about.into()),
            div().flex().px(px(18. + inset)).children(note.map(|note| note.mb(px(8.)))).into_any_element(),
            kinds.into_any_element(),
            self.columns(theme, inset, "Of disk".into()),
        ];
        if self.page.is_empty() {
            let empty = div().px(px(20. + inset)).py(px(8.)).text_color(theme.ink2).child("Nothing was found here.");
            content.push(empty.into_any_element());
        }
        content.push(self.rows(Which::Page, theme, inset, cx));
        content
    }

    fn head(&self, theme: &Theme, inset: f32, name: SharedString, about: SharedString) -> AnyElement {
        let is_long = name.chars().count() > 26;
        div()
            .flex_none()
            .px(px(20. + inset))
            .pt(px(14.))
            .pb(px(10.))
            .child(
                div()
                    .id("heading")
                    .role(Role::Heading)
                    .aria_level(1)
                    .aria_label(name.clone())
                    .test_support()
                    .font_weight(FontWeight::BOLD)
                    .text_size(px(if is_long { 21. } else { 25. }))
                    .line_height(relative(1.15))
                    .line_clamp(4)
                    .text_ellipsis()
                    .child(name),
            )
            .child(
                div()
                    .id("about")
                    .role(Role::Note)
                    .aria_label(about.clone())
                    .test_support()
                    .mt(px(5.))
                    .text_color(theme.ink2)
                    .line_clamp(4)
                    .text_ellipsis()
                    .child(about),
            )
            .children(self.notice(theme))
            .into_any_element()
    }

    /// Something that happened by itself.
    pub(crate) fn notice(&self, theme: &Theme) -> Option<impl IntoElement + use<>> {
        let notice = self.state.notice.clone()?;
        Some(
            div()
                .id("notice")
                .role(Role::Alert)
                .aria_label(notice.clone())
                .test_support()
                .mt(px(10.))
                .px(px(12.))
                .py(px(8.))
                .rounded(px(8.))
                .bg(theme.hover)
                .child(notice),
        )
    }

    /// What is above the numbers of a wide list.
    fn columns(&self, theme: &Theme, inset: f32, share_of: SharedString) -> AnyElement {
        div()
            .flex_none()
            .mx(px(12. + inset))
            .px(px(10.))
            .py(px(4.))
            .flex()
            .justify_end()
            .gap(px(10.))
            .text_size(px(14.))
            .text_color(theme.ink2)
            .border_b_1()
            .border_color(theme.line)
            .child("Size")
            .child(div().min_w(px(SHARES)).text_right().child(share_of))
            .into_any_element()
    }

    /// A list of rows with a scrollbar. The arrow keys move through it.
    fn rows(&self, which: Which, theme: &Theme, inset: f32, cx: &mut Context<Self>) -> AnyElement {
        let (id, rows) = match which {
            Which::Page => ("page", &self.page),
            Which::Dialog => ("plan", &self.dialog),
        };
        let draw = cx.processor(move |screen: &mut Self, at: usize, window, cx| {
            let theme = screen.theme(window);
            div().px(px(12. + inset)).children(screen.row(which, at, &theme, window, cx)).into_any_element()
        });
        let (line, ink2) = (theme.line, theme.ink2);
        div()
            .id(id)
            .role(Role::List)
            .aria_label(if which == Which::Page { "Contents" } else { "What will happen" })
            .test_support()
            .track_focus(&rows.focus.clone().tab_stop(which == Which::Dialog || !rows.has_stops()))
            .on_key_down(cx.listener(Self::on_page_key))
            .relative()
            .flex_1()
            .min_h_0()
            .child(list(rows.list.clone(), draw).size_full())
            .child(div().absolute().inset_0().child(
                Scrollbar::vertical(&rows.list).id(format!("{id} scrollbar")).mode(ScrollbarMode::Always).styles(
                    |styles| {
                        styles
                            .thumb(|thumb| thumb.bg(line).radius(px(4.)))
                            .thumb_hover(|thumb| thumb.bg(ink2).radius(px(4.)))
                            .thumb_active(|thumb| thumb.bg(ink2).radius(px(4.)))
                    },
                ),
            ))
            .into_any_element()
    }

    // An opened unit

    fn unit(&self, theme: &Theme, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(open) = self.state.open() else { return Vec::new() };
        let Some(item) = self.shown.find(&open.id).map(|item| &self.shown.items[item]) else { return Vec::new() };
        let shown = &self.shown;
        let inset = self.inset(window);
        let is_wide = self.is_wide();
        let mut about = vec![text::size(item.size)];
        about.extend(is_wide.then(|| format!("{} of the disk", text::share(item.size, shown.total))));
        about.extend(pages::place(shown, open).map(|place| shown.path(place).to_string()));
        let mut content = vec![self.head(theme, inset, item.name.clone(), about.join(", ").into())];
        if is_wide && matches!(item.unit.contents, Contents::Parts(_)) {
            content.push(self.columns(theme, inset, shown.sections[item.section].words.share_of.clone()));
        }
        content.push(self.rows(Which::Page, theme, inset, cx));
        content.extend(self.offers(theme, open, inset, window, cx));
        content
    }

    /// What can be done with the selection, or with a unit that has no parts.
    fn offers(
        &self,
        theme: &Theme,
        open: &Open,
        inset: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let offered = self.offered.as_ref().filter(|offered| !offered.actions.is_empty() && !self.has_dialog())?;
        let selected = open.selected_parts(&self.shown);
        let tally = (!selected.is_empty()).then(|| {
            let mut counts: Vec<(&crate::data::Noun, usize)> = Vec::new();
            for part in selected {
                match counts.iter_mut().find(|(noun, _)| *noun == &part.what) {
                    Some((_, count)) => *count += 1,
                    None => counts.push((&part.what, 1)),
                }
            }
            let counts = text::join(counts.into_iter().map(|(noun, count)| text::count(count, noun)).collect());
            div()
                .flex()
                .items_baseline()
                .justify_between()
                .gap(px(12.))
                .px(px(8.))
                .pb(px(4.))
                .child(
                    div()
                        .id("selected")
                        .role(Role::Status)
                        .aria_label(format!("{counts} selected"))
                        .test_support()
                        .min_w_0()
                        .font_weight(FontWeight::BOLD)
                        .child(counts),
                )
                .child(
                    widgets::link("clear", "Clear selection", theme)
                        .flex_none()
                        .text_color(theme.ink2)
                        .on_click(cx.listener(once(|screen, window, cx| screen.clear_selection(window, cx)))),
                )
        });
        let actions = offered.actions.iter().enumerate().map(|(at, action)| {
            let name = action.name.clone();
            match &action.offer {
                Offer::Frees(freed) => {
                    let frees = frees(*freed);
                    let button = widgets::button(("action", at), format!("{name}, {frees}"), theme);
                    let action = action.clone();
                    widgets::wide(button, name, Some(frees.into()), theme)
                        .on_click(cx.listener(once(move |screen, window, cx| screen.pick(action.clone(), window, cx))))
                        .into_any_element()
                }
                Offer::Blocked(reason) => {
                    let reason = text::name(reason);
                    div()
                        .id(("action", at))
                        .role(Role::Note)
                        .aria_label(format!("{name} isn't possible. {reason}"))
                        .test_support()
                        .px(px(10.))
                        .py(px(7.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(theme.line)
                        .child(div().font_weight(FontWeight::SEMIBOLD).text_color(theme.ink2).child(name))
                        .child(div().text_size(px(14.)).child(reason))
                        .into_any_element()
                }
            }
        });
        let has_columns = self.is_wide() && f32::from(window.viewport_size().width) > 660. && offered.actions.len() > 1;
        let actions = div().grid().grid_cols(if has_columns { 2 } else { 1 }).gap(px(4.)).children(actions);
        Some(
            div()
                .id("actions")
                .flex_none()
                .max_h(relative(0.5))
                .overflow_y_scroll()
                .border_t_1()
                .border_color(theme.line)
                .px(px(12. + inset))
                .pt(px(10.))
                .pb(px(12.))
                .children(tally)
                .child(actions)
                .into_any_element(),
        )
    }

    // The plan and what became of it

    fn dialog(&self, theme: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(open) = self.state.open() else { return Vec::new() };
        let foot = div().flex_none().flex().gap(px(8.)).px(px(20.)).pt(px(12.)).pb(px(16.));
        let foot = foot.border_t_1().border_color(theme.line);
        let quiet = |button: Control| {
            button.px(px(14.)).py(px(7.)).rounded(px(9.)).font_weight(FontWeight::SEMIBOLD).bg(theme.hover)
        };
        let main = |button: Control| {
            let hover = mix(theme.ink, theme.panel, 0.14);
            let button = button.flex_1().min_w_0().px(px(14.)).py(px(7.)).rounded(px(9.)).text_center();
            button
                .font_weight(FontWeight::SEMIBOLD)
                .bg(theme.ink)
                .text_color(theme.panel)
                .hover(move |style| style.bg(hover))
        };
        let waiting = |name: &'static str| {
            let wait = div().flex_1().px(px(16.)).py(px(9.)).rounded(px(9.)).text_center().text_color(theme.ink2);
            wait.font_weight(FontWeight::SEMIBOLD).bg(theme.hover).child(name)
        };
        let back = |name: SharedString, cx: &mut Context<Self>| {
            let back = quiet(widgets::button("back", name.clone(), theme)).child(name);
            back.on_click(cx.listener(once(|screen, window, cx| screen.go_back(window, cx))))
        };
        let foot = match &open.stage {
            Stage::Choosing => return Vec::new(),
            Stage::Preparing(_) => foot.child(back("Go back".into(), cx)).child(waiting("One moment")),
            Stage::Confirming(confirmed) => {
                let name = confirmed.request.action.name.clone();
                foot.child(back("Go back".into(), cx)).child(
                    main(widgets::button("confirm", name.clone(), theme))
                        .child(name)
                        // Nor does the second click put the keyboard here, where the next key would confirm.
                        .on_mouse_down(MouseButton::Left, |event, window, _| {
                            if event.click_count > 1 {
                                window.prevent_default();
                            }
                        })
                        .on_click(cx.listener(once(|screen, window, cx| screen.confirm(window, cx)))),
                )
            }
            Stage::Running(..) => foot.child(waiting("Working")),
            Stage::Finished(..) => {
                let name = SharedString::from(format!("Back to {}", self.name_behind(open)));
                foot.child(
                    main(widgets::button("back", name.clone(), theme))
                        .child(div().truncate().child(name))
                        .on_click(cx.listener(once(|screen, window, cx| screen.go_back(window, cx)))),
                )
            }
        };
        vec![self.rows(Which::Dialog, theme, 0., cx), foot.into_any_element()]
    }

    /// Where the result leads back to. The unit can be gone.
    fn name_behind(&self, open: &Open) -> SharedString {
        let shown = &self.shown;
        let section = shown.section(&open.id.section).filter(|_| open.from_section);
        match (shown.find(&open.id), section) {
            (Some(item), _) => shown.items[item].name.clone(),
            (None, Some(section)) => shown.sections[section].name.clone(),
            (None, None) => shown.disk.name.clone(),
        }
    }

    /// What the scan has to say, for the first screen. It leads to the details.
    pub(crate) fn scan_note(&self, theme: &Theme, cx: &mut Context<Self>) -> Option<Control> {
        let count = self.shown.disk.warnings.len();
        let unread = self.shown.sections.iter().position(|section| !section.is_kind())?;
        let name = match count {
            0 => return None,
            1 => "There is something to know about this scan".to_owned(),
            _ => format!("There are {} things to know about this scan", text::grouped(count)),
        };
        let link = widgets::link("scan note", name, theme).text_color(theme.ink2);
        Some(link.on_click(cx.listener(once(move |screen, window, cx| screen.go_to_section(unread, window, cx)))))
    }
}

fn frees(freed: Freed) -> String {
    match freed.at_most {
        // Deleting a branch gives nothing back until Git cleans up.
        0 => "frees no space yet".to_owned(),
        _ => format!("frees {}", text::freed(freed)),
    }
}
