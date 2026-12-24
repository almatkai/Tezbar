//! Liquid Glass for the launcher window (macOS 26+).
//!
//! AppKit draws the glass, GPUI draws the content. Three `NSGlassEffectView`s (search bar,
//! results and footer) lie in a transparent window attached *below* the launcher and refract the
//! desktop. That window is larger than the launcher: the shadow of the glass needs the room.
//! The selection is a plain highlight at rest, so its row reads crisply; while it travels, a
//! lens *above* the Metal view fades in and bends the text and icons it passes over.
//!
//! The user may prefer the regular sheet: [`Glass::remove`] gives the window back as it was.
//!
//! `Motion` holds every animated value and knows nothing about AppKit. Other platforms and
//! older macOS versions get `None` from [`Glass::install`] and keep the regular sheet.
use std::time::Instant;

/// Window points, origin at the top left (GPUI's convention).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}
impl From<gpui::Bounds<gpui::Pixels>> for Rect {
    fn from(b: gpui::Bounds<gpui::Pixels>) -> Self {
        Self {
            x: f64::from(b.left()),
            y: f64::from(b.top()),
            w: f64::from(b.size.width),
            h: f64::from(b.size.height),
        }
    }
}
/// The selected row. `key` tells a moved selection (glide) from a scrolled list (stick).
#[derive(Clone, Debug, PartialEq)]
pub struct Lens {
    pub key: String,
    pub rect: Rect,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    pub size: (f64, f64),
    /// `None`: one sheet fills the window (Terminal, AI Chat, extensions…).
    pub bar: Option<Rect>,
    pub body: Rect,
    pub foot: Option<Rect>,
    pub lens: Option<Lens>,
    /// The lens is clipped here, so it slides under neither the search bar nor the footer.
    pub viewport: Rect,
    /// Something floats over the content. The lens above it may not bend that.
    pub covered: bool,
    pub light: bool,
}
/// What is on screen right now.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frame {
    pub bar: Option<Rect>,
    pub body: Rect,
    pub foot: Option<Rect>,
    pub lens: Option<Rect>,
    pub lens_alpha: f64,
    /// How much of the lens lies above the content: 0 at rest, 1 in full flight.
    pub bend: f64,
    pub content_alpha: f64,
    /// Keep the content inside glass that is still growing.
    pub clipped: bool,
    /// Glass closer together than this flows into one shape.
    pub merge: f64,
}

#[derive(Clone, Copy, Debug, Default)]
struct Spring {
    x: f64,
    v: f64,
}
impl Spring {
    /// `duration` and `bounce` as in SwiftUI's `spring(duration:bounce:)`.
    fn step(&mut self, to: f64, duration: f64, bounce: f64, dt: f64) {
        let w = std::f64::consts::TAU / duration;
        let h = dt / 8.;
        for _ in 0..8 {
            self.v += (-w * w * (self.x - to) - 2. * (1. - bounce) * w * self.v) * h;
            self.x += self.v * h;
        }
    }
    fn rest(&mut self, to: f64) -> bool {
        if (self.x - to).abs() < 0.1 && self.v.abs() < 2. {
            *self = Self { x: to, v: 0. };
            return true;
        }
        false
    }
}
/// Left, right, top and bottom move separately, which is what makes the shapes stretch.
#[derive(Clone, Copy, Debug, Default)]
struct Shape([Spring; 4]);
impl Shape {
    fn edges(r: Rect) -> [f64; 4] {
        [r.x, r.x + r.w, r.y, r.y + r.h]
    }
    fn at(r: Rect) -> Self {
        Self(Self::edges(r).map(|x| Spring { x, v: 0. }))
    }
    fn shift(&mut self, from: Rect, to: Rect) {
        for (s, (a, b)) in self
            .0
            .iter_mut()
            .zip(Self::edges(from).into_iter().zip(Self::edges(to)))
        {
            s.x += b - a;
        }
    }
    /// A drop of height `h` hanging inside the bottom edge, moving along with it.
    fn drip(&self, h: f64) -> Self {
        let [l, r, _, b] = self.0;
        Self([l, r, Spring { x: b.x - h, ..b }, b])
    }
    fn rect(&self) -> Rect {
        let [l, r, t, b] = self.0.map(|s| s.x);
        Rect {
            x: l,
            y: t,
            w: (r - l).max(1.),
            h: (b - t).max(1.),
        }
    }
    fn step(&mut self, to: Rect, duration: f64, bounce: f64, dt: f64) -> bool {
        let mut busy = false;
        for (s, to) in self.0.iter_mut().zip(Self::edges(to)) {
            s.step(to, duration, bounce, dt);
            busy |= !s.rest(to);
        }
        busy
    }
    /// The edge facing the target hurries and the other one catches up, like a drop.
    fn chase(&mut self, to: Rect, dt: f64) -> bool {
        const LEAD: f64 = 0.24;
        const TRAIL: f64 = 0.38;
        let target = Self::edges(to);
        let mut busy = false;
        for pair in [0, 2] {
            let forward = target[pair] >= self.0[pair].x;
            for i in [pair, pair + 1] {
                let leads = (i == pair + 1) == forward;
                self.0[i].step(target[i], if leads { LEAD } else { TRAIL }, 0.18, dt);
                busy |= !self.0[i].rest(target[i]);
            }
        }
        busy
    }
}

