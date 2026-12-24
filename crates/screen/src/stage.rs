//! The part of the window with the ring, and what the pointer and the keyboard do on it.

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    time::Instant,
};

use gpui_kit::{
    AccessibleAction, AnyElement, ClickEvent, Context, FontWeight, Global, Hsla, IntoElement, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point, Role, Window, canvas, div, prelude::*, px,
};

use crate::{
    around::{self, Spot},
    data::UnitId,
    label::{Label, Measure},
    pages::Page,
    paint::{Ball, Band, Caption, Fill, Picture, shape},
    ring::{Camera, Glide, Hit, Level, Slice, ease},
    screen::{Screen, TITLE},
    shown::Item,
    text,
    theme::{Theme, fade, narrow, sans},
    widgets::{self, ControlExt as _},
};

/// How the window is divided below the title.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Room {
    /// The size of what the stage has to itself. Behind an opened unit it goes on, because the ring moves there.
    pub width: f32,
    pub height: f32,
    pub panel: Panel,
    /// The space at the bottom of the stage that the ring and its names leave free.
    pub below: f32,
}

/// Gives every bubble a name and a place, also without a screen reader. Set it for a program that looks for things on the
/// screen by name, such as a test.
pub struct NamedBubbles;

impl Global for NamedBubbles {}

/// The height of the note about the scan, which is at the bottom of the first screen.
pub(crate) const NOTE: f32 = 30.;
/// The height of the space for something that happened by itself.
pub(crate) const NOTICE: f32 = 54.;

/// What an empty kind says.
pub(crate) const NOTHING: &str = "Nothing was found here.";

/// Where an opened unit is, next to the ring.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Panel {
    Closed,
    /// On the right side, this wide.
    Side(f32),
    /// At the bottom, this high.
    Below(f32),
}

impl Room {
    pub(crate) fn new(width: f32, height: f32, is_open: bool, below: f32) -> Self {
        let height = (height - TITLE).max(1.);
        match width {
            _ if !is_open => Self { width, height, panel: Panel::Closed, below },
            ..=620. => {
                // In a low window the ring gets smaller, because the list needs the space more.
                let panel = (height * 0.665).max(400.).min(height * 0.8);
                Self { width, height: height - panel, panel: Panel::Below(panel), below: 0. }
            }
            _ => {
                let side = if width < 1000. { 400. } else { 460. };
                Self { width: width - side, height, panel: Panel::Side(side), below: 0. }
            }
        }
    }

    /// Where the ring goes at a level. The first screen has names around it.
    pub(crate) fn camera(&self, level: Level) -> Camera {
        let (beside, above) = match (self.panel, level) {
            (Panel::Closed, Level::Disk) => (136., 34.),
            (Panel::Closed, _) => (60., 16.),
            _ => (14., 14.),
        };
        let height = self.height - self.below;
        let r = (self.width / 2. - beside).min(height / 2. - above) / 1.13;
        Camera { x: self.width / 2., y: height / 2., r: r.max(10.) }
    }
}

/// The labels in the bubbles, for the sizes that the bubbles have when nothing moves.
#[derive(Default)]
pub(crate) struct Labels {
    fitted: Option<Fitted>,
    now: HashMap<UnitId, Label>,
    /// Labels that newer data brought. They wait until their bubble has grown.
    fresh: HashSet<UnitId>,
    /// What was on the screen when the ring started to move somewhere else, and how much of it could be seen.
    before: HashMap<UnitId, Label>,
    before_alpha: f32,
    /// The movement to somewhere else. Newer data moves the bubbles too, but no label fades for it.
    clock: Option<Glide>,
    /// What the last frame showed.
    drawn: Drawn,
    widths: RefCell<HashMap<(String, bool), f32>>,
}

/// How much of the labels a frame showed, from 0 to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Drawn {
    /// Whether these were the labels from before the movement.
    is_before: bool,
    alpha: f32,
    /// The names around the ring.
    names: f32,
}

impl Labels {
    /// Newer data has other names, so the old ones would pile up.
    pub(crate) fn forget_widths(&mut self) {
        self.widths.get_mut().clear();
    }

