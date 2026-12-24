//! Controls that look like the mockup and work with keys and screen readers.

use gpui_kit::{
    Div, ElementId, FontWeight, IntoElement, Role, SharedString, Stateful, TestSupportExt as _, Toggled,
    base::ObservedElement, div, pattern_slash, prelude::*, px,
};

use crate::theme::{Shades, Theme, fade, mix};

pub(crate) type Control = ObservedElement<Stateful<Div>>;

/// Anything that can be used. It shows when the keyboard is on it.
pub(crate) fn control(id: impl Into<ElementId>, role: Role, name: impl Into<SharedString>, theme: &Theme) -> Control {
    let ink = theme.ink;
    div()
        .id(id)
        .role(role)
        .aria_label(name)
        .test_support()
        .cursor_pointer()
        .border_2()
        .border_color(fade(ink, 0.))
        .focus_visible(move |style| style.border_color(ink))
}

/// A control that the Tab key leads to.
pub(crate) fn button(id: impl Into<ElementId>, name: impl Into<SharedString>, theme: &Theme) -> Control {
    control(id, Role::Button, name, theme).focusable().tab_stop(true)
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

/// The color a group of parts has on the ring.
pub(crate) fn swatch(
    group: crate::shown::Group,
    shades: Shades,
    theme: &Theme,
    scale: f32,
) -> impl IntoElement + use<> {
    use crate::shown::Group;
    let color = match group {
        Group::Suggested => shades.full,
        Group::YourCall | Group::GrowsBack => shades.soft,
        Group::Stays => theme.faint,
    };
    div().size(px(15.)).flex_none().rounded(px(4.)).bg(color).overflow_hidden().when(
        group == Group::YourCall,
        |swatch| {
            swatch.child(div().size_full().rounded(px(4.)).bg(pattern_slash(shades.full, 3.5 * scale, 4. * scale)))
        },
    )
}

/// A wide button with something on its right side, such as what an action frees.
pub(crate) fn wide(control: Control, name: SharedString, right: Option<SharedString>, theme: &Theme) -> Control {
    let hover = mix(theme.hover, theme.ink, 0.1);
    control
        .flex()
        .justify_between()
        .gap(px(10.))
        .w_full()
        .px(px(8.))
        .py(px(5.))
        .rounded(px(8.))
        .bg(theme.hover)
        .hover(move |style| style.bg(hover))
        .child(div().min_w_0().font_weight(FontWeight::SEMIBOLD).child(name))
        .children(right.map(|right| div().flex_none().text_color(theme.ink2).child(right)))
}
