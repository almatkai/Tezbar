//! Built-in clock: timers, alarms and a stopwatch. Only the visible utility owner ticks;
//! core owns deadlines, ringing and the stopwatch record.
use super::super::command_bar::{
    locale,
    presentation::{duration_label, remaining_label},
};
use super::*;
use chrono::{DateTime, Local};
use tezbar_ui::roll::Scroll;
use tezbar_core::{
    instant::reminder::{self, Kind, Plan},
    timers::{Entry, State, Stopwatch},
};

pub(super) const EMPTY: &str = "No timers yet. Pick a preset above or type a time like 10, 25m or 1h 30m.";
const EMPTY_ALARMS: &str = "No alarms yet. Pick a time above or type one like 7:30 or 6am.";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Tab {
    #[default]
    Timer,
    Alarm,
    Stopwatch,
}
const TABS: [(Tab, &str); 3] = [
    (Tab::Timer, "Timer"),
    (Tab::Alarm, "Alarm"),
    (Tab::Stopwatch, "Stopwatch"),
];
const TIMER_PRESETS: [(&str, &str); 8] = [
    ("1 min", "timer 1m"),
    ("3 min", "timer 3m"),
    ("5 min", "timer 5m"),
    ("10 min", "timer 10m"),
    ("15 min", "timer 15m"),
    ("25 min", "timer 25m"),
    ("30 min", "timer 30m"),
    ("1 h", "timer 1h"),
];
const ALARM_PRESETS: [(&str, &str); 6] = [
    ("6:00", "alarm 6:00"),
    ("6:30", "alarm 6:30"),
    ("7:00", "alarm 7:00"),
    ("7:30", "alarm 7:30"),
    ("8:00", "alarm 8:00"),
    ("9:00", "alarm 9:00"),
];

#[derive(serde::Deserialize)]
struct Reply {
    entries: Vec<Entry>,
    #[serde(default)]
    sound: Option<String>,
    #[serde(default)]
    stopwatch: Stopwatch,
}

#[derive(Default)]
pub(super) struct Screen {
    pub entries: Vec<Entry>,
    pub query: String,
    pub selected: usize,
    pub menu: Option<usize>,
    pub busy: bool,
    pub tab: Tab,
    /// Default alert sound; `None` means the system default.
    pub sound: Option<String>,
    /// Sound picker: `Some(highlighted row)` while open.
    pub sound_menu: Option<usize>,
    pub stopwatch: Stopwatch,
    /// What Enter would set from the search text in the current tab.
    plan: Option<(String, Plan)>,
    generation: u64,
}

/// Search text read as a new timer or alarm in `tab`, in the search grammar.
/// A bare number is minutes on the Timer tab; anything else that parses is accepted
/// when it is the tab's kind (a duration for Timer, a clock time for Alarm).
pub(super) fn composer(tab: Tab, query: &str, now: DateTime<Local>) -> Option<(String, Plan)> {
    let q = query.trim();
    if q.is_empty() {
        return None;
    }
    let candidates = match tab {
        Tab::Timer => {
            let minutes = q.chars().all(|c| c.is_ascii_digit());
            vec![
                format!("timer {q}{}", if minutes { " min" } else { "" }),
                q.to_string(),
            ]
        }
        Tab::Alarm => vec![format!("alarm {q}"), q.to_string()],
        Tab::Stopwatch => return None,
    };
    candidates.into_iter().find_map(|candidate| {
        let plan = reminder::parse(&candidate, now)?;
        let fits = match tab {
            Tab::Timer => plan.duration_ms.is_some(),
            _ => plan.duration_ms.is_none(),
        };
        fits.then_some((candidate, plan))
    })
}

