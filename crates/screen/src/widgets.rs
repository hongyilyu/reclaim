//! Controls that look like the mockup and work with keys and screen readers.

use gpui_kit::{
    BoxShadow, ClickEvent, Context, Div, ElementId, IntoElement, MouseButton, Rgba, Role, SharedString, Stateful,
    TestSupportExt as _, Toggled, Window, base::ObservedElement, div, pattern_slash, prelude::*, px,
};

use crate::{
    data::Hue,
    shown::Group,
    theme::{Theme, fade},
};

pub(crate) type Control = ObservedElement<Stateful<Div>>;

/// Something that tells screen readers what it shows, because GPUI doesn't tell them about text. Without a role they
/// don't know about it, which is for what is covered by something else.
pub(crate) fn told(id: impl Into<ElementId>, role: impl Into<Option<Role>>, says: impl Into<SharedString>) -> Control {
    div().id(id).when_some(role.into(), |told, role| told.role(role)).aria_label(says).test_support()
}

/// Anything that can be used. It shows when the keyboard is on it.
pub(crate) fn control(
    id: impl Into<ElementId>,
    role: impl Into<Option<Role>>,
    name: impl Into<SharedString>,
    theme: &Theme,
) -> Control {
    let ink = theme.ink;
    told(id, role, name)
        .cursor_pointer()
        .border_2()
        .border_color(fade(ink, 0.))
        .focus_visible(move |style| style.border_color(ink))
}

/// A control that the Tab key leads to.
pub(crate) fn button(id: impl Into<ElementId>, name: impl Into<SharedString>, theme: &Theme) -> Control {
    control(id, Role::Button, name, theme).focusable().tab_stop(true)
}

pub(crate) trait ControlExt {
    /// Runs something for a click or a key. The second click of a double click does nothing, because it was meant for
    /// what was there before the first one.
    fn on_press<V: 'static>(
        self,
        cx: &Context<V>,
        run: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    ) -> Self;

    /// Colors a control that stands out, such as the last confirmation. When the keyboard is on it, it gets a line at
    /// a distance, because one on its edge couldn't be told from its color.
    fn stands_out(self, theme: &Theme) -> Self;
}

impl ControlExt for Control {
    fn on_press<V: 'static>(
        self,
        cx: &Context<V>,
        run: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
    ) -> Self {
        // Nor does the second click move the keyboard here, where the next key would press it.
        self.on_mouse_down(MouseButton::Left, |event, window, _| {
            if event.click_count > 1 {
                window.prevent_default();
            }
        })
        .on_click(cx.listener(move |view, event: &ClickEvent, window, cx| {
            if event.click_count() == 1 {
                run(view, window, cx);
            }
        }))
    }

    fn stands_out(self, theme: &Theme) -> Self {
        let line = |color: Rgba, spread| BoxShadow::new(px(0.), px(0.), color.into()).spread_radius(px(spread));
        let lines = vec![line(theme.ink, 4.), line(theme.panel, 2.)];
        self.bg(theme.ink).text_color(theme.panel).focus_visible(move |style| style.shadow(lines))
    }
}

/// Underlined text that does something.
pub(crate) fn link(id: impl Into<ElementId>, name: impl Into<SharedString>, theme: &Theme) -> Control {
    let name = name.into();
    button(id, name.clone(), theme).rounded(px(4.)).text_size(px(14.)).child(underlined(name))
}

pub(crate) fn underlined(text: SharedString) -> impl IntoElement {
    div().underline().child(text)
}

/// A box that is empty or has a check mark.
pub(crate) fn checkbox(checked: bool, theme: &Theme) -> impl IntoElement + use<> {
    let (ink, panel) = (theme.ink, theme.panel);
    div()
        .size(px(18.))
        .flex_none()
        .mt(px(1.))
        .rounded(px(5.))
        .border_1()
        .border_color(theme.ink2)
        .when(checked, |mark| mark.bg(ink).border_color(ink).child(check_mark(panel)))
}

pub(crate) fn check_mark(color: gpui_kit::Rgba) -> impl IntoElement {
    gpui_kit::canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let at = |x: f32, y: f32| {
                gpui_kit::point(bounds.left() + bounds.size.width * x, bounds.top() + bounds.size.height * y)
            };
            let mut mark = gpui_kit::PathBuilder::stroke(px(2.));
            mark.move_to(at(0.22, 0.52));
            mark.line_to(at(0.42, 0.72));
            mark.line_to(at(0.78, 0.28));
            if let Ok(mark) = mark.build() {
                window.paint_path(mark, color);
            }
        },
    )
    .size(px(16.))
}

/// The knob and track of something that is on or off.
pub(crate) fn switch(on: bool, theme: &Theme) -> impl IntoElement + use<> {
    let track = if on { theme.ink } else { theme.ink2 };
    div()
        .w(px(42.))
        .h(px(24.))
        .flex_none()
        .rounded(px(12.))
        .bg(track)
        .child(div().size(px(18.)).mt(px(3.)).ml(px(if on { 21. } else { 3. })).rounded(px(9.)).bg(theme.panel))
}

pub(crate) fn toggled(on: bool) -> Toggled {
    if on { Toggled::True } else { Toggled::False }
}

/// The color a group of parts has on the ring. Without a group it is that of the parts that stay.
pub(crate) fn swatch(group: Option<Group>, hue: Option<Hue>, theme: &Theme, scale: f32) -> impl IntoElement + use<> {
    let shades = theme.shades(hue);
    let color = match group {
        Some(Group::Suggested) => shades.full,
        Some(Group::YourCall | Group::GrowsBack) => shades.soft,
        None => theme.faint,
    };
    div().size(px(15.)).flex_none().rounded(px(4.)).bg(color).overflow_hidden().when(
        group == Some(Group::YourCall),
        |swatch| {
            swatch.child(div().size_full().rounded(px(4.)).bg(pattern_slash(shades.full, 3.5 * scale, 4. * scale)))
        },
    )
}
