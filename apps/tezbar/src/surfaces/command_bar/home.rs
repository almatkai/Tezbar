//! The launcher on Liquid Glass: one sheet, and controls that float on it as drops. The search
//! field and the capsule of the modes above, what is pinned below them, and at the foot whatever
//! runs, the main action and the menu of all the others.
use super::*;
use presentation::RowAction;
use std::f32::consts::TAU;
use tezbar_ui::liquid::{self, Skin, drop, liquid};
use tezbar_ui::plate;
use tezbar_ui::tokens::{GLASS_EDGE as EDGE, GLASS_FOOTER as FOOT, GLASS_HEADER as BAR, Tokens};

/// Of the capsule with all the modes, and of one mode in it.
const MODES: f32 = 184.;
const STEP: f32 = 44.;
const GAP: f32 = 10.;
const MENU: f32 = 268.;
const LINE: f32 = 36.;
/// Of the button that the menu flows out of.
const MORE: f32 = 128.;
/// Above the pinned ones; the header has left some room of its own.
const ABOVE: f32 = 2.;
/// The height of their names.
const NAME: f32 = 15.;
/// Of a pinned one with its name beside it, and between two of them.
const PILL: f32 = 36.;
const APART: f32 = 8.;

/// A value on a spring. It can be sent elsewhere at any moment and keeps its speed.
#[derive(Clone, Copy)]
struct Moved {
    at: SpringState,
    to: f32,
    by: SpringConfig,
}
/// `response` and `damping` as SwiftUI counts them.
fn spring(response: f32, damping: f32) -> SpringConfig {
    let speed = TAU / response;
    SpringConfig {
        stiffness: speed * speed,
        damping: 2. * damping * speed,
        mass: 1.,
    }
}
impl Moved {
    fn at(x: f32) -> Self {
        Self {
            at: SpringState {
                position: x,
                velocity: 0.,
            },
            to: x,
            by: spring(0.4, 1.),
        }
    }
    fn go(&mut self, to: f32, by: SpringConfig) {
        if self.to != to {
            (self.to, self.by) = (to, by);
        }
    }
    fn x(&self) -> f32 {
        self.at.position
    }
    /// Without `dt` it is put where it belongs. Tells whether it still moves.
    fn step(&mut self, dt: Option<f32>) -> bool {
        let Some(dt) = dt else {
            *self = Self {
                by: self.by,
                ..Self::at(self.to)
            };
            return false;
        };
        self.at = self.by.step(self.at, self.to, dt);
        let rest = self.by.is_settled(self.at, self.to, 0.002);
        if rest {
            self.at = Self::at(self.to).at;
        }
        !rest
    }
}
fn mix(a: f32, b: f32, x: f32) -> f32 {
    a + (b - a) * x
}
/// How far `x` is on the way from `from` to `to`, 0 to 1.
fn part(x: f32, from: f32, to: f32) -> f32 {
    ((x - from) / (to - from)).clamp(0., 1.)
}

/// The pinned ones share one line: the more there are, the smaller they get. Up to five of them
/// have room for a name like "Convert Color".
const ROOMY: usize = 5;
fn cell(width: f32, count: usize) -> f32 {
    width / count.max(ROOMY) as f32
}
fn tile(cell: f32) -> f32 {
    (cell * 0.47).clamp(26., 32.)
}
/// How much of their names there is room for.
fn named(cell: f32) -> f32 {
    part(cell, 62., 72.)
}
/// Whether each is a drop of glass with its name beside the icon. More of them than that stand
/// closer, with the names below.
fn beside(cell: f32) -> bool {
    cell >= 110.
}
/// The list below begins a `GLASS_GAP` early, to touch the field when nothing is pinned. That much
/// is left free, or its rows would roll away over the names.
fn rail(cell: f32, pill: f32) -> f32 {
    let below = tile(cell) + mix(4., 3. + NAME, named(cell));
    ABOVE + mix(below, PILL + 6., pill) + tokens::GLASS_GAP
}
/// Under an icon there is room for a word or two.
fn short(title: &str) -> &str {
    match title {
        "Release Notes" => "Releases",
        "Clipboard History" => "Clipboard",
        "Open Vault" => "Vault",
        "Hide Desktop Icons" | "Toggle Desktop Icons" => "Desktop",
        "Network Info" => "Network",
        "Emoji Picker" => "Emoji",
        "Extension Store" => "Store",
        "System Monitor" => "Monitor",
        "Quick Notes" => "Notes",
        _ => title,
    }
}

