use gpui::{Hsla, Window, WindowAppearance, rgb, rgba};
use std::{
    cell::Cell,
    sync::atomic::{AtomicU8, Ordering},
};
static CHOICE: AtomicU8 = AtomicU8::new(0);
const NO_WINDOW: u64 = u64::MAX;
thread_local! {
    /// The one window whose sheet is drawn by the system as Liquid Glass. Windows stay on their
    /// thread; tests run on many, where the ids of windows repeat.
    static GLASS_WINDOW: Cell<u64> = const { Cell::new(NO_WINDOW) };
}
pub fn set_glass_window(w: Option<&Window>) {
    let id = w.map_or(NO_WINDOW, |w| w.window_handle().window_id().as_u64());
    GLASS_WINDOW.set(id);
}
pub fn set(choice: &str) -> Result<(), String> {
    CHOICE.store(
        match choice {
            "system" => 0,
            "light" | "white" => 1,
            "dark" => 2,
            _ => return Err("theme must be system, light or dark".into()),
        },
        Ordering::Relaxed,
    );
    Ok(())
}
#[derive(Clone, Copy)]
pub struct Tokens {
    pub zoom: f32,
    pub light: bool,
    /// The window has glass behind it: paint no sheet of our own.
    pub glass: bool,
    pub settings_panel: Hsla,
    pub settings_accent_strong: Hsla,
    pub bar_float: Hsla,
    pub panel: Hsla,
    pub field: Hsla,
    pub popover: Hsla,
    pub popover_solid: Hsla,
    pub hover: Hsla,
    pub selected: Hsla,
    pub accent: Hsla,
    pub accent_strong: Hsla,
    pub accent_hover: Hsla,
    pub link: Hsla,
    pub success: Hsla,
    pub warning: Hsla,
    pub shell: Hsla,
    pub sheet: Hsla,
    pub rim: Hsla,
    pub hairline: Hsla,
    pub pill: Hsla,
    pub pill_strong: Hsla,
    pub bar: Hsla,
    pub text1: Hsla,
    pub text2: Hsla,
    pub text3: Hsla,
    pub text4: Hsla,
    pub danger: Hsla,
}
pub fn tokens(w: &Window) -> Tokens {
    let light = match CHOICE.load(Ordering::Relaxed) {
        1 => true,
        2 => false,
        _ => matches!(
            w.appearance(),
            WindowAppearance::Light | WindowAppearance::VibrantLight
        ),
    };
    let t = palette(light, f32::from(w.rem_size()) / 16.);
    if GLASS_WINDOW.get() == w.window_handle().window_id().as_u64() {
        t.on_glass()
    } else {
        t
    }
}
impl Tokens {
    /// Height the header takes from the top of a sheet, with the gap below its capsule.
    pub fn header_space(self) -> f32 {
        if self.glass {
            GLASS_EDGE + GLASS_HEADER + GLASS_GAP
        } else {
            HEADER
        }
    }
    /// Height the footer takes from the bottom of a sheet, with the gap above its capsule.
    pub fn footer_space(self) -> f32 {
        if self.glass {
            GLASS_EDGE + GLASS_FOOTER + GLASS_GAP
        } else {
            FOOTER
        }
    }
    /// Corners of a button or tab: a capsule on glass, `flat` elsewhere.
    pub fn capsule(self, flat: f32) -> f32 {
        if self.glass { 999. } else { flat }
    }
    /// Corners of a card or a two-line row: concentric with the glass sheet around it.
    pub fn card(self, flat: f32) -> f32 {
        if self.glass { 16. } else { flat }
    }
    /// What lies on a row filled with the accent colour: the greys of the sheet vanish there.
    /// A chosen row on glass has no such fill.
    pub fn on_accent(self) -> Self {
        if self.glass {
            return self;
        }
        let white = |alpha: f32| Hsla {
            a: alpha,
            ..gpui::white()
        };
        Self {
            text1: white(1.),
            text2: white(0.94),
            text3: white(0.88),
            text4: white(0.88),
            field: white(0.16),
            hairline: white(0.2),
            ..self
        }
    }
    /// Solid fills would hide the glass, and the dimmer greys do not survive on it.
    fn on_glass(self) -> Self {
        let ink = |alpha: f32| {
            let ink: Hsla = rgb(if self.light { 0x0f172a } else { 0xffffff }).into();
            Hsla { a: alpha, ..ink }
        };
        // On light glass the same step shows with less ink.
        let fill = |light: f32, dark: f32| ink(if self.light { light } else { dark });
        Self {
            glass: true,
            // Lies over text, which must not show through.
            popover: self.popover_solid,
            sheet: gpui::transparent_black(),
            bar_float: gpui::transparent_black(),
            hairline: fill(0.08, 0.10),
            hover: fill(0.05, 0.08),
            selected: fill(0.09, 0.14),
            pill: fill(0.07, 0.10),
            pill_strong: fill(0.11, 0.15),
            // Cards and fields are a step in the same glass, not sheets laid upon it.
            bar: fill(0.035, 0.05),
            panel: fill(0.035, 0.05),
            field: fill(0.05, 0.07),
            text2: ink(0.86),
            text3: ink(0.74),
            text4: ink(0.60),
            accent: rgb(0x1f6feb).into(),
            accent_strong: rgb(0x1f6feb).into(),
            accent_hover: rgb(0x2f74e0).into(),
            link: rgb(if self.light { 0x0b57d0 } else { 0x5aa9ff }).into(),
            ..self
        }
    }
}
fn palette(light: bool, zoom: f32) -> Tokens {
    if light {
        Tokens {
            zoom,
            light: true,
            glass: false,
            settings_panel: rgb(0xffffff).into(),
            settings_accent_strong: rgb(0x3e35a5).into(),
            bar_float: rgba(0xf7f7f9d1).into(),
            panel: rgba(0xffffffb3).into(),
            field: rgba(0xffffffe6).into(),
            popover: rgba(0xfffffffa).into(),
            popover_solid: rgb(0xffffff).into(),
            hover: rgba(0x0f172a0b).into(),
            selected: rgba(0x0f172a0f).into(),
            accent: rgb(0x4f52d9).into(),
            accent_strong: rgb(0x5b5ef0).into(),
            // White button text must retain AA contrast in its hover state.
            accent_hover: rgb(0x6063e6).into(),
            link: rgb(0x4c44c1).into(),
            // The legacy light status colours failed AA as normal-size text on the sheet.
            success: rgb(0x047857).into(),
            warning: rgb(0xb45309).into(),
            shell: rgb(0xf1f4f9).into(),
            sheet: if cfg!(windows) {
                rgb(0xfafafb).into()
            } else {
                rgba(0xfafafbf5).into()
            },
            rim: rgba(0x0f172a33).into(),
            hairline: rgba(0x0f172a1a).into(),
            pill: rgba(0x0f172a0d).into(),
            pill_strong: rgba(0x0f172a12).into(),
            bar: rgba(0x0f172a06).into(),
            text1: rgb(0x1b2539).into(),
            text2: rgb(0x3e4c65).into(),
            text3: rgb(0x5b6a81).into(),
            text4: rgb(0x637187).into(),
            danger: rgb(0xdc2626).into(),
        }
    } else {
        Tokens {
            zoom,
            light: false,
            glass: false,
            settings_panel: rgb(0x12141a).into(),
            settings_accent_strong: rgb(0xa8aaff).into(),
            bar_float: rgba(0x16171bc7).into(),
            panel: rgba(0xffffff06).into(),
            field: rgba(0x00000038).into(),
            popover: rgba(0x202126fa).into(),
            popover_solid: rgb(0x202126).into(),
            hover: rgba(0xffffff0d).into(),
            selected: rgba(0xffffff12).into(),
            accent: rgb(0x4f52d9).into(),
            accent_strong: rgb(0x5b5ef0).into(),
            accent_hover: rgb(0x6063e6).into(),
            link: rgb(0x8b8df7).into(),
            success: rgb(0x34d399).into(),
            warning: rgb(0xfbbf24).into(),
            shell: rgb(0x0a0b0e).into(),
            sheet: if cfg!(windows) {
                rgb(0x1c1d21).into()
            } else {
                rgba(0x1c1d21f2).into()
            },
            rim: rgba(0xffffff14).into(),
            hairline: rgba(0xffffff11).into(),
            pill: rgba(0xffffff0f).into(),
            pill_strong: rgba(0xffffff17).into(),
            bar: rgba(0x00000029).into(),
            text1: rgb(0xf5f6fa).into(),
            text2: rgb(0xbcbec8).into(),
            text3: rgb(0x979ba7).into(),
            text4: rgb(0x5e6270).into(),
            danger: rgb(0xf87171).into(),
        }
    }
}