/// Merge distance while the shapes pour out of one bead.
const POUR: f64 = 56.;
#[derive(Debug, Default)]
pub struct Motion {
    layout: Layout,
    laid_out: bool,
    /// Seconds since the window appeared; `None` once the opening is over.
    opening: Option<f64>,
    bar: Shape,
    body: Shape,
    foot: Shape,
    lens: Shape,
    lens_alpha: f64,
    merge: f64,
    reduced: bool,
}
impl Motion {
    fn seed(&self) -> Rect {
        let h = self.layout.bar.map_or(52., |b| b.h);
        Rect {
            x: self.layout.size.0 / 2. - h / 2.,
            y: 0.,
            w: h,
            h,
        }
    }
    /// Resting merge distance: just under the smallest gap, so the pieces stay apart.
    fn apart(&self) -> f64 {
        let Layout {
            bar, body, foot, ..
        } = &self.layout;
        let above = bar.map(|b| body.y - b.y - b.h);
        let below = foot.map(|f| f.y - body.y - body.h);
        let gap = above.into_iter().chain(below).reduce(f64::min);
        gap.map_or(0., |gap| (gap - 1.).max(0.))
    }
    pub fn open(&mut self, reduced: bool) {
        self.reduced = reduced;
        self.lens_alpha = 0.;
        if reduced {
            self.settle();
            return;
        }
        self.opening = Some(0.);
        self.merge = POUR;
        self.bar = Shape::at(self.seed());
        self.body = Shape::at(self.seed());
    }
    fn settle(&mut self) {
        self.opening = None;
        self.bar = Shape::at(self.layout.bar.unwrap_or(self.layout.body));
        self.body = Shape::at(self.layout.body);
        self.foot = Shape::at(self.layout.foot.unwrap_or(self.layout.body));
        self.merge = self.apart();
    }
    pub fn set(&mut self, next: Layout) {
        let old = std::mem::replace(&mut self.layout, next);
        let resized = old.size != self.layout.size || !self.laid_out;
        self.laid_out = true;
        if resized {
            // A live resize must track the pointer; a fresh opening starts from the new middle.
            if self.opening.is_some_and(|t| t < 0.05) {
                self.bar = Shape::at(self.seed());
                self.body = Shape::at(self.seed());
            } else {
                self.settle();
            }
        } else if self.layout.bar.is_some() && old.bar.is_none() && self.opening.is_none() {
            // Back from a full sheet: the bar splits off the top of it.
            self.bar = Shape::at(self.layout.bar.unwrap());
            self.foot = self.body.drip(self.layout.foot.map_or(0., |f| f.h));
        }
        // Another list altogether: its lens appears in place instead of flying across.
        let moved = (old.viewport.x, old.viewport.w) != (self.layout.viewport.x, self.layout.viewport.w);
        match (&old.lens, &self.layout.lens) {
            (Some(a), Some(b)) if moved && a.key != b.key => {
                self.lens = Shape::at(b.rect);
                self.lens_alpha = 0.;
            }
            (Some(a), Some(b)) if resized => {
                let _ = a;
                self.lens = Shape::at(b.rect)
            }
            (Some(a), Some(b)) if a.key == b.key && a.rect != b.rect => {
                let (a, b) = (a.rect, b.rect);
                self.lens.shift(a, b)
            }
            (None, Some(b)) => self.lens = Shape::at(b.rect),
            _ => {}
        }
        if self.reduced {
            self.settle();
            if let Some(lens) = &self.layout.lens {
                self.lens = Shape::at(lens.rect);
            }
        }
    }
    /// Advances by `dt` seconds; `false` means everything is at rest.
    pub fn step(&mut self, dt: f64) -> bool {
        let dt = dt.clamp(0., 1. / 30.);
        let layout = &self.layout;
        let ease = |from: f64, to: f64, rate: f64| from + (to - from) * (1. - (-dt * rate).exp());
        let mut busy = false;
        let t = self.opening.map(|t| t + dt);
        let started = |after: f64| t.is_none_or(|t| t >= after);
        let (duration, bounce) = if t.is_some() {
            (0.40, 0.16)
        } else {
            (0.30, 0.10)
        };
        if started(0.02)
            && let Some(bar) = layout.bar
        {
            busy |= self.bar.step(bar, 0.34, 0.20, dt);
        }
        if started(if layout.bar.is_some() { 0.09 } else { 0.02 }) {
            busy |= self.body.step(layout.body, duration, bounce, dt);
        }
        if let Some(foot) = layout.foot {
            // Rides down inside the results, then drops off their lower edge.
            if started(0.20) {
                busy |= self.foot.step(foot, 0.32, 0.20, dt);
            } else {
                self.foot = self.body.drip(foot.h.min(self.body.rect().h));
            }
        }
        let merge = self.apart();
        if started(0.28) {
            self.merge = ease(self.merge, merge, 14.);
            if (self.merge - merge).abs() < 0.3 {
                self.merge = merge;
            } else {
                busy = true;
            }
        }
        // The lens waits until its row is there to bend.
        let shown = if layout.lens.is_some() && started(0.26) {
            1.
        } else {
            0.
        };
        self.lens_alpha = if self.reduced {
            shown
        } else {
            ease(self.lens_alpha, shown, 26.)
        };
        if (self.lens_alpha - shown).abs() < 0.01 {
            self.lens_alpha = shown;
        } else {
            busy = true;
        }
        if let Some(lens) = &layout.lens {
            busy |= self.lens.chase(lens.rect, dt);
        }
        self.opening = t.filter(|t| *t < 0.3 || busy);
        busy || self.opening.is_some()
    }
    pub fn frame(&self) -> Frame {
        Frame {
            bar: self.layout.bar.map(|_| self.bar.rect()),
            body: self.body.rect(),
            foot: self.layout.foot.map(|_| self.foot.rect()),
            lens: (self.lens_alpha > 0.).then(|| self.lens.rect()),
            lens_alpha: self.lens_alpha,
            // A lens only as tall as its row would squash the text beyond reading.
            bend: self
                .layout
                .lens
                .as_ref()
                .filter(|_| !self.layout.covered)
                .map_or(0., |lens| {
                    ((self.lens.rect().h - lens.rect.h - 4.) / 18.).clamp(0., 1.)
                }),
            clipped: self.opening.is_some(),
            // Readable within ~0.15 s: typing never waits for the glass.
            content_alpha: self
                .opening
                .map_or(1., |t| ((t - 0.05) / 0.12).clamp(0., 1.)),
            merge: self.merge,
        }
    }
}

