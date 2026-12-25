//! Draws the lists: all units, an opened unit next to the ring or alone, and the last look before a removal.

use gpui_kit::{
    AnyElement, App, Context, FontWeight, IntoElement, Role, SharedString, Window,
    base::{Scrollbar, ScrollbarHandle, ScrollbarMode},
    canvas, div, list,
    prelude::*,
    px, relative,
};

use crate::{
    data::{Freed, Offer},
    pages,
    ring::{Level, ease},
    rows::{Place, Rows},
    screen::{Offered, Screen, TITLE},
    shown::Item,
    stage::{NOTHING, Panel},
    state::{Open, Stage},
    text,
    theme::{Theme, fade, mix},
    widgets::{self, Control, ControlExt as _},
};

/// The two lists that can be on the screen at once.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Which {
    Page,
    Dialog,
}

/// The widest that a list gets when it has the window to itself.
const WIDEST: f32 = 800.;
/// The space on both sides of a row. The line that shows the focus of the whole list takes 2 pixels of the 12.
const LINE_INSET: f32 = 10.;
/// What a list keeps in a low window, enough for two rows. The actions below it scroll in what is left.
const ROOM: f32 = 96.;
/// The column with percentages.
pub(crate) const SHARES: f32 = 62.;

impl Screen {
    pub(crate) fn panel(&mut self, theme: &Theme, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.reveal_action(window);
        [&mut self.page, &mut self.dialog].into_iter().for_each(Rows::guess);
        // What is in it is only the same as long as the same unit is open. A press that began in another one is over.
        let page = match self.state.open() {
            Some(open) => format!("unit {}\0{}", open.id.section, open.id.unit),
            None => "units".to_owned(),
        };
        let appears = ease(self.appears.at(cx.background_executor().now()));
        if self.has_stage() {
            // The ring goes on behind it, so it takes the clicks. It comes in from the edge.
            let panel = div().id(page).absolute().right_0().bottom_0().occlude().bg(theme.panel).flex().flex_col();
            let panel = match self.room(window).panel {
                Panel::Closed => return None,
                Panel::Below(height) => {
                    panel.left_0().h(px(height)).bottom(px(-height * (1. - appears))).rounded_t(px(14.))
                }
                Panel::Side(width) => panel.w(px(width)).top(px(TITLE)).right(px(-width * (1. - appears))),
            };
            let content = match self.dialog(theme, cx) {
                Some(dialog) => vec![dialog],
                None => self.unit(theme, window, cx),
            };
            return Some(panel.overflow_hidden().children(content).into_any_element());
        }

        let full = || div().absolute().top(px(TITLE)).left_0().right_0().bottom_0().flex().flex_col();
        let is_open = self.state.open().is_some();
        let content = if is_open { self.unit(theme, window, cx) } else { self.units(theme, window, cx) };
        let page = div().id(page).flex_1().min_h_0().flex().flex_col().opacity(appears);
        let page = page.ml(px(self.appears_from * (1. - appears))).children(content);
        let dialog = self.dialog(theme, cx).map(|content| {
            let dialog = div().w_full().max_w(px(520.)).h_full().max_h(px(620.)).rounded(px(14.)).overflow_hidden();
            let dialog = dialog.shadow_xl().bg(theme.panel).flex().flex_col().child(content);
            // It leaves the title free, because switching the view works at any time.
            let behind = full().bg(fade(theme.ground, 0.7)).id("behind").occlude();
            behind.items_center().justify_center().p(px(14.)).child(dialog)
        });
        let page = full().bg(theme.panel).child(page);
        Some(div().absolute().inset_0().child(page).children(dialog).into_any_element())
    }

    /// Keeps the content of a wide list in the middle of the window.
    fn inset(&self, window: &Window) -> f32 {
        if !self.has_stage() { ((f32::from(window.viewport_size().width) - WIDEST) / 2.).max(0.) } else { 0. }
    }

    // All units, or those of one section

    /// The section that is open, if one is.
    fn section(&self) -> Option<usize> {
        match self.state.level(&self.shown) {
            Level::Section(section) => Some(section),
            _ => None,
        }
    }

