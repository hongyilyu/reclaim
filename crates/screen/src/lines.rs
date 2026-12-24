//! Draws one row of a list.

use gpui_kit::{
    AnyElement, Context, FontWeight, IntoElement, Role, SharedString, TestSupportExt as _, Window, div, prelude::*, px,
    relative,
};

use crate::{
    data::{Event, Progress, Step},
    pages::{self, Row},
    panel::{SHARES, Which, once},
    ring::Hit,
    screen::Screen,
    shown::Group,
    state::Stage,
    text,
    theme::Theme,
    widgets::{self, Control},
};

impl Screen {
    pub(crate) fn row(
        &self,
        which: Which,
        at: usize,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let rows = if which == Which::Page { &self.page } else { &self.dialog };
        // Nothing behind a plan can be reached until it is gone.
        let is_behind = which == Which::Page && self.has_dialog();
        let focus = rows.focus_of(at).map(|focus| if is_behind { focus.tab_stop(false) } else { focus });
        let use_with = |control: Control| match &focus {
            Some(focus) => control.track_focus(focus),
            None => control,
        };
        // GPUI doesn't tell screen readers about text, so each line says what it shows.
        let line = |role: Role, says: String, line: gpui_kit::Div| {
            line.id(("line", at)).role(role).aria_label(says).test_support().into_any_element()
        };
        let small = |text: SharedString| div().text_size(px(14.)).text_color(theme.ink2).child(text);
        Some(match rows.row(at)? {
            Row::Item(item, _) => use_with(self.item_row(*item, theme, cx)).into_any_element(),
            Row::Group(group, size, can_select) => {
                let all = can_select.then(|| use_with(self.all_link(*group, theme, cx)));
                self.group_row(*group, *size, theme, window).children(all).into_any_element()
            }
            Row::Part(at, _, can_select) => use_with(self.part_row(*at, *can_select, theme, cx)).into_any_element(),
            Row::Reveal => div().flex().child(use_with(self.reveal_button(theme, cx))).into_any_element(),
            Row::Recovery => use_with(self.recovery_row(theme, cx)).into_any_element(),
            Row::Step(at, step, progress) => self.step_row(*at, step, progress, theme),
            Row::Heading(name) => line(Role::Heading, name.to_string(), heading(name.clone(), which)),
            Row::Note(note) => {
                line(Role::ListItem, note.to_string(), small(note.clone()).px(px(8.)).pt(px(2.)).pb(px(4.)))
            }
            Row::Pair(name, about) => line(
                Role::ListItem,
                format!("{name}. {about}"),
                div().px(px(8.)).py(px(4.)).child(name.clone()).child(small(about.clone())),
            ),
            Row::Title(title) => line(
                Role::Heading,
                title.to_string(),
                div()
                    .px(px(8.))
                    .pt(px(18.))
                    .font_weight(FontWeight::BOLD)
                    .text_size(px(23.))
                    .line_height(relative(1.15))
                    .child(title.clone()),
            ),
            Row::Frees(freed, about) => {
                let size = div().font_weight(FontWeight::BOLD).text_size(px(34.)).line_height(relative(1.2));
                let size = size.child(text::freed(*freed));
                let about_it = div().text_color(theme.ink2).child(about.clone());
                let says = format!("{} {about}", text::freed(*freed));
                line(Role::ListItem, says, div().px(px(8.)).pt(px(6.)).child(size).child(about_it))
            }
            Row::Bullet(loss) => {
                let dot = div().size(px(5.)).mt(px(8.)).ml(px(4.)).flex_none().rounded_full().bg(theme.ink);
                let text = div().min_w_0().child(loss.clone());
                let row = div().flex().gap(px(10.)).px(px(8.)).py(px(1.)).child(dot).child(text);
                line(Role::ListItem, loss.to_string(), row)
            }
            Row::Named(name) => line(Role::ListItem, name.to_string(), small(name.clone()).pl(px(27.)).pr(px(8.))),
        })
    }