struct Pinned {
    row: Row,
    /// The place in the line, in cells.
    slot: Moved,
    there: Moved,
}
/// Where the main screen is heading.
#[derive(Clone, Copy)]
pub(super) struct Aim {
    /// There is something in the field to be cleared.
    pub typed: bool,
    /// The pinned ones are in sight.
    pub pins: bool,
    /// The room for them, in points, within the line around the sheet.
    pub width: f32,
}
pub(super) struct Home {
    /// The modes run together into one drop, and the field takes the room.
    typed: Moved,
    pins: Moved,
    cell: Moved,
    /// How far they are drops of glass: 1 with the names beside the icons, 0 with them below.
    pill: Moved,
    menu: Moved,
    /// What the menu said, while it flows back into its button.
    said: Option<(Row, usize)>,
    line: Vec<Pinned>,
    last: Option<Instant>,
    fresh: bool,
    /// ⌥ is held: every pinned one shows its key.
    pub(super) keys: bool,
}
impl Default for Home {
    fn default() -> Self {
        Self {
            typed: Moved::at(0.),
            pins: Moved::at(0.),
            cell: Moved::at(0.),
            pill: Moved::at(1.),
            menu: Moved::at(0.),
            said: None,
            line: Vec::new(),
            last: None,
            fresh: true,
            keys: false,
        }
    }
}
impl Home {
    /// The window has just been opened: everything is where it belongs.
    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }
    /// Lines the pinned ones up in this order. A new one pops in, the others make room or close up.
    fn line_up(&mut self, order: &[Row]) {
        let (soft, pop) = (spring(0.42, 0.78), spring(0.40, 0.66));
        for (i, row) in order.iter().enumerate() {
            match self.line.iter_mut().find(|pin| pin.row.id == row.id) {
                Some(pin) => {
                    pin.row = row.clone();
                    pin.slot.go(i as f32, soft);
                    pin.there.go(1., pop);
                }
                None => {
                    let mut pin = Pinned {
                        row: row.clone(),
                        slot: Moved::at(i as f32),
                        there: Moved::at(0.),
                    };
                    pin.there.go(1., pop);
                    self.line.push(pin);
                }
            }
        }
        for pin in &mut self.line {
            if !order.iter().any(|row| row.id == pin.row.id) {
                pin.there.go(0., spring(0.24, 1.));
            }
        }
    }
    /// Tells whether anything still moves.
    fn step(
        &mut self,
        aim: Aim,
        order: &[Row],
        menu: Option<&(Row, usize)>,
        still: bool,
        now: Instant,
    ) -> bool {
        let flag = |on: bool| if on { 1. } else { 0. };
        self.typed.go(flag(aim.typed), spring(0.46, 0.76));
        self.pins.go(flag(aim.pins), spring(0.44, 0.86));
        self.line_up(order);
        let to = cell(aim.width, order.len());
        if self.cell.to != to && self.line.len() == order.len() && self.line.iter().all(|p| p.there.to == p.there.x()) {
            // The window is being resized: they keep to its edges.
            self.cell = Moved::at(to);
            self.pill = Moved::at(flag(beside(to)));
        }
        self.cell.go(to, spring(0.42, 0.78));
        self.pill.go(flag(beside(to)), spring(0.42, 1.));
        if menu.is_some() {
            self.said = menu.cloned();
        }
        self.menu.go(
            flag(menu.is_some()),
            if menu.is_some() {
                spring(0.32, 0.76)
            } else {
                spring(0.28, 1.)
            },
        );
        let dt = self
            .last
            .map_or(1. / 120., |last| (now - last).as_secs_f32())
            .min(1. / 30.);
        let dt = (!still && !std::mem::take(&mut self.fresh)).then_some(dt);
        let mut moving = false;
        for value in [
            &mut self.typed,
            &mut self.pins,
            &mut self.cell,
            &mut self.pill,
            &mut self.menu,
        ] {
            moving |= value.step(dt);
        }
        for pin in &mut self.line {
            moving |= pin.slot.step(dt) | pin.there.step(dt);
        }
        self.line.retain(|pin| pin.there.to > 0. || pin.there.x() > 0.02);
        if self.menu.to == 0. && self.menu.x() < 0.02 {
            self.said = None;
        }
        self.last = moving.then_some(now);
        moving
    }
}

/// A line of the menu.
pub(super) struct Choice {
    pub label: SharedString,
    pub keys: String,
    glyph: &'static str,
    pub action: RowAction,
}
fn choice(
    glyph: &'static str,
    label: &'static str,
    keys: impl Into<String>,
    action: RowAction,
) -> Choice {
    Choice {
        label: label.into(),
        keys: keys.into(),
        glyph,
        action,
    }
}
/// Stands for no row at all in the menu: what is said about the query needs none.
fn nothing() -> Row {
    Row::command("", "")
}