    fn units(&self, theme: &Theme, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let shown = &self.shown;
        let section = self.section();
        let (name, about) = match section.map(|section| &shown.sections[section]) {
            Some(section) => {
                let count = text::count(section.items.len(), &section.words.unit);
                let share = shown.share(section.size);
                let whole = shown.whole();
                (section.name.clone(), format!("{} in {count}, {share} of the {whole}", text::size(section.size)))
            }
            None => {
                let used = shown.used();
                let share = shown.share(used);
                let about = match shown.disk.is_whole_disk {
                    true => format!("{} used, {share} of the disk", text::size(used)),
                    false => format!("{} in this folder", text::size(used)),
                };
                (shown.disk.name.clone(), about)
            }
        };
        let inset = self.inset(window);
        let kinds = shown.sections.iter().enumerate().filter(|(_, section)| section.is_kind()).map(|(at, kind)| {
            let is_picked = section == Some(at);
            let share = shown.share(kind.size);
            let key = kind.key.clone();
            widgets::button(format!("kind {key}"), format!("{}, {share}", kind.name), theme)
                .aria_toggled(widgets::toggled(is_picked))
                .flex()
                .items_center()
                .gap(px(6.))
                .px(px(8.))
                .py(px(2.))
                .rounded_full()
                .text_size(px(14.))
                .bg(theme.hover)
                .when(is_picked, |kind| kind.stands_out(theme))
                .child(div().size(px(10.)).rounded_full().bg(theme.shades(kind.hue).full))
                .child(div().font_weight(FontWeight::SEMIBOLD).child(kind.name.clone()))
                .child(share)
                .on_press(cx, move |screen, window, cx| match is_picked {
                    true => screen.go_to_disk(window, cx),
                    false => screen.go_to_section(&key, window, cx),
                })
        });
        let kinds = div().flex().flex_wrap().gap(px(4.)).px(px(16. + inset)).pb(px(8.)).children(kinds);
        let note = self.scan_note(theme, cx).filter(|_| section.is_none());
        let mut content = vec![
            self.head(theme, inset, name, about.into(), window),
            div().flex().px(px(18. + inset)).children(note.map(|note| note.mb(px(8.)))).into_any_element(),
            kinds.into_any_element(),
            self.columns(theme, inset, format!("Of {}", shown.whole()).into()),
        ];
        if self.page.is_empty() {
            let empty = widgets::told("empty", Role::Note, NOTHING);
            let empty = empty.px(px(20. + inset)).py(px(8.)).text_color(theme.ink2).child(NOTHING);
            content.push(empty.into_any_element());
        }
        content.push(self.rows(Which::Page, theme, inset, cx));
        content
    }

    fn head(&self, theme: &Theme, inset: f32, name: SharedString, about: SharedString, window: &Window) -> AnyElement {
        let is_long = name.chars().count() > 26;
        // In a low window the rows need the space more, and then a message needs it more than the name and the place.
        let (lines, of_message) = match (self.page_height(window) < 600., self.state.notice.is_some()) {
            (false, _) => (4, 6),
            (true, false) => (2, 0),
            (true, true) => (1, 4),
        };
        div()
            .flex_none()
            .px(px(20. + inset))
            .pt(px(14.))
            .pb(px(10.))
            .child(
                widgets::told("heading", self.role(Which::Page, Role::Heading), name.clone())
                    .aria_level(1)
                    .font_weight(FontWeight::BOLD)
                    .text_size(px(if is_long { 21. } else { 25. }))
                    .line_height(relative(1.15))
                    .line_clamp(lines)
                    .text_ellipsis()
                    .child(name),
            )
            .children((!about.is_empty()).then(|| {
                widgets::told("about", self.role(Which::Page, Role::Note), about.clone())
                    .mt(px(5.))
                    .text_color(theme.ink2)
                    .line_clamp(lines)
                    .text_ellipsis()
                    .child(about)
            }))
            .children(self.notice(theme).map(|notice| notice.line_clamp(of_message).text_ellipsis()))
            .into_any_element()
    }

    /// How high the page is that a list is on, with what is above and below the list.
    fn page_height(&self, window: &Window) -> f32 {
        match self.room(window).panel {
            Panel::Below(height) if self.has_stage() => height,
            _ => f32::from(window.viewport_size().height) - TITLE - self.bar_height(window),
        }
    }