/// Those corners of `body` that `list` reaches into, as a `CACornerMask` of a layer that counts
/// from the bottom, and the radius that is left there.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn corners(list: Rect, body: Rect, radius: f64) -> (usize, f64) {
    const NEAR: f64 = 12.;
    let left = list.x - body.x;
    let right = body.x + body.w - list.x - list.w;
    let top = list.y - body.y < NEAR;
    let bottom = body.y + body.h - list.y - list.h < NEAR;
    let mask = [
        bottom && left < NEAR,
        bottom && right < NEAR,
        top && left < NEAR,
        top && right < NEAR,
    ];
    let bits = mask.into_iter().enumerate();
    (
        bits.map(|(bit, there)| usize::from(there) << bit).sum(),
        radius - left.min(right).clamp(0., NEAR),
    )
}

pub struct Glass {
    motion: Motion,
    scene: native::Scene,
    last: Option<Instant>,
    /// A frame callback is already queued.
    pub ticking: bool,
}
/// Whether this system can draw Liquid Glass at all.
pub fn available() -> bool {
    native::available()
}
impl Glass {
    /// `None` where the system has no Liquid Glass.
    pub fn install(w: &gpui::Window) -> Option<Self> {
        Some(Self {
            motion: Motion::default(),
            scene: native::Scene::install(w)?,
            last: None,
            ticking: false,
        })
    }
    pub fn remove(self) {
        self.scene.remove();
    }
    /// Without the sharp lens the selected row keeps a painted highlight.
    pub fn has_lens(&self) -> bool {
        self.scene.has_lens()
    }
    pub fn open(&mut self, reduced: bool) {
        self.motion.open(reduced);
        self.last = None;
        self.apply();
    }
    pub fn set(&mut self, layout: Layout) {
        self.motion.set(layout);
        self.apply();
    }
    pub fn tick(&mut self) -> bool {
        let now = Instant::now();
        let dt = self
            .last
            .map_or(1. / 120., |last| (now - last).as_secs_f64());
        let busy = self.motion.step(dt);
        self.last = busy.then_some(now);
        self.apply();
        busy
    }
    fn apply(&mut self) {
        let layout = &self.motion.layout;
        self.scene
            .apply(self.motion.frame(), layout.viewport, layout.light);
    }
}

#[cfg(not(target_os = "macos"))]
mod native {
    use super::{Frame, Rect};
    pub enum Scene {}
    pub fn available() -> bool {
        false
    }
    impl Scene {
        pub fn install(_: &gpui::Window) -> Option<Self> {
            None
        }
        pub fn remove(self) {
            match self {}
        }
        pub fn has_lens(&self) -> bool {
            match *self {}
        }
        pub fn apply(&mut self, _: Frame, _: Rect, _: bool) {
            match *self {}
        }
    }
}