    /// The ring starts to move somewhere else, and these are the labels for when it arrives. What can be seen right now
    /// fades out from there, also if it was only on its way.
    fn turn(&mut self, labels: HashMap<UnitId, Label>, clock: Glide) {
        if !self.drawn.is_before {
            self.before = std::mem::take(&mut self.now);
        }
        self.fresh = labels.keys().cloned().collect();
        self.now = labels;
        self.before_alpha = self.drawn.alpha;
        self.clock = Some(clock);
    }

    /// The same place with newer data. Labels that are there stay as they are.
    fn follow(&mut self, labels: HashMap<UnitId, Label>) {
        let (now, fresh) = (&self.now, &self.fresh);
        let is_fresh = |id: &&UnitId| !now.contains_key(*id) || fresh.contains(*id);
        self.fresh = labels.keys().filter(is_fresh).cloned().collect();
        self.now = labels;
    }

    /// Labels fade out at their old size and then in at their new one. The names around the ring follow at the end.
    fn fade(&mut self, now: Instant) {
        let progress = self.clock.map_or(1., |clock| clock.at(now));
        let names = ease(((progress - 0.6) / 0.4).clamp(0., 1.));
        self.drawn = match progress {
            ..0.5 => Drawn { is_before: true, alpha: self.before_alpha * (1. - 2. * progress), names },
            _ => Drawn { is_before: false, alpha: 2. * progress - 1., names },
        };
    }

    /// The units that have a label, and those whose label still waits for its bubble.
    #[cfg(test)]
    pub(crate) fn there_and_waiting(&self) -> (HashSet<UnitId>, HashSet<UnitId>) {
        (self.now.keys().cloned().collect(), self.fresh.clone())
    }

    /// Nothing moves anymore, so every bubble has the size that its label was made for.
    fn arrive(&mut self) {
        self.fresh.clear();
    }
}

/// What labels were fitted for.
struct Fitted {
    /// [`Shown::version`].
    version: u64,
    /// What the ring stands for, in words that stay the same with newer data, and whether something is next to it.
    place: (Page, bool),
    radius: f32,
    third: Option<String>,
}

/// Measures text in the font of the labels, and remembers the result.
struct Fonts<'a> {
    window: &'a Window,
    widths: &'a RefCell<HashMap<(String, bool), f32>>,
}

impl Fonts<'_> {
    fn width(&self, text: &str, is_bold: bool) -> f32 {
        let key = (text.to_owned(), is_bold);
        if let Some(width) = self.widths.borrow().get(&key) {
            return *width;
        }
        // A text gets wider in step with its letters, so one size tells all of them.
        let weight = if is_bold { FontWeight::BOLD } else { FontWeight::NORMAL };
        let line = shape(self.window, text.to_owned().into(), 100., weight, Hsla::default());
        let width = f32::from(line.width()) / 100.;
        self.widths.borrow_mut().insert(key, width);
        width
    }
}

impl Measure for Fonts<'_> {
    fn bold(&self, text: &str) -> f32 {
        self.width(text, true)
    }

    fn regular(&self, text: &str) -> f32 {
        self.width(text, false)
    }
}

