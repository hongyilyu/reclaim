//! Draws one row of a list.

use gpui_kit::{
    AnyElement, ClipboardItem, Context, Div, ElementId, FontWeight, IntoElement, Role, SharedString, Window, div,
    prelude::*, px, relative,
};

use crate::{
    data::{Event, Part, Progress, Step, UnitId},
    pages::{self, Row},
    panel::{SHARES, Which},
    screen::Screen,
    shown::Group,
    text,
    theme::Theme,
    widgets::{self, Control, ControlExt as _},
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
        let use_with = |control: Control| {
            // Only rows in view are there, so nobody could count them. This counts from 0, and the list says how many there are.
            let control = control.aria_position_in_set(at);
            match &focus {
                Some(focus) => control.track_focus(focus),
                None => control,
            }
        };
        let line = |role: Role, says: String, line: Div| {
            let row = readable(("line", at), self.role(which, role), says, theme);
            // Nothing is drawn above the first one.
            use_with(row.when(at == 0, |row| row.mt(px(0.)))).child(line).into_any_element()
        };
        let small = |text: SharedString| div().text_size(px(14.)).text_color(theme.ink2).child(text);
        Some(match rows.row(at)? {
            Row::Item(id) => use_with(self.item_row(id, theme, cx)?).into_any_element(),
            Row::Group(group, size, can_select) => {
                let (says, row) = self.group_row(Some(*group), *size, theme, window)?;
                if *can_select {
                    let all = use_with(self.all_link(*group, theme, cx)).aria_description(says.clone());
                    let title = widgets::told(("group", at), self.role(which, Role::Heading), says).flex_1();
                    div()
                        .flex()
                        .items_center()
                        .child(title.child(row))
                        .child(all.mt(px(14.)).mr(px(8.)))
                        .into_any_element()
                } else {
                    line(Role::Heading, says, row)
                }
            }
            Row::Stays(size) => {
                let (says, row) = self.group_row(None, *size, theme, window)?;
                line(Role::Heading, says, row)
            }
            Row::Part(key, can_select) => use_with(self.part_row(key, *can_select, theme, cx)?).into_any_element(),
            Row::Reveal => div().flex().child(use_with(self.reveal_button(theme, cx))).into_any_element(),
            Row::Recovery(is_on, about) => use_with(recovery_row(*is_on, about, theme, cx)).into_any_element(),
            Row::Restore(command) => {
                let copy = use_with(copy_button(command, theme, cx));
                let command = text::message(command);
                let copy = div().flex().child(copy.aria_description(command.clone()));
                let command =
                    widgets::told("command", self.role(which, Role::ListItem), command.clone()).child(small(command));
                div().px(px(8.)).flex().flex_col().gap(px(4.)).child(command).child(copy).into_any_element()
            }
            Row::Step(number, step, progress) => {
                let (says, row) = self.step_row(*number, step, progress, theme);
                line(Role::ListItem, says, row)
            }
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

    fn item_row(&self, id: &UnitId, theme: &Theme, cx: &mut Context<Self>) -> Option<Control> {
        let item = self.shown.item(id)?;
        let share = self.shown.share(item.size);
        let hover = theme.hover;
        let numbers = div().flex_none().flex().gap(px(10.)).items_baseline();
        let says = format!("{}, {share}", item.says());
        let row = widgets::control(format!("row {}", item.element()), Role::Button, says, theme)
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
                        div().font_weight(FontWeight::SEMIBOLD).line_clamp(2).text_ellipsis().child(item.name.clone()),
                    )
                    .children(item.about().map(|line| {
                        div()
                            .text_size(px(14.))
                            .text_color(theme.ink2)
                            .line_clamp(2)
                            .text_ellipsis()
                            .child(text::capitalized(&line))
                    })),
            )
            .child(
                numbers
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(text::size(item.size)))
                    .child(div().w(px(SHARES)).text_right().text_size(px(14.)).text_color(theme.ink2).child(share)),
            )
            .on_press(cx, {
                let id = id.clone();
                move |screen, window, cx| screen.go_to_item(&id, window, cx)
            });
        Some(row)
    }

    /// The heading of a group, or of the parts that stay, and what it says.
    fn group_row(
        &self,
        group: Option<Group>,
        size: Option<u64>,
        theme: &Theme,
        window: &Window,
    ) -> Option<(String, Div)> {
        let (_, item) = self.opened()?;
        let section = self.shown.section_of(item);
        let name: SharedString = match group {
            Some(Group::Suggested) => "Suggested".into(),
            Some(Group::YourCall) => "Your call".into(),
            Some(Group::GrowsBack) => section.words.grows_back.clone(),
            None => "The rest stays".into(),
        };
        let size = size.map(|size| match !self.has_stage() {
            true => format!("{}, {}", text::size(size), text::share(size, item.size)),
            false => text::size(size),
        });
        // Next to the ring, it shows which slices these are.
        let swatch = self.has_stage().then(|| widgets::swatch(group, section.hue, theme, window.scale_factor()));
        let says = size.as_ref().map_or_else(|| name.to_string(), |size| format!("{name}, {size}"));
        let title = div().font_weight(FontWeight::BOLD).text_size(px(18.)).child(name);
        let row = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(8.))
            .pt(px(14.))
            .children(swatch)
            .child(title)
            .child(div().flex_1().text_color(theme.ink2).children(size));
        Some((says, row))
    }

    /// Selects a whole group, or nothing of it.
    fn all_link(&self, group: Group, theme: &Theme, cx: &mut Context<Self>) -> Control {
        let all_selected = self
            .state
            .open()
            .is_some_and(|open| open.group(&self.shown, group).iter().all(|part| open.selected.contains(part)));
        let name = if all_selected { "Select none" } else { "Select all" };
        widgets::control((name, group as usize), self.role(Which::Page, Role::Button), name, theme)
            .flex_none()
            .rounded(px(4.))
            .text_size(px(14.))
            .child(widgets::underlined(name.into()))
            .on_press(cx, move |screen, _, cx| screen.toggle_group(group, cx))
    }

    fn part_row(&self, key: &SharedString, can_select: bool, theme: &Theme, cx: &mut Context<Self>) -> Option<Control> {
        let (open, item) = self.opened()?;
        let part: &Part = item.parts().iter().find(|part| part.key == *key)?;
        let is_checked = open.selected.contains(key);
        let is_hot = self.is_pointed_at(key);
        let name = text::name(&part.name);
        let size = part.size.map(text::size);
        let share = part.size.filter(|_| !self.has_stage()).map(|size| text::share(size, item.size));
        let known = pages::what_is_known(&self.shown, part);
        let says = [Some(name.to_string()), size.clone(), share.clone(), known.as_ref().map(ToString::to_string)];
        let says = says.into_iter().flatten().collect::<Vec<_>>().join(", ");
        let role = self.role(Which::Page, if can_select { Role::CheckBox } else { Role::ListItem });
        let hover = theme.hover;
        let row = widgets::control(format!("part {key}"), role, says, theme)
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
                    if *is_inside {
                        screen.over_row = Some(key.clone());
                    } else if screen.over_row.as_ref() == Some(&key) {
                        screen.over_row = None;
                    }
                    screen.pointed(cx);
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
        Some(if can_select {
            let key = key.clone();
            row.aria_toggled(widgets::toggled(is_checked))
                .on_press(cx, move |screen, _, cx| screen.toggle_part(&key, cx))
        } else {
            only_says(row)
        })
    }

    fn reveal_button(&self, theme: &Theme, cx: &mut Context<Self>) -> Control {
        widgets::control("reveal", self.role(Which::Page, Role::Button), pages::REVEAL, theme)
            .mt(px(8.))
            .mx(px(8.))
            .px(px(10.))
            .py(px(5.))
            .rounded(px(8.))
            .bg(theme.hover)
            .font_weight(FontWeight::SEMIBOLD)
            .child(pages::REVEAL)
            .on_press(cx, |screen, _, cx| {
                if let Some(place) = screen.opened().and_then(|(_, item)| item.place()) {
                    cx.emit(Event::Reveal(place.to_owned()));
                }
            })
    }

    /// A step and what became of it, and what that says.
    fn step_row(&self, number: usize, step: &Step, progress: &Progress, theme: &Theme) -> (String, Div) {
        let (what, target) = (text::message(&step.what), self.shown.target(&step.target));
        let mark = div().w(px(22.)).flex_none().text_color(theme.ink2);
        let mark = match progress {
            Progress::Done => mark.pt(px(2.)).child(widgets::check_mark(theme.ink)),
            Progress::Skipped(_) | Progress::NotReached => mark.child("–"),
            Progress::Failed(_) => mark.font_weight(FontWeight::BOLD).text_color(theme.ink).child("!"),
            Progress::Waiting | Progress::Now => mark.child(number.to_string()),
        };
        let became = match progress {
            Progress::Skipped(reason) => Some(format!("Left out. {}", text::message(reason))),
            Progress::Failed(reason) => Some(format!("Didn't work. {}", text::message(reason))),
            Progress::NotReached => Some("Not started, because a step before it didn't work.".to_owned()),
            _ => None,
        };
        let is_now = *progress == Progress::Now;
        let frees = step.frees.filter(|freed| freed.at_most > 0).map(text::freed);
        let mut says = vec![format!("Step {number}"), what.to_string(), target.to_string()];
        says.extend(frees.clone());
        // What a step looks like says this to everybody else.
        says.extend(match progress {
            Progress::Done => Some("Done".to_owned()),
            Progress::Now => Some("Working on it".to_owned()),
            _ => became.clone(),
        });
        let row = div()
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
                    .child(what)
                    .child(div().text_size(px(14.)).text_color(theme.ink2).child(target))
                    .children(
                        became.map(|became| div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child(became)),
                    ),
            )
            .children(frees.map(|frees| div().flex_none().child(frees)));
        (says.join(", "), row)
    }
}