    /// Something that happened by itself.
    pub(crate) fn notice(&self, theme: &Theme) -> Option<Control> {
        let notice = self.state.notice.clone()?;
        let told = widgets::told("notice", self.role(Which::Page, Role::Alert), notice.clone());
        Some(told.mt(px(10.)).px(px(12.)).py(px(8.)).rounded(px(8.)).bg(theme.hover).child(notice))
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
        let (id, rows, name) = match which {
            // It says of what, because the same list comes for every unit.
            Which::Page => {
                let of = self.opened().map(|(_, item)| &item.name);
                let of = of.or_else(|| Some(&self.shown.sections[self.section()?].name));
                ("page", &self.page, format!("Contents of {}", of.unwrap_or(&self.shown.disk.name)))
            }
            Which::Dialog => ("plan", &self.dialog, self.steps_name().to_owned()),
        };
        let draw = cx.processor(move |screen: &mut Self, at: usize, window, cx| {
            let theme = screen.theme(window);
            div().px(px(LINE_INSET + inset)).children(screen.row(which, at, &theme, window, cx)).into_any_element()
        });
        // Nothing behind a plan can be reached until it is gone.
        let is_covered = which == Which::Page && self.has_dialog();
        let ink = theme.ink;
        let (state, known) = (rows.list.clone(), rows.known_place());
        widgets::told(id, self.role(which, Role::List), name)
            .aria_size_of_set(rows.count())
            .track_focus(&rows.focus.clone().tab_stop(!rows.leads_to_row() && !is_covered))
            .on_key_down(cx.listener(Self::on_page_key))
            .border_2()
            .border_color(fade(ink, 0.))
            .focus_visible(move |style| style.border_color(ink))
            .relative()
            .flex_1()
            .min_h(px(ROOM))
            .child(list(rows.list.clone(), draw).size_full())
            .child(scrollbar(format!("{id} scrollbar"), &rows.bar(), theme))
            .child(after_layout(
                known,
                move || Place::of(&state),
                move |screen, place, window, cx| {
                    screen.laid_out(which, place, window, cx);
                },
                cx,
            ))
            .into_any_element()
    }

    // An opened unit

    fn unit(&self, theme: &Theme, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some((open, item)) = self.opened() else { return Vec::new() };
        let shown = &self.shown;
        let inset = self.inset(window);
        let is_wide = !self.has_stage();
        // Notes about a scan don't take any space.
        let mut about: Vec<_> = item.is_listed.then(|| text::size(item.size)).into_iter().collect();
        let share = || format!("{} of the {}", shown.share(item.size), shown.whole());
        about.extend((is_wide && item.is_listed).then(share));
        about.extend(item.what.as_ref().map(ToString::to_string));
        let mut content = vec![self.head(theme, inset, item.name.clone(), about.join(", ").into(), window)];
        if is_wide && !item.parts().is_empty() {
            content.push(self.columns(theme, inset, shown.section_of(item).words.share_of.clone()));
        }
        content.push(self.rows(Which::Page, theme, inset, cx));
        content.extend(self.offers(theme, open, item, inset, window, cx));
        content
    }