impl Screen {
    pub(crate) fn stage(&mut self, theme: &Theme, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let now = cx.background_executor().now();
        let room = self.room(window);
        let goal = self.goal(window);
        let camera = self.ring.camera(goal, now);
        self.drawn = Some(camera);
        self.fit_labels(goal.r, window);
        if !self.ring.travels(now) {
            self.labels.arrive();
        }
        self.labels.fade(now);

        let picture = self.picture(theme, camera, window, now);
        let captions = self.captions(theme, camera, now);
        // Only screen readers and tests need these, and 1,500 of them take most of the time that a frame takes.
        let has_names = window.is_a11y_active() || cx.has_global::<NamedBubbles>();
        let bubbles = if has_names { self.bubble_elements(camera, now, cx) } else { Vec::new() };
        let around = self.around(theme, room, camera, cx);
        let can_click = matches!(self.over_ring, Some((_, Some(_))));
        let is_open = self.state.open().is_some();
        let has_keys = self.ring_has_keys();

        let name = format!("What takes the space on {}", self.shown.disk.name);
        let ring = widgets::told("ring", Role::Group, name)
            .when(has_keys, |ring| {
                let keys = "Arrow keys move from bubble to bubble. Enter opens one.";
                ring.aria_description(keys).track_focus(&self.ring_focus)
            })
            .absolute()
            .inset_0()
            .when(can_click, |ring| ring.cursor_pointer())
            .on_mouse_move(cx.listener(Self::on_stage_move))
            .on_hover(cx.listener(|screen, is_inside: &bool, _, cx| {
                if !is_inside {
                    screen.over_ring = None;
                    screen.pointed(cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|screen, event: &MouseDownEvent, window, cx| {
                    screen.pressed = Some(screen.hit(event.position, window, cx));
                }),
            )
            .on_click(cx.listener(Self::on_stage_click))
            .on_key_down(cx.listener(Self::on_stage_key))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, cx| {
                        picture.paint(bounds.origin, window);
                        for caption in captions {
                            caption.paint(bounds.origin, window, cx);
                        }
                    },
                )
                .absolute()
                .size_full(),
            )
            .children(bubbles);
        div()
            .absolute()
            .top(px(TITLE))
            .left_0()
            .right_0()
            .bottom_0()
            .overflow_hidden()
            .child(ring)
            .children(around)
            .children(self.notice(theme).filter(|_| !is_open).map(|notice| {
                // There is room for two lines. A name can be longer than that.
                let notice = notice.line_clamp(2).text_ellipsis();
                let notice =
                    div().absolute().bottom(px(room.below - NOTICE)).h(px(NOTICE)).left_0().right_0().child(notice);
                notice.flex().items_center().justify_center().px(px(16.)).pb(px(10.))
            }))
            .into_any_element()
    }

    /// Fits a label into each bubble. Text can't be scaled, so a label has one size for as long as a bubble moves.
    fn fit_labels(&mut self, radius: f32, window: &Window) {
        let third = self.would_free().filter(|freed| freed.at_most > 0);
        let third = third.map(|freed| format!("frees {}", text::freed(freed)));
        let (shown, level) = (&self.shown, self.ring.level);
        let old = self.labels.fitted.as_ref();
        let stands_for = match level {
            Level::Disk => Page::Items(None),
            Level::Section(section) => Page::Items(Some(shown.sections[section].key.clone())),
            Level::Item(item) => Page::Unit(shown.items[item].id.clone()),
        };
        let place = (stands_for, self.ring.is_beside);
        let is_done =
            |old: &Fitted| (old.version, &old.place, old.radius, &old.third) == (shown.version, &place, radius, &third);
        if old.is_some_and(is_done) {
            return;
        }

        let fonts = Fonts { window, widths: &self.labels.widths };
        let fit = |(at, item): (usize, &Item)| {
            let line = if level == Level::Item(at) { third.as_deref() } else { None };
            let line = line.or(item.line.as_deref());
            let radius = self.ring.goal(at)?.r * radius;
            let label = Label::fit(radius, &item.name, &text::size(item.size), line, &fonts)?;
            Some((item.id.clone(), label))
        };
        let labels = shown.items.iter().enumerate().filter_map(fit).collect();
        if old.is_some_and(|old| old.place == place) {
            self.labels.follow(labels);
        } else {
            self.labels.turn(labels, self.ring.clock());
        }
        self.labels.fitted = Some(Fitted { version: shown.version, place, radius, third });
    }

    fn captions(&self, theme: &Theme, camera: Camera, now: Instant) -> Vec<Caption> {
        let Drawn { is_before, alpha, .. } = self.labels.drawn;
        let labels = if is_before { &self.labels.before } else { &self.labels.now };
        let captions = labels.iter().filter_map(|(id, label)| {
            let at = self.shown.find(id)?;
            let circle = self.ring.circle(at, now);
            // A bubble that still grows has no room for its label yet.
            let waits = !is_before && self.labels.fresh.contains(id);
            let grown = self.ring.goal(at).filter(|_| waits).map_or(1., |goal| circle.r / goal.r);
            let alpha = alpha * (grown * 3. - 2.).clamp(0., 1.);
            let hue = self.shown.section_of(&self.shown.items[at]).hue;
            Some(Caption {
                x: camera.x + circle.x * camera.r,
                y: camera.y + circle.y * camera.r,
                label: label.clone(),
                color: fade(theme.shades(hue).on, alpha),
            })
        });
        captions.collect()
    }

    fn picture(&self, theme: &Theme, camera: Camera, window: &Window, now: Instant) -> Picture {
        let open = self.state.open();
        let hue = |item: usize| self.shown.section_of(&self.shown.items[item]).hue;
        let band = |slice: &Slice| {
            let hue = hue(slice.item);
            let part = slice.part.as_ref();
            Band {
                span: slice.span,
                fill: Fill::new(theme.shades(hue), part.map(|part| (part.group, part.tone)), hue.is_none(), theme),
                pop: part.map_or(0., |part| part.pop),
                is_selected: self.ring.level == Level::Item(slice.item)
                    && part.is_some_and(|part| open.is_some_and(|open| open.selected.contains(&part.key))),
            }
        };
        let pointed = match &self.over_ring {
            Some((_, Some(Hit::Bubble(id) | Hit::Slice(id)))) => self.shown.find(id),
            _ => None,
        };
        let cursor = self.cursor(window);
        let slices = self.ring.slices(now);
        let lifted = pointed.or(cursor).and_then(|item| slices.iter().find(|slice| slice.item == item)).map(band);

        let balls = (0..self.shown.items.len()).filter_map(|item| {
            let circle = Some(self.ring.circle(item, now)).filter(|circle| circle.r > 0.)?;
            let hue = hue(item);
            let shades = theme.shades(hue);
            let outline = [(cursor, 3.), (pointed, 2.)].into_iter().find(|(on, _)| *on == Some(item));
            // Nobody knows what is in space that couldn't be read, so its bubble looks empty.
            let (fill, edge) = if hue.is_some() { (shades.full, None) } else { (shades.soft, Some(shades.full)) };
            Some(Ball { circle, fill, edge, outline: outline.map(|(_, width)| width) })
        });
        Picture {
            camera,
            bands: slices.iter().map(band).collect(),
            lifted,
            balls: balls.collect(),
            faint: theme.faint,
            air: theme.air,
            ink: theme.ink,
            scale: window.scale_factor(),
        }
    }

    /// The bubbles that are there once nothing moves, by their place in [`Shown::items`].
    pub(crate) fn bubbles(&self) -> impl DoubleEndedIterator<Item = usize> {
        (0..self.shown.items.len()).filter(|&item| self.ring.goal(item).is_some())
    }

    /// Whether there is anything on the ring for the keyboard. In an opened unit that is the list of its parts.
    pub(crate) fn ring_has_keys(&self) -> bool {
        self.has_stage() && self.state.open().is_none() && self.bubbles().next().is_some()
    }

    /// The bubble the keyboard is on, if it shows.
    fn cursor(&self, window: &Window) -> Option<usize> {
        let has_keyboard = self.ring_focus.is_focused(window) && window.last_input_was_keyboard();
        self.cursor_item().filter(|_| has_keyboard && self.state.open().is_none())
    }

    pub(crate) fn cursor_item(&self) -> Option<usize> {
        let item = self.cursor.as_ref().and_then(|id| self.shown.find(id));
        item.filter(|&item| self.ring.goal(item).is_some())
    }

    /// One element for each bubble. It is invisible, and gives the bubble a name and a place for screen readers.
    fn bubble_elements(&self, camera: Camera, now: Instant, cx: &Context<Self>) -> Vec<AnyElement> {
        let opened = match self.ring.level {
            Level::Item(item) => Some(item),
            _ => None,
        };
        if self.state.open().is_some() && opened.is_none() {
            return Vec::new();
        }
        let cursor = self.cursor_item();
        let screen = cx.weak_entity();
        let bubbles = self.bubbles().map(|at| {
            let item = &self.shown.items[at];
            let circle = self.ring.circle(at, now);
            let r = circle.r * camera.r;
            let (screen, id) = (screen.clone(), item.id.clone());
            let is_opened = opened == Some(at);
            widgets::told(item.element(), Role::Button, item.says())
                .when(is_opened, |bubble| bubble.aria_description("Goes back"))
                .when(cursor == Some(at) && !is_opened, |bubble| bubble.aria_active_descendant())
                .on_a11y_action(AccessibleAction::Click, move |_, window, cx| {
                    let _ = screen.update(cx, |screen, cx| match is_opened {
                        true => screen.go_back(window, cx),
                        false => screen.go_to_item(&id, window, cx),
                    });
                })
                .absolute()
                .left(px(camera.x + circle.x * camera.r - r))
                .top(px(camera.y + circle.y * camera.r - r))
                .size(px(2. * r))
                .into_any_element()
        });
        bubbles.collect()
    }

    /// The names of the sections next to their slices, and the free space.
    fn around(&self, theme: &Theme, room: Room, camera: Camera, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if self.state.open().is_some() {
            return Vec::new();
        }
        if self.ring.level != Level::Disk {
            let is_empty = self.bubbles().next().is_none();
            return Vec::from_iter(is_empty.then(|| {
                let empty = widgets::told("empty", Role::Note, NOTHING).text_color(theme.ink2).child(NOTHING);
                let place = div().absolute().left_0().w(px(room.width)).top(px(camera.y - 10.));
                place.flex().justify_center().child(empty).into_any_element()
            }));
        }
        let shown = &self.shown;
        let arcs = shown.sections.iter().map(|section| self.ring.arc(section.items.clone())).enumerate();
        let (sections, arcs): (Vec<_>, Vec<_>) = arcs.filter(|(_, arc)| arc.end > arc.start).unzip();
        let free = shown.free_share();
        let inside = free.and_then(around::free_inside);
        let is_free_above = free.is_some() && inside.is_none();
        let spots = around::spots(&arcs, camera, room.height - room.below, is_free_above);

        let alpha = self.labels.drawn.names;
        let mut around: Vec<_> = sections
            .into_iter()
            .zip(spots)
            .map(|(section, spot)| self.section_name(theme, room, section, spot, alpha, cx))
            .collect();
        around.extend(free.map(|free| match inside {
            Some(circle) => {
                let font_size = (circle.r * camera.r * 0.6).max(16.);
                let (x, y) = (camera.x + circle.x * camera.r, camera.y + circle.y * camera.r);
                div()
                    .absolute()
                    .left(px(x - 150.))
                    .w(px(300.))
                    .top(px(y - font_size * 0.9))
                    .opacity(alpha)
                    .flex()
                    .flex_col()
                    .items_center()
                    .line_height(px(font_size * 1.1))
                    .child(
                        div().font(sans(FontWeight::BOLD)).text_size(px(font_size)).child(text::size(shown.disk.free)),
                    )
                    .child(div().text_size(px((font_size * 0.42).clamp(14., 20.))).line_height(px(24.)).child("free"))
                    .into_any_element()
            }
            None => {
                let (x, top) = around::free_above(free, camera);
                div()
                    .absolute()
                    .right(px(room.width - x))
                    .top(px(top.max(0.)))
                    .opacity(alpha)
                    .flex()
                    .items_start()
                    .gap(px(6.))
                    .child(
                        div()
                            .line_height(px(28.))
                            .font_weight(FontWeight::BOLD)
                            .text_size(px(24.))
                            .child(text::size(shown.disk.free)),
                    )
                    .child(div().line_height(px(32.)).child("free"))
                    .child(div().mt(px(17.)).w(px(10.)).h(px(18.)).border_t_1().border_r_1().border_color(theme.ink2))
                    .into_any_element()
            }
        }));
        around.extend(self.scan_note(theme, cx).map(|note| {
            div().absolute().occlude().left(px(16.)).bottom(px(6.)).opacity(alpha).child(note).into_any_element()
        }));
        around
    }

    fn section_name(
        &self,
        theme: &Theme,
        room: Room,
        section: usize,
        spot: Spot,
        alpha: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let shown = &self.shown.sections[section];
        let size = text::size(shown.size);
        let name = widgets::button(format!("section {}", shown.key), format!("{}, {size}", shown.name), theme)
            // The ring behind it would take the same click as one next to all bubbles, and go back.
            .occlude()
            .absolute()
            .top(px(spot.top - 2.))
            .opacity(alpha)
            .rounded(px(8.))
            .px(px(4.))
            .flex()
            .flex_col()
            .line_height(px(19.))
            .hover({
                let ink = theme.ink;
                move |style| style.bg(fade(ink, 0.07))
            })
            .child(div().font(narrow(FontWeight::BOLD)).text_size(px(16.5)).truncate().child(shown.name.clone()))
            .child(div().font(narrow(FontWeight::NORMAL)).child(size))
            .on_press(cx, {
                let key = shown.key.clone();
                move |screen, window, cx| screen.go_to_section(&key, window, cx)
            });
        // The text starts after the border and the padding.
        let x = spot.x - if spot.is_right { 6. } else { -6. };
        if spot.is_right {
            name.left(px(x)).max_w(px(room.width - x)).items_start().into_any_element()
        } else {
            name.right(px(room.width - x)).max_w(px(x)).items_end().into_any_element()
        }
    }

    /// Where the ring goes in this window.
    fn goal(&self, window: &Window) -> Camera {
        self.room(window).camera(self.ring.level)
    }

    fn hit(&self, at: Point<Pixels>, window: &Window, cx: &Context<Self>) -> Option<Hit> {
        let now = cx.background_executor().now();
        let (x, y) = (f32::from(at.x), f32::from(at.y) - TITLE);
        self.ring.hit(x, y, self.ring.camera(self.goal(window), now), now)
    }

    fn on_stage_move(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        let hit = self.hit(event.position, window, cx);
        let was = self.over_ring.replace((event.position, hit.clone())).and_then(|(_, hit)| hit);
        // The note next to the pointer follows it. Where there is nothing, nothing has to be drawn.
        if hit.is_some() || was.is_some() {
            self.pointed(cx);
        }
    }

    fn on_stage_click(&mut self, event: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let click = match event {
            ClickEvent::Mouse(click) => click,
            ClickEvent::Keyboard(_) => {
                if let Some(item) = self.cursor_item() {
                    self.go_to_item(&self.shown.items[item].id.clone(), window, cx);
                }
                return;
            }
            ClickEvent::Touch(_) => return,
        };
        // Going somewhere else in between has ended the press.
        let Some(pressed) = self.pressed.take() else { return };
        // What the first click of a double click opened isn't what the second one was meant for.
        if event.click_count() > 1 || self.hit(click.up.position, window, cx) != pressed {
            return;
        }
        match pressed {
            Some(Hit::Part(part)) => self.toggle_part(&part, cx),
            Some(Hit::Slice(id)) if self.ring.level == Level::Disk => self.go_to_section(&id.section, window, cx),
            Some(Hit::Bubble(id) | Hit::Slice(id)) => self.go_to_item(&id, window, cx),
            Some(Hit::Opened) => self.go_back(window, cx),
            // Next to everything.
            None if !self.ring.travels(cx.background_executor().now()) => self.go_back(window, cx),
            None => {}
        }
    }

    fn on_stage_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        if event.keystroke.modifiers.modified() {
            return;
        }
        let there: Vec<usize> = self.bubbles().collect();
        let Some(&first) = there.first() else { return };
        let at = self.cursor_item().and_then(|cursor| there.iter().position(|&item| item == cursor));
        let next = match (key, at) {
            ("right" | "down" | "left" | "up" | "pageup" | "pagedown", None) => first,
            ("right" | "down", Some(at)) => there[(at + 1) % there.len()],
            ("left" | "up", Some(at)) => there[(at + there.len() - 1) % there.len()],
            // From one kind to the next.
            ("pagedown", Some(at)) => {
                let section = self.shown.items[there[at]].section;
                there[at..].iter().copied().find(|&item| self.shown.items[item].section > section).unwrap_or(first)
            }
            ("pageup", Some(at)) => {
                let section = self.shown.items[there[at]].section;
                let before = there[..at].iter().rev().find(|&&item| self.shown.items[item].section < section);
                let section = before.map_or(section, |&item| self.shown.items[item].section);
                self.shown.sections[section].items.start
            }
            ("home", _) => first,
            ("end", _) => there[there.len() - 1],
            _ => return,
        };
        self.cursor = Some(self.shown.items[next].id.clone());
        cx.notify();
        cx.stop_propagation();
    }