/// A row that only says something. The keyboard gets to it, so that screen readers read it.
fn readable(
    id: impl Into<ElementId>,
    role: impl Into<Option<Role>>,
    says: impl Into<SharedString>,
    theme: &Theme,
) -> Control {
    // The line that shows the focus takes no space from what is in it.
    only_says(widgets::control(id, role, says, theme)).rounded(px(6.)).m(px(-2.))
}

/// A click on it leaves the keyboard where it is.
fn only_says(row: Control) -> Control {
    row.cursor_default().on_any_mouse_down(|_, window, _| window.prevent_default())
}

fn recovery_row(is_on: bool, about: &SharedString, theme: &Theme, cx: &mut Context<Screen>) -> Control {
    const NAME: &str = "Save a recovery file first";
    widgets::control("recovery", Role::Switch, NAME, theme)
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
                .child(div().font_weight(FontWeight::SEMIBOLD).child(NAME))
                .child(div().text_size(px(14.)).text_color(theme.ink2).child(about.clone())),
        )
        .on_press(cx, |screen, _, cx| screen.toggle_recovery(cx))
}

/// Copies the command that undoes a removal, exactly as it has to be typed.
fn copy_button(command: &SharedString, theme: &Theme, cx: &mut Context<Screen>) -> Control {
    let command = command.to_string();
    widgets::control("copy", Role::Button, COPY, theme)
        .px(px(10.))
        .py(px(5.))
        .rounded(px(8.))
        .bg(theme.hover)
        .font_weight(FontWeight::SEMIBOLD)
        .child(COPY)
        .on_press(cx, move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(command.clone())))
}

const COPY: &str = "Copy this command";

fn heading(name: SharedString, which: Which) -> Div {
    let heading = div().px(px(8.)).pb(px(2.)).font_weight(FontWeight::SEMIBOLD).child(name);
    match which {
        Which::Page => heading.pt(px(10.)).text_size(px(14.)),
        Which::Dialog => heading.pt(px(16.)).font_weight(FontWeight::BOLD),
    }
}