/// Sections in display order: Ringing, Running, Paused, Scheduled, Finished. Ids stay
/// stable (`timer-section-N`) so adding Ringing kept the others where they were.
const SECTIONS: [&str; 5] = ["Running", "Paused", "Scheduled", "Finished", "Ringing"];
fn section(e: &Entry) -> usize {
    if e.ringing {
        4
    } else if e.fired_ms.is_some() {
        3
    } else if e.state == State::Paused {
        1
    } else if e.duration_ms.is_some() {
        0
    } else {
        2
    }
}
fn rank(section: usize) -> usize {
    if section == 4 {
        0
    } else {
        section + 1
    }
}
impl Screen {
    pub(super) fn update_plan(&mut self) {
        self.plan = composer(self.tab, &self.query, Local::now());
    }
    fn visible(&self) -> Vec<&Entry> {
        // Text that sets a new timer is not a filter.
        let query = if self.plan.is_some() {
            String::new()
        } else {
            self.query.to_lowercase()
        };
        let mut entries: Vec<_> = self
            .entries
            .iter()
            .filter(|e| {
                !e.cancel_requested
                    && (query.is_empty()
                        || format!("{} {}", e.label, kind(e))
                            .to_lowercase()
                            .contains(&query))
            })
            .collect();
        entries.sort_by_key(|e| {
            (
                rank(section(e)),
                if section(e) >= 3 {
                    e.fired_ms.unwrap_or(0).saturating_neg()
                } else {
                    e.due_ms
                },
            )
        });
        entries
    }
    fn selected_entry(&self) -> Option<&Entry> {
        self.visible().get(self.selected).copied()
    }
    fn actions(&self) -> Vec<(&'static str, UtilityRequest)> {
        self.selected_entry().map(actions).unwrap_or_default()
    }
    fn ringing(&self) -> Option<&Entry> {
        self.entries
            .iter()
            .filter(|e| e.ringing && !e.cancel_requested)
            .max_by_key(|e| e.fired_ms)
    }
    fn sound_id(&self) -> Option<&str> {
        self.sound
            .as_deref()
            .or_else(|| tezbar_host::alarm::default_sound())
    }
}
fn kind(e: &Entry) -> &'static str {
    match e.kind {
        Kind::Timer => "Timer",
        Kind::Alarm => "Alarm",
        Kind::Reminder => "Reminder",
    }
}
fn sound_title(id: Option<&str>) -> &'static str {
    let sounds = tezbar_host::alarm::sounds();
    id.and_then(|id| sounds.iter().find(|(known, _)| *known == id))
        .or_else(|| sounds.first())
        .map(|(_, title)| *title)
        .unwrap_or("Default")
}
fn actions(e: &Entry) -> Vec<(&'static str, UtilityRequest)> {
    if e.ringing {
        return vec![
            ("Stop", UtilityRequest::StopTimer(Some(e.id.clone()))),
            ("Snooze", UtilityRequest::SnoozeTimer(e.id.clone())),
            (
                "Dismiss",
                UtilityRequest::DeleteTimer {
                    id: e.id.clone(),
                    fired: true,
                },
            ),
        ];
    }
    if e.fired_ms.is_some() {
        return vec![(
            "Dismiss",
            UtilityRequest::DeleteTimer {
                id: e.id.clone(),
                fired: true,
            },
        )];
    }
    let mut actions = Vec::new();
    if e.pausable() {
        actions.push(if e.state == State::Paused {
            ("Resume", UtilityRequest::ResumeTimer(e.id.clone()))
        } else {
            ("Pause", UtilityRequest::PauseTimer(e.id.clone()))
        });
    }
    actions.push((
        "Delete",
        UtilityRequest::DeleteTimer {
            id: e.id.clone(),
            fired: false,
        },
    ));
    actions
}
fn due_text(due_ms: i64, relative: bool) -> String {
    let time = locale::short_time(due_ms);
    let now = Local::now().date_naive();
    let due = chrono::DateTime::from_timestamp_millis(due_ms)
        .unwrap_or_default()
        .with_timezone(&Local);
    if due.date_naive() == now {
        if relative {
            format!("ends {time}")
        } else {
            time
        }
    } else if now.succ_opt() == Some(due.date_naive()) {
        format!("tomorrow {time}")
    } else {
        format!("{} {time}", due.format("%a %-d %b"))
    }
}
fn subtitle(e: &Entry) -> String {
    if e.ringing {
        return format!("{} · Time is up", kind(e));
    }
    if e.state == State::Paused {
        return "Paused".into();
    }
    format!("{} · {}", kind(e), due_text(e.due_ms, e.duration_ms.is_some()))
}
/// `12:34.56`, or `1:02:03.45` past an hour.
pub(super) fn stopwatch_label(ms: i64) -> String {
    let ms = ms.max(0);
    let (h, m, s, cs) = (
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1000 % 60,
        ms / 10 % 100,
    );
    if h > 0 {
        format!("{h}:{m:02}:{s:02}.{cs:02}")
    } else {
        format!("{m:02}:{s:02}.{cs:02}")
    }
}
fn glyph(label: &str) -> &'static str {
    match label {
        "Pause" => "Ⅱ",
        "Resume" => "▷",
        "Delete" => "×",
        "Stop" => "■",
        "Snooze" => "z",
        _ => "✓",
    }
}
impl Utilities {
    pub(super) fn timers_placeholder(&self) -> &'static str {
        match self.timers.tab {
            Tab::Timer => "Set a timer: 10, 25m, 1h 30m tea… or filter",
            Tab::Alarm => "Set an alarm: 7:30, 6am, tomorrow 9:15… or filter",
            Tab::Stopwatch => "Stopwatch",
        }
    }
    /// The stopwatch repaints at 20 Hz only while it runs on screen.
    pub(super) fn timers_fast(&self) -> bool {
        self.timers.tab == Tab::Stopwatch && self.timers.stopwatch.started_ms.is_some()
    }
    fn timers_reschedule(&mut self, cx: &mut Context<Self>) {
        if self.visible {
            self.timer = None;
            self.schedule(cx);
        }
    }
    pub(super) fn timers_search(&mut self, q: String) {
        self.timers.query = q;
        self.timers.selected = 0;
        self.timers.menu = None;
        self.timers.update_plan();
    }
    pub(super) fn timers_refresh(&mut self, cx: &mut Context<Self>) {
        self.timers.generation += 1;
        self.request(
            UtilityRequest::Timers,
            Completion::Timers(self.timers.generation),
            false,
            cx,
        );
    }
    pub(super) fn timers_complete(&mut self, generation: u64, result: super::Reply, cx: &mut Context<Self>) {
        if generation != self.timers.generation {
            return;
        }
        match result.and_then(decode::<Reply>) {
            Ok(reply) => {
                let selected = self.timers.selected_entry().map(|e| e.id.clone());
                let fast = self.timers_fast();
                self.timers.entries = reply.entries;
                self.timers.sound = reply.sound;
                self.timers.stopwatch = reply.stopwatch;
                self.timers.selected = selected
                    .and_then(|id| self.timers.visible().iter().position(|e| e.id == id))
                    .unwrap_or(
                        self.timers
                            .selected
                            .min(self.timers.visible().len().saturating_sub(1)),
                    );
                // A ringing alert always takes the selection, so Enter stops it.
                if let Some(id) = self.timers.ringing().map(|e| e.id.clone()) {
                    if self.timers.tab == Tab::Stopwatch {
                        self.timers_tab(Tab::Timer, None, cx);
                    }
                    self.timers.selected = self
                        .timers
                        .visible()
                        .iter()
                        .position(|e| e.id == id)
                        .unwrap_or(0);
                }
                if fast != self.timers_fast() {
                    self.timers_reschedule(cx);
                }
            }
            Err(e) => self.error = Some(e),
        }
    }
    fn timers_tab(&mut self, tab: Tab, w: Option<&mut Window>, cx: &mut Context<Self>) {
        if self.timers.tab == tab {
            return;
        }
        self.timers.tab = tab;
        self.timers.menu = None;
        self.timers.sound_menu = None;
        self.timers.update_plan();
        let placeholder = self.timers_placeholder();
        self.search.update(cx, |s, cx| {
            s.configure(FieldOptions {
                placeholder: placeholder.into(),
                ..s.options.clone()
            });
            cx.notify();
        });
        if let Some(w) = w {
            w.focus(&self.search.focus_handle(cx), cx);
        }
        self.timers_reschedule(cx);
    }
    fn timers_clear_search(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |s, cx| s.clear_silently(w, cx));
        self.timers_search(String::new());
    }
    fn timers_start(&mut self, query: String) -> UtilityRequest {
        UtilityRequest::StartTimer {
            query,
            id: uuid::Uuid::new_v4().to_string(),
            sound: self.timers.sound.clone(),
        }
    }
    pub(super) fn timers_action(&mut self, a: Action, w: &mut Window, cx: &mut Context<Self>) {
        let request = match a {
            Action::Select(i) => {
                self.timers.selected = i;
                self.timers.menu = None;
                None
            }
            Action::TimerMenu => {
                self.timers.sound_menu = None;
                self.timers.menu = (self.timers.menu.is_none()
                    && self.timers.selected_entry().is_some())
                .then_some(0);
                None
            }
            Action::TimerTab(i) => {
                let tab = TABS.get(i).map(|(tab, _)| *tab).unwrap_or_default();
                self.timers_tab(tab, Some(w), cx);
                None
            }
            Action::TimerSoundMenu => {
                self.timers.menu = None;
                self.timers.sound_menu = if self.timers.sound_menu.is_some() {
                    None
                } else {
                    let current = self.timers.sound_id().map(str::to_owned);
                    Some(
                        tezbar_host::alarm::sounds()
                            .iter()
                            .position(|(id, _)| Some(*id) == current.as_deref())
                            .unwrap_or(0),
                    )
                };
                None
            }
            Action::TimerSound(sound) => {
                if let Some(i) = tezbar_host::alarm::sounds()
                    .iter()
                    .position(|(id, _)| *id == sound)
                {
                    self.timers.sound_menu = Some(i);
                }
                // Hear it while choosing; the choice itself is durable.
                self.request(
                    UtilityRequest::PreviewTimerSound(sound.clone()),
                    Completion::TimerQuiet,
                    false,
                    cx,
                );
                self.timers.sound = Some(sound.clone());
                Some(UtilityRequest::SetTimerSound(sound))
            }
            Action::TimerStart(query) => Some(self.timers_start(query)),
            Action::Activate if self.timers.tab == Tab::Stopwatch => {
                Some(UtilityRequest::Stopwatch("toggle"))
            }
            Action::Activate if self.timers.ringing().is_some() => {
                Some(UtilityRequest::StopTimer(None))
            }
            Action::Activate if self.timers.plan.is_some() => {
                let (query, _) = self.timers.plan.clone().unwrap();
                self.timers_clear_search(w, cx);
                Some(self.timers_start(query))
            }
            Action::Activate => self.timers.actions().first().map(|(_, r)| r.clone()),
            Action::Delete if self.timers.tab == Tab::Stopwatch => {
                Some(UtilityRequest::Stopwatch("reset"))
            }
            Action::Delete => self
                .timers
                .selected_entry()
                .map(|e| UtilityRequest::DeleteTimer {
                    id: e.id.clone(),
                    fired: e.fired_ms.is_some(),
                }),
            Action::TimerRequest(r) => Some(r),
            _ => None,
        };
        if let Some(request) = request {
            if self.timers.busy {
                return;
            }
            self.timers.busy = true;
            self.timers.menu = None;
            self.timers.generation += 1; // fence reads admitted before this mutation
            self.request(request, Completion::TimerMutation, true, cx);
        }
    }
    pub(super) fn timers_scroll_index(&self, selected: usize) -> usize {
        let mut last = None;
        let headers = self
            .timers
            .visible()
            .iter()
            .take(selected + 1)
            .filter(|e| {
                let s = section(e);
                let changed = last != Some(s);
                last = Some(s);
                changed
            })
            .count();
        selected + headers
    }
    pub(super) fn timers_hints(&self) -> Vec<(&'static str, &'static str)> {
        let primary = |label| vec![("↵", label), ("Esc", "Back")];
        if self.timers.tab == Tab::Stopwatch {
            let toggle = if self.timers.stopwatch.started_ms.is_some() {
                "Pause"
            } else {
                "Start"
            };
            return vec![("↵", toggle), ("⌘ L", "Lap"), ("⌘ ⌫", "Reset"), ("Esc", "Back")];
        }
        if self.timers.ringing().is_some() {
            return primary("Stop");
        }
        if self.timers.plan.is_some() {
            return primary(if self.timers.tab == Tab::Alarm {
                "Set Alarm"
            } else {
                "Start Timer"
            });
        }
        let actions = self.timers.actions();
        if actions.is_empty() {
            return vec![("Esc", "Back")];
        }
        vec![
            ("↵", actions.first().map(|a| a.0).unwrap_or("")),
            ("⌘ ⌫", actions.last().map(|a| a.0).unwrap_or("")),
            ("⌘ K", "Actions"),
            ("Esc", "Back"),
        ]
    }
    pub(super) fn timers_rows(&self) -> Vec<(String, String)> {
        self.timers
            .visible()
            .iter()
            .map(|e| (e.id.clone(), e.label.clone()))
            .collect()
    }
    pub(super) fn timers_key(
        &mut self,
        e: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = e.keystroke.key.as_str();
        let command = e.keystroke.modifiers.secondary(cx);
        if key == "escape" {
            if self.timers.menu.is_some() || self.timers.sound_menu.is_some() {
                self.timers.menu = None;
                self.timers.sound_menu = None;
                cx.notify();
            } else if !self.timers.query.is_empty() {
                self.timers_clear_search(w, cx);
                cx.notify();
            } else {
                cx.emit(UtilityEffect::Back);
            }
            return true;
        }
        if let Some(selected) = self.timers.sound_menu {
            let sounds = tezbar_host::alarm::sounds();
            match key {
                "up" => self.timers.sound_menu = Some(selected.saturating_sub(1)),
                "down" => {
                    self.timers.sound_menu =
                        Some((selected + 1).min(sounds.len().saturating_sub(1)))
                }
                "enter" => {
                    if let Some((id, _)) = sounds.get(selected) {
                        self.act(Action::TimerSound(id.to_string()), w, cx);
                    }
                }
                _ => return false,
            }
            cx.notify();
            return true;
        }
        if let Some(selected) = self.timers.menu {
            match key {
                "up" => self.timers.menu = Some(selected.saturating_sub(1)),
                "down" => {
                    self.timers.menu =
                        Some((selected + 1).min(self.timers.actions().len().saturating_sub(1)))
                }
                "enter" => {
                    if let Some((_, r)) = self.timers.actions().get(selected).cloned() {
                        self.act(Action::TimerRequest(r), w, cx);
                    }
                }
                _ if !(command && key == "k") => return false,
                _ => self.timers.menu = None,
            }
            cx.notify();
            return true;
        }
        let action = match key {
            "k" if command => Some(Action::TimerMenu),
            "backspace" | "delete" if command => Some(Action::Delete),
            "1" | "2" | "3" if command => Some(Action::TimerTab(key.parse::<usize>().unwrap() - 1)),
            "l" if command && self.timers.tab == Tab::Stopwatch => {
                Some(Action::TimerRequest(UtilityRequest::Stopwatch("lap")))
            }
            _ => None,
        };
        if let Some(action) = action {
            self.act(action, w, cx);
            return true;
        }
        false
    }
    fn timers_chip(
        &self,
        id: SharedString,
        label: &'static str,
        action: Action,
        cx: &mut Context<Self>,
        t: tokens::Tokens,
    ) -> Stateful<Div> {
        controls::button(id, label, controls::ButtonTone::Quiet, self.timers.busy, t)
            .when(!t.glass, |d| {
                d.px(px(10. * t.zoom))
                    .py(px(5. * t.zoom))
                    .hover(move |d| d.bg(t.hover))
            })
            .on_click(cx.listener(move |this, _, w, cx| this.act(action.clone(), w, cx)))
    }
    /// Tabs, sound picker, presets and the ringing banner.
    pub(super) fn timers_header(&self, cx: &mut Context<Self>, t: tokens::Tokens) -> AnyElement {
        let mut tabs = Vec::new();
        for (i, (tab, label)) in TABS.iter().enumerate() {
            tabs.push(
                controls::segment(
                    SharedString::from(format!("timer-tab-{i}")),
                    *label,
                    self.timers.tab == *tab,
                    t,
                )
                .debug_selector(move || format!("timer-tab-{i}"))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, w, cx| this.act(Action::TimerTab(i), w, cx))),
            );
        }
        let chosen = TABS.iter().position(|(tab, _)| self.timers.tab == *tab);
        let tabs = div().flex_shrink_0().text_size(px(12. * t.zoom)).child(
            tezbar_ui::liquid::tabs("timer-tabs", t, 4., chosen, tabs),
        );
        let sound = controls::dropdown(
            "timer-sound",
            format!("♪ {}", sound_title(self.timers.sound_id())),
            self.timers.sound_menu.is_some(),
            t,
        )
        .debug_selector(|| "timer-sound".into())
        .aria_label("Alarm sound")
        .on_click(cx.listener(|this, _, w, cx| this.act(Action::TimerSoundMenu, w, cx)));
        let mut header = div()
            .flex()
            .flex_col()
            .gap(px(8. * t.zoom))
            .px(px(if t.glass { 0. } else { 12. } * t.zoom))
            .pb(px(8. * t.zoom))
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(tabs)
                    .child(div().flex_1())
                    .when(self.timers.tab != Tab::Stopwatch, |d| d.child(sound)),
            );
        if let Some(e) = self.timers.ringing() {
            let id = e.id.clone();
            header = header.child(
                div()
                    .id("timer-ringing")
                    .debug_selector(|| "timer-ringing".into())
                    .role(Role::Alert)
                    .flex()
                    .items_center()
                    .gap(px(10. * t.zoom))
                    .p(px(12. * t.zoom))
                    .rounded(px(t.card(10.) * t.zoom))
                    .bg(t.accent)
                    .child(super::super::command_bar::icons::timer_glyph(22. * t.zoom, t.text1))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(e.label.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(11. * t.zoom))
                                    .text_color(t.text2)
                                    .child(format!("{} · Time is up", kind(e))),
                            ),
                    )
                    .child({
                        let busy = self.timers.busy;
                        let snooze = controls::button(
                            "timer-snooze",
                            "Snooze 9 min",
                            controls::ButtonTone::Quiet,
                            self.timers.busy,
                            t,
                        )
                        .on_click(cx.listener({
                            let id = id.clone();
                            move |this, _, w, cx| {
                                this.act(
                                    Action::TimerRequest(UtilityRequest::SnoozeTimer(id.clone())),
                                    w,
                                    cx,
                                )
                            }
                        }));
                        let stop = controls::button(
                            "timer-stop",
                            "Stop",
                            controls::ButtonTone::Primary,
                            self.timers.busy,
                            t,
                        )
                        .debug_selector(|| "timer-stop".into())
                        .on_click(cx.listener(|this, _, w, cx| {
                            this.act(Action::TimerRequest(UtilityRequest::StopTimer(None)), w, cx)
                        }));
                        let pieces = vec![
                            controls::piece(controls::ButtonTone::Quiet, busy, snooze, t),
                            controls::piece(controls::ButtonTone::Primary, busy, stop, t),
                        ];
                        controls::joined("timer-ringing-ways", 10., t, pieces)
                    }),
            );
        }
        let presets: &[(&'static str, &'static str)] = match self.timers.tab {
            Tab::Timer => &TIMER_PRESETS,
            Tab::Alarm => &ALARM_PRESETS,
            Tab::Stopwatch => &[],
        };
        if !presets.is_empty() {
            let mut row = Vec::new();
            for (i, (label, query)) in presets.iter().enumerate() {
                row.push(self.timers_chip(
                    SharedString::from(format!("timer-preset-{i}")),
                    *label,
                    Action::TimerStart((*query).into()),
                    cx,
                    t,
                ));
            }
            header = header.child(controls::wrapping("timer-presets", 6., 8, t, row));
        }
        if let Some((_, plan)) = &self.timers.plan {
            let text = match self.timers.tab {
                Tab::Alarm => format!("↵  Set alarm for {}", due_text(plan.due_ms, false)),
                _ => format!(
                    "↵  Start {} timer · {}",
                    duration_label(plan.duration_ms.unwrap_or(0)),
                    due_text(plan.due_ms, true)
                ),
            };
            let label = (!plan.label.is_empty()
                && !plan.label.eq_ignore_ascii_case(plan.kind.title()))
            .then(|| format!(" · {}", plan.label))
            .unwrap_or_default();
            header = header.child(
                div()
                    .id("timer-composer")
                    .debug_selector(|| "timer-composer".into())
                    .text_size(px(12. * t.zoom))
                    .text_color(t.text2)
                    .child(format!("{text}{label}")),
            );
        }
        header.into_any_element()
    }
    /// The list, its empty state, or the stopwatch.
    pub(super) fn timers_content(&self, cx: &mut Context<Self>, t: tokens::Tokens) -> AnyElement {
        if self.timers.tab == Tab::Stopwatch {
            return self.timers_stopwatch(cx, t);
        }
        if self.timers.visible().is_empty() {
            return div()
                .id("utility-empty")
                .debug_selector(|| "utility-empty".into())
                .p(px(16.))
                .text_color(t.text3)
                .child(if !self.timers.entries.is_empty() {
                    "No timers match your search."
                } else if self.timers.tab == Tab::Alarm {
                    EMPTY_ALARMS
                } else {
                    EMPTY
                })
                .into_any_element();
        }
        self.timers_list(cx, t)
    }
    fn timers_stopwatch(&self, cx: &mut Context<Self>, t: tokens::Tokens) -> AnyElement {
        let mono = tokens::font_family(cx, true);
        let now = self.now() as i64;
        let sw = &self.timers.stopwatch;
        let total = sw.total_ms(now);
        let running = sw.started_ms.is_some();
        let fresh = total == 0 && !running;
        let button = |id: &'static str, label: &'static str, tone, disabled: bool, request| {
            let off = disabled || self.timers.busy;
            let button = controls::button(id, label, tone, off, t)
                .min_w(px(96. * t.zoom))
                .when(!t.glass, |d| d.py(px(9. * t.zoom)))
                .debug_selector(move || id.into())
                .on_click(cx.listener(move |this, _, w, cx| {
                    if !disabled {
                        this.act(Action::TimerRequest(UtilityRequest::Stopwatch(request)), w, cx)
                    }
                }));
            controls::piece(tone, off, button, t)
        };
        let frame = div()
            .id("stopwatch-laps")
            .w_full()
            .max_w(px(420. * t.zoom))
            .flex_1()
            .min_h_0();
        let mut laps = div().flex().flex_col();
        let count = sw.laps.len();
        for (i, lap) in sw.laps.iter().enumerate().rev() {
            let split = lap - if i == 0 { 0 } else { sw.laps[i - 1] };
            laps = laps.child(
                div()
                    .flex()
                    .items_center()
                    .py(px(6. * t.zoom))
                    .border_b_1()
                    .border_color(t.hairline)
                    .text_size(px(12. * t.zoom))
                    .child(div().w(px(80. * t.zoom)).text_color(t.text3).child(format!("Lap {}", i + 1)))
                    .child(
                        div()
                            .flex_1()
                            .font_family(mono.clone())
                            .child(stopwatch_label(split)),
                    )
                    .child(
                        div()
                            .font_family(mono.clone())
                            .text_color(t.text3)
                            .child(stopwatch_label(*lap)),
                    ),
            );
        }
        if running {
            let split = total - sw.laps.last().copied().unwrap_or(0);
            laps = laps.when(count > 0, |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .py(px(6. * t.zoom))
                        .text_size(px(12. * t.zoom))
                        .text_color(t.text2)
                        .child(div().w(px(80. * t.zoom)).child(format!("Lap {}", count + 1)))
                        .child(
                            div()
                                .flex_1()
                                .font_family(mono.clone())
                                .child(stopwatch_label(split)),
                        ),
                )
            });
        }
        div()
            .id("stopwatch")
            .debug_selector(|| "stopwatch".into())
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(16. * t.zoom))
            .pt(px(24. * t.zoom))
            .px(px(16. * t.zoom))
            .child(
                div()
                    .debug_selector(|| "stopwatch-time".into())
                    .font_family(mono.clone())
                    .text_size(px(56. * t.zoom))
                    .line_height(px(64. * t.zoom))
                    .font_weight(FontWeight::LIGHT)
                    .text_color(t.text1)
                    .child(stopwatch_label(total)),
            )
            .child({
                let toggle = if running { "Pause" } else if fresh { "Start" } else { "Resume" };
                let (quiet, main) = (controls::ButtonTone::Quiet, controls::ButtonTone::Primary);
                let pieces = vec![
                    button("stopwatch-reset", "Reset", quiet, fresh, "reset"),
                    button("stopwatch-lap", "Lap", quiet, !running, "lap"),
                    button("stopwatch-toggle", toggle, main, false, "toggle"),
                ];
                controls::joined("stopwatch-ways", 10., t, pieces)
            })
            .child(tezbar_ui::roll::scrolling(frame, laps, t))
            .into_any_element()
    }
    fn timers_list(&self, cx: &mut Context<Self>, t: tokens::Tokens) -> AnyElement {
        // Section headers are list items, not cards; bounded store, shared virtual list/scroll owner.
        let entries: Vec<_> = self.timers.visible().into_iter().cloned().collect();
        let mut display = Vec::new();
        let mut last = None;
        for (i, e) in entries.iter().enumerate() {
            let s = section(e);
            if last != Some(s) {
                display.push((Some(s), i));
                last = Some(s);
            }
            display.push((None, i));
        }
        let count = display.len();
        let list = uniform_list(
            "timers-list",
            count,
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|index| {
                        let (header, i) = display[index];
                        if let Some(s) = header {
                            return div()
                                .id(SharedString::from(format!("timer-section-{s}")))
                                .debug_selector(move || format!("timer-section-{s}"))
                                .h(px(48. * t.zoom))
                                .flex()
                                .items_center()
                                .px(px(12. * t.zoom))
                                .text_size(px(11. * t.zoom))
                                .text_color(t.text3)
                                .child(SECTIONS[s])
                                .into_any_element();
                        }
                        let e = &entries[i];
                        let selected = this.timers.selected == i;
                        let now = this.now() as i64;
                        let mut row = tezbar_ui::virtual_list::row(
                            SharedString::from(e.id.clone()),
                            SharedString::from(e.label.clone()),
                            i,
                            entries.len(),
                            selected,
                            t,
                        )
                        .h(px(48. * t.zoom))
                        .gap(px(10. * t.zoom))
                        .bg(if selected {
                            tezbar_ui::glass::fill(t)
                        } else {
                            transparent_black()
                        })
                        .text_color(t.text1)
                        .child(super::super::command_bar::icons::timer_glyph(
                            18. * t.zoom,
                            if e.ringing { t.accent_strong } else { t.text3 },
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(div().truncate().child(e.label.clone()))
                                .child(
                                    div()
                                        .text_size(px(11. * t.zoom))
                                        .text_color(t.text3)
                                        .child(subtitle(e)),
                                ),
                        )
                        .child(
                            div()
                                .font_family(tokens::font_family(cx, true))
                                .text_color(t.text2)
                                .child(if e.fired_ms.is_some() {
                                    String::new()
                                } else {
                                    remaining_label(e.remaining_ms(now))
                                }),
                        );
                        if selected {
                            let mut buttons = Vec::new();
                            for (label, request) in actions(e) {
                                buttons.push(
                                    this.action_button_with_id(
                                        SharedString::from(format!("timer-{}-{label}", e.id)),
                                        glyph(label),
                                        Action::TimerRequest(request),
                                        this.timers.busy,
                                        cx,
                                        t,
                                    )
                                    .size(px(if t.glass { 28. } else { 24. } * t.zoom))
                                    .p_0()
                                    .text_color(t.text3)
                                    .when(!t.glass, |d| d.hover(move |d| d.bg(t.hover)))
                                    .aria_label(format!("{label} timer")),
                                );
                            }
                            row = if t.glass {
                                row.child(controls::group(
                                    "timer-row-actions",
                                    controls::ButtonTone::Ghost,
                                    2.,
                                    t,
                                    buttons,
                                ))
                            } else {
                                row.children(buttons)
                            };
                        }
                        row.on_mouse_move(
                            cx.listener(move |this, e, w, cx| this.hover(i, e, w, cx)),
                        )
                        .on_click(
                            cx.listener(move |this, _, w, cx| this.act(Action::Select(i), w, cx)),
                        )
                        .into_any_element()
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scroll)
        .debug_selector(|| "timers-list".into())
        .flex_1();
        if !t.glass {
            return list.into_any_element();
        }
        let past = px(tezbar_ui::roll::padding(t));
        let scroll = Scroll::Uniform(self.scroll.clone(), count);
        tezbar_ui::roll::rolled(scroll, t, list.pt(past).pb(past))
            .mb(px(-tokens::GLASS_GAP * t.zoom))
            .into_any_element()
    }
    pub(super) fn timers_menu(&self, cx: &mut Context<Self>, t: tokens::Tokens) -> AnyElement {
        if let Some(highlighted) = self.timers.sound_menu {
            let current = self.timers.sound_id().map(str::to_owned);
            return controls::popover("timer-sounds", "Alarm sound", t)
                .debug_selector(|| "timer-sounds".into())
                .role(Role::Menu)
                .absolute()
                .right(px(12.))
                .top(px(96.))
                .w(px(220.))
                .max_h(px(320.))
                .overflow_y_scroll()
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.timers.sound_menu = None;
                    cx.notify();
                }))
                .children(tezbar_host::alarm::sounds().into_iter().enumerate().map(
                    |(i, (id, title))| {
                        let chosen = current.as_deref() == Some(id);
                        let label = format!("{}{title}", if chosen { "✓ " } else { "   " });
                        let row = SharedString::from(format!("timer-sound-{id}"));
                        if t.glass {
                            controls::menu_item(row, label, i == highlighted, false, t)
                                .on_mouse_move(cx.listener(move |this, _: &MouseMoveEvent, _, cx| {
                                    if this.timers.sound_menu.is_some_and(|old| old != i) {
                                        this.timers.sound_menu = Some(i);
                                        cx.notify();
                                    }
                                }))
                        } else {
                            let tone = if i == highlighted {
                                controls::ButtonTone::Quiet
                            } else {
                                controls::ButtonTone::Ghost
                            };
                            controls::button(row, label, tone, false, t)
                                .hover(move |d| d.bg(t.hover))
                        }
                        .role(Role::MenuItemRadio)
                        .aria_toggled(if chosen { Toggled::True } else { Toggled::False })
                        .justify_start()
                        .w_full()
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.act(Action::TimerSound(id.to_string()), w, cx)
                        }))
                    },
                ))
                .into_any_element();
        }
        let Some(selected) = self.timers.menu else {
            return div().into_any_element();
        };
        controls::popover("timer-actions", "Timer actions", t)
            .role(Role::Menu)
            .absolute()
            .right(px(if t.glass { tokens::GLASS_EDGE * t.zoom } else { 12. }))
            .bottom(px(if t.glass { t.footer_space() * t.zoom } else { t.footer_space() + 4. }))
            .w(px(260.))
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.timers.menu = None;
                cx.notify();
            }))
            .children(
                self.timers
                    .actions()
                    .into_iter()
                    .enumerate()
                    .map(|(i, (label, request))| {
                        controls::menu_item(
                            SharedString::from(format!("timer-action-{i}")),
                            label,
                            i == selected,
                            self.timers.busy,
                            t,
                        )
                        .role(Role::MenuItem)
                        .w_full()
                        .when(t.glass, |d| {
                            d.on_mouse_move(cx.listener(move |this, _: &MouseMoveEvent, _, cx| {
                                if this.timers.menu.is_some_and(|old| old != i) {
                                    this.timers.menu = Some(i);
                                    cx.notify();
                                }
                            }))
                        })
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.act(Action::TimerRequest(request.clone()), w, cx)
                        }))
                    }),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{composer, reminder, stopwatch_label, Tab, ALARM_PRESETS, TIMER_PRESETS};
    use chrono::{DateTime, Local, TimeZone};
    fn noon() -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 12, 14, 12, 0, 0).unwrap()
    }
    #[test]
    fn composer_reads_bare_minutes_durations_and_clock_times() {
        let now = noon();
        let (query, plan) = composer(Tab::Timer, "10", now).unwrap();
        assert_eq!(query, "timer 10 min");
        assert_eq!(plan.duration_ms, Some(600_000));
        assert_eq!(
            composer(Tab::Timer, "1h 30m", now).unwrap().1.duration_ms,
            Some(5_400_000)
        );
        let (_, alarm) = composer(Tab::Alarm, "7:30", now).unwrap();
        assert_eq!(alarm.duration_ms, None);
        let due = chrono::DateTime::from_timestamp_millis(alarm.due_ms)
            .unwrap()
            .with_timezone(&Local);
        assert_eq!(due.format("%d %H:%M").to_string(), "15 07:30");
        assert!(composer(Tab::Timer, "tea", now).is_none(), "plain words filter");
        assert!(composer(Tab::Alarm, "10 min", now).is_none(), "a duration is not an alarm");
        assert!(composer(Tab::Stopwatch, "10", now).is_none());
    }
    #[test]
    fn every_preset_parses_as_its_tab() {
        let now = noon();
        for (_, query) in TIMER_PRESETS {
            let plan = reminder::parse(query, now).unwrap_or_else(|| panic!("{query}"));
            assert!(plan.duration_ms.is_some(), "{query}");
        }
        for (_, query) in ALARM_PRESETS {
            let plan = reminder::parse(query, now).unwrap_or_else(|| panic!("{query}"));
            assert!(plan.duration_ms.is_none(), "{query}");
        }
    }
    #[test]
    fn stopwatch_label_shows_centiseconds_and_hours_only_when_needed() {
        assert_eq!(stopwatch_label(0), "00:00.00");
        assert_eq!(stopwatch_label(61_234), "01:01.23");
        assert_eq!(stopwatch_label(3_723_450), "1:02:03.45");
    }
}