pub const HEADER: f32 = 44.;
pub const ROW: f32 = 36.;
/// On glass everything lies in one sheet. The controls float this far from its edges, as drops
/// whose round ends are concentric with its corners.
pub const GLASS_EDGE: f32 = 14.;
pub const GLASS_RADIUS: f32 = 36.;
pub const GLASS_ROW: f32 = 44.;
pub const GLASS_ROW_RADIUS: f32 = 16.;
pub const GLASS_HEADER: f32 = 50.;
pub const GLASS_FOOTER: f32 = 42.;
pub const GLASS_GAP: f32 = 8.;
pub const FOOTER: f32 = 32.;
pub const SHEET_RADIUS: f32 = 18.;
pub const PANEL_RADIUS: f32 = 10.;
pub const ROW_RADIUS: f32 = 8.;
pub const FIELD_RADIUS: f32 = 7.;
pub const CHIP_RADIUS: f32 = 5.;
pub const SPACING: [f32; 6] = [4., 8., 12., 16., 20., 24.];
pub const TYPE_SCALE: [f32; 8] = [15., 13.5, 13., 12.5, 12., 11., 10.5, 10.];
#[derive(Clone, Copy, Debug)]
pub struct Metrics {
    pub zoom: f32,
    pub reduced_motion: bool,
}
impl Default for Metrics {
    fn default() -> Self {
        Self {
            zoom: 1.,
            reduced_motion: false,
        }
    }
}
impl Metrics {
    pub fn for_window(w: &Window, cx: &gpui::App) -> Self {
        Self {
            zoom: f32::from(w.rem_size()) / 16.,
            reduced_motion: cx.reduce_motion(),
        }
    }
    pub fn set_zoom(&mut self, zoom: f32) {
        self.zoom = if zoom.is_finite() {
            zoom.clamp(0.75, 2.)
        } else {
            1.
        };
    }
    pub fn px(self, value: f32) -> gpui::Pixels {
        gpui::px(value * self.zoom)
    }
    pub fn surface_duration(self) -> std::time::Duration {
        std::time::Duration::from_millis(if self.reduced_motion { 0 } else { 90 })
    }
}
static FONTS: std::sync::OnceLock<(gpui::SharedString, gpui::SharedString)> =
    std::sync::OnceLock::new();