    /// What can be done with the selection, or with a unit that has no parts.
    fn offers(
        &self,
        theme: &Theme,
        open: &Open,
        item: &Item,
        inset: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let offered = self.offered.as_ref().filter(|offered| !offered.actions.is_empty() && !self.has_dialog())?;
        let tally = (!open.selected.is_empty()).then(|| {
            let counts = text::counts(open.selected_parts(item).map(|part| &part.what));
            let selected = widgets::told("selected", Role::Status, format!("{counts} selected"));
            let selected = selected.min_w_0().font_weight(FontWeight::BOLD).child(counts);
            let clear = widgets::link("clear", "Clear selection", theme).flex_none().text_color(theme.ink2);
            let clear = clear.on_press(cx, Self::clear_selection);
            let tally = div().flex().flex_none().items_baseline().justify_between().gap(px(12.)).px(px(8.));
            tally.pb(px(4.)).child(selected).child(clear)
        });
        let actions = offered.actions.iter().enumerate().map(|(at, (action, focus))| {
            let name = text::name(&action.name);
            match &action.offer {
                Offer::Frees(freed) => {
                    let frees = frees(*freed);
                    let action = action.clone();
                    let hover = mix(theme.hover, theme.ink, 0.08);
                    let id = format!("action {}\0{name}", action.key);
                    widgets::control(id, Role::Button, format!("{name}, {frees}"), theme)
                        .track_focus(focus)
                        .flex()
                        .justify_between()
                        .items_baseline()
                        .gap(px(14.))
                        .px(px(10.))
                        .py(px(7.))
                        .rounded(px(8.))
                        .bg(theme.hover)
                        .hover(move |style| style.bg(hover))
                        .child(div().min_w_0().font_weight(FontWeight::SEMIBOLD).child(name))
                        .child(div().flex_none().text_size(px(14.)).text_color(theme.ink2).child(frees))
                        .on_press(cx, move |screen, window, cx| screen.pick(&action, window, cx))
                        .into_any_element()
                }
                Offer::Blocked(reason) => {
                    let reason = text::message(reason);
                    // It does nothing, but the keyboard has to get here to scroll to it.
                    let says = format!("{name} isn't possible. {reason}");
                    widgets::control(("action", at), Role::Note, says, theme)
                        .track_focus(focus)
                        .cursor_default()
                        .px(px(10.))
                        .py(px(7.))
                        .rounded(px(8.))
                        .border_color(theme.line)
                        .child(div().font_weight(FontWeight::SEMIBOLD).text_color(theme.ink2).child(name))
                        .child(div().text_size(px(14.)).child(reason))
                        .into_any_element()
                }
            }
        });
        let has_columns =
            !self.has_stage() && f32::from(window.viewport_size().width) > 660. && offered.actions.len() > 1;
        // They scroll by themselves, so the keyboard can bring each one into view.
        let actions = div()
            .id("actions")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&offered.scroll)
            .px(px(12. + inset))
            .grid()
            .grid_cols(if has_columns { 2 } else { 1 })
            .gap(px(4.))
            .children(actions);
        let actions = div().relative().flex().flex_col().min_h_0().child(actions);
        let actions = actions.child(scrollbar("actions scrollbar".to_owned(), &offered.scroll, theme));
        // The same as for rows: what has the keyboard can always be seen.
        let (scroll, known) = (offered.scroll.clone(), offered.place);
        let place = move || Offered::place_of(&scroll);
        let follow =
            |screen: &mut Self, _, window: &mut Window, cx: &mut Context<Self>| screen.actions_laid_out(window, cx);
        let actions = actions.child(after_layout(known, place, follow, cx));
        let offers = div().flex().flex_col().min_h_0().max_h(relative(0.5)).border_t_1().border_color(theme.line);
        let tally = tally.map(|tally| div().flex_none().px(px(12. + inset)).child(tally));
        Some(offers.pt(px(10.)).pb(px(12.)).children(tally).child(actions).into_any_element())
    }

    // The plan and what became of it

    fn dialog(&self, theme: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let open = self.state.open()?;
        let foot = div().flex_none().flex().items_center().gap(px(8.)).px(px(20.)).pt(px(12.)).pb(px(16.));
        let foot = foot.border_t_1().border_color(theme.line);
        let shape = |button: Control| {
            button.min_w_0().px(px(14.)).py(px(7.)).rounded(px(9.)).text_center().font_weight(FontWeight::SEMIBOLD)
        };
        let main = |button: Control, name: AnyElement| {
            let hover = mix(theme.ink, theme.panel, 0.14);
            shape(button).flex_1().stands_out(theme).hover(move |style| style.bg(hover)).child(name)
        };
        let waiting = |name: &'static str| {
            shape(widgets::told("waiting", Role::Status, name))
                .flex_1()
                .border_2()
                .border_color(fade(theme.ink, 0.))
                .text_color(theme.ink2)
                .bg(theme.hover)
                .child(name)
        };
        let back = |name: SharedString| widgets::button("back", name, theme).on_press(cx, Self::go_back);
        let go_back = || shape(back("Go back".into())).flex_none().bg(theme.hover).child("Go back");
        let foot = match &open.stage {
            Stage::Choosing => return None,
            Stage::Preparing(_) => foot.child(go_back()).child(waiting("One moment")),
            Stage::Checking(..) => foot.child(go_back()).child(waiting("Checking again")),
            Stage::Confirming(confirmed) => {
                let name = text::name(&confirmed.request.action.name);
                let confirm = widgets::button("confirm", name.clone(), theme).on_press(cx, Self::confirm);
                // Nobody should have to guess what they confirm, so all of it is there.
                foot.child(go_back()).child(main(confirm, name.into_any_element()))
            }
            Stage::Running(..) => foot.child(waiting("Working")),
            Stage::Finished(..) => {
                let name = SharedString::from(format!("Back to {}", self.name_behind(open)));
                foot.child(main(back(name.clone()), div().truncate().child(name).into_any_element()))
            }
        };
        // A press that began on another plan is over.
        let id = match &open.stage {
            Stage::Confirming(confirmed) => format!("plan {}", confirmed.request.id.0),
            _ => "plan".to_owned(),
        };
        let title = pages::dialog_title(&open.stage)?;
        let dialog = widgets::told("dialog", Role::AlertDialog, title).size_full().flex().flex_col();
        let content = div().id(id).size_full().flex().flex_col().child(self.rows(Which::Dialog, theme, 0., cx));
        Some(dialog.child(content.child(foot)).into_any_element())
    }

    /// What the list of a plan is called.
    fn steps_name(&self) -> &'static str {
        match self.state.open().map(|open| &open.stage) {
            Some(Stage::Finished(..)) => "What happened",
            _ => "What will happen",
        }
    }

    /// Where the result leads back to. The unit can be gone.
    fn name_behind(&self, open: &Open) -> SharedString {
        let shown = &self.shown;
        let section = shown.section(&open.id.section).filter(|_| open.from_section);
        match (shown.item(&open.id), section) {
            (Some(item), _) => item.name.clone(),
            (None, Some(section)) => shown.sections[section].name.clone(),
            (None, None) => shown.disk.name.clone(),
        }
    }

    /// What the scan has to say, for the first screen. It leads to the details.
    pub(crate) fn scan_note(&self, theme: &Theme, cx: &mut Context<Self>) -> Option<Control> {
        let count = self.shown.notes();
        let unread = self.shown.unread()?.id.clone();
        let name = match count {
            0 => return None,
            1 => "There is something to know about this scan".to_owned(),
            _ => format!("There are {} things to know about this scan", text::grouped(count)),
        };
        let link = widgets::link("scan note", name, theme).text_color(theme.ink2);
        Some(link.on_press(cx, move |screen, window, cx| screen.go_to_item(&unread, window, cx)))
    }
}

