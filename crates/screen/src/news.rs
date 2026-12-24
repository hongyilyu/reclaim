//! What the app says about its scans: a bar at the bottom of the screen, and the whole window until there is a disk.

use gpui_kit::{
    Context, EventEmitter, FocusHandle, FontWeight, IntoElement, Render, Role, SharedString, Subscription, TextRun,
    Window, div, prelude::*, px, relative,
};

use crate::{
    data::{Event, News},
    text,
    theme::{Appearance, SANS, Theme, sans},
    widgets::{self, Control, ControlExt as _},
};

/// The height of the last line of the bar, with the line above it.
const BAR: f32 = 34.;
/// The height of a line of text about a problem, and the space above the first one.
const LINE: f32 = 19.;
const ABOVE: f32 = 8.;
/// The space on both sides.
const BESIDE: f32 = 16.;
const FONT_SIZE: f32 = 14.;
/// A path can be very long. More of it than this would leave no room for the disk.
const MOST_LINES: usize = 4;
/// About this many characters fit into these lines in the smallest window.
const MOST: usize = 240;

/// How high the bar is in a window of this width. The ring needs to know that before anything is laid out.
pub(crate) fn height(news: &News, width: f32, window: &Window) -> f32 {
    let lines = |problem: &SharedString| {
        let text = text::shortened(&text::message(problem), MOST);
        let run = TextRun {
            len: text.len(),
            font: sans(FontWeight::NORMAL),
            color: gpui_kit::Hsla::default(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let width = px(width - 2. * BESIDE);
        let lines = window.text_system().shape_text(text, px(FONT_SIZE), &[run], Some(width), None);
        lines.map_or(1, |lines| lines.iter().map(|line| line.wrap_boundaries().len() + 1).sum::<usize>())
    };
    let problems: usize = news.problems.iter().map(|problem| lines(problem).min(MOST_LINES)).sum();
    BAR + if problems > 0 { problems as f32 * LINE + ABOVE } else { 0. }
}

/// The bar, with the height that [`height`] says. Its last line says which scan this is and how far a new one is, and
/// the others what went wrong. So the button never moves away from the pointer.
pub(crate) fn bar<V: EventEmitter<Event>>(
    news: &News,
    height: f32,
    focus: &FocusHandle,
    theme: &Theme,
    cx: &Context<V>,
) -> impl IntoElement + use<V> {
    let about = text::message(&news.about);
    // The name is only for tests, because the whole bar has one for screen readers.
    let about = widgets::told("about the scans", None, about.clone()).min_w_0().truncate().child(about);
    let last = div().h(px(BAR - 1.)).flex().items_center().gap(px(14.));
    let last = match &news.scanning {
        // How far the scan is needs the rest of the line.
        Some(scanning) => {
            let scanning = div().truncate().child(text::message(scanning));
            let scanning = div().flex_1().min_w_0().flex().justify_end().child(scanning);
            last.child(about.flex_none().max_w(relative(0.6))).child(scanning)
        }
        None => last.child(about.flex_1()),
    };
    let button = scan_button(news, focus, theme, cx).rounded(px(4.));
    let last = last.child(button.child(widgets::underlined(name_of_button(news).into())));
    div()
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .h(px(height))
        .bg(theme.ground)
        .border_t_1()
        .border_color(theme.line)
        .child(
            widgets::told("news", Role::Status, says(news))
                .px(px(BESIDE))
                .text_size(px(FONT_SIZE))
                .line_height(px(LINE))
                .text_color(theme.ink2)
                .when(!news.problems.is_empty(), |bar| bar.pt(px(ABOVE)))
                .children(problems(news, theme))
                .child(last),
        )
}

/// Everything there is to say, for screen readers.
fn says(news: &News) -> String {
    let states = [Some(&news.about), news.scanning.as_ref()].into_iter().flatten();
    let states = states.filter(|text| !text.is_empty()).map(|text| format!("{}.", text::message(text)));
    states.chain(news.problems.iter().map(|text| text::message(text).to_string())).collect::<Vec<_>>().join(" ")
}

fn problems(news: &News, theme: &Theme) -> Vec<gpui_kit::Div> {
    let ink = theme.ink;
    let problem = |problem: &SharedString| {
        let text = text::shortened(&text::message(problem), MOST);
        div().text_color(ink).line_clamp(MOST_LINES).text_ellipsis().child(text)
    };
    news.problems.iter().map(problem).collect()
}

fn name_of_button(news: &News) -> &'static str {
    if news.scanning.is_some() { "Stop" } else { "Scan again" }
}

/// The button that starts a scan, or stops the one that runs. It keeps the keyboard when it changes from one to the
/// other. A press that began on one never counts for the other, so each has an id of its own.
fn scan_button<V: EventEmitter<Event>>(news: &News, focus: &FocusHandle, theme: &Theme, cx: &Context<V>) -> Control {
    let is_running = news.scanning.is_some();
    let name = name_of_button(news);
    let button = widgets::control(name, Role::Button, name, theme).track_focus(focus);
    let button = button.flex_none().text_color(theme.ink);
    button.on_press(cx, move |_, _, cx| cx.emit(if is_running { Event::Stop } else { Event::Scan }))
}

/// What the window shows until there is a disk: how far the first scan is, or why there is nothing to show.
pub struct Start {
    news: Option<News>,
    /// Of the button.
    focus: FocusHandle,
    _appearance: Subscription,
}

impl EventEmitter<Event> for Start {}

impl Start {
    /// The window stays empty until there are news, for the moment in which the app looks for an older scan.
    #[must_use]
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let appearance = cx.observe_window_appearance(window, |_, _, cx| cx.notify());
        Self { news: None, focus: cx.focus_handle().tab_stop(true), _appearance: appearance }
    }

    /// Shows something newer.
    pub fn tell(&mut self, news: News, cx: &mut Context<Self>) {
        if self.news.as_ref() != Some(&news) {
            self.news = Some(news);
            cx.notify();
        }
    }

    fn content(&self, news: &News, theme: &Theme, cx: &Context<Self>) -> impl IntoElement + use<> {
        let is_running = news.scanning.is_some();
        let promise = "This can take a few minutes. It only reads, and changes nothing on the disk.";
        let button = scan_button(news, &self.focus, theme, cx).px(px(14.)).py(px(7.)).rounded(px(9.)).bg(theme.hover);
        let about = text::message(&news.about);
        let small = || div().text_size(px(FONT_SIZE)).text_color(theme.ink2);
        div()
            .w_full()
            .max_w(px(500.))
            .flex()
            .flex_col()
            .items_start()
            .gap(px(10.))
            .child(
                widgets::told("news", Role::Status, says(news))
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(
                        div().font_weight(FontWeight::BOLD).text_size(px(25.)).line_height(relative(1.2)).child(about),
                    )
                    // Its numbers get longer all the time, and nothing else should move for that.
                    .children(news.scanning.as_ref().map(|text| div().truncate().child(text::message(text))))
                    .children(problems(news, theme)),
            )
            .children(is_running.then(|| small().child(widgets::told("promise", Role::Note, promise).child(promise))))
            .child(button.mt(px(6.)).font_weight(FontWeight::SEMIBOLD).child(name_of_button(news)))
    }
}

impl Render for Start {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::new(Appearance::System, window.appearance());
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p(px(24.))
            .bg(theme.ground)
            .text_color(theme.ink)
            .font_family(SANS)
            .text_size(px(15.))
            .line_height(relative(1.35))
            .children(self.news.as_ref().map(|news| self.content(news, &theme, cx)))
    }
}
