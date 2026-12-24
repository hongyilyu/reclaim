//! Another view in place of the list, as the ring screen will be (3e). It only needs what the app gives to every view.

use gpui_kit::{
    Context, EventEmitter, IntoElement, Render, Role, TestAppContext, TestSupportExt as _, Window, div, prelude::*,
};
use reclaim_app::{Event, Now, Shown, View};
use reclaim_core::Holder;

use crate::{fixture::Fixture, window::Test};

/// Says in one line what all that grows back is, and what clearing it frees. A click scans again.
struct OneLine(Shown);

impl EventEmitter<Event> for OneLine {}

impl View for OneLine {
    fn new(shown: Shown, _: &mut Window, _: &mut Context<Self>) -> Self {
        Self(shown)
    }

    fn show(&mut self, shown: Shown, _: &mut Window, cx: &mut Context<Self>) {
        self.0 = shown;
        cx.notify();
    }
}

impl Render for OneLine {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let line = match (&self.0.last, &self.0.now) {
            (None, Now::Running(progress)) => format!("{} files", progress.found()),
            (None, _) => "Nothing".to_owned(),
            (Some(last), now) => {
                let cleared = last.scan.units.iter().filter(|found| found.can_be_cleared);
                let words: Vec<_> = cleared.clone().map(|found| found.words.grows_back).collect();
                let parts = cleared.flat_map(|found| found.holders().zip(&found.unit.parts));
                let selected: Vec<Holder> = parts
                    .filter(|(_, part)| part.finding == Some(reclaim_core::Finding::GrowsBack))
                    .map(|(holder, _)| holder)
                    .collect();
                let megabytes = last.scan.frees(&selected).at_most / 1_000_000;
                let place = last.scan.root.strip_prefix(&self.0.home).unwrap().display();
                format!("{words:?} in ~/{place} free {megabytes} MB, {}", matches!(now, Now::Finished))
            }
        };
        let again = cx.listener(|_, _, _, cx| cx.emit(Event::Scan));
        div().id("line").size_full().role(Role::Button).aria_label(line).test_support().on_click(again)
    }
}

#[gpui_kit::test]
fn another_view_takes_the_place_of_the_list(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let mut test = Test::open::<OneLine>(cx, fixture.setup());
    test.see("[\"Can be cleared\", \"Build output\"] in ~/ free 6 MB, true");
    fixture.fill("home/.npm/other", 3);
    test.click("[");
    test.see("[\"Can be cleared\", \"Build output\"] in ~/ free 9 MB, true");
}
