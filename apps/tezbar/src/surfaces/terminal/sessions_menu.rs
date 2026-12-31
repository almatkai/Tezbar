//! The sessions on Liquid Glass: a card inside the window that pours out of its button. The
//! regular look keeps the panel in a window of its own.
use super::*;
use crate::windows::terminal_sessions::session_age;
use std::time::Duration;
use tezbar_ui::{
    controls::{self, ButtonTone, RAISED_PADDING, RAISED_RADIUS},
    liquid::{Plate, Skin},
    roll::{self, Scroll},
    tokens::Tokens,
};
use tezbar_ui_model::terminal::Session;

const WIDTH: f32 = 320.;
const TITLE: f32 = 44.;
const ROW: f32 = 48.;
const POUR: Duration = Duration::from_millis(340);
const DRY: Duration = Duration::from_millis(170);

#[derive(Default)]
pub(super) struct SessionsMenu {
    chosen: usize,
    scroll: UniformListScrollHandle,
    /// Runs back into the button until this is done.
    closing: Option<Task<()>>,
}
/// Where the card is while it pours: its size and how far it still is from its place.
fn pour(x: f32, height: f32) -> (Size<f32>, Point<f32>) {
    let part = |from: f32, to: f32| from + (to - from) * x;
    (
        size(part(110., WIDTH), part(28., height)),
        // The button lies in the bar above, next to the round one at its end.
        point(part(45., 0.), part(-47., 0.)),
    )
}
fn status(session: &Session) -> String {
    if session.running {
        return "Running".into();
    }
    session
        .metadata
        .get("updatedAt")
        .and_then(serde_json::Value::as_u64)
        .map_or("Saved".into(), |at| format!("Saved {}", session_age(at)))
}
impl TerminalView {
    pub(super) fn toggle_sessions(&mut self, cx: &mut Context<Self>) {
        match &self.sessions_menu {
            Some(menu) if menu.closing.is_none() => self.close_sessions(cx),
            _ => {
                let rows = &self.state.sessions.rows;
                let active = self.state.active.as_ref();
                let chosen = rows.iter().position(|s| Some(&s.session_id) == active);
                let menu = SessionsMenu {
                    chosen: chosen.unwrap_or(0),
                    ..Default::default()
                };
                menu.scroll
                    .scroll_to_item(menu.chosen, ScrollStrategy::Nearest);
                self.sessions_menu = Some(menu);
                cx.notify();
            }
        }
    }
    pub(super) fn close_sessions(&mut self, cx: &mut Context<Self>) {
        let still = cx.reduce_motion();
        let Some(menu) = &mut self.sessions_menu else {
            return;
        };
        if still {
            self.sessions_menu = None;
        } else if menu.closing.is_none() {
            menu.closing = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(DRY).await;
                let _ = this.update(cx, |this, cx| {
                    this.sessions_menu = None;
                    cx.notify();
                });
            }));
        }
        cx.notify();
    }
    /// `true`: the key was for the list and not for the shell.
    pub(super) fn sessions_key(&mut self, k: &Keystroke, cx: &mut Context<Self>) -> bool {
        let last = self.state.sessions.rows.len().saturating_sub(1);
        let Some(menu) = self.sessions_menu.as_mut().filter(|m| m.closing.is_none()) else {
            return false;
        };
        if k.modifiers.modified() {
            // A shortcut does what it always does.
            self.close_sessions(cx);
            return false;
        }
        match k.key.as_str() {
            "down" => menu.chosen = (menu.chosen + 1).min(last),
            "up" => menu.chosen = menu.chosen.saturating_sub(1),
            "enter" => {
                let chosen = menu.chosen;
                self.pick_session(chosen, cx);
                return true;
            }
            "escape" => {
                self.close_sessions(cx);
                return true;
            }
            _ => {
                self.close_sessions(cx);
                return false;
            }
        }
        menu.scroll
            .scroll_to_item(menu.chosen, ScrollStrategy::Nearest);
        cx.notify();
        true
    }
    fn pick_session(&mut self, index: usize, cx: &mut Context<Self>) {
        let id = self.state.sessions.rows.get(index);
        if let Some(id) = id.map(|s| s.session_id.clone()) {
            self.select_session(&id, cx);
        }
        self.close_sessions(cx);
    }
    pub(super) fn sessions_card(
        &self,
        t: Tokens,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let menu = self.sessions_menu.as_ref().filter(|_| t.glass)?;
        let z = t.zoom;
        let rows = &self.state.sessions.rows;
        let room = f32::from(w.viewport_size().height) / z - t.header_space() - t.footer_space();
        let height = TITLE + ROW * rows.len().max(1) as f32 + 2. * (RAISED_PADDING + roll::REST);
        let height = height.min(room - 16.);
        let running = rows.iter().filter(|s| s.running).count();
        let list = uniform_list(
            "sessions-rows",
            rows.len(),
            cx.processor(|this, range: std::ops::Range<usize>, w, cx| {
                let t = tezbar_ui::tokens::tokens(w);
                range
                    .map(|index| this.session_row(index, t, cx))
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&menu.scroll)
        .flex_1()
        .min_h_0();
        let content = div()
            .absolute()
            .top(px(RAISED_PADDING * z))
            .right(px(RAISED_PADDING * z))
            .w(px((WIDTH - 2. * RAISED_PADDING) * z))
            .h(px((height - 2. * RAISED_PADDING) * z))
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(TITLE * z))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(8. * z))
                    .pl(px(12. * z))
                    .pr(px(6. * z))
                    .child(
                        div()
                            .text_size(px(13. * z))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text1)
                            .child("Sessions"),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(11.5 * z))
                            .text_color(t.text3)
                            .child(format!("{running} running")),
                    )
                    .child(
                        controls::button("sessions-new", "New", ButtonTone::Quiet, false, t)
                            .debug_selector(|| "sessions-new".into())
                            .aria_label("New session")
                            .on_click(cx.listener(|this, _, w, cx| {
                                this.close_sessions(cx);
                                this.new_session(cx);
                                this.focus.focus(w, cx);
                            })),
                    ),
            )
            .child(if rows.is_empty() {
                div()
                    .pt(px(roll::REST * z))
                    .px(px(12. * z))
                    .text_color(t.text3)
                    .child("Starting shell…")
                    .into_any_element()
            } else {
                let past = px(roll::padding(t));
                let scroll = Scroll::Uniform(menu.scroll.clone(), rows.len());
                let plate = Plate {
                    id: "sessions-plate".into(),
                    skin: Skin::glass(t),
                    radius: RAISED_RADIUS - RAISED_PADDING,
                    zoom: z,
                    top: roll::padding(t) / z + ROW * menu.chosen.min(rows.len() - 1) as f32,
                    high: ROW,
                    scroll: menu.scroll.clone(),
                };
                let list = div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(plate)
                    .child(list.pt(past).pb(past));
                roll::rolled(scroll, t, list).into_any_element()
            });
        let closing = menu.closing.is_some();
        let place = move |shell: Div, x: f32, content: Div| {
            let (extent, away) = pour(x, height);
            shell
                .absolute()
                .top(px((t.header_space() + away.y) * z))
                .right(px((tezbar_ui::tokens::GLASS_EDGE + away.x) * z))
                .opacity((x * 4.).min(1.))
                .child(
                    controls::popover("sessions-menu", "Terminal sessions", t)
                        .debug_selector(|| "sessions-menu".into())
                        .relative()
                        .w(px(extent.width * z))
                        .h(px(extent.height * z))
                        .rounded(px(RAISED_RADIUS.min(extent.height / 2.) * z))
                        .overflow_hidden()
                        .child(content.opacity(((x - 0.4) / 0.6).clamp(0., 1.))),
                )
        };
        let shell = div().on_mouse_down_out(cx.listener(|this, _, _, cx| this.close_sessions(cx)));
        if cx.reduce_motion() {
            return Some(place(shell, 1., content).into_any_element());
        }
        let (name, time) = if closing {
            ("sessions-dry", DRY)
        } else {
            ("sessions-pour", POUR)
        };
        let content = std::cell::Cell::new(Some(content));
        Some(
            shell
                .with_animation(
                    name,
                    Animation::new(time).with_easing(ease_out_quint()),
                    move |shell, x| {
                        let content = content.take().unwrap_or_else(div);
                        place(shell, if closing { 1. - x } else { x }, content)
                    },
                )
                .into_any_element(),
        )
    }
    fn session_row(&self, index: usize, t: Tokens, cx: &mut Context<Self>) -> AnyElement {
        let z = t.zoom;
        let Some(session) = self.state.sessions.rows.get(index) else {
            return div().into_any_element();
        };
        let chosen = self
            .sessions_menu
            .as_ref()
            .is_some_and(|menu| menu.chosen == index);
        let status = status(session);
        div()
            .id(("sessions-row", index))
            .debug_selector(move || format!("sessions-row-{index}"))
            .role(Role::ListBoxOption)
            .aria_label(format!("{}, {status}", session.name))
            .aria_selected(chosen)
            .w_full()
            .h(px(ROW * z))
            .flex()
            .items_center()
            .gap(px(10. * z))
            .px(px(12. * z))
            .cursor_pointer()
            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                if let Some(menu) = this.sessions_menu.as_mut().filter(|m| m.chosen != index) {
                    menu.chosen = index;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _, w, cx| {
                this.pick_session(index, cx);
                this.focus.focus(w, cx);
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(13. * z))
                            .line_height(px(18. * z))
                            .text_color(t.text1)
                            .child(session.name.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(11. * z))
                            .line_height(px(15. * z))
                            .text_color(if session.running { t.success } else { t.text3 })
                            .child(status),
                    ),
            )
            .when(index < 9, |d| {
                d.child(controls::keycap(
                    format!(
                        "{}{}",
                        if cfg!(target_os = "macos") {
                            "⌘"
                        } else {
                            "Ctrl+"
                        },
                        index + 1
                    ),
                    t,
                ))
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn the_card_pours_out_of_its_button_into_its_place() {
        let (first, away) = pour(0., 300.);
        assert_eq!((first.height, away.y), (28., -47.));
        assert_eq!(pour(1., 300.), (size(WIDTH, 300.), point(0., 0.)));
    }
}