#[cfg(target_os = "macos")]
mod native {
    use super::{Frame, Rect, corners};
    use objc2::{
        class,
        encode::{Encoding, RefEncode},
        msg_send,
        rc::Retained,
        runtime::{AnyClass, AnyObject, Bool, ClassBuilder, Sel},
        sel,
    };
    use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    const BODY_RADIUS: f64 = 24.;
    /// Concentric with the results: their radius less the inset of a row.
    const LENS_RADIUS: f64 = 18.;
    /// Room for the shadow around the launcher.
    const MARGIN: f64 = 72.;
    /// `NSGlassEffectView`'s public styles both blur what is behind them. This AppKit-internal
    /// variant only refracts, so the row under the lens stays sharp. It is probed at runtime.
    const LENS_VARIANT: isize = 11;

    /// AppKit-internal: 0 automatic, 1 off, 2 on (the default).
    const ADAPTIVE_OFF: isize = 1;

    type Object = Retained<AnyObject>;
    #[repr(C)]
    struct CGColor([u8; 0]);
    unsafe impl RefEncode for CGColor {
        const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("CGColor", &[]));
    }
    pub struct Scene {
        content: Object,
        metal: Object,
        window: Object,
        underlay: Object,
        container: Object,
        bar: Object,
        body: Object,
        foot: Object,
        /// One layer each for the search bar, results and footer, see `Frame::clipped`.
        mask: [Object; 4],
        lens: Option<Lens>,
        shown: Option<(Frame, Rect, NSSize)>,
        light: Option<bool>,
        /// What the launcher window looked like before: its shadow and its title bar views.
        shadow: Bool,
        titlebar: Vec<Object>,
    }
    /// `under` and `over` are clipping views below and above the Metal view.
    struct Lens {
        under: Object,
        fill: Object,
        over: Object,
        moving: Object,
    }
    extern "C" fn no_hit(_: &AnyObject, _: Sel, _: NSPoint) -> *mut AnyObject {
        std::ptr::null_mut()
    }
    /// The lens lies over the Metal view; every click must still reach it.
    fn passthrough_class() -> &'static AnyClass {
        static CLASS: std::sync::OnceLock<&'static AnyClass> = std::sync::OnceLock::new();
        CLASS.get_or_init(|| {
            let mut class = ClassBuilder::new(c"TezbarGlassClip", class!(NSView))
                .expect("glass clip class registered twice");
            unsafe { class.add_method(sel!(hitTest:), no_hit as extern "C" fn(_, _, _) -> _) };
            class.register()
        })
    }
    extern "C" fn yes(_: &AnyObject, _: Sel) -> Bool {
        Bool::YES
    }
    /// Never the key window, but the glass in it must look as active as the launcher above it.
    fn underlay_class() -> &'static AnyClass {
        static CLASS: std::sync::OnceLock<&'static AnyClass> = std::sync::OnceLock::new();
        CLASS.get_or_init(|| {
            let mut class = ClassBuilder::new(c"TezbarGlassUnderlay", class!(NSWindow))
                .expect("glass underlay class registered twice");
            for name in [
                sel!(hasKeyAppearance),
                sel!(_hasKeyAppearance),
                sel!(_hasActiveAppearance),
            ] {
                unsafe { class.add_method(name, yes as extern "C" fn(_, _) -> _) };
            }
            class.register()
        })
    }
    /// The launcher's frame plus the margin.
    unsafe fn around(window: &AnyObject) -> NSRect {
        unsafe {
            let frame: NSRect = msg_send![window, frame];
            NSRect::new(
                NSPoint::new(frame.origin.x - MARGIN, frame.origin.y - MARGIN),
                NSSize::new(
                    frame.size.width + 2. * MARGIN,
                    frame.size.height + 2. * MARGIN,
                ),
            )
        }
    }
    unsafe fn underlay(window: &AnyObject) -> Option<Object> {
        unsafe {
            let under: *mut AnyObject = msg_send![underlay_class(), alloc];
            // Borderless, buffered.
            let under: *mut AnyObject = msg_send![under, initWithContentRect: around(window), styleMask: 0usize, backing: 2usize, defer: Bool::NO];
            let under = Retained::from_raw(under)?;
            let clear: *mut AnyObject = msg_send![class!(NSColor), clearColor];
            let level: isize = msg_send![window, level];
            let spaces: usize = msg_send![window, collectionBehavior];
            let _: () = msg_send![&*under, setReleasedWhenClosed: Bool::NO];
            let _: () = msg_send![&*under, setOpaque: Bool::NO];
            let _: () = msg_send![&*under, setBackgroundColor: clear];
            let _: () = msg_send![&*under, setHasShadow: Bool::NO];
            let _: () = msg_send![&*under, setIgnoresMouseEvents: Bool::YES];
            let _: () = msg_send![&*under, setLevel: level];
            let _: () = msg_send![&*under, setCollectionBehavior: spaces];
            Some(under)
        }
    }
    unsafe fn view(class: &AnyClass, frame: NSRect) -> Option<Object> {
        unsafe {
            let view: *mut AnyObject = msg_send![class, alloc];
            let view: *mut AnyObject = msg_send![view, initWithFrame: frame];
            Retained::from_raw(view)
        }
    }
    pub fn available() -> bool {
        AnyClass::get(c"NSGlassEffectView").is_some()
            && AnyClass::get(c"NSGlassEffectContainerView").is_some()
    }
    impl Scene {
        pub fn install(w: &gpui::Window) -> Option<Self> {
            objc2::MainThreadMarker::new()?;
            let glass = AnyClass::get(c"NSGlassEffectView")?;
            let group = AnyClass::get(c"NSGlassEffectContainerView")?;
            let RawWindowHandle::AppKit(handle) = HasWindowHandle::window_handle(w).ok()?.as_raw()
            else {
                return None;
            };
            unsafe {
                let metal = Retained::retain(handle.ns_view.as_ptr() as *mut AnyObject)?;
                let content: *mut AnyObject = msg_send![&*metal, superview];
                let content = Retained::retain(content)?;
                let bounds: NSRect = msg_send![&*content, bounds];
                let window: *mut AnyObject = msg_send![&*content, window];
                let window = Retained::retain(window)?;
                let underlay = underlay(&window)?;
                let container = view(group, bounds)?;
                let holder = view(class!(NSView), bounds)?;
                let bar = view(glass, bounds)?;
                let body = view(glass, bounds)?;
                let foot = view(glass, bounds)?;
                for piece in [&body, &foot, &bar] {
                    // Left to adapt, glass turns white over a white page, dark theme or not,
                    // and takes our white text with it.
                    let known: Bool =
                        msg_send![&**piece, respondsToSelector: sel!(set_adaptiveAppearance:)];
                    if known.as_bool() {
                        let _: () = msg_send![&**piece, set_adaptiveAppearance: ADAPTIVE_OFF];
                    }
                    let _: () = msg_send![&*holder, addSubview: &**piece];
                }
                let _: () = msg_send![&*container, setContentView: &*holder];
                let _: () = msg_send![&*underlay, setContentView: &*container];
                let layer = |color: bool| -> Option<Object> {
                    let layer: *mut AnyObject = msg_send![class!(CALayer), layer];
                    if color {
                        let black: *mut AnyObject = msg_send![class!(NSColor), blackColor];
                        let black: *const CGColor = msg_send![black, CGColor];
                        let _: () = msg_send![layer, setBackgroundColor: black];
                    }
                    Retained::retain(layer)
                };
                let mask = [layer(false)?, layer(true)?, layer(true)?, layer(true)?];
                for piece in &mask[1..] {
                    let _: () = msg_send![&*mask[0], addSublayer: &**piece];
                }
                // The window's own shadow and rim trace its full rectangle, not the glass in it.
                let shadow: Bool = msg_send![&*window, hasShadow];
                let _: () = msg_send![&*window, setHasShadow: false];
                // Said explicitly, clicks no longer fall through the transparent pixels.
                let _: () = msg_send![&*window, setIgnoresMouseEvents: Bool::NO];
                // The empty title bar next to it still draws a highlight along the top edge.
                let mut titlebar = Vec::new();
                let frame: *mut AnyObject = msg_send![&*content, superview];
                if !frame.is_null() {
                    let views: Object = msg_send![frame, subviews];
                    let count: usize = msg_send![&*views, count];
                    for i in 0..count {
                        let view: *mut AnyObject = msg_send![&*views, objectAtIndex: i];
                        let hidden: Bool = msg_send![view, isHidden];
                        if !std::ptr::eq(view, &*content) && !hidden.as_bool() {
                            let _: () = msg_send![view, setHidden: Bool::YES];
                            titlebar.extend(Retained::retain(view));
                        }
                    }
                }
                let lens = Self::lens(glass, &content, &metal, bounds);
                Some(Self {
                    content,
                    metal,
                    window,
                    underlay,
                    container,
                    bar,
                    body,
                    foot,
                    mask,
                    lens,
                    shown: None,
                    light: None,
                    shadow,
                    titlebar,
                })
            }
        }
        /// Undoes `install` and whatever `apply` left on the Metal view.
        pub fn remove(self) {
            unsafe {
                let _: () = msg_send![&*self.window, removeChildWindow: &*self.underlay];
                let _: () = msg_send![&*self.underlay, close];
                if let Some(lens) = &self.lens {
                    let _: () = msg_send![&*lens.under, removeFromSuperview];
                    let _: () = msg_send![&*lens.over, removeFromSuperview];
                }
                let _: () = msg_send![&*self.metal, setAlphaValue: 1f64];
                let layer: *mut AnyObject = msg_send![&*self.metal, layer];
                let _: () = msg_send![layer, setMask: std::ptr::null::<AnyObject>()];
                for view in &self.titlebar {
                    let _: () = msg_send![&**view, setHidden: Bool::NO];
                }
                let _: () = msg_send![&*self.window, setHasShadow: self.shadow];
            }
        }
        unsafe fn lens(
            glass: &AnyClass,
            content: &AnyObject,
            metal: &AnyObject,
            bounds: NSRect,
        ) -> Option<Lens> {
            unsafe {
                let moving = view(glass, bounds)?;
                let known: Bool = msg_send![&*moving, respondsToSelector: sel!(set_variant:)];
                if !known.as_bool() {
                    return None;
                }
                let _: () = msg_send![&*moving, set_variant: LENS_VARIANT];
                let _: () = msg_send![&*moving, setCornerRadius: LENS_RADIUS];
                let clip = |order: isize| {
                    let clip = view(passthrough_class(), bounds)?;
                    let _: () = msg_send![&*clip, setWantsLayer: Bool::YES];
                    let _: () = msg_send![&*clip, setClipsToBounds: Bool::YES];
                    let _: () = msg_send![content, addSubview: &*clip, positioned: order, relativeTo: metal];
                    Some(clip)
                };
                let fill = view(class!(NSBox), bounds)?;
                // NSBoxCustom: a plain rounded fill with a hairline.
                let _: () = msg_send![&*fill, setBoxType: 4usize];
                let _: () = msg_send![&*fill, setBorderWidth: 1f64];
                let _: () = msg_send![&*fill, setCornerRadius: LENS_RADIUS];
                // NSWindowBelow / NSWindowAbove relative to the Metal view.
                let (under, over) = (clip(-1)?, clip(1)?);
                let _: () = msg_send![&*under, addSubview: &*fill];
                let _: () = msg_send![&*over, addSubview: &*moving];
                Some(Lens {
                    under,
                    fill,
                    over,
                    moving,
                })
            }
        }
        pub fn has_lens(&self) -> bool {
            self.lens.is_some()
        }
        fn theme(&mut self, light: bool) {
            if self.light.replace(light) == Some(light) {
                return;
            }
            unsafe {
                let name = NSString::from_str(if light {
                    "NSAppearanceNameAqua"
                } else {
                    "NSAppearanceNameDarkAqua"
                });
                let look: *mut AnyObject = msg_send![class!(NSAppearance), appearanceNamed: &*name];
                // Lifts the glass off what is behind it: a dark tint turns it into black plastic.
                let (white, alpha) = if light {
                    (1f64, 0.30f64)
                } else {
                    (1f64, 0.05f64)
                };
                let tint: *mut AnyObject =
                    msg_send![class!(NSColor), colorWithWhite: white, alpha: alpha];
                for piece in [&self.bar, &self.body, &self.foot] {
                    let _: () = msg_send![&**piece, setTintColor: tint];
                }
                let _: () = msg_send![&*self.underlay, setAppearance: look];
                let _: () = msg_send![&*self.container, setAppearance: look];
                if let Some(lens) = &self.lens {
                    for piece in [&lens.under, &lens.over] {
                        let _: () = msg_send![&**piece, setAppearance: look];
                    }
                    let (white, fill, rim) = if light {
                        (0f64, 0.07f64, 0.05f64)
                    } else {
                        (1f64, 0.10f64, 0.08f64)
                    };
                    let color = |alpha: f64| -> *mut AnyObject {
                        msg_send![class!(NSColor), colorWithWhite: white, alpha: alpha]
                    };
                    let _: () = msg_send![&*lens.fill, setFillColor: color(fill)];
                    let _: () = msg_send![&*lens.fill, setBorderColor: color(rim)];
                }
            }
        }
        /// AppKit moves, hides and shows an attached window together with the launcher. Attaching
        /// it while the launcher is hidden would put it on screen alone; resizing is on us.
        unsafe fn attach(&self) {
            unsafe {
                let frame = around(&self.window);
                let old: NSRect = msg_send![&*self.underlay, frame];
                if old != frame {
                    let _: () = msg_send![&*self.underlay, setFrame: frame, display: Bool::NO];
                }
                let visible: Bool = msg_send![&*self.window, isVisible];
                let parent: *mut AnyObject = msg_send![&*self.underlay, parentWindow];
                if visible.as_bool() && parent.is_null() {
                    let _: () =
                        msg_send![&*self.window, addChildWindow: &*self.underlay, ordered: -1isize];
                }
            }
        }
        pub fn apply(&mut self, frame: Frame, viewport: Rect, light: bool) {
            self.theme(light);
            unsafe {
                self.attach();
                let bounds: NSRect = msg_send![&*self.content, bounds];
                if self.shown == Some((frame, viewport, bounds.size)) {
                    return;
                }
                self.shown = Some((frame, viewport, bounds.size));
                // AppKit's origin is at the bottom left.
                let flip = |r: Rect, height: f64| {
                    NSRect::new(NSPoint::new(r.x, height - r.y - r.h), NSSize::new(r.w, r.h))
                };
                let height = bounds.size.height;
                let glass = |r: Rect| {
                    let mut frame = flip(r, height);
                    frame.origin.x += MARGIN;
                    frame.origin.y += MARGIN;
                    frame
                };
                let _: () = msg_send![class!(CATransaction), begin];
                let _: () = msg_send![class!(CATransaction), setDisableActions: Bool::YES];
                let _: () = msg_send![&*self.container, setSpacing: frame.merge];
                let _: () = msg_send![&*self.body, setFrame: glass(frame.body)];
                let radius = BODY_RADIUS.min(frame.body.h / 2.).min(frame.body.w / 2.);
                let _: () = msg_send![&*self.body, setCornerRadius: radius];
                for (view, capsule) in [(&self.bar, frame.bar), (&self.foot, frame.foot)] {
                    let _: () = msg_send![&**view, setHidden: Bool::new(capsule.is_none())];
                    if let Some(rect) = capsule {
                        let _: () = msg_send![&**view, setFrame: glass(rect)];
                        let _: () = msg_send![&**view, setCornerRadius: rect.h.min(rect.w) / 2.];
                    }
                }
                let _: () = msg_send![&*self.metal, setAlphaValue: frame.content_alpha];
                let layer: *mut AnyObject = msg_send![&*self.metal, layer];
                let mask: *const AnyObject = if frame.clipped {
                    let _: () = msg_send![&*self.mask[0], setFrame: bounds];
                    for (piece, rect, round) in [
                        (&self.mask[1], frame.bar.unwrap_or_default(), f64::MAX),
                        (&self.mask[2], frame.body, BODY_RADIUS),
                        (&self.mask[3], frame.foot.unwrap_or_default(), f64::MAX),
                    ] {
                        let _: () = msg_send![&**piece, setFrame: flip(rect, height)];
                        let round = round.min(rect.h / 2.).min(rect.w / 2.);
                        let _: () = msg_send![&**piece, setCornerRadius: round];
                    }
                    &*self.mask[0]
                } else {
                    std::ptr::null()
                };
                let _: () = msg_send![layer, setMask: mask];
                if let Some(view) = &self.lens {
                    let over = frame.lens.is_some() && frame.bend > 0.;
                    let _: () = msg_send![&*view.under, setHidden: Bool::new(frame.lens.is_none())];
                    let _: () = msg_send![&*view.over, setHidden: Bool::new(!over)];
                    if let Some(lens) = frame.lens {
                        let local = Rect {
                            x: lens.x - viewport.x,
                            y: lens.y - viewport.y,
                            ..lens
                        };
                        // A half-scrolled lens must not poke out of the rounded results, but
                        // only where the list reaches into their corners.
                        let (corners, radius) = corners(viewport, frame.body, BODY_RADIUS);
                        for clip in [&view.under, &view.over] {
                            let _: () = msg_send![&**clip, setFrame: flip(viewport, height)];
                            let layer: *mut AnyObject = msg_send![&**clip, layer];
                            let _: () = msg_send![layer, setCornerRadius: radius];
                            let _: () = msg_send![layer, setMaskedCorners: corners];
                        }
                        for piece in [&view.fill, &view.moving] {
                            let _: () = msg_send![&**piece, setFrame: flip(local, viewport.h)];
                        }
                        let _: () = msg_send![&*view.under, setAlphaValue: frame.lens_alpha];
                        let _: () =
                            msg_send![&*view.moving, setAlphaValue: frame.lens_alpha * frame.bend];
                    }
                }
                let _: () = msg_send![class!(CATransaction), commit];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const BAR: Rect = Rect {
        x: 0.,
        y: 0.,
        w: 760.,
        h: 52.,
    };
    const BODY: Rect = Rect {
        x: 0.,
        y: 60.,
        w: 760.,
        h: 536.,
    };
    const FOOT: Rect = Rect {
        x: 0.,
        y: 604.,
        w: 760.,
        h: 36.,
    };
    fn row(i: usize) -> Lens {
        Lens {
            key: i.to_string(),
            rect: Rect {
                x: 6.,
                y: 66. + 38. * i as f64,
                w: 748.,
                h: 36.,
            },
        }
    }
    fn layout(selected: usize) -> Layout {
        Layout {
            size: (760., 640.),
            bar: Some(BAR),
            body: BODY,
            foot: Some(FOOT),
            lens: Some(row(selected)),
            viewport: BODY,
            covered: false,
            light: false,
        }
    }
    fn run(motion: &mut Motion) -> usize {
        (0..600).find(|_| !motion.step(1. / 120.)).expect("settles")
    }
    fn opened() -> Motion {
        let mut motion = Motion::default();
        motion.set(layout(0));
        motion.open(false);
        run(&mut motion);
        motion
    }
    #[::core::prelude::v1::test]
    fn opening_pours_from_one_bead_and_pinches_off() {
        let mut motion = Motion::default();
        motion.set(layout(0));
        motion.open(false);
        let first = motion.frame();
        assert_eq!(first.bar, Some(first.body));
        assert_eq!(
            (first.body.w, first.content_alpha, first.lens),
            (52., 0., None)
        );
        for _ in 0..24 {
            motion.step(1. / 120.);
        }
        assert_eq!(
            motion.frame().content_alpha,
            1.,
            "content is up within 0.2 s"
        );
        assert_eq!(motion.frame().merge, POUR, "still one body of liquid");
        assert!(run(&mut motion) < 120, "settles within about a second");
        let last = motion.frame();
        assert_eq!(
            (last.bar, last.body, last.foot),
            (Some(BAR), BODY, Some(FOOT))
        );
        assert_eq!((last.lens, last.lens_alpha), (Some(row(0).rect), 1.));
        assert!(last.merge < BODY.y - BAR.h, "the pieces rest apart");
    }
    #[::core::prelude::v1::test]
    fn the_lens_is_clipped_only_in_the_corners_its_list_reaches() {
        assert_eq!(corners(BODY, BODY, 24.), (15, 24.));
        // Next to the pin rail, 6 from the right edge.
        let beside = Rect {
            x: 60.,
            w: 694.,
            ..BODY
        };
        assert_eq!(corners(beside, BODY, 24.), (10, 18.));
        // Below a row of tabs, in the left third.
        let below = Rect {
            x: 10.,
            y: 100.,
            w: 250.,
            h: 488.,
        };
        assert_eq!(corners(below, BODY, 24.), (1, 14.));
    }
    #[::core::prelude::v1::test]
    fn the_lens_neither_flies_between_lists_nor_bends_what_floats() {
        let mut motion = opened();
        let list = Rect {
            x: 10.,
            w: 250.,
            ..BODY
        };
        let target = Rect {
            x: 10.,
            y: 400.,
            w: 250.,
            h: 48.,
        };
        let mut next = layout(0);
        next.viewport = list;
        next.lens = Some(Lens {
            key: "store".into(),
            rect: target,
        });
        motion.set(next.clone());
        assert_eq!(motion.lens.rect(), target);
        run(&mut motion);
        next.lens = Some(Lens {
            key: "far".into(),
            rect: Rect { y: 80., ..target },
        });
        motion.set(next.clone());
        for _ in 0..8 {
            motion.step(1. / 120.);
        }
        assert!(motion.frame().bend > 0.);
        next.covered = true;
        motion.set(next);
        assert_eq!(motion.frame().bend, 0.);
    }
    #[::core::prelude::v1::test]
    fn footer_drips_off_the_results() {
        let mut motion = Motion::default();
        motion.set(layout(0));
        motion.open(false);
        let bottom = |r: Rect| r.y + r.h;
        for _ in 0..23 {
            motion.step(1. / 120.);
            let frame = motion.frame();
            let foot = frame.foot.unwrap();
            assert!(
                (bottom(foot) - bottom(frame.body)).abs() < 1. && foot.y >= frame.body.y - 1.,
                "hidden inside the results until it drops: {frame:?}"
            );
        }
        run(&mut motion);
        assert_eq!(motion.frame().foot, Some(FOOT));
        // Back from a full sheet it lets go of the sheet's lower edge.
        motion.set(Layout {
            bar: None,
            body: Rect {
                y: 0.,
                h: 640.,
                ..BODY
            },
            foot: None,
            lens: None,
            ..layout(0)
        });
        run(&mut motion);
        motion.set(layout(0));
        assert_eq!(motion.frame().foot, Some(FOOT));
        run(&mut motion);
        assert_eq!(
            (motion.frame().body, motion.frame().foot),
            (BODY, Some(FOOT))
        );
    }
    #[::core::prelude::v1::test]
    fn lens_stretches_towards_a_new_selection_and_settles_on_it() {
        let mut motion = opened();
        motion.set(layout(4));
        let tallest = (0..60)
            .map(|_| {
                motion.step(1. / 120.);
                motion.frame().lens.unwrap().h
            })
            .fold(0., f64::max);
        assert!(tallest > 58., "tall enough to bend fully: {tallest}");
        run(&mut motion);
        assert_eq!(motion.frame().bend, 0., "the row under it reads crisply");
        assert_eq!(motion.frame().lens, Some(row(4).rect));
    }
    #[::core::prelude::v1::test]
    fn scrolling_and_resizing_stick_without_a_glide() {
        let mut motion = opened();
        let mut scrolled = layout(0);
        scrolled.lens.as_mut().unwrap().rect.y -= 17.;
        motion.set(scrolled.clone());
        assert_eq!(motion.frame().lens, Some(scrolled.lens.unwrap().rect));
        let mut resized = layout(0);
        resized.size.0 = 900.;
        resized.body.w = 900.;
        motion.set(resized.clone());
        assert_eq!(motion.frame().body, resized.body);
    }
    #[::core::prelude::v1::test]
    fn full_sheet_surfaces_and_reduced_motion() {
        let mut motion = opened();
        let sheet = Rect {
            x: 0.,
            y: 0.,
            w: 760.,
            h: 640.,
        };
        motion.set(Layout {
            bar: None,
            body: sheet,
            foot: None,
            lens: None,
            ..layout(0)
        });
        run(&mut motion);
        assert_eq!(
            (motion.frame().bar, motion.frame().body, motion.frame().lens),
            (None, sheet, None)
        );
        let mut still = Motion::default();
        still.open(true);
        still.set(layout(2));
        still.step(1. / 120.);
        let frame = still.frame();
        assert_eq!((frame.body, frame.lens), (BODY, Some(row(2).rect)));
        assert_eq!(frame.content_alpha, 1.);
    }
}