    fn item_row(&self, item: usize, theme: &Theme, cx: &mut Context<Self>) -> Control {
        let unit = &self.shown.items[item];
        let share = text::share(unit.size, self.shown.total);
        let hover = theme.hover;
        let numbers = div().flex_none().flex().gap(px(10.)).items_baseline();
        widgets::control(format!("row {}", unit.element), Role::Button, format!("{}, {share}", self.says(item)), theme)
            .flex()
            .gap(px(10.))
            .px(px(6.))
            .py(px(4.))
            .rounded(px(8.))
            .hover(move |style| style.bg(hover))
            .child(
                div()
                    .size(px(10.))
                    .mt(px(5.))
                    .flex_none()
                    .rounded_full()
                    .bg(theme.shades(self.shown.section_of(item).hue).full),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div().font_weight(FontWeight::SEMIBOLD).line_clamp(2).text_ellipsis().child(unit.name.clone()),
                    )
                    .children(unit.line.clone().map(|line| {
                        div().text_size(px(14.)).text_color(theme.ink2).line_clamp(2).text_ellipsis().child(line)
                    })),
            )
            .child(
                numbers
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(text::size(unit.size)))
                    .child(div().w(px(SHARES)).text_right().text_size(px(14.)).text_color(theme.ink2).child(share)),
            )
            .on_click(cx.listener(once(move |screen, window, cx| screen.go_to_item(item, window, cx))))
    }

    fn group_row(&self, group: Group, size: Option<u64>, theme: &Theme, window: &Window) -> gpui_kit::Div {
        let item = self.state.open().and_then(|open| self.shown.find(&open.id));
        let words = item.map(|item| self.shown.section_of(item).words.clone()).unwrap_or_default();
        let name: SharedString = match group {
            Group::Suggested => "Suggested".into(),
            Group::YourCall => "Your call".into(),
            Group::GrowsBack => words.grows_back,
            Group::Stays => "Stays".into(),
        };
        let whole = item.map_or(0, |item| self.shown.items[item].size);
        let size = size.map(|size| match self.is_wide() {
            true => format!("{}, {}", text::size(size), text::share(size, whole)),
            false => text::size(size),
        });
        let shades = item.map(|item| theme.shades(self.shown.section_of(item).hue)).filter(|_| !self.is_wide());
        let says = size.as_ref().map_or_else(|| name.to_string(), |size| format!("{name}, {size}"));
        let title = div()
            .id(("group", group as usize))
            .role(Role::Heading)
            .aria_label(says)
            .test_support()
            .font_weight(FontWeight::BOLD)
            .text_size(px(18.))
            .child(name);
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(8.))
            .pt(px(14.))
            .children(shades.map(|shades| widgets::swatch(group, shades, theme, window.scale_factor())))
            .child(title)
            .child(div().flex_1().text_color(theme.ink2).children(size))
    }

    /// Selects a whole group, or nothing of it.
    fn all_link(&self, group: Group, theme: &Theme, cx: &mut Context<Self>) -> Control {
        let all_selected = self
            .state
            .open()
            .is_some_and(|open| open.group(&self.shown, group).iter().all(|part| open.selected.contains(part)));
        let name = if all_selected { "Clear selection" } else { "Select all" };
        widgets::control(("all", group as usize), Role::Button, name, theme)
            .flex_none()
            .rounded(px(4.))
            .text_size(px(14.))
            .child(widgets::underlined(name.into()))
            .on_click(cx.listener(once(move |screen, _, cx| screen.toggle_group(group, cx))))
    }

    fn part_row(&self, at: usize, can_select: bool, theme: &Theme, cx: &mut Context<Self>) -> Control {
        let open = self.state.open();
        let item = open.and_then(|open| self.shown.find(&open.id)).map(|item| &self.shown.items[item]);
        let Some((open, item, part)) =
            open.zip(item).and_then(|(open, item)| Some((open, item, item.unit.parts().get(at)?)))
        else {
            return widgets::control("gone", Role::ListItem, "", theme);
        };
        let is_checked = open.selected.contains(&part.key);
        let is_hot = matches!(&self.hot, Some(Hit::Part(hot)) if *hot == part.key);
        let name = text::name(&part.name);
        let size = part.size.map(text::size);
        let known = pages::what_is_known(&self.shown, part);
        let says = [Some(name.to_string()), size.clone(), known.as_ref().map(ToString::to_string)];
        let says = says.into_iter().flatten().collect::<Vec<_>>().join(", ");
        let role = if can_select { Role::CheckBox } else { Role::ListItem };
        let hover = theme.hover;
        let key = part.key.clone();
        let share = part.size.filter(|_| self.is_wide()).map(|size| text::share(size, item.size));
        let row = widgets::control(format!("part {}", part.key), role, says, theme)
            .flex()
            .gap(px(10.))
            .px(px(6.))
            .py(px(4.))
            .rounded(px(8.))
            .when(is_hot, |row| row.bg(hover))
            .hover(move |style| style.bg(hover))
            .on_hover(cx.listener({
                let key = key.clone();
                move |screen, is_inside: &bool, _, cx| {
                    let hit = Hit::Part(key.clone());
                    if *is_inside {
                        screen.point_at(Some(hit), cx);
                    } else if screen.hot.as_ref() == Some(&hit) {
                        screen.point_at(None, cx);
                    }
                }
            }))
            .when(can_select, |row| row.child(widgets::checkbox(is_checked, theme)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(name))
                    .children(known.map(|known| div().text_size(px(14.)).text_color(theme.ink2).child(known))),
            )
            .children(size.map(|size| div().flex_none().font_weight(FontWeight::SEMIBOLD).child(size)))
            .children(share.map(|share| {
                let share = div().w(px(SHARES)).flex_none().text_right().text_size(px(14.)).child(share);
                share.text_color(theme.ink2)
            }));
        if can_select {
            row.aria_toggled(widgets::toggled(is_checked))
                .on_click(cx.listener(move |screen, _, window, cx| screen.toggle_part(&key, window, cx)))
        } else {
            row.cursor_default()
        }
    }

    fn reveal_button(&self, theme: &Theme, cx: &mut Context<Self>) -> Control {
        widgets::control("reveal", Role::Button, pages::REVEAL, theme)
            .mt(px(8.))
            .mx(px(8.))
            .px(px(10.))
            .py(px(5.))
            .rounded(px(8.))
            .bg(theme.hover)
            .font_weight(FontWeight::SEMIBOLD)
            .child(pages::REVEAL)
            .on_click(cx.listener(once(|screen, _, cx| {
                let place = screen.state.open().and_then(|open| pages::place(&screen.shown, open));
                if let Some(place) = place.map(ToOwned::to_owned) {
                    cx.emit(Event::Reveal(place));
                }
            })))
    }

    fn recovery_row(&self, theme: &Theme, cx: &mut Context<Self>) -> Control {
        let confirmed = self.state.open().and_then(|open| match &open.stage {
            Stage::Confirming(confirmed) => Some(confirmed),
            _ => None,
        });
        let is_on = confirmed.is_some_and(|confirmed| confirmed.write_recovery);
        let about = confirmed
            .and_then(|confirmed| confirmed.plan.recovery.as_ref())
            .map_or_else(String::new, |file| format!("About {}. {}", text::size(file.size), file.holds));
        widgets::control("recovery", Role::Switch, "Save a recovery file first", theme)
            .aria_description(about.clone())
            .aria_toggled(widgets::toggled(is_on))
            .flex()
            .gap(px(12.))
            .mx(px(8.))
            .mt(px(14.))
            .p(px(10.))
            .rounded(px(10.))
            .bg(theme.hover)
            .child(widgets::switch(is_on, theme))
            .child(
                div()
                    .min_w_0()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Save a recovery file first"))
                    .child(div().text_size(px(14.)).text_color(theme.ink2).child(about)),
            )
            .on_click(cx.listener(|screen, _, _, cx| screen.toggle_recovery(cx)))
    }

    fn step_row(&self, at: usize, step: &Step, progress: &Progress, theme: &Theme) -> AnyElement {
        let target = self.shown.target(&step.target);
        let mark = div().w(px(22.)).flex_none().text_color(theme.ink2);
        let mark = match progress {
            Progress::Done => mark.pt(px(2.)).child(widgets::check_mark(theme.ink)),
            Progress::Skipped(_) | Progress::NotReached => mark.child("–"),
            Progress::Failed(_) => mark.font_weight(FontWeight::BOLD).text_color(theme.ink).child("!"),
            Progress::Waiting | Progress::Now => mark.child((at + 1).to_string()),
        };
        let became = match progress {
            Progress::Skipped(reason) => Some(format!("Left out. {}", text::name(reason))),
            Progress::Failed(reason) => Some(format!("Didn't work. {}", text::name(reason))),
            Progress::NotReached => Some("Not started, because a step before it didn't work.".to_owned()),
            _ => None,
        };
        let is_now = *progress == Progress::Now;
        let mut says = vec![format!("Step {}", at + 1), step.what.to_string(), target.to_string()];
        says.extend(became.clone());
        let frees = step.frees.filter(|freed| freed.at_most > 0).map(text::freed);
        div()
            .id(("step", at))
            .role(Role::ListItem)
            .aria_label(says.join(", "))
            .test_support()
            .mx(px(8.))
            .py(px(5.))
            .flex()
            .gap(px(6.))
            .border_b_1()
            .border_color(theme.line)
            .when(is_now, |row| row.font_weight(FontWeight::BOLD))
            .child(mark)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(step.what.clone())
                    .child(div().text_size(px(14.)).text_color(theme.ink2).child(target))
                    .children(
                        became.map(|became| div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child(became)),
                    ),
            )
            .children(frees.map(|frees| div().flex_none().child(frees)))
            .into_any_element()
    }
}

fn heading(name: SharedString, which: Which) -> gpui_kit::Div {
    let heading = div().px(px(8.)).pb(px(2.)).font_weight(FontWeight::SEMIBOLD).child(name);
    match which {
        Which::Page => heading.pt(px(10.)).text_size(px(14.)),
        Which::Dialog => heading.pt(px(16.)).font_weight(FontWeight::BOLD),
    }
}
