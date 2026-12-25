//! The System Monitor on Liquid Glass: round vessels filled as high as the load.
use crate::surfaces::command_bar::icons;
use gpui::{prelude::*, *};
use std::{
    cell::RefCell,
    collections::HashMap,
    rc::Rc,
    time::{Duration, Instant},
};
use tezbar_ui::tokens::Tokens;

macro_rules! lucide {
    ($body:literal) => {
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">"#,
            $body,
            "</svg>"
        )
    };
}
const CHIP: &str = lucide!(
    r#"<rect x="5" y="5" width="14" height="14" rx="2.5"/><rect x="9.5" y="9.5" width="5" height="5" rx="1"/><path d="M9 2v3M15 2v3M9 19v3M15 19v3M2 9h3M2 15h3M19 9h3M19 15h3"/>"#
);
const MEMORY: &str = lucide!(
    r#"<path d="M4 7h16a2 2 0 0 1 2 2v6a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V9a2 2 0 0 1 2-2zM7 11v2M12 11v2M17 11v2M6 17v2.5M10 17v2.5M14 17v2.5M18 17v2.5"/>"#
);
const BATTERY: &str = lucide!(
    r#"<rect x="2" y="7" width="17" height="10" rx="2.5"/><path d="M22 11v2M6 10.5v3M10 10.5v3"/>"#
);
const DRIVE: &str = lucide!(
    r#"<path d="M22 12H2M5.5 5.1 2 12v6a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-6l-3.5-6.9A2 2 0 0 0 16.8 4H7.2a2 2 0 0 0-1.7 1.1zM6 16h.01M10 16h.01"/>"#
);
const HEART: &str = lucide!(
    r#"<path d="M20.8 5.6a5.5 5.5 0 0 0-7.8 0L12 6.6l-1-1a5.5 5.5 0 0 0-7.8 7.8L12 22l8.8-8.6a5.5 5.5 0 0 0 0-7.8z"/>"#
);
const NETWORK: &str = lucide!(r#"<path d="m7 4-4 4 4 4M3 8h13M17 12l4 4-4 4M21 16H8"/>"#);
const HEAT: &str =
    lucide!(r#"<path d="M14 14.8V4a2 2 0 0 0-4 0v10.8a4.5 4.5 0 1 0 4 0zM12 9v9"/>"#);

const FLOW: Duration = Duration::from_millis(900);
/// The liquid in one vessel. A new level is reached in one movement, with waves that calm down.
#[derive(Clone, Copy, Debug)]
struct Tide {
    from: f32,
    to: f32,
    began: Option<Instant>,
}
impl Tide {
    fn new(level: f32) -> Self {
        Self {
            from: 0.,
            to: level,
            began: None,
        }
    }
    fn aim(&mut self, level: f32, still: bool, now: Instant) {
        // A load is never quite the same twice; what nobody can see does not move.
        if still || (level - self.to).abs() < 0.01 {
            if still {
                *self = Self::new(level);
            }
            return;
        }
        *self = Self {
            from: self.at(now).0,
            to: level,
            began: Some(now),
        };
    }
    /// How full it is and how high its waves are, 0 to 1 each.
    fn at(&self, now: Instant) -> (f32, f32) {
        let Some(began) = self.began else {
            return (self.to, 0.);
        };
        let x = now.saturating_duration_since(began).as_secs_f32() / FLOW.as_secs_f32();
        if x >= 1. {
            return (self.to, 0.);
        }
        let eased = 1. - (1. - x).powi(3);
        (
            self.from + (self.to - self.from) * eased,
            (1. - x) * (x * 8.).min(1.),
        )
    }
}
#[derive(Clone, Default)]
pub(super) struct Tides(Rc<RefCell<HashMap<&'static str, Tide>>>);

/// The outline of the liquid in a circle around the origin: its surface from left to right, then
/// back along the bottom.
fn liquid(radius: f32, level: f32, wave: f32, phase: f32) -> Vec<(f32, f32)> {
    const STEPS: usize = 36;
    let surface = radius - 2. * radius * level;
    let edge = |x: f32| (radius * radius - x * x).max(0.).sqrt();
    let x = |i: usize| -radius * (std::f32::consts::PI * i as f32 / STEPS as f32).cos();
    let top = (0..=STEPS).map(|i| {
        let x = x(i);
        let y = surface + wave * (x / radius * 4. + phase).sin();
        (x, y.clamp(-edge(x), edge(x)))
    });
    let bottom = (0..=STEPS).rev().map(|i| (x(i), edge(x(i))));
    top.chain(bottom).collect()
}
/// Calm below 65 %, a warning above it, red from 85 % on. A battery is the other way round.
pub(super) fn load_color(percent: f64, calm: u32) -> u32 {
    match percent {
        p if p >= 85. => 0xfb7185,
        p if p >= 65. => 0xfbbf24,
        _ => calm,
    }
}
pub(super) fn charge_color(percent: f64) -> u32 {
    match percent {
        p if p <= 20. => 0xfb7185,
        p if p <= 40. => 0xfbbf24,
        _ => 0x34d399,
    }
}
fn glint(t: Tokens) -> BoxShadow {
    BoxShadow {
        color: white().opacity(if t.light { 0.9 } else { 0.20 }),
        offset: point(px(0.), px(t.zoom)),
        blur_radius: px(t.zoom),
        spread_radius: px(0.),
        inset: true,
    }
}
fn pour(from: Hsla, to: Hsla) -> Background {
    linear_gradient(180., linear_color_stop(from, 0.), linear_color_stop(to, 1.))
}
/// A pane of glass lying on the sheet, lit from above. `tint` colours it.
pub(super) fn pane(d: Stateful<Div>, radius: f32, tint: Option<u32>, t: Tokens) -> Stateful<Div> {
    let (color, top, bottom) = match (tint, t.light) {
        (Some(tint), true) => (rgb(tint).into(), 0.30, 0.14),
        (Some(tint), false) => (rgb(tint).into(), 0.20, 0.07),
        (None, true) => (white(), 0.55, 0.28),
        (None, false) => (white(), 0.10, 0.035),
    };
    d.rounded(px(radius * t.zoom))
        .border_1()
        .border_color(white().opacity(if t.light { 0.6 } else { 0.10 }))
        .bg(pour(color.opacity(top), color.opacity(bottom)))
        .shadow(vec![glint(t)])
}
/// A round glass filled to `percent`.
pub(super) fn vessel(
    id: &'static str,
    name: &'static str,
    percent: f64,
    color: u32,
    tides: &Tides,
    t: Tokens,
) -> Stateful<Div> {
    let percent = if percent.is_finite() {
        percent.clamp(0., 100.)
    } else {
        0.
    };
    let level = (percent / 100.) as f32;
    let tides = tides.clone();
    let z = t.zoom;
    let icon = match id {
        "monitor-stat-cpu" => CHIP,
        "monitor-stat-memory" => MEMORY,
        _ => BATTERY,
    };
    let edge = 58. * z;
    div()
        .id(SharedString::from(format!("vessel-{id}")))
        .debug_selector(move || format!("vessel-{id}"))
        .role(Role::ProgressIndicator)
        .aria_label(format!("{name}: {percent:.0}%"))
        .relative()
        .size(px(edge))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .border_1()
        .border_color(white().opacity(if t.light { 0.85 } else { 0.20 }))
        .bg(if t.light {
            pour(black().opacity(0.07), black().opacity(0.02))
        } else {
            pour(black().opacity(0.26), black().opacity(0.10))
        })
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, _, w, cx| {
                    let now = Instant::now();
                    let (level, wave) = {
                        let mut tides = tides.0.borrow_mut();
                        let tide = tides.entry(id).or_insert_with(|| Tide::new(0.));
                        tide.aim(level, cx.reduce_motion(), now);
                        tide.at(now)
                    };
                    if wave > 0. {
                        w.request_animation_frame();
                    }
                    let center = bounds.center();
                    // A rim of clear glass stays around the liquid.
                    let radius = f32::from(bounds.size.width) / 2. - 2.5 * z;
                    let tint: Hsla = rgb(color).into();
                    // A drop stays at the bottom, and the full one still has a surface.
                    let level = 0.05 + level * 0.89;
                    let time = (1. - wave) * 9.;
                    for (phase, lift, top, bottom) in
                        [(2.4 - time, 0.035, 0.42, 0.42), (time, 0., 0.95, 0.70)]
                    {
                        let height = (1.3 + 3.2 * wave) * z;
                        let points = liquid(radius, level + lift, height, phase);
                        let mut path = PathBuilder::fill();
                        for (i, (x, y)) in points.into_iter().enumerate() {
                            let at = center + point(px(x), px(y));
                            if i == 0 {
                                path.move_to(at)
                            } else {
                                path.line_to(at)
                            }
                        }
                        path.close();
                        if let Ok(path) = path.build() {
                            w.paint_path(path, pour(tint.opacity(top), tint.opacity(bottom)));
                        }
                    }
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
        // The light falls on the glass in front of the liquid.
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .rounded_full()
                .shadow(vec![BoxShadow {
                    color: white().opacity(if t.light { 0.95 } else { 0.42 }),
                    offset: point(px(0.), px(1.5 * z)),
                    blur_radius: px(2. * z),
                    spread_radius: px(0.),
                    inset: true,
                }]),
        )
        .child(
            svg()
                .data(icon.as_bytes())
                .size(px(22. * z))
                // The dark ink of the light theme until the liquid reaches the icon.
                .text_color(if t.light && percent < 50. {
                    t.text1
                } else {
                    white()
                }),
        )
}
/// A tube of glass, filled from the left.
pub(super) fn tube(value: f64, name: &'static str, color: u32, t: Tokens) -> Stateful<Div> {
    let value = if value.is_finite() {
        value.clamp(0., 100.)
    } else {
        0.
    };
    let tint: Hsla = rgb(color).into();
    div()
        .id(SharedString::from(format!("meter-{name}")))
        .role(Role::ProgressIndicator)
        .aria_label(format!("{name}: {value:.0}%"))
        .h(px(12. * t.zoom))
        .w_full()
        .p(px(2. * t.zoom))
        .rounded_full()
        .border_1()
        .border_color(white().opacity(if t.light { 0.7 } else { 0.12 }))
        .bg(black().opacity(if t.light { 0.07 } else { 0.22 }))
        .child(
            div()
                .h_full()
                .min_w(px(8. * t.zoom))
                .w(relative((value / 100.) as f32))
                .rounded_full()
                .bg(pour(tint, tint.opacity(0.72)))
                .shadow(vec![BoxShadow {
                    color: white().opacity(0.5),
                    ..glint(t)
                }]),
        )
}
/// The title of a card behind a small disc, like the rows of the launcher.
pub(super) fn heading(title: &'static str, t: Tokens) -> Div {
    let (color, icon) = match title {
        "Storage" => (0xf59e0b, DRIVE),
        "Battery Health" => (0x10b981, HEART),
        "Processor & GPU" => (0x0ea5e9, CHIP),
        "Network Activity" => (0x8b5cf6, NETWORK),
        _ => (0xf43f5e, HEAT),
    };
    div()
        .flex()
        .items_center()
        .gap(px(8. * t.zoom))
        .child(
            icons::disc(color, 22. * t.zoom, t).child(
                svg()
                    .data(icon.as_bytes())
                    .size(px(12. * t.zoom))
                    .text_color(icons::disc_ink(color, t.light)),
            ),
        )
        .child(
            div()
                .text_size(px(12. * t.zoom))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.text1)
                .child(title),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::core::prelude::v1::test;
    #[test]
    fn a_new_level_flows_in_and_comes_to_rest() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut tide = Tide::new(0.);
        tide.aim(0.8, false, at(0));
        assert_eq!(tide.at(at(0)).0, 0.);
        let (half, wave) = tide.at(at(300));
        assert!(half > 0.3 && half < 0.8 && wave > 0.);
        // The next reading arrives on the way: it goes on from there.
        tide.aim(0.2, false, at(300));
        assert!((tide.at(at(300)).0 - half).abs() < 0.001);
        assert_eq!(tide.at(at(1200)), (0.2, 0.));
        tide.aim(0.205, false, at(1300));
        assert_eq!(tide.at(at(1301)).1, 0., "too little to see");
        tide.aim(0.9, true, at(1400));
        assert_eq!(tide.at(at(1400)), (0.9, 0.), "reduced motion");
    }
    #[test]
    fn the_liquid_stays_in_its_vessel() {
        for level in [0.05, 0.5, 0.94] {
            for (x, y) in liquid(25., level, 4., 1.) {
                assert!(x.hypot(y) < 25.01, "{level}: {x} {y}");
            }
        }
        let depth = |level: f32| {
            let points = liquid(25., level, 0., 0.);
            points[points.len() / 4].1
        };
        assert!(depth(0.9) < depth(0.5) && depth(0.5) < depth(0.1));
    }
    #[test]
    fn an_empty_battery_warns_and_an_idle_processor_does_not() {
        assert_eq!(charge_color(9.), load_color(98., 0));
        assert_eq!(charge_color(90.), 0x34d399);
        assert_eq!(load_color(12., 0x38bdf8), 0x38bdf8);
    }
}
