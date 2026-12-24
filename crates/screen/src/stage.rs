//! The part of the window with the ring, and what the pointer and the keyboard do on it.

use std::{cell::RefCell, collections::HashMap, f32::consts::TAU, rc::Rc, time::Instant};

use gpui_kit::{
    AccessibleAction, AnyElement, ClickEvent, Context, FontWeight, Hsla, IntoElement, KeyDownEvent, MouseMoveEvent,
    Pixels, Point, Role, SharedString, TestSupportExt as _, Window, canvas, div, prelude::*, px,
};

use crate::{
    around::{self, Spot},
    label::{Label, Measure},
    paint::{Ball, Band, Caption, Fill, Picture, shape},
    ring::{Camera, Hit, Level, Slice, Span, ease},
    rows::Go,
    screen::{Screen, TITLE},
    shown::Shown,
    text,
    theme::{Theme, fade, narrow, sans},
    widgets,
};

/// How the window is divided below the title.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Room {
    /// The size of the stage.
    pub width: f32,
    pub height: f32,
    pub panel: Panel,
    /// The space at the bottom of the stage that the ring and its names leave free.
    pub below: f32,
}

/// The height of the note about the scan, which is at the bottom of the first screen.
pub(crate) const NOTE: f32 = 30.;
/// The height of the space for something that happened by itself.
pub(crate) const NOTICE: f32 = 54.;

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
                let panel = height * 0.665;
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
    now: HashMap<usize, Label>,
    /// The labels from before the ring started to move.
    before: HashMap<usize, Label>,
    widths: RefCell<HashMap<(String, bool), f32>>,
}

/// What labels were fitted for.
#[derive(Clone)]
struct Fitted {
    shown: Rc<Shown>,
    level: Level,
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
        let goal = room.camera(self.ring.level);
        let camera = self.ring.camera(goal, now);
        self.drawn = Some(camera);
        self.fit_labels(goal.r, window);

        let picture = self.picture(theme, camera, window, now);
        let captions = self.captions(theme, camera, now);
        let bubbles = self.bubble_elements(camera, now, cx);
        let around = self.around(theme, room, camera, now, cx);
        let can_click = self.hot.is_some();
        let is_open = self.state.open().is_some();