/// Runs something once everything drawn before it is laid out, if its place isn't the known one anymore.
fn after_layout<P: PartialEq + 'static>(
    known: Option<P>,
    place: impl Fn() -> P + 'static,
    run: impl FnOnce(&mut Screen, P, &mut Window, &mut Context<Screen>) + 'static,
    cx: &Context<Screen>,
) -> AnyElement {
    let screen = cx.weak_entity();
    let look = move |_, window: &mut Window, cx: &mut App| {
        let place = place();
        if known.as_ref() != Some(&place) {
            window.defer(cx, move |window, cx| {
                let _ = screen.update(cx, |screen, cx| run(screen, place, window, cx));
            });
        }
    };
    canvas(look, |_, (), _, _| ()).into_any_element()
}

/// A scrollbar on the right side of what it is for. It is only there if there is more than can be seen.
fn scrollbar<H: ScrollbarHandle + Clone>(id: String, of: &H, theme: &Theme) -> impl IntoElement + use<H> {
    let (line, ink2) = (theme.line, theme.ink2);
    let bar = Scrollbar::vertical(of).id(id).mode(ScrollbarMode::Always).styles(|styles| {
        styles
            .thumb(|thumb| thumb.bg(line).radius(px(4.)))
            .thumb_hover(|thumb| thumb.bg(ink2).radius(px(4.)))
            .thumb_active(|thumb| thumb.bg(ink2).radius(px(4.)))
    });
    div().absolute().inset_0().child(bar)
}

fn frees(freed: Freed) -> String {
    match freed.at_most {
        // Deleting a branch gives nothing back until Git cleans up.
        0 => "frees no space yet".to_owned(),
        _ => format!("frees {}", text::freed(freed)),
    }
}