pub fn font_family(cx: &gpui::App, mono: bool) -> gpui::SharedString {
    let fonts = FONTS.get_or_init(|| (choose_font(cx, false), choose_font(cx, true)));
    if mono {
        fonts.1.clone()
    } else {
        fonts.0.clone()
    }
}
/// The installed monospace family for call sites without an `App`. GPUI has no CSS-style
/// `monospace` alias, so `font_family("monospace")` silently falls back to the UI font.
/// Surfaces render inside a sheet that already resolved [`font_family`]; before that,
/// Menlo ships with every macOS.
pub fn mono_family() -> gpui::SharedString {
    FONTS
        .get()
        .map(|fonts| fonts.1.clone())
        .unwrap_or_else(|| "Menlo".into())
}
fn choose_font(cx: &gpui::App, mono: bool) -> gpui::SharedString {
    let available = cx.text_system().all_font_names();
    let choices: &[&str] = if mono {
        &["Geist Mono", "SF Mono", "Menlo", "Consolas"]
    } else {
        &["Geist", ".SystemUIFont", "Segoe UI"]
    };
    choices
        .iter()
        .find(|name| available.iter().any(|font| font.as_str() == **name))
        .copied()
        .unwrap_or(if mono { "monospace" } else { ".SystemUIFont" })
        .into()
}