        let ring = div()
            .id("ring")
            .role(Role::Group)
            .aria_label(format!("What takes the space on {}", self.shown.disk.name))
            .aria_description("Arrow keys move from bubble to bubble. Enter opens one.")
            .test_support()
            .track_focus(&self.ring_focus)
            .absolute()
            .inset_0()
            .when(can_click, |ring| ring.cursor_pointer())
            .on_mouse_move(cx.listener(Self::on_stage_move))
            .on_hover(cx.listener(|screen, is_inside: &bool, _, cx| {
                if !is_inside {
                    screen.pointer = None;
                    screen.point_at(None, cx);
                }
            }))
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
            .w(px(room.width))
            .h(px(room.height))
            .overflow_hidden()
            .child(ring)
            .children(around)
            .children(self.notice(theme).filter(|_| !is_open).map(|notice| {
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
        let same_place = old.is_some_and(|old| Rc::ptr_eq(&old.shown, shown) && old.level == level);
        if same_place && old.is_some_and(|old| old.radius == radius && old.third == third) {
            return;
        }

        let fonts = Fonts { window, widths: &self.labels.widths };
        let fit = |item: usize| {
            let unit = &shown.items[item];
            let line = if level == Level::Item(item) { third.as_deref() } else { None };
            let line = line.or(unit.line.as_deref());
            let radius = self.ring.goal(item)?.r * radius;
            Label::fit(radius, &unit.name, &text::size(unit.size), line, &fonts).map(|label| (item, label))
        };
        let labels = (0..shown.items.len()).filter_map(fit).collect();
        if !same_place {
            // The numbers of the bubbles only mean the same as long as the data does.
            let same_data = old.is_some_and(|old| Rc::ptr_eq(&old.shown, shown));
            self.labels.before = if same_data { std::mem::take(&mut self.labels.now) } else { HashMap::new() };
        }
        self.labels.now = labels;
        self.labels.fitted = Some(Fitted { shown: self.shown.clone(), level, radius, third });
    }

    /// Labels fade out at their old size and then in at their new one.
    fn captions(&self, theme: &Theme, camera: Camera, now: Instant) -> Vec<Caption> {
        let progress = self.ring.progress(now);
        let (labels, alpha) = match progress {
            ..0.5 => (&self.labels.before, 1. - 2. * progress),
            _ => (&self.labels.now, 2. * progress - 1.),
        };
        let captions = labels.iter().map(|(&item, label)| {
            let circle = self.ring.circle(item, now);
            Caption {
                x: camera.x + circle.x * camera.r,
                y: camera.y + circle.y * camera.r,
                label: label.clone(),
                color: fade(theme.shades(self.shown.section_of(item).hue).on, alpha),
            }
        });
        captions.collect()
    }

    fn picture(&self, theme: &Theme, camera: Camera, window: &Window, now: Instant) -> Picture {
        let open = self.state.open();
        let band = |slice: &Slice| {
            let hue = self.shown.section_of(slice.item).hue;
            let part = slice.part.as_ref();
            Band {
                span: slice.span,
                fill: Fill::new(theme.shades(hue), part.map(|part| (part.group, part.tone)), hue.is_none(), theme),
                pop: part.map_or(0., |part| part.pop),
                is_selected: part.is_some_and(|part| open.is_some_and(|open| open.selected.contains(&part.key))),
            }
        };
        let pointed = match self.hot {
            Some(Hit::Bubble(item) | Hit::Slice(item)) => Some(item),
            _ => None,
        };
        let cursor = self.cursor(window);
        let slices = self.ring.slices(now);
        let lifted = pointed.or(cursor).and_then(|item| slices.iter().find(|slice| slice.item == item)).map(band);

        let balls = (0..self.shown.items.len()).filter_map(|item| {
            let circle = Some(self.ring.circle(item, now)).filter(|circle| circle.r > 0.)?;
            let hue = self.shown.section_of(item).hue;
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

    /// The bubble the keyboard is on, if it shows.
    fn cursor(&self, window: &Window) -> Option<usize> {
        let has_keyboard = self.ring_focus.is_focused(window) && window.last_input_was_keyboard();
        self.cursor_item().filter(|_| has_keyboard && self.state.open().is_none())
    }

    fn cursor_item(&self) -> Option<usize> {
        let item = self.cursor.as_ref().and_then(|id| self.shown.find(id));
        item.filter(|&item| self.ring.goal(item).is_some())
    }

    /// One element for each bubble. It is invisible, and gives the bubble a name and a place for screen readers.
    fn bubble_elements(&self, camera: Camera, now: Instant, cx: &Context<Self>) -> Vec<AnyElement> {
        if self.state.open().is_some() {
            return Vec::new();
        }
        let cursor = self.cursor_item();
        let screen = cx.weak_entity();
        let bubbles = (0..self.shown.items.len()).filter(|&item| self.ring.goal(item).is_some()).map(|item| {
            let circle = self.ring.circle(item, now);
            let r = circle.r * camera.r;
            let screen = screen.clone();
            div()
                .id(self.shown.items[item].element.clone())
                .role(Role::Button)
                .aria_label(self.says(item))
                .when(cursor == Some(item), |bubble| bubble.aria_active_descendant())
                .on_a11y_action(AccessibleAction::Click, move |_, window, cx| {
                    let _ = screen.update(cx, |screen, cx| screen.go_to_item(item, window, cx));
                })
                .test_support()
                .absolute()
                .left(px(camera.x + circle.x * camera.r - r))
                .top(px(camera.y + circle.y * camera.r - r))
                .size(px(2. * r))
                .into_any_element()
        });
        bubbles.collect()
    }

    /// A unit in a few captions, such as "atlas, 28.6 GB, 3.6 GB suggested".
    pub(crate) fn says(&self, item: usize) -> SharedString {
        let item = &self.shown.items[item];
        let line = item.line.as_ref().map_or_else(String::new, |line| format!(", {line}"));
        format!("{}, {}{line}", item.name, text::size(item.size)).into()
    }

    /// The names of the sections next to their slices, and the free space.
    fn around(
        &self,
        theme: &Theme,
        room: Room,
        camera: Camera,
        now: Instant,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        if self.ring.level != Level::Disk || self.state.open().is_some() {
            return Vec::new();
        }
        let shown = &self.shown;
        let angle = |bytes: u64| (bytes as f64 / shown.total.max(1) as f64) as f32 * TAU;
        let mut before = 0;
        let sections = shown.sections.iter().enumerate().filter_map(|(at, section)| {
            let start = before;
            before += section.size;
            (section.size > 0).then(|| (at, Span { start: angle(start), end: angle(before) }))
        });
        let (sections, spans): (Vec<_>, Vec<_>) = sections.unzip();
        let free = shown.free_share();
        let inside = around::free_inside(free);
        let spots = around::spots(&spans, camera, room.height - room.below, inside.is_none());

        let alpha = ease(((self.ring.progress(now) - 0.6) / 0.4).clamp(0., 1.));
        let mut around: Vec<_> = sections
            .into_iter()
            .zip(spots)
            .map(|(section, spot)| self.section_name(theme, room, section, spot, alpha, cx))
            .collect();
        around.push(match inside {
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
        });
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
        let name = widgets::button(("section", section), format!("{}, {size}", shown.name), theme)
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
            .on_click(cx.listener(move |screen, event: &ClickEvent, window, cx| {
                if event.click_count() == 1 {
                    screen.go_to_section(section, window, cx);
                }
            }));
        // The text starts after the border and the padding.
        let x = spot.x - if spot.is_right { 6. } else { -6. };
        if spot.is_right {
            name.left(px(x)).max_w(px(room.width - x)).items_start().into_any_element()
        } else {
            name.right(px(room.width - x)).max_w(px(x)).items_end().into_any_element()
        }
    }

    fn camera(&self, window: &Window, cx: &Context<Self>) -> Camera {
        let goal = self.room(window).camera(self.ring.level);
        self.ring.camera(goal, cx.background_executor().now())
    }

    fn hit(&self, at: Point<Pixels>, window: &Window, cx: &Context<Self>) -> Option<Hit> {
        let (x, y) = (f32::from(at.x), f32::from(at.y) - TITLE);
        self.ring.hit(x, y, self.camera(window, cx), cx.background_executor().now())
    }

    fn on_stage_move(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.pointer = Some(event.position);
        let hit = self.hit(event.position, window, cx);
        if hit.is_some() {
            // The note next to the pointer follows it.
            cx.notify();
        }
        self.point_at(hit, cx);
    }

    fn on_stage_click(&mut self, event: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ClickEvent::Mouse(click) = event else {
            if let Some(item) = self.cursor_item().filter(|_| self.state.open().is_none()) {
                self.go_to_item(item, window, cx);
            }
            return;
        };
        let hit = self.hit(click.up.position, window, cx);
        if hit != self.hit(click.down.position, window, cx) {
            return;
        }
        // What the first click of a double click opened isn't what the second one was meant for.
        let is_first = event.click_count() == 1;
        match hit {
            Some(Hit::Part(part)) => self.toggle_part(&part, window, cx),
            Some(Hit::Bubble(item)) if is_first => self.go_to_item(item, window, cx),
            Some(Hit::Slice(item)) if is_first => match self.ring.level {
                Level::Disk => self.go_to_section(self.shown.items[item].section, window, cx),
                _ => self.go_to_item(item, window, cx),
            },
            None if is_first && !self.ring.travels(cx.background_executor().now()) => self.go_back(window, cx),
            _ => {}
        }
    }

    fn on_stage_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        if event.keystroke.modifiers.modified() || self.state.open().is_some() {
            return;
        }
        let there: Vec<usize> = (0..self.shown.items.len()).filter(|&item| self.ring.goal(item).is_some()).collect();
        let Some(&first) = there.first() else { return };
        let at = self.cursor_item().and_then(|cursor| there.iter().position(|&item| item == cursor));
        let next = match (key, at) {
            ("right" | "down" | "left" | "up" | "home" | "pageup" | "pagedown", None) => first,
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
            ("home" | "end", _) => there[Go::from_key(key).map_or(0, |go| go.from(0, there.len(), 1))],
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
        let goal = self.room(window).camera(self.ring.level);
        let (hit, x, y) = match (&self.hot, self.pointer) {
            (Some(hit), Some(at)) => (hit.clone(), f32::from(at.x) + 16., f32::from(at.y) + 18.),
            _ => {
                let item = self.cursor(window).filter(|_| !self.ring.travels(cx.background_executor().now()))?;
                let circle = self.ring.goal(item)?;
                let below = goal.y + (circle.y + circle.r) * goal.r + TITLE;
                (Hit::Bubble(item), goal.x + circle.x * goal.r + 8., below + 8.)
            }
        };
        let (name, about) = match &hit {
            Hit::Bubble(item) | Hit::Slice(item) => {
                let unit = &self.shown.items[*item];
                let mut about = vec![text::size(unit.size)];
                about.extend(unit.line.iter().map(ToString::to_string));
                if matches!(hit, Hit::Slice(_)) && self.ring.level == Level::Disk {
                    about.push(format!("Click to look inside {}", self.shown.section_of(*item).name));
                }
                (unit.name.clone(), about)
            }
            Hit::Part(key) => {
                let part = self.state.open()?.parts(&self.shown).iter().find(|part| part.key == *key)?;
                let known = crate::pages::what_is_known(&self.shown, part);
                let about = part.size.map(text::size).into_iter().chain(known.iter().map(ToString::to_string));
                (text::name(&part.name), about.collect())
            }
        };
        let size = window.viewport_size();
        let (width, height) = (f32::from(size.width), f32::from(size.height));
        const WIDE: f32 = 280.;
        // Near an edge it goes to the other side.
        let left = x.min(width - WIDE - 8.).max(8.);
        let about = about.join(". ");
        let tip = div()
            .id("tip")
            .role(Role::Tooltip)
            .aria_label(format!("{name}. {about}"))
            .test_support()
            .absolute()
            .left(px(left))
            .max_w(px(WIDE));
        let tip = if y > height - 90. { tip.bottom(px(height - y + 30.)) } else { tip.top(px(y)) };
        Some(
            tip.px(px(10.))
                .py(px(6.))
                .rounded(px(8.))
                .bg(theme.ink)
                .text_color(theme.ground)
                .text_size(px(14.))
                .child(div().font_weight(FontWeight::BOLD).line_clamp(4).text_ellipsis().child(name))
                .child(div().line_clamp(4).text_ellipsis().child(about))
                .into_any_element(),
        )
    }
}
