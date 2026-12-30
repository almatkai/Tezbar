//! The slider for how long the launcher takes to open.
use super::*;
use std::{cell::Cell, rc::Rc};
use tezbar_ui::tokens::Tokens;

/// Where the slider was last painted.
pub(super) type Track = Rc<Cell<Option<Bounds<Pixels>>>>;
const WIDTH: f32 = 240.;
const BEAD: f32 = 18.;
/// Milliseconds between two positions.
const STEP: u16 = 10;

/// The time at `x`, counted from the left edge of a slider `width` wide.
fn millis_at(x: f32, width: f32) -> u16 {
    let part = ((x - BEAD / 2.) / (width - BEAD).max(1.)).clamp(0., 1.);
    (part * f32::from(OPEN_MILLIS_MAX / STEP)).round() as u16 * STEP
}
impl SettingsContent {
    pub(super) fn open_millis(&self) -> u16 {
        let glass = self.state.look != Look::Classic && crate::windows::glass::available();
        self.speed_drag
            .unwrap_or_else(|| self.state.open_millis(glass))
    }
    fn speed_pointer(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        if let Some(b) = self.speed_track.get() {
            let millis = millis_at(f32::from(at.x - b.left()), f32::from(b.size.width));
            if self.speed_drag.replace(millis) != Some(millis) {
                cx.notify();
            }
        }
    }
    /// One drag passes dozens of positions; only the last one is saved.
    fn speed_release(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(millis) = self.speed_drag.take() {
            self.action(Action::OpenMillis(millis), w, cx);
            cx.notify();
        }
    }
    pub(super) fn speed_slider(&self, t: Tokens, cx: &mut Context<Self>) -> Stateful<Div> {
        let millis = self.open_millis();
        let filled = (WIDTH - BEAD) * f32::from(millis) / f32::from(OPEN_MILLIS_MAX);
        let bar = |width: f32| {
            div()
                .absolute()
                .left(px(BEAD / 2.))
                .top(px(BEAD / 2. - 2.))
                .w(px(width))
                .h(px(4.))
                .rounded_full()
        };
        let track = self.speed_track.clone();
        let view = cx.entity().downgrade();
        let up = view.clone();
        div()
            .id("open-millis-slider")
            .debug_selector(|| "open-millis-slider".into())
            .role(Role::Slider)
            .aria_label("Opening time")
            .aria_value(format!("{millis} ms"))
            .tab_index(0)
            .relative()
            .flex_shrink_0()
            .w(px(WIDTH))
            .h(px(BEAD))
            .rounded_full()
            .cursor_pointer()
            .focus_visible(move |d| d.bg(t.selected))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|v, e: &MouseDownEvent, _, cx| v.speed_pointer(e.position, cx)),
            )
            .on_key_down(cx.listener(|v, e: &KeyDownEvent, w, cx| {
                let millis = v.open_millis();
                let next = match e.keystroke.key.as_str() {
                    "left" | "down" => millis.saturating_sub(STEP),
                    "right" | "up" => millis + STEP,
                    "pagedown" => millis.saturating_sub(10 * STEP),
                    "pageup" => millis + 10 * STEP,
                    "home" => 0,
                    "end" => OPEN_MILLIS_MAX,
                    _ => return,
                }
                .min(OPEN_MILLIS_MAX);
                if next != millis {
                    v.action(Action::OpenMillis(next), w, cx);
                    cx.notify();
                }
                cx.stop_propagation();
            }))
            .child(bar(WIDTH - BEAD).bg(t.pill_strong))
            .child(bar(filled).bg(t.accent))
            .child(
                div()
                    .absolute()
                    .left(px(filled))
                    .top(px(0.))
                    .size(px(BEAD))
                    .rounded_full()
                    .bg(white())
                    .border_1()
                    .border_color(t.hairline)
                    .shadow_sm(),
            )
            .child(
                canvas(
                    move |b, _, _| track.set(Some(b)),
                    move |_, _, w, _| {
                        // The window follows the drag, so it goes on beside the slider and ends
                        // wherever the button is released.
                        w.on_mouse_event(move |e: &MouseMoveEvent, phase, w, cx| {
                            if phase != DispatchPhase::Bubble {
                                return;
                            }
                            let _ = view.update(cx, |v, cx| {
                                if v.speed_drag.is_none() {
                                } else if e.pressed_button == Some(MouseButton::Left) {
                                    v.speed_pointer(e.position, cx);
                                } else {
                                    v.speed_release(w, cx);
                                }
                            });
                        });
                        w.on_mouse_event(move |e: &MouseUpEvent, phase, w, cx| {
                            if phase == DispatchPhase::Bubble && e.button == MouseButton::Left {
                                let _ = up.update(cx, |v, cx| v.speed_release(w, cx));
                            }
                        });
                    },
                )
                .absolute()
                .size_full(),
            )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn the_whole_range_is_within_reach() {
        assert_eq!(millis_at(-40., WIDTH), 0);
        assert_eq!(millis_at(BEAD / 2., WIDTH), 0);
        assert_eq!(millis_at(WIDTH / 2., WIDTH), OPEN_MILLIS_MAX / 2);
        assert_eq!(millis_at(WIDTH + 40., WIDTH), OPEN_MILLIS_MAX);
        assert_eq!(millis_at(10., 0.), OPEN_MILLIS_MAX);
        for x in 0..=WIDTH as u16 {
            assert_eq!(millis_at(x.into(), WIDTH) % STEP, 0);
        }
        // Every position can be picked with the pointer.
        let picked: std::collections::BTreeSet<_> = (0..=WIDTH as u16)
            .map(|x| millis_at(x.into(), WIDTH))
            .collect();
        assert_eq!(picked.len(), usize::from(OPEN_MILLIS_MAX / STEP) + 1);
    }
}