#[cfg(test)]
mod repair_tests {
    use super::*;
    fn contrast(foreground: Hsla, background: gpui::Rgba) -> f64 {
        let luminance = |color: gpui::Rgba| {
            [color.r, color.g, color.b]
                .into_iter()
                .zip([0.2126, 0.7152, 0.0722])
                .map(|(value, weight)| {
                    let value = value as f64;
                    weight
                        * if value <= 0.04045 {
                            value / 12.92
                        } else {
                            ((value + 0.055) / 1.055).powf(2.4)
                        }
                })
                .sum::<f64>()
        };
        let a = luminance(background.blend(foreground.into()));
        let b = luminance(background);
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }
    #[test]
    fn tokens_contrast_test() {
        let mut failures = Vec::new();
        for light in [false, true] {
            // Test the same palette consumed by tokens(window), including translucent fills.
            let t = palette(light, 1.);
            let sheet = gpui::Rgba::from(t.shell).blend(t.sheet.into());
            let mut check = |text, fill, name| {
                let ratio = contrast(text, fill);
                if ratio < 4.5 {
                    failures.push(format!("light={light} {name}: {ratio:.3}"));
                }
            };
            for (name, fill) in [
                ("sheet", t.sheet),
                ("footer", t.bar_float),
                ("panel", t.panel),
                ("field", t.field),
                ("popover", t.popover),
                ("solid popover", t.popover_solid),
                ("selected", t.selected),
                ("hover", t.hover),
                ("pill", t.pill_strong),
            ] {
                let fill = sheet.blend(fill.into());
                for (text_name, text) in
                    [("text1", t.text1), ("text2", t.text2), ("text3", t.text3)]
                {
                    check(text, fill, format!("{text_name} on {name}"));
                }
            }
            for (name, text) in [
                ("danger", t.danger),
                ("success", t.success),
                ("warning", t.warning),
                ("link", t.link),
            ] {
                check(text, sheet, format!("{name} on sheet"));
                check(
                    text,
                    sheet.blend(t.bar_float.into()),
                    format!("{name} on footer"),
                );
                check(
                    text,
                    t.settings_panel.into(),
                    format!("{name} on Settings panel"),
                );
            }
            for (name, text) in [
                ("text1", t.text1),
                ("text2", t.text2),
                ("text3", t.text3),
                ("strong link", t.settings_accent_strong),
            ] {
                check(
                    text,
                    t.settings_panel.into(),
                    format!("{name} on Settings panel"),
                );
            }
            for (name, fill) in [
                ("accent", t.accent),
                ("primary button", t.accent_strong),
                ("button hover", t.accent_hover),
            ] {
                check(
                    rgb(0xffffff).into(),
                    sheet.blend(fill.into()),
                    format!("white on {name}"),
                );
            }
            // text4 is reserved for placeholder/disabled text, the sole spec exemption.
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }
    #[gpui::test]
    fn launcher_bar_and_float_are_distinct_and_os_motion_is_consumed(
        cx: &mut gpui::TestAppContext,
    ) {
        struct View;
        impl gpui::Render for View {
            fn render(
                &mut self,
                _: &mut Window,
                _: &mut gpui::Context<Self>,
            ) -> impl gpui::IntoElement {
                gpui::div()
            }
        }
        let (_, cx) = cx.add_window_view(|_, _| View);
        cx.update(|w, cx| {
            let t = tokens(w);
            assert_ne!(t.bar, t.bar_float);
            let mut footer = crate::controls::footer(t);
            assert_eq!(
                gpui::Styled::style(&mut footer).background,
                Some(gpui::Fill::from(t.bar_float))
            );
            assert_ne!(t.panel, t.settings_panel);
            cx.set_reduce_motion(true);
            assert!(Metrics::for_window(w, cx).surface_duration().is_zero());
        });
    }
    #[::core::prelude::v1::test]
    fn small_text_reads_on_a_chosen_row() {
        for light in [true, false] {
            let t = palette(light, 1.).on_accent();
            let fill = gpui::Rgba::from(t.accent);
            for ink in [t.text1, t.text2, t.text3, t.text4] {
                let ratio = contrast(fill.blend(ink.into()).into(), fill);
                assert!(ratio >= 4.5, "contrast {ratio}");
            }
        }
    }
}