    /// The note next to the pointer or the keyboard, for what has no room for a label.
    pub(crate) fn tip(&self, theme: &Theme, window: &Window, cx: &Context<Self>) -> Option<AnyElement> {
        if !self.has_stage() {
            return None;
        }
        let goal = self.goal(window);
        let (hit, x, y) = match &self.over_ring {
            Some((at, Some(hit))) => (hit.clone(), f32::from(at.x) + 16., f32::from(at.y) + 18.),
            _ => {
                let item = self.cursor(window).filter(|_| !self.ring.travels(cx.background_executor().now()))?;
                let circle = self.ring.goal(item)?;
                let below = goal.y + (circle.y + circle.r) * goal.r + TITLE;
                (Hit::Bubble(self.shown.items[item].id.clone()), goal.x + circle.x * goal.r + 8., below + 8.)
            }
        };
        // The same words as in a row of the list, for the eyes and for screen readers.
        let (name, lines, says) = match &hit {
            Hit::Bubble(id) | Hit::Slice(id) => {
                let item = self.shown.item(id)?;
                let about: Vec<_> = [text::size(item.size)].into_iter().chain(item.about()).collect();
                let (mut lines, mut says) = (vec![about.join(", ")], item.says());
                let section = self.shown.section_of(item);
                if matches!(hit, Hit::Slice(_)) && self.ring.level == Level::Disk && section.is_kind() {
                    let hint = format!("Click to look inside {}", section.name);
                    says = format!("{says}. {hint}");
                    lines.push(hint);
                }
                (item.name.clone(), lines, says)
            }
            Hit::Opened => return None,
            Hit::Part(key) => {
                let (_, item) = self.opened()?;
                let part = item.parts().iter().find(|part| part.key == *key)?;
                let known = crate::pages::what_is_known(&self.shown, part).map(|known| known.to_string());
                let name = text::name(&part.name);
                let lines: Vec<_> = part.size.map(text::size).into_iter().chain(known).collect();
                let says: Vec<_> = [name.to_string()].into_iter().chain(lines.iter().cloned()).collect();
                (name, lines, says.join(", "))
            }
        };
        let size = window.viewport_size();
        let (width, height) = (f32::from(size.width), f32::from(size.height));
        const WIDE: f32 = 280.;
        // Near an edge it goes to the other side.
        let left = x.min(width - WIDE - 8.).max(8.);
        let tip = widgets::told("tip", Role::Tooltip, says).absolute().left(px(left)).max_w(px(WIDE));
        let tip = if y > height - 90. { tip.bottom(px(height - y + 30.)) } else { tip.top(px(y)) };
        Some(
            tip.px(px(10.))
                .py(px(6.))
                .rounded(px(8.))
                .bg(theme.ink)
                .text_color(theme.ground)
                .text_size(px(14.))
                .child(div().font_weight(FontWeight::BOLD).line_clamp(4).text_ellipsis().child(name))
                .children(lines.into_iter().map(|line| div().line_clamp(4).text_ellipsis().child(line)))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    const LASTS: Duration = Duration::from_millis(100);

    #[test]
    fn labels_never_jump_when_the_ring_turns_around() {
        let start = Instant::now();
        for progress in [10, 40, 60, 90, 100] {
            let mut labels = Labels::default();
            labels.fade(start);
            labels.turn(HashMap::new(), Glide::new(0., 1., start, LASTS));
            let turns = start + LASTS * progress / 100;
            labels.fade(turns);
            let seen = labels.drawn.alpha;
            labels.turn(HashMap::new(), Glide::new(0., 1., turns, LASTS));
            labels.fade(turns);
            assert_eq!((labels.drawn.is_before, labels.drawn.alpha), (true, seen), "after {progress}% of the way");
        }
    }

    #[test]
    fn only_labels_that_newer_data_brings_wait_for_their_bubble() {
        struct Square;
        impl Measure for Square {
            fn bold(&self, text: &str) -> f32 {
                text.len() as f32
            }

            fn regular(&self, text: &str) -> f32 {
                text.len() as f32
            }
        }
        let labels = |keys: &[&'static str]| -> HashMap<UnitId, Label> {
            let id = |unit: &&'static str| UnitId { section: "s".into(), unit: (*unit).into() };
            let label = Label::fit(100., "a", "1", None, &Square);
            keys.iter().map(id).zip(std::iter::repeat(label).flatten()).collect()
        };
        let waiting = |labels: &Labels| -> Vec<String> { labels.fresh.iter().map(|id| id.unit.to_string()).collect() };
        let start = Instant::now();
        let mut all = Labels::default();
        all.turn(labels(&["a", "b"]), Glide::new(0., 1., start, LASTS));
        all.fade(start + LASTS / 2);
        all.follow(labels(&["a", "b"]));
        assert_eq!(waiting(&all).len(), 2, "they are still on their way");
        all.arrive();
        all.follow(labels(&["a", "b", "c"]));
        assert_eq!(waiting(&all), ["c"]);
    }

    #[test]
    fn names_and_labels_are_there_when_nothing_moves() {
        let mut labels = Labels::default();
        labels.fade(Instant::now());
        assert_eq!(labels.drawn, Drawn { is_before: false, alpha: 1., names: 1. });
    }
}
