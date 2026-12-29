//! The slider for how fast the launcher appears.
use super::*;
use std::{cell::Cell, rc::Rc};
use tezbar_ui::tokens::Tokens;

/// Where the slider was last painted.
pub(super) type Track = Rc<Cell<Option<Bounds<Pixels>>>>;
const WIDTH: f32 = 220.;
const BEAD: f32 = 18.;
const LAST: usize = OpenSpeed::ALL.len() - 1;

/// The stop nearest to `x`, counted from the left edge of a slider `width` wide.
fn stop_at(x: f32, width: f32) -> usize {
    let part = (x - BEAD / 2.) / (width - BEAD).max(1.);
    (part.clamp(0., 1.) * LAST as f32).round() as usize
}
impl SettingsContent {
    fn speed_stop(&self) -> usize {
        OpenSpeed::ALL
            .iter()
            .position(|speed| *speed == self.state.open_speed)
            .unwrap_or(0)
    }
    fn set_speed_stop(&mut self, stop: usize, w: &mut Window, cx: &mut Context<Self>) {
        let speed = OpenSpeed::ALL[stop.min(LAST)];
        // A drag passes the same stop many times; only a new one is saved.
        if speed != self.state.open_speed {
            self.action(Action::OpenSpeed(speed), w, cx);
            cx.notify();
        }
    }
    fn speed_pointer(&mut self, at: Point<Pixels>, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(b) = self.speed_track.get() {
            let stop = stop_at(f32::from(at.x - b.left()), f32::from(b.size.width));
            self.set_speed_stop(stop, w, cx);
        }
    }
    pub(super) fn speed_slider(&self, t: Tokens, cx: &mut Context<Self>) -> Stateful<Div> {
        let stop = self.speed_stop();
        let left = |stop: usize| BEAD / 2. + (WIDTH - BEAD) * stop as f32 / LAST as f32;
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
            .id("open-speed-slider")
            .debug_selector(|| "open-speed-slider".into())
            .role(Role::Slider)
            .aria_label("Appearing speed")
            .aria_value(self.state.open_speed.label())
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
                cx.listener(|v, e: &MouseDownEvent, w, cx| {
                    v.speed_drag = true;
                    v.speed_pointer(e.position, w, cx);
                }),
            )
            .on_key_down(cx.listener(|v, e: &KeyDownEvent, w, cx| {
                let stop = v.speed_stop();
                let next = match e.keystroke.key.as_str() {
                    "left" | "down" => stop.saturating_sub(1),
                    "right" | "up" => stop + 1,
                    "home" => 0,
                    "end" => LAST,
                    _ => return,
                };
                v.set_speed_stop(next, w, cx);
                cx.stop_propagation();
            }))
            .child(bar(WIDTH - BEAD).bg(t.pill_strong))
            .child(bar(left(stop) - BEAD / 2.).bg(t.accent))
            .children((0..=LAST).map(|at| {
                div()
                    .absolute()
                    .left(px(left(at) - 3.))
                    .top(px(BEAD / 2. - 3.))
                    .size(px(6.))
                    .rounded_full()
                    .bg(if at <= stop { t.accent } else { t.text4 })
            }))
            .child(
                div()
                    .absolute()
                    .left(px(left(stop) - BEAD / 2.))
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
                                if !v.speed_drag {
                                } else if e.pressed_button == Some(MouseButton::Left) {
                                    v.speed_pointer(e.position, w, cx);
                                } else {
                                    v.speed_drag = false;
                                }
                            });
                        });
                        w.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
                            if phase == DispatchPhase::Bubble && e.button == MouseButton::Left {
                                let _ = up.update(cx, |v, _| v.speed_drag = false);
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
    fn every_position_belongs_to_the_nearest_stop() {
        assert_eq!(stop_at(-40., WIDTH), 0);
        assert_eq!(stop_at(BEAD / 2., WIDTH), 0);
        assert_eq!(stop_at(WIDTH / 3., WIDTH), 1);
        assert_eq!(stop_at(WIDTH * 2. / 3., WIDTH), 2);
        assert_eq!(stop_at(WIDTH + 40., WIDTH), LAST);
        assert_eq!(stop_at(10., 0.), LAST);
    }
}
