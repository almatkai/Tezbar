//! Built-in timer management. Only the visible utility owner ticks; core owns deadlines.
use super::super::command_bar::{locale, presentation::remaining_label};
use super::*;
use tezbar_core::{
    instant::reminder::Kind,
    timers::{Entry, State},
};

pub(super) const EMPTY: &str = "No timers. Type \"timer 10 min\" in search to start one.";
#[derive(Default)]
pub(super) struct Screen {
    pub entries: Vec<Entry>,
    pub query: String,
    pub selected: usize,
    pub menu: Option<usize>,
    pub busy: bool,
    generation: u64,
}
fn section(e: &Entry) -> usize {
    if e.fired_ms.is_some() {
        3
    } else if e.state == State::Paused {
        1
    } else if e.duration_ms.is_some() {
        0
    } else {
        2
    }
}
const SECTIONS: [&str; 4] = ["Running", "Paused", "Scheduled", "Finished"];
impl Screen {
    fn visible(&self) -> Vec<&Entry> {
        let query = self.query.to_lowercase();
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
                section(e),
                if section(e) == 3 {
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
}
fn kind(e: &Entry) -> &'static str {
    match e.kind {
        Kind::Timer => "Timer",
        Kind::Alarm => "Alarm",
        Kind::Reminder => "Reminder",
    }
}
fn actions(e: &Entry) -> Vec<(&'static str, UtilityRequest)> {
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
fn subtitle(e: &Entry) -> String {
    if e.state == State::Paused {
        return "Paused".into();
    }
    let time = locale::short_time(e.due_ms);
    let now = chrono::Local::now().date_naive();
    let due = chrono::DateTime::from_timestamp_millis(e.due_ms)
        .unwrap()
        .with_timezone(&chrono::Local);
    let when = if due.date_naive() == now {
        if e.duration_ms.is_some() {
            format!("ends {time}")
        } else {
            time
        }
    } else if now.succ_opt() == Some(due.date_naive()) {
        format!("tomorrow {time}")
    } else {
        format!("{} {time}", due.format("%a %-d %b"))
    };
    format!("{} · {when}", kind(e))
}
impl Utilities {
    pub(super) fn timers_refresh(&mut self, cx: &mut Context<Self>) {
        self.timers.generation += 1;
        self.request(
            UtilityRequest::Timers,
            Completion::Timers(self.timers.generation),
            false,
            cx,
        );
    }
    pub(super) fn timers_complete(&mut self, generation: u64, result: Reply) {
        if generation != self.timers.generation {
            return;
        }
        match result.and_then(decode::<Vec<Entry>>) {
            Ok(entries) => {
                let selected = self.timers.selected_entry().map(|e| e.id.clone());
                self.timers.entries = entries;
                self.timers.selected = selected
                    .and_then(|id| self.timers.visible().iter().position(|e| e.id == id))
                    .unwrap_or(
                        self.timers
                            .selected
                            .min(self.timers.visible().len().saturating_sub(1)),
                    );
            }
            Err(e) => self.error = Some(e),
        }
    }
    pub(super) fn timers_action(&mut self, a: Action, cx: &mut Context<Self>) {
        let request = match a {
            Action::Select(i) => {
                self.timers.selected = i;
                self.timers.menu = None;
                None
            }
            Action::TimerMenu => {
                self.timers.menu = (self.timers.menu.is_none()
                    && self.timers.selected_entry().is_some())
                .then_some(0);
                None
            }
            Action::Activate => self.timers.actions().first().map(|(_, r)| r.clone()),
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
    pub(super) fn timers_action_label(&self, primary: bool) -> &'static str {
        let actions = self.timers.actions();
        (if primary {
            actions.first()
        } else {
            actions.last()
        })
        .map(|a| a.0)
        .unwrap_or("")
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
            if self.timers.menu.is_some() {
                self.timers.menu = None;
                cx.notify();
            } else {
                cx.emit(UtilityEffect::Back);
            }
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
        let action = if command && key == "k" {
            Some(Action::TimerMenu)
        } else if command && matches!(key, "backspace" | "delete") {
            Some(Action::Delete)
        } else {
            None
        };
        if let Some(action) = action {
            self.act(action, w, cx);
            return true;
        }
        false
    }
    pub(super) fn timers_list(&self, cx: &mut Context<Self>, t: tokens::Tokens) -> AnyElement {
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
        uniform_list(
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
                            t.selected
                        } else {
                            transparent_black()
                        })
                        .text_color(t.text1)
                        .child(super::super::command_bar::icons::timer_glyph(
                            18. * t.zoom,
                            t.text3,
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
                            for (label, request) in actions(e) {
                                row = row.child(
                                    this.action_button_with_id(
                                        SharedString::from(format!("timer-{}-{label}", e.id)),
                                        if label == "Pause" {
                                            "Ⅱ"
                                        } else if label == "Resume" {
                                            "▷"
                                        } else if label == "Delete" {
                                            "×"
                                        } else {
                                            "✓"
                                        },
                                        Action::TimerRequest(request),
                                        this.timers.busy,
                                        cx,
                                        t,
                                    )
                                    .size(px(24. * t.zoom))
                                    .p_0()
                                    .text_color(t.text3)
                                    .hover(move |d| d.bg(t.hover))
                                    .aria_label(
                                        if label == "Dismiss" {
                                            "Dismiss timer".to_string()
                                        } else {
                                            format!("{label} timer")
                                        },
                                    ),
                                );
                            }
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
        .flex_1()
        .into_any_element()
    }
    pub(super) fn timers_menu(&self, cx: &mut Context<Self>, t: tokens::Tokens) -> AnyElement {
        let Some(selected) = self.timers.menu else {
            return div().into_any_element();
        };
        controls::popover("timer-actions", "Timer actions", t)
            .role(Role::Menu)
            .absolute()
            .right(px(12.))
            .bottom(px(36.))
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
                        controls::button(
                            SharedString::from(format!("timer-action-{i}")),
                            label,
                            if i == selected {
                                controls::ButtonTone::Primary
                            } else {
                                controls::ButtonTone::Ghost
                            },
                            self.timers.busy,
                            t,
                        )
                        .role(Role::MenuItem)
                        .w_full()
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.act(Action::TimerRequest(request.clone()), w, cx)
                        }))
                    }),
            )
            .into_any_element()
    }
}