impl Launcher {
    pub(super) fn mode(&self) -> Mode {
        launcher::input_mode(&self.model.input, self.model.terminal_mode).mode
    }
    /// What the menu offers. Classic names only what can be done with the row; on glass the menu
    /// also stands in for the hints of the footer.
    pub(super) fn actions(&self, row: &Row) -> Vec<Choice> {
        let mode = self.mode();
        let sessions = matches!(mode, Mode::Terminal | Mode::Ai);
        let mut all: Vec<_> = presentation::menu(row)
            .into_iter()
            .map(|(label, action)| {
                let (glyph, label, keys) = match &action {
                    _ if !self.on_glass => ("", label, String::new()),
                    RowAction::Open => ("open", label, "↵".into()),
                    RowAction::Arguments => ("edit", "Run with arguments", "⇧↵".into()),
                    RowAction::Reveal => ("folder-downloads", label, String::new()),
                    RowAction::Copy => ("copy-path", label, String::new()),
                    RowAction::Paste => ("clipboard", label, String::new()),
                    RowAction::QuickLook => ("file", label, String::new()),
                    RowAction::DeleteTimer => ("trash", label, String::new()),
                    RowAction::Pin => {
                        let pinned = self.state.pins.iter().any(|pin| pin.id == row.id);
                        let label = if pinned { "Unpin" } else { "Pin to the top" };
                        ("pin", label, view::chord("P"))
                    }
                    RowAction::Key(_) | RowAction::TerminalSettings => ("", label, String::new()),
                };
                choice(glyph, label, keys, action)
            })
            .collect();
        if !self.on_glass {
            return all;
        }
        if row.title.is_empty() {
            all.clear();
        }
        let key = |glyph, label, shown: &str, key| {
            choice(glyph, label, view::chord(shown), RowAction::Key(key))
        };
        if sessions {
            all.retain(|line| !matches!(line.action, RowAction::Pin));
        }
        match mode {
            Mode::Terminal => {
                if !all.is_empty() {
                    all.push(key("pin", "Pin / Unpin", "P", "secondary-p"));
                    all.push(key("quit", "Stop", "X", "secondary-x"));
                    all.push(key("trash", "Delete", "D", "secondary-d"));
                }
                all.push(choice(
                    "settings",
                    "Terminal settings",
                    "",
                    RowAction::TerminalSettings,
                ));
            }
            Mode::Ai => {
                all.push(key("edit", "New chat", "N", "secondary-n"));
                all.push(key("display", "Attach screen", "⇧S", "secondary-shift-s"));
                all.push(key("settings", "Providers", ",", "secondary-,"));
            }
            Mode::Path => all.push(key("open", "Open this path", "↵", "secondary-enter")),
            Mode::Basic | Mode::Deep => {
                if self.generated_password().is_some() {
                    all.push(key("key", "Save to Vault", "S", "secondary-s"));
                }
                if !self.typed_query().is_empty() {
                    all.push(key("notes", "Save as a note", "N", "secondary-n"));
                    if mode == Mode::Basic {
                        all.push(key("layers", "Deep Search", "↵", "secondary-enter"));
                    }
                }
            }
            Mode::Applications => {}
        }
        all
    }
    pub(super) fn typed_query(&self) -> String {
        let input = launcher::input_mode(&self.model.input, self.model.terminal_mode);
        match input.mode {
            Mode::Ai => input.ai_task,
            Mode::Terminal => self.model.input.trim_start_matches('>').trim().into(),
            _ => input.query,
        }
    }
    /// The same as typing the sign of the mode in front of what is there.
    pub(super) fn switch_mode(&mut self, mode: Mode, w: &mut Window, cx: &mut Context<Self>) {
        self.input.focus_handle(cx).focus(w, cx);
        if self.mode() == mode && !self.terminal_settings {
            return;
        }
        let query = self.typed_query();
        let sign = match mode {
            Mode::Deep => "!",
            Mode::Terminal => ">",
            Mode::Ai => " ",
            _ => "",
        };
        if self.model.terminal_mode || self.terminal_settings {
            self.return_home(w, cx);
        }
        self.edit(&format!("{sign}{query}"), w, cx);
    }
    /// Tab in an empty field goes from mode to mode.
    pub(super) fn cycle_mode(&mut self, back: bool, w: &mut Window, cx: &mut Context<Self>) -> bool {
        const RING: [Mode; 4] = [Mode::Basic, Mode::Deep, Mode::Terminal, Mode::Ai];
        let at = RING.iter().position(|mode| *mode == self.mode());
        let Some(at) = at.filter(|_| {
            self.on_glass
                && self.typed_query().is_empty()
                && !self.answer_active
                && self.input.focus_handle(cx).is_focused(w)
        }) else {
            return false;
        };
        let next = (at + if back { 3 } else { 1 }) % 4;
        self.switch_mode(RING[next], w, cx);
        true
    }
    /// Whether there is anything for the ✕ to take away.
    fn clearable(&self, cx: &App) -> bool {
        self.form.is_some()
            || self.model_menu
            || self.terminal_settings
            || !self.input.read(cx).content.is_empty()
    }
    /// The ✕: empties the field but stays in its mode, or closes what lies in place of the results.
    fn clear(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.input.focus_handle(cx).focus(w, cx);
        if self.form.is_some() || self.model_menu || self.terminal_settings {
            if let Some(form) = &mut self.form {
                form.args.values.iter_mut().for_each(String::clear);
            }
            self.key(&key("escape"), w, cx);
            return;
        }
        let sign = match self.mode() {
            Mode::Deep => "!",
            Mode::Terminal => ">",
            Mode::Ai => " ",
            _ => "",
        };
        self.edit(sign, w, cx);
    }
    pub(super) fn press_key(&mut self, name: &'static str, w: &mut Window, cx: &mut Context<Self>) {
        self.input.focus_handle(cx).focus(w, cx);
        self.key(&key(name), w, cx);
    }
    pub(super) fn open_menu(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let row = self.selected().unwrap_or_else(nothing);
        if self.actions(&row).is_empty() {
            return;
        }
        self.menu = Some((row, 0));
        self.popover_focus.focus(w, cx);
        cx.notify();
    }
    /// Moves the main screen on. Called once a frame, before any part of it is drawn.
    pub(super) fn step_home(&mut self, picking: bool, t: Tokens, w: &mut Window, cx: &App) {
        let dragging = self.drag.as_ref().filter(|drag| drag.active);
        let result = dragging.is_some_and(|drag| matches!(drag.source, DragSource::Result(_)));
        let typed = self.clearable(cx);
        let pins = self.navigation.is_none()
            && !self.answer_active
            && !picking
            && self.form.is_none()
            && (result
                || self.mode() == Mode::Basic && !typed && !self.state.pins.is_empty());
        let mut order: Vec<Row> = self.state.pins.iter().map(presentation::pinned_row).collect();
        // The others already make room for the one that is held.
        if let Some(drag) = dragging {
            let from = order.iter().position(|row| row.id == drag.id);
            match (from, drag.target) {
                (Some(from), Some(to)) => {
                    let row = order.remove(from);
                    order.insert(if from < to { to - 1 } else { to }.min(order.len()), row);
                }
                (Some(from), None) if drag.unpin => {
                    order.remove(from);
                }
                (None, Some(to)) if order.len() < ui_state::MAX_PINS => {
                    if let DragSource::Result(row) = &drag.source {
                        order.insert(to.min(order.len()), row.clone());
                    }
                }
                _ => {}
            }
        }
        let aim = Aim {
            typed,
            pins,
            width: f32::from(w.viewport_size().width) / t.zoom - 2. * (EDGE + 1.),
        };
        let moving = self.home_view.step(
            aim,
            &order,
            self.menu.as_ref(),
            cx.reduce_motion(),
            Instant::now(),
        );
        if moving {
            w.request_animation_frame();
        }
    }
    /// The capsule at the right of the field: a mark flows to the chosen mode. With something in
    /// the field it runs together into a drop that clears it.
    pub(super) fn mode_capsule(&self, mode: &Mode, t: Tokens, cx: &mut Context<Self>) -> Div {
        let typed = self.home_view.typed.x();
        let there = 1. - part(typed, 0., 0.6);
        const NAMES: [(Mode, &str, &str, &str); 4] = [
            (Mode::Basic, "mode-search", "Search", "search"),
            (Mode::Deep, "mode-deep", "Deep Search", "layers"),
            (Mode::Terminal, "mode-terminal", "Terminal", "terminal"),
            (Mode::Ai, "mode-ai", "AI", "ai"),
        ];
        let chosen = NAMES.iter().position(|(m, ..)| m == mode).unwrap_or(0);
        let tabs = NAMES
            .into_iter()
            .enumerate()
            .map(|(i, (mode, id, name, glyph))| {
                let drag = mode.clone();
                div()
                    .id(id)
                    .debug_selector(move || id.into())
                    .role(Role::Tab)
                    .aria_label(name)
                    .aria_selected(i == chosen)
                    .w(px(STEP * t.zoom))
                    .h(px((BAR - 8.) * t.zoom))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .child(
                        svg()
                            .data(icons::glyph(glyph).as_bytes())
                            .size(px(19. * t.zoom))
                            .text_color(if i == chosen { t.link } else { t.text2 }),
                    )
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.switch_mode(mode.clone(), w, cx)
                    }))
                    // The mark can also be drawn along with the pointer.
                    .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, w, cx| {
                        if e.pressed_button == Some(MouseButton::Left)
                            && this.drag.is_none()
                            && this.resize.is_none()
                            && this.mode() != drag
                        {
                            this.switch_mode(drag.clone(), w, cx);
                        }
                    }))
            })
            .collect();
        let modes = div()
            .debug_selector(|| "launcher-mode-chips".into())
            .absolute()
            .top_0()
            .right_0()
            .h_full()
            .w(px(MODES * t.zoom))
            .flex()
            .items_center()
            .justify_center()
            .opacity(there)
            .child(liquid::tabs("mode-tabs", t, 0., Some(chosen), tabs));
        let clear = div()
            .id("clear-query")
            .debug_selector(|| "clear-query".into())
            .role(Role::Button)
            .aria_label("Clear")
            .absolute()
            .top_0()
            .right_0()
            .size(px(BAR * t.zoom))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .opacity(part(typed, 0.4, 1.))
            .active(|d| d.opacity(0.6))
            .child(
                svg()
                    .data(icons::glyph("close").as_bytes())
                    .size(px(17. * mix(0.6, 1., typed.clamp(0., 1.)) * t.zoom))
                    .text_color(t.text1),
            )
            .on_click(cx.listener(|this, _, w, cx| this.clear(w, cx)));
        div()
            .relative()
            .flex_shrink_0()
            .mt(px(EDGE * t.zoom))
            .mr(px(EDGE * t.zoom))
            .h(px(BAR * t.zoom))
            .w(px(mix(MODES, BAR, typed).max(BAR * 0.9) * t.zoom))
            .child(controls::under("modes-body", Skin::field(t), t))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .overflow_hidden()
                    .when(there > 0., |d| d.child(modes))
                    .when(self.home_view.typed.to > 0., |d| d.child(clear)),
            )
    }
    /// The line of what is pinned. It makes room for itself, or is drawn up into the search.
    pub(super) fn pinned_line(&self, t: Tokens, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let home = &self.home_view;
        let there = home.pins.x();
        let result = self
            .drag
            .as_ref()
            .is_some_and(|drag| drag.active && matches!(drag.source, DragSource::Result(_)));
        if home.pins.to == 0. && there < 0.01 {
            return None;
        }
        let (cell, seen) = (home.cell.x(), part(there, 0.3, 1.));
        // The one look goes before the other comes.
        let pill = home.pill.x();
        let (side, shown) = (pill > 0.5, (2. * pill - 1.).abs());
        let (edge, names) = (if side { 22. } else { tile(cell) }, named(cell));
        let held = self.drag.as_ref().filter(|drag| drag.active).map(|d| &d.id);
        let bounds = self.pin_bounds.clone();
        let mut line = div()
            .id("pins")
            .role(Role::Toolbar)
            .aria_label("Pinned commands")
            .relative()
            .flex_shrink_0()
            .mx(px(EDGE * t.zoom))
            .h(px((rail(cell, pill) * there).max(0.) * t.zoom))
            .child(
                canvas(|_, _, _| (), move |b, _, _, _| bounds.set(Some(b)))
                    .absolute()
                    .size_full(),
            )
            .when(home.line.is_empty() && result, |d| {
                d.child(
                    div()
                        .absolute()
                        .top(px(ABOVE * t.zoom))
                        .left_0()
                        .right_0()
                        .h(px(PILL * t.zoom))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(PILL / 2. * t.zoom))
                        .bg(t.panel)
                        .text_size(px(12.5 * t.zoom))
                        .text_color(t.text3)
                        .child("Drop here to pin"),
                )
            });
        for pin in &home.line {
            let index = self.state.pins.iter().position(|p| p.id == pin.row.id);
            let here = pin.there.x().max(0.);
            let alpha = seen * shown * here.min(1.) * if held == Some(&pin.row.id) { 0.25 } else { 1. };
            let size = edge * mix(0.4, 1., here) * mix(0.6, 1., seen);
            let icon = match self.icons.get(&pin.row.id) {
                // Icons of applications bring an empty margin along.
                Some(image) => img(image.clone())
                    .size(px(size * 1.16 * t.zoom))
                    .into_any_element(),
                None => icons::tile(&pin.row, size * t.zoom, t).into_any_element(),
            };
            let key = index.map(|index| ui_state::slot_key(index + 1));
            let mut glass = side.then(|| liquid::body(Skin::glass(t), index.is_some(), 0., t.zoom));
            let end = glass.as_mut().map(|glass| glass.end());
            // Five or six of them fill the line from end to end.
            let (step, wide) = if side {
                let step = cell + APART / self.state.pins.len().max(ROOMY) as f32;
                (step, step - APART)
            } else {
                (cell, cell)
            };
            let body = div()
                .id(SharedString::from(format!("pin-{}", pin.row.id)))
                .absolute()
                .top(px((ABOVE - 40. * (1. - there)) * t.zoom))
                .left(px(pin.slot.x() * step * t.zoom))
                .w(px(wide * t.zoom))
                .flex()
                .items_center()
                .map(|d| {
                    if side {
                        d.h(px(PILL * t.zoom))
                            .justify_center()
                            .gap(px(7. * t.zoom))
                            .pl(px(7. * t.zoom))
                            .pr(px(11. * t.zoom))
                    } else {
                        d.flex_col()
                    }
                })
                .opacity(alpha)
                .children(glass)
                .child(
                    div()
                        .relative()
                        .flex_shrink_0()
                        .size(px(edge * t.zoom))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon)
                        .when_some(key.filter(|_| home.keys), |d, key| {
                            d.child(
                                div()
                                    .absolute()
                                    .right(px(-5. * t.zoom))
                                    .bottom(px(-3. * t.zoom))
                                    .size(px(14. * t.zoom))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded_full()
                                    .bg(t.popover_solid)
                                    .text_color(t.text1)
                                    .text_size(px(9. * t.zoom))
                                    .line_height(px(14. * t.zoom))
                                    .child(key),
                            )
                        }),
                )
                .when(side, |d| {
                    d.child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(13. * t.zoom))
                            .line_height(px(18. * t.zoom))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.text1)
                            .child(short(&pin.row.title).to_owned()),
                    )
                })
                .when(!side && names > 0., |d| {
                    d.child(
                        div()
                            .mt(px(3. * t.zoom))
                            .w_full()
                            .px(px(3. * t.zoom))
                            .text_center()
                            .truncate()
                            .text_size(px(11. * t.zoom))
                            .line_height(px(NAME * t.zoom))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.text2)
                            .opacity(names)
                            .child(short(&pin.row.title).to_owned()),
                    )
                })
                .children(end);
            // One on its way out or in is only a picture.
            line = match index {
                Some(index) => line.child(self.pin_button(body, index, t, cx).cursor_pointer()),
                None => line.child(body),
            };
        }
        Some(line)
    }
    /// Where in the line a pin that is let go here would come, as `reorder_pin` counts.
    pub(super) fn pin_target(&self, at: Point<Pixels>, id: &str) -> Option<usize> {
        let line = self.pin_bounds.get()?;
        let zoom = px(self.zoom);
        // A line that is only just opening is felt as a whole.
        let low = line.bottom().max(line.top() + rail(self.home_view.cell.x(), self.home_view.pill.x()) * zoom);
        if at.y < line.top() - 12. * zoom || at.y > low || at.x < line.left() || at.x > line.right() {
            return None;
        }
        let count = self.state.pins.len();
        let from = self.state.pins.iter().position(|pin| pin.id == id);
        let slot = ((at.x - line.left()) / (self.home_view.cell.x() * zoom)) as usize;
        Some(match from {
            Some(from) if slot > from => (slot + 1).min(count),
            _ => slot.min(count),
        })
    }
    /// The main action in one word.
    fn primary(&self, picking: bool) -> &'static str {
        if self.form.is_some() {
            return "Run";
        }
        if picking {
            return "Use";
        }
        if self.terminal_settings {
            return "Save";
        }
        match self.mode() {
            Mode::Terminal | Mode::Ai if self.model.list_selection_active => "Open",
            Mode::Terminal => "Run",
            Mode::Ai => "Ask",
            _ => match self.selected().map(|row| (row.action, row.category)) {
                Some((Action::CopyText { .. } | Action::CopyAndPasteText { .. }, _)) => "Copy",
                Some((Action::CreateTimer { .. }, _)) => "Start",
                Some((Action::PauseTimer { .. }, _)) => "Pause",
                Some((Action::ResumeTimer { .. }, _)) => "Resume",
                Some((Action::CancelTimer { .. }, _)) => "Delete",
                Some((Action::DismissTimer { .. }, _)) => "Dismiss",
                Some((Action::RunNativeCommand { .. }, _)) => "Run",
                None if !self.typed_query().is_empty() && self.mode() == Mode::Basic => "Ask",
                _ => "Open",
            },
        }
    }
    /// The drops at the foot of the sheet.
    pub(super) fn foot(
        &self,
        status: String,
        picking: bool,
        t: Tokens,
        cx: &mut Context<Self>,
    ) -> Div {
        let failed = self.error.is_some() && !self.ready;
        let label = |d: Stateful<Div>| {
            d.role(Role::Button)
                .flex()
                .flex_shrink_0()
                .items_center()
                .h(px(FOOT * t.zoom))
                .px(px(20. * t.zoom))
                .whitespace_nowrap()
                .text_size(px(14. * t.zoom))
                .font_weight(FontWeight::MEDIUM)
                .cursor_pointer()
        };
        let one = |id: &'static str, skin: Skin, child: AnyElement| {
            liquid(id, skin, 999., 0., t.zoom, vec![drop(true, child)])
        };
        let primary = label(div().id("primary-action"))
            .debug_selector(|| "primary-action".into())
            .aria_label(self.primary(picking))
            .text_color(white())
            .child(self.primary(picking))
            .on_click(cx.listener(|this, _, w, cx| {
                if this.model_menu {
                    this.select_model(this.model_choice, cx);
                } else if this.terminal_settings {
                    this.save_terminal_settings(cx);
                } else {
                    this.input.focus_handle(cx).focus(w, cx);
                    this.enter(false, false, w, cx);
                }
            }));
        let more = label(div().id("more-actions"))
            .debug_selector(|| "more-actions".into())
            .aria_label("Actions")
            .aria_expanded(self.menu.is_some())
            .w(px(MORE * t.zoom))
            .justify_between()
            .text_color(t.text1)
            .child("Actions")
            .child(
                div()
                    .text_size(px(12. * t.zoom))
                    .text_color(t.text3)
                    .child(view::chord("K")),
            )
            .on_click(cx.listener(|this, _, w, cx| this.open_menu(w, cx)));
        let model = self.model_config["model"].as_str().unwrap_or("Choose model");
        let model = label(div().id("model-picker"))
            .debug_selector(|| "model-picker".into())
            .role(Role::ComboBox)
            .aria_expanded(self.model_menu)
            .aria_label("Choose AI model")
            .gap(px(8. * t.zoom))
            .pr(px(15. * t.zoom))
            .text_color(t.text1)
            .when(self.model_saving, |d| d.opacity(0.5))
            .child(
                div()
                    .max_w(px(190. * t.zoom))
                    .truncate()
                    .child(model.to_owned()),
            )
            .child(
                svg()
                    .data(icons::glyph(if picking { "up" } else { "down" }).as_bytes())
                    .size(px(12. * t.zoom))
                    .flex_shrink_0()
                    .text_color(t.text3),
            )
            .on_click(cx.listener(move |this, _, w, cx| {
                if this.model_saving {
                    return;
                }
                if this.model_menu {
                    this.close_models(w, cx);
                    return;
                }
                this.open_models(cx);
                this.model_search.focus_handle(cx).focus(w, cx);
            }));
        let quiet = self.form.is_some() || picking || self.terminal_settings;
        // Side by side they are one liquid: blue runs into clear glass where they join.
        let mut ways = vec![drop(true, primary).of(Skin::prominent(t, t.accent_strong))];
        if !quiet {
            ways.push(drop(true, more));
        }
        let mode = self.mode();
        controls::footer(t)
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .px_0()
            .gap(px(GAP * t.zoom))
            .child(self.task_indicator.clone())
            .when(mode == Mode::Ai, |d| {
                d.child(one("model-liquid", Skin::glass(t), model.into_any_element()))
            })
            .when(!status.is_empty(), |d| {
                d.child(
                    div()
                        .relative()
                        .flex()
                        .items_center()
                        .min_w_0()
                        .h(px(FOOT * t.zoom))
                        .px(px(18. * t.zoom))
                        .child(controls::under("status-body", Skin::glass(t), t))
                        .child(
                            div()
                                .id("launcher-status")
                                .role(Role::Status)
                                .min_w_0()
                                .truncate()
                                .text_size(px(13. * t.zoom))
                                .text_color(if failed { t.danger } else { t.text2 })
                                .child(status),
                        ),
                )
            })
            .when(failed, |d| {
                let relay = self.relay.clone();
                let retry = label(div().id("retry-core"))
                    .debug_selector(|| "retry-core".into())
                    .aria_label("Retry")
                    .text_color(t.text1)
                    .child("Retry")
                    .on_click(move |_, _, _| {
                        let _ = relay.send(Event::RetryCore);
                    });
                d.child(one("retry-liquid", Skin::glass(t), retry.into_any_element()))
            })
            .when(mode == Mode::Terminal && !quiet, |d| {
                // Where a new command would run.
                d.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .pl(px(6. * t.zoom))
                        .font_family(tokens::mono_family())
                        .text_size(px(12. * t.zoom))
                        .text_color(t.text3)
                        .child(self.terminal_prompt.clone()),
                )
            })
            .child(div().flex_1())
            .child(liquid("ways-liquid", Skin::glass(t), 999., 6., t.zoom, ways).holding())
    }
    /// The menu flows out of its button and back into it.
    pub(super) fn menu_drop(&self, t: Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        let home = &self.home_view;
        let (row, chosen) = self.menu.clone().or_else(|| home.said.clone())?;
        let open = self.menu.is_some();
        let lines = self.actions(&row);
        let x = home.menu.x();
        let high = lines.len() as f32 * LINE + 16.;
        let (w, h) = (mix(MORE, MENU, x), mix(FOOT, high, x));
        let lines = lines.into_iter().enumerate().map(|(index, line)| {
            let (row, action) = (row.clone(), line.action.clone());
            div()
                .id(SharedString::from(format!("row-action-{index}")))
                .debug_selector(move || format!("row-action-{index}"))
                .role(Role::MenuItem)
                .aria_label(line.label.clone())
                .when(chosen == index, |d| d.aria_active_descendant())
                .map(|d| {
                    let key = format!("row-action-{index}");
                    plate::line(d, key, open && chosen == index, 14., t)
                })
                .flex()
                .items_center()
                .gap(px(11. * t.zoom))
                .h(px(LINE * t.zoom))
                .px(px(12. * t.zoom))
                .rounded(px(14. * t.zoom))
                .whitespace_nowrap()
                .text_size(px(14. * t.zoom))
                .font_weight(FontWeight::MEDIUM)
                .cursor_pointer()
                .child(
                    svg()
                        .data(icons::glyph(line.glyph).as_bytes())
                        .size(px(16. * t.zoom))
                        .flex_shrink_0()
                        .text_color(t.text2),
                )
                .child(div().flex_1().child(line.label))
                .child(
                    div()
                        .text_size(px(12. * t.zoom))
                        .text_color(t.text3)
                        .child(line.keys),
                )
                .on_mouse_move(cx.listener(move |this, _, _, cx| {
                    if let Some((_, chosen)) = &mut this.menu
                        && *chosen != index
                    {
                        *chosen = index;
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |this, _, w, cx| {
                    if this.menu.is_some() {
                        this.input.focus_handle(cx).focus(w, cx);
                        this.row_action(row.clone(), action.clone(), w, cx);
                    }
                }))
        });
        let plate = controls::popover("result-actions", "Result actions", t)
            .debug_selector(|| "result-actions".into())
            .role(Role::Menu)
            .track_focus(&self.popover_focus)
            .when(open, |d| {
                d.on_mouse_down_out(cx.listener(|this, _, w, cx| {
                    this.menu = None;
                    this.input.focus_handle(cx).focus(w, cx);
                    cx.notify();
                }))
            })
            .absolute()
            .right(px(EDGE * t.zoom))
            .bottom(px(EDGE * t.zoom))
            .w(px(w * t.zoom))
            .h(px(h * t.zoom))
            .p_0()
            .rounded(px((h / 2.).min(controls::RAISED_RADIUS) * t.zoom))
            .opacity(part(x, 0., 0.25))
            .child(
                div()
                    .size_full()
                    .overflow_hidden()
                    .relative()
                    .child(
                        div()
                            .absolute()
                            .right(px(8. * t.zoom))
                            .bottom(px(8. * t.zoom))
                            .w(px((MENU - 16.) * t.zoom))
                            .flex()
                            .flex_col()
                            .opacity(part(x, 0.35, 0.9))
                            .children(lines),
                    ),
            );
        Some(plate.into_any_element())
    }
    /// The heading over the results.
    pub(super) fn heading(&self) -> &'static str {
        let empty = self.typed_query().is_empty();
        match self.mode() {
            Mode::Terminal => "Sessions",
            Mode::Ai => "Chats",
            Mode::Deep if empty => "Recent files",
            Mode::Basic if empty => "Suggested",
            _ => "Results",
        }
    }
    /// What the end of a row has to say, if it is worth a word.
    pub(super) fn row_note(&self, row: &Row) -> Option<(bool, String)> {
        let payload = match &row.action {
            Action::InvokeCommand { payload, .. } => payload,
            _ => &Value::Null,
        };
        match row.category.as_str() {
            "chat" | "terminal" => {
                if payload["status"] == "running" {
                    return Some((true, "Running".into()));
                }
                let at = ["updatedAt", "updated_at", "createdAt"]
                    .into_iter()
                    .find_map(|name| payload[name].as_f64())
                    .filter(|at| *at > 1e12)?;
                Some((false, ago(chrono::Utc::now().timestamp_millis() - at as i64)))
            }
            "directory" | "file" | "files" | "knowledge" | "clipboard" | "snippets"
            | "quick-links" | "quick-notes" | "vault" | "store" => {
                Some((false, presentation::kind_label(&row.category).to_owned()))
            }
            _ => None,
        }
    }
}
fn ago(ms: i64) -> String {
    match ms.max(0) / 60_000 {
        0 => "Now".into(),
        minutes @ 1..=59 => format!("{minutes}m ago"),
        minutes @ 60..=1439 => format!("{}h ago", minutes / 60),
        1440..=2879 => "Yesterday".into(),
        minutes => format!("{}d ago", minutes / 1440),
    }
}
fn key(name: &str) -> KeyDownEvent {
    let os = if cfg!(target_os = "macos") { OperatingSystem::Mac } else { OperatingSystem::Windows };
    KeyDownEvent {
        keystroke: Keystroke::parse_with_os(name, os)
            .expect("a key of our own"),
        is_held: false,
        prefer_character_input: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::core::prelude::v1::test;
    const WIDTH: f32 = 732.;
    fn rows(names: &[&str]) -> Vec<Row> {
        names.iter().map(|name| Row::command(name, name)).collect()
    }
    fn aim(pins: bool) -> Aim {
        Aim {
            typed: !pins,
            pins,
            width: WIDTH,
        }
    }
    #[test]
    fn the_more_is_pinned_the_smaller_it_gets_and_all_of_it_stays_in_sight() {
        let mut last = f32::MAX;
        for count in 1..=ui_state::MAX_PINS {
            let cell = cell(WIDTH, count);
            assert!(cell * count as f32 <= WIDTH + 0.01, "{count} fit");
            assert!(tile(cell) <= last && tile(cell) + 4. <= cell);
            last = tile(cell);
        }
        for count in 1..=ui_state::MAX_PINS {
            let cell = cell(WIDTH, count);
            assert_eq!(beside(cell), count <= 6, "{count}");
            for pill in [0., 1.] {
                assert!(rail(cell, pill) < 62., "a line, not a second list");
            }
        }
        assert_eq!(named(cell(WIDTH, 9)), 1., "nine still have names");
        assert_eq!(named(cell(WIDTH, 12)), 0., "twelve are icons only");
        assert!(rail(cell(WIDTH, 12), 0.) < rail(cell(WIDTH, 9), 0.) - 16.);
    }
    #[test]
    fn a_new_pin_pops_in_and_a_removed_one_closes_the_gap() {
        let (mut home, now) = (Home::default(), Instant::now());
        assert!(!home.step(aim(true), &rows(&["a", "b", "c"]), None, false, now));
        let at = |home: &Home, id: &str| {
            let id = format!("command:{id}");
            home.line.iter().find(|pin| pin.row.id == id).map(|pin| pin.slot.x())
        };
        assert_eq!((home.pins.x(), at(&home, "c")), (1., Some(2.)), "there at once");
        assert!(home.step(aim(true), &rows(&["b", "c", "d"]), None, false, now));
        assert_eq!(home.line.len(), 4, "the removed one shrinks first");
        let frames = (1..240)
            .find(|n| {
                let now = now + Duration::from_millis(n * 8);
                !home.step(aim(true), &rows(&["b", "c", "d"]), None, false, now)
            })
            .expect("comes to rest");
        assert!(frames < 200, "{frames}");
        assert_eq!(home.line.len(), 3);
        assert_eq!((at(&home, "b"), at(&home, "d")), (Some(0.), Some(2.)));
        // Without motion it is all there in one step.
        assert!(!home.step(aim(false), &rows(&["b"]), None, true, now));
        assert_eq!((home.pins.x(), home.typed.x(), home.line.len()), (0., 1., 1));
    }
    #[test]
    fn times_are_told_in_a_word() {
        let minute = 60_000;
        let told = [0, 2, 59, 60, 1439, 1440, 2880].map(|n| ago(n * minute));
        assert_eq!(told, ["Now", "2m ago", "59m ago", "1h ago", "23h ago", "Yesterday", "2d ago"]);
    }
}
