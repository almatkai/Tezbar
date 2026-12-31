//! Feeds the painted geometry of this frame to the window's Liquid Glass.
use super::*;
use crate::windows::glass::{Glass, Layout, Lens, Optics, Pane};
use tezbar_ui::glass::{Chrome, set_lens, take_chrome};
use tezbar_ui_model::{extensions::runtime::NodeKind, router::Surface};
pub(super) struct Integration {
    glass: Glass,
    screen: Option<Screen>,
    /// The next frame shows another screen: does it lie deeper than the last one?
    turn: Option<bool>,
}
/// What fills the window, as far as a change of it is a change of screens.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Screen {
    /// 0 is the launcher itself.
    depth: u8,
    surface: Option<Surface>,
    /// An extension opens screens of its own.
    page: Option<(String, NodeKind)>,
}
impl Integration {
    pub(super) fn install(w: &Window) -> Option<Self> {
        let glass = Glass::install(w)?;
        // Replaces GPUI's own window blur; the glass samples the desktop directly.
        w.set_background_appearance(WindowBackgroundAppearance::Transparent);
        tokens::set_glass_window(Some(w));
        set_lens(glass.has_lens());
        Some(Self {
            glass,
            screen: None,
            turn: None,
        })
    }
    fn remove(self, w: &Window) {
        self.glass.remove();
        w.set_background_appearance(WindowBackgroundAppearance::Blurred);
        tokens::set_glass_window(None);
        set_lens(false);
    }
}
impl Launcher {
    /// Puts the glass on or takes it off, as the saved preference says.
    pub(crate) fn apply_look(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let wanted = self.state.look != Look::Classic;
        if wanted == self.glass.is_some() {
            // The next frame changes the glass itself.
            cx.notify();
            return;
        }
        match self.glass.take() {
            Some(it) => it.remove(w),
            None => self.glass = Integration::install(w),
        }
        if self.visible {
            self.open_glass(w, cx);
        }
        cx.notify();
    }
    pub(super) fn open_glass(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.mode_shift.reset();
        self.home_view.reset();
        if let Some(it) = &mut self.glass {
            let millis = self.state.open_millis(true);
            it.glass.open(cx.reduce_motion(), f64::from(millis) / 1000.);
            // It pours out with whatever is in it.
            (it.screen, it.turn) = (None, None);
            self.tick_glass(w, cx);
        }
    }
    /// The lens floats above everything GPUI paints, so popovers and drags switch it off and
    /// the selected row falls back to its painted highlight.
    pub(super) fn lens_active(&self) -> bool {
        self.glass.as_ref().is_some_and(|it| it.glass.has_lens())
            && self.menu.is_none()
            && !self.tip_shown()
            && !self.drag.as_ref().is_some_and(|drag| drag.active)
    }
    pub(super) fn screen(&self, cx: &App) -> Screen {
        let surface = self.navigation.as_ref().map(|n| n.surface.clone());
        let page = (surface == Some(Surface::ExtensionRuntime))
            .then(|| self.extensions.runtime.as_ref()?.read(cx).page())
            .flatten();
        let list = page
            .as_ref()
            .is_none_or(|(_, kind)| matches!(kind, NodeKind::List | NodeKind::Grid));
        Screen {
            depth: match surface {
                None => u8::from(self.terminal_settings),
                Some(_) if list => 1,
                Some(_) => 2,
            },
            surface,
            page,
        }
    }
    /// Wraps whichever surface is mounted; the trailing canvas paints after all of it.
    pub(super) fn with_glass(&mut self, surface: AnyElement, cx: &mut Context<Self>) -> AnyElement {
        let screen = self.screen(cx);
        let Some(it) = &mut self.glass else {
            return surface;
        };
        if let Some(last) = it.screen.replace(screen.clone())
            && last != screen
        {
            it.turn = Some(screen.depth >= last.depth);
        }
        take_chrome();
        let view = cx.entity();
        div()
            .relative()
            .size_full()
            .child(surface)
            .child(
                canvas(
                    |_, _, _| (),
                    move |window, _, w, cx| {
                        view.update(cx, |this, cx| this.sync_glass(window, w, cx));
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .into_any_element()
    }
    fn sync_glass(&mut self, window: Bounds<Pixels>, w: &mut Window, cx: &mut Context<Self>) {
        let light = tokens::tokens(w).light;
        let Chrome { row, panes } = take_chrome();
        let optics = match self.state.look {
            Look::Frosted => Optics::Frosted,
            _ => Optics::Clear(self.state.clarity),
        };
        let viewport = row.as_ref().map_or(window, |row| row.clip.intersect(&window));
        let lens = row.map(|row| Lens {
            key: row.key.to_string(),
            rect: row.bounds.into(),
        });
        if let Some(it) = &mut self.glass {
            let turn = it.turn.take();
            let layout = Layout {
                size: (f64::from(window.size.width), f64::from(window.size.height)),
                body: window.into(),
                lens,
                viewport: viewport.into(),
                panes: panes
                    .into_iter()
                    .map(|pane| Pane {
                        rect: pane.bounds.into(),
                        radius: f64::from(pane.radius),
                    })
                    .collect(),
                light,
                optics,
            };
            it.glass.set(layout, turn);
            self.tick_glass(w, cx);
        }
    }
    /// Moves only the glass: no frame of the content is re-rendered for it.
    fn tick_glass(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(it) = &mut self.glass else { return };
        if std::mem::replace(&mut it.glass.ticking, true) {
            return;
        }
        cx.on_next_frame(w, |this, w, cx| {
            let Some(it) = &mut this.glass else { return };
            it.glass.ticking = false;
            if it.glass.tick() {
                this.tick_glass(w, cx);
            }
        });
    }
}
