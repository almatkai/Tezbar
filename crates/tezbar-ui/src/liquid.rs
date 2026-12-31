//! Buttons made of one liquid. A row of them is drawn as a single shape, a smooth union of
//! capsules: near the pointer two neighbours lean together and flow into one drop, the neck
//! between them stretches as the pointer moves on, and at last it snaps.
use crate::tokens::Tokens;
use gpui::*;
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
    sync::OnceLock,
    time::Instant,
};
thread_local! {
    /// Set while the buttons of a row are laid out and painted: the row brings their bodies.
    static IN_ROW: Cell<bool> = const { Cell::new(false) };
    /// All liquid there is, so that a drop drawn out by the pointer keeps clear of the others.
    static ALL: RefCell<Vec<(WindowId, Weak<RefCell<State>>)>> = const { RefCell::new(Vec::new()) };
}
fn within_row<R>(f: impl FnOnce() -> R) -> R {
    let before = IN_ROW.replace(true);
    let result = f();
    IN_ROW.set(before);
    result
}
/// How far outside its bounds a button still feels the pointer.
const REACH: f32 = 16.;
/// From this speed on, in points a second, the pointer stirs the liquid as much as it can.
const FAST: f32 = 350.;
/// Seconds over which the speed of the pointer is averaged.
const RECENT: f32 = 0.09;
/// Seconds for which an icon and the next one flow together as the pointer goes over to it, and
/// how near the middle of the gap that begins. The way is too short for the speed to show.
const PASSING: f32 = 0.14;
const BETWEEN: f32 = 10.;
/// How far the near side of a button is drawn out towards the pointer: a share of half its
/// thickness, and no more than so many points.
const PULL: f32 = 0.42;
const FURTHEST: f32 = 6.5;
/// A round button is drawn out by this share of it only: it would lose its shape and stick out of
/// the bar that most of them stand in, close to its end.
const ROUND: f32 = 0.4;
/// How much of that its label goes along with: at 1 it would bend just as much, hard to read.
const ALONG: f32 = 0.7;
/// The quads around the label of a button that is drawn out: the renderer bends what is painted
/// between them just like the button. No colour has these hues; keep in step with
/// `vendor/gpui_apple`.
const BEFORE: f32 = -11.;
const AFTER: f32 = -12.;
/// A pointer slower than this, in points a second, only trembles.
const SLOW: f32 = 40.;
/// How bright a pressed button is, where one that is merely pointed at is 1.
const PRESSED: f32 = 1.8;
/// How strongly the buttons answer to the pointer, each from 0 (not at all) to 10.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Feel {
    /// How far a button leans towards the pointer.
    pub pull: f32,
    /// How readily two buttons join, how thick their neck is and how long it holds. All of that
    /// takes a moving pointer: under a resting one they always part, but for the chosen tab and
    /// the one next to it, and for a pointer between two buttons of a row that is `holding`.
    pub stick: f32,
    /// How much `stick` still grows as the pointer gets faster.
    pub speed: f32,
}
impl Default for Feel {
    fn default() -> Self {
        Self {
            pull: 2.,
            stick: 6.,
            speed: 5.,
        }
    }
}
impl Feel {
    /// `TEZBAR_LIQUID=pull,stick,speed` tries other values without a build.
    fn chosen() -> Self {
        static CHOSEN: OnceLock<Feel> = OnceLock::new();
        *CHOSEN.get_or_init(|| {
            std::env::var("TEZBAR_LIQUID")
                .ok()
                .and_then(|text| Self::parse(&text))
                .unwrap_or_default()
        })
    }
    fn parse(text: &str) -> Option<Self> {
        let [pull, stick, speed] = text.split(',').collect::<Vec<_>>().try_into().ok()?;
        let number = |text: &str| {
            let number: f32 = text.trim().parse().ok()?;
            number.is_finite().then(|| number.clamp(0., 10.))
        };
        Some(Self {
            pull: number(pull)?,
            stick: number(stick)?,
            speed: number(speed)?,
        })
    }
    /// What `stick` comes to under the fastest pointer.
    fn most(self) -> f32 {
        (self.stick * (1. + self.speed / 10.)).min(10.)
    }
    /// The same under a pointer that rests (0), races (1) or anything between.
    fn stirred(self, stir: f32) -> Self {
        Self {
            stick: (self.most() * stir.clamp(0., 1.)).min(10.),
            ..self
        }
    }
    /// The furthest a button leans, across and up or down.
    fn lean(self) -> (f32, f32) {
        (self.pull * 0.7, self.pull * 0.35)
    }
    /// Two buttons join when the pointer comes this close to the gap between them.
    fn join(self) -> f32 {
        if self.stick > 0. {
            10. + 2. * self.stick
        } else {
            0.
        }
    }
    /// They hold on until it is this far away: a drop is slow to let go.
    fn release(self) -> f32 {
        self.join() * 1.56
    }
    /// Thickness of a full neck, as a share of the button. Even a weak one is no mere thread.
    fn waist(self, stir: f32) -> f32 {
        (0.2 + 0.066 * self.most()) * stir.clamp(0., 1.)
    }
}
/// Buttons further apart than this stay strangers.
const NEIGHBOURS: f32 = 14.;
/// The blend radius of a full neck. Capsules 6 apart touch from 12 on.
const NECK: f32 = 22.;
/// Half the thickness at which a neck snaps, and which it has as soon as it forms: anything
/// thinner is a thread and not a liquid.
const THIN: f32 = 2.5;
const FORMED: f32 = 3.5;
/// Two tabs that touch draw back this far from one another as they flow together: right next to
/// each other they would leave a neck no room to curve in.
const PARTED: f32 = 6.;
/// How far a tab may reach beyond its place, or it would stick out of the bar it stands in.
const BEYOND: f32 = 3.5;
/// How much the liquid is stirred, at least, between the chosen tab and the one next to it for as
/// long as the pointer is on that: two tabs side by side would show the edges between them. The
/// same goes for two buttons of a row that is `holding` while the pointer is between them.
const HELD: f32 = 0.75;
/// In such a row two buttons begin to reach for one another when the pointer is this close to the
/// middle of the gap between them, and are one as it comes as near as the second. A pointer that
/// is simply on a button, in its middle, leaves the next one alone.
const REACHING: f32 = 16.;
const MET: f32 = 6.;
/// A moving pointer draws the neck out no further than over this share of half a button.
const LEFT: f32 = 0.7;
/// Spacing of the grid on which the outline is traced; off by about 0.02 on a capsule's end.
const STEP: f32 = 1.5;
const LEAN: SpringConfig = SpringConfig {
    stiffness: 420.,
    damping: 28.,
    mass: 1.,
};
const FLOW: SpringConfig = SpringConfig {
    stiffness: 260.,
    damping: 18.,
    mass: 1.,
};
const GLOW: SpringConfig = SpringConfig {
    stiffness: 380.,
    damping: 36.,
    mass: 1.,
};
/// Without a bounce: the necks have their own.
const STIR: SpringConfig = SpringConfig {
    stiffness: 200.,
    damping: 28.,
    mass: 1.,
};
/// The two ends of the mark on the chosen tab: the front runs ahead, the back is dragged along.
const FRONT: SpringConfig = SpringConfig {
    stiffness: 420.,
    damping: 34.,
    mass: 1.,
};
const BACK: SpringConfig = SpringConfig {
    stiffness: 190.,
    damping: 25.,
    mass: 1.,
};
/// What the drops are made of.
#[derive(Clone, Copy)]
pub struct Skin {
    /// Top and bottom of the body.
    pub body: (Hsla, Hsla),
    /// Top and bottom of the edge.
    pub rim: (Hsla, Hsla),
    /// Laid over the button under the pointer.
    pub lit: Hsla,
    pub shadow: Hsla,
    /// A hairline just outside the edge, which sets white glass off from a white ground.
    pub line: Hsla,
    /// Size of a button nobody points at: 1 always shows its body, 0 only its icon.
    pub idle: f32,
}
impl Skin {
    pub fn glass(t: Tokens) -> Self {
        let white = |a: f32| Hsla { a, ..white() };
        let (top, bottom, glint, rim) = if t.light {
            (0.72, 0.38, 1., 0.80)
        } else {
            (0.17, 0.06, 0.42, 0.13)
        };
        Self {
            body: (white(top), white(bottom)),
            rim: (white(glint), white(rim)),
            lit: white(if t.light { 0.35 } else { 0.10 }),
            shadow: black().opacity(0.16),
            line: black().opacity(if t.light { 0.10 } else { 0.20 }),
            idle: 1.,
        }
    }
    /// What is typed into: clearer than a button.
    pub fn field(t: Tokens) -> Self {
        let white = |a: f32| Hsla { a, ..white() };
        let (top, bottom, glint, rim) = if t.light {
            (0.80, 0.55, 1., 0.80)
        } else {
            (0.09, 0.04, 0.34, 0.11)
        };
        Self {
            body: (white(top), white(bottom)),
            rim: (white(glint), white(rim)),
            ..Self::glass(t)
        }
    }
    /// Glass that wells up under the pointer only.
    pub fn ghost(t: Tokens) -> Self {
        Self {
            shadow: transparent_black(),
            line: transparent_black(),
            idle: 0.,
            ..Self::glass(t)
        }
    }
    /// Coloured glass.
    pub fn tinted(t: Tokens, tint: Hsla) -> Self {
        let (top, bottom, cast) = if t.light {
            (0.18, 0.12, 0.)
        } else {
            (0.40, 0.20, 0.16)
        };
        Self {
            shadow: black().opacity(cast),
            body: (Hsla { a: top, ..tint }, Hsla { a: bottom, ..tint }),
            ..Self::glass(t)
        }
    }
    /// The one button that matters most: glass in the accent colour, yet dense enough for white
    /// text. What lies behind a light sheet would leave that no contrast.
    pub fn prominent(t: Tokens, color: Hsla) -> Self {
        let white = |a: f32| Hsla { a, ..white() };
        let (top, bottom) = if t.light { (1., 1.) } else { (0.66, 0.42) };
        Self {
            body: (color.opacity(top), color.opacity(bottom)),
            rim: (white(0.45), white(0.12)),
            lit: white(0.12),
            ..Self::glass(t)
        }
    }
    /// What cannot be pressed is thinner.
    pub fn dimmed(mut self) -> Self {
        for color in [
            &mut self.body.0,
            &mut self.body.1,
            &mut self.rim.0,
            &mut self.rim.1,
            &mut self.shadow,
            &mut self.line,
        ] {
            color.a *= 0.45;
        }
        self
    }
    /// What lies `x` of the way from this one to the next.
    fn towards(self, next: Self, x: f32) -> Self {
        let pair = |a: (Hsla, Hsla), b: (Hsla, Hsla)| (mixed(a.0, b.0, x), mixed(a.1, b.1, x));
        Self {
            body: pair(self.body, next.body),
            rim: pair(self.rim, next.rim),
            lit: mixed(self.lit, next.lit, x),
            ..self
        }
    }
    /// The same with all that is painted inside its outline made fainter.
    fn faded(mut self, by: f32) -> Self {
        for color in [
            &mut self.body.0,
            &mut self.body.1,
            &mut self.rim.0,
            &mut self.rim.1,
            &mut self.lit,
        ] {
            color.a *= by;
        }
        self
    }
    pub fn solid(color: Hsla, lit: Hsla) -> Self {
        Self {
            body: (color, color),
            rim: (transparent_black(), transparent_black()),
            lit,
            shadow: transparent_black(),
            line: transparent_black(),
            idle: 1.,
        }
    }
}
/// Mixes light, not hues: from blue to white glass there is no other colour on the way.
fn mixed(a: Hsla, b: Hsla, x: f32) -> Hsla {
    let (a, b) = (Rgba::from(a), Rgba::from(b));
    let alpha = a.a + (b.a - a.a) * x;
    if alpha <= 0. {
        return transparent_black();
    }
    let part = |p: f32, q: f32| (p * a.a * (1. - x) + q * b.a * x) / alpha;
    Rgba {
        r: part(a.r, b.r),
        g: part(a.g, b.g),
        b: part(a.b, b.b),
        a: alpha,
    }
    .into()
}
/// A button of the row; `live` is false while it is disabled.
pub struct Drop {
    child: AnyElement,
    live: bool,
    full: f32,
    skin: Option<Skin>,
}
impl Drop {
    /// How much liquid is in it: 0 is dried up, a little over 1 swollen.
    pub fn full(mut self, full: f32) -> Self {
        self.full = full;
        self
    }
    /// Made of something else than the rest of the row. Where the two flow together, one colour
    /// runs into the other.
    pub fn of(mut self, skin: Skin) -> Self {
        self.skin = Some(skin);
        self
    }
}
pub fn drop(live: bool, child: impl IntoElement) -> Drop {
    Drop {
        child: child.into_any_element(),
        live,
        full: 1.,
        skin: None,
    }
}
/// A row of buttons, left to right. Their own backgrounds must be left out: `skin` paints them.
pub fn liquid(
    id: impl Into<ElementId>,
    skin: Skin,
    radius: f32,
    gap: f32,
    zoom: f32,
    drops: Vec<Drop>,
) -> Liquid {
    Liquid {
        id: id.into(),
        skin,
        radius,
        gap,
        zoom,
        drops,
        still: false,
        flowing: false,
        holding: false,
        chosen: None,
    }
}
/// A row of tabs. The mark of the chosen one flows from tab to tab; the others well up under the
/// pointer. Off glass the tabs show all of that themselves.
pub fn tabs(
    id: impl Into<ElementId>,
    t: Tokens,
    gap: f32,
    chosen: Option<usize>,
    tabs: Vec<Stateful<Div>>,
) -> Liquid {
    let tabs = tabs.into_iter().map(|tab| {
        drop(
            true,
            if t.glass {
                tab.bg(transparent_black())
            } else {
                tab
            },
        )
    });
    let mut row = liquid(
        id,
        Skin::ghost(t),
        t.capsule(5.),
        gap,
        t.zoom,
        tabs.collect(),
    );
    row.chosen = chosen.map(|chosen| (chosen, t.pill_strong));
    row.still(!t.glass)
}
pub struct Liquid {
    id: ElementId,
    skin: Skin,
    radius: f32,
    gap: f32,
    zoom: f32,
    drops: Vec<Drop>,
    still: bool,
    flowing: bool,
    holding: bool,
    /// The chosen tab and what is laid over the liquid there.
    chosen: Option<(usize, Hsla)>,
}
impl Liquid {
    /// Only lays the buttons out: where the look stays flat, they paint themselves.
    pub fn still(mut self, still: bool) -> Self {
        self.still = still;
        self
    }
    /// Neighbours run into one another whatever the pointer does: the row is being rearranged.
    pub fn flowing(mut self, flowing: bool) -> Self {
        self.flowing = flowing;
        self
    }
    /// Two buttons with the pointer between them reach for one another and stay joined even while
    /// it rests there.
    pub fn holding(mut self) -> Self {
        self.holding = true;
        self
    }
    /// How much of button `d` there is while nobody points at it.
    fn idle(&self, d: &Drop) -> f32 {
        d.skin.unwrap_or(self.skin).idle
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
struct Capsule {
    x: f32,
    y: f32,
    /// Half of the width and of the height.
    w: f32,
    h: f32,
    r: f32,
}
impl Capsule {
    fn inner(&self) -> (f32, f32) {
        (self.w - self.r, self.h - self.r)
    }
    fn distance(&self, x: f32, y: f32) -> f32 {
        let (w, h) = self.inner();
        let (x, y) = ((x - self.x).abs() - w, (y - self.y).abs() - h);
        x.max(0.).hypot(y.max(0.)) + x.max(y).min(0.) - self.r
    }
    /// Distance from the pointer to the box around the button, 0 within it.
    fn outside(&self, (x, y): (f32, f32)) -> f32 {
        let (x, y) = ((x - self.x).abs() - self.w, (y - self.y).abs() - self.h);
        x.max(0.).hypot(y.max(0.))
    }
}
/// A button drawn out to one side, whichever that is.
#[derive(Clone, Copy, Debug)]
struct Pull {
    /// Where to and how far.
    way: (f32, f32),
    /// The point inside the button nearest to the pointer: the tip lies beyond it.
    from: (f32, f32),
}
impl Capsule {
    /// The point nearest to the pointer on the line, or box, that the rounding runs around.
    fn heart(&self, at: (f32, f32)) -> (f32, f32) {
        let (w, h) = (self.inner().0.max(0.), self.inner().1.max(0.));
        (
            self.x + (at.0 - self.x).clamp(-w, w),
            self.y + (at.1 - self.y).clamp(-h, h),
        )
    }
    /// The furthest it can be drawn out: a button twice as long as thick, all the way.
    fn furthest(&self) -> f32 {
        let long = self.w.max(self.h) / self.w.min(self.h).max(1.);
        (self.w.min(self.h) * PULL).min(FURTHEST) * (ROUND + (1. - ROUND) * ease(long - 1.))
    }
    /// How far a pointer draws it out: straight towards the pointer, and not at all from the
    /// middle. `room` is what is free to the left, right, above and below.
    fn pulled(&self, at: (f32, f32), hold: f32, room: [f32; 4]) -> (f32, f32) {
        let from = self.heart(at);
        let (dx, dy) = (at.0 - from.0, at.1 - from.1);
        let r = self.r.max(1.);
        let far = dx.hypot(dy).max(0.001);
        let out = (far / r).min(1.);
        let along = |from: f32, half: f32| (1. - out) * from / half.max(1.);
        let most = self.furthest() * hold;
        (
            ((dx / far * out + along(from.0 - self.x, self.w)) * most).clamp(-room[0], room[1]),
            ((dy / far * out + along(from.1 - self.y, self.h)) * most).clamp(-room[2], room[3]),
        )
    }
    /// The distance to the button as `pull` draws it out: the near side follows the pointer, a
    /// soft hill of it only where the side is long, and the far side stays.
    fn drawn(&self, pull: &Pull, x: f32, y: f32) -> f32 {
        let (x, y) = self.origin(pull, x, y);
        self.distance(x, y)
    }
    /// Where in the button at rest that lies which `pull` brings to this place. The shader
    /// `drop_fragment` in `vendor/gpui_apple` does the same to the label.
    fn origin(&self, pull: &Pull, x: f32, y: f32) -> (f32, f32) {
        let long = pull.way.0.hypot(pull.way.1);
        if long < 0.01 {
            return (x, y);
        }
        let (u, v) = (pull.way.0 / long, pull.way.1 / long);
        let (dx, dy) = (x - pull.from.0, y - pull.from.1);
        let (along, across) = (dx * u + dy * v, dy * u - dx * v);
        let (w, h) = self.inner();
        let behind = (pull.from.0 - self.x) * u + (pull.from.1 - self.y) * v;
        let behind = (behind + w.max(0.) * u.abs() + h.max(0.) * v.abs() + self.r).min(2. * self.r);
        let wide = across / (1.5 * self.r).max(1.);
        let part =
            ease((along + behind) / (behind + 0.6 * self.r).max(1.)) * (-wide * wide / 2.).exp();
        // Only its near side: on a long button an oblique pull would drag the other one far along.
        let held = |from: f32, way: f32, half: f32, other: f32| {
            let long = 0.5 * (other / self.r.max(1.)).clamp(0., 1.);
            1. - long + long * ease((from * way.signum() + half) / half.max(1.))
        };
        (
            x - pull.way.0 * part * held(x - self.x, pull.way.0, self.w, h),
            y - pull.way.1 * part * held(y - self.y, pull.way.1, self.h, w),
        )
    }
    /// What is free on each side of it before the next of `others`: left, right, above, below.
    fn room<'a>(&self, others: impl Iterator<Item = &'a Capsule>) -> [f32; 4] {
        let mut room = [f32::MAX; 4];
        for o in others.filter(|o| o.w > 0. && o.h > 0.) {
            let (x, y) = (o.x - self.x, o.y - self.y);
            let (across, down) = (x.abs() - self.w - o.w, y.abs() - self.h - o.h);
            let (side, free) = if across >= 0. && down < 4. {
                (usize::from(x > 0.), across)
            } else if down >= 0. && across < 4. {
                (2 + usize::from(y > 0.), down)
            } else {
                continue;
            };
            // Both may be drawn towards a pointer between them.
            room[side] = room[side].min(free * 0.35);
        }
        room
    }
}
fn ease(x: f32) -> f32 {
    let x = x.clamp(0., 1.);
    x * x * (3. - 2. * x)
}
/// Middle of the gap between two neighbours, if they are close enough to flow together.
fn gap(a: &Capsule, b: &Capsule) -> Option<f32> {
    let (from, to) = (a.x + a.w, b.x - b.w);
    (to - from <= NEIGHBOURS).then_some((from + to) / 2.)
}
/// Where the springs of a row are heading.
#[derive(Clone, Debug, Default, PartialEq)]
struct Aim {
    lean: Vec<(f32, f32)>,
    size: Vec<f32>,
    glow: Vec<f32>,
    neck: Vec<f32>,
}
fn aim(
    row: &[Capsule],
    live: &[bool],
    idle: f32,
    feel: Feel,
    stir: f32,
    joined: &mut Vec<bool>,
    pointer: Option<(f32, f32)>,
) -> Aim {
    let count = row.len();
    joined.resize(count.saturating_sub(1), false);
    let mut out = Aim {
        lean: vec![(0., 0.); count],
        size: vec![idle; count],
        glow: vec![0.; count],
        neck: vec![0.; joined.len()],
    };
    let Some(at) = pointer else {
        joined.fill(false);
        return out;
    };
    let feel = feel.stirred(stir);
    let (pull, release) = (feel.lean(), feel.release());
    // Two that lean towards the pointer between them must not touch: that is up to the neck.
    let room = |a: Option<&Capsule>, b: Option<&Capsule>| {
        a.zip(b)
            .map_or(f32::MAX, |(a, b)| (b.x - b.w - a.x - a.w).max(0.) * 0.35)
    };
    for (i, c) in row.iter().enumerate().filter(|(i, c)| live[*i] && c.w > 0.) {
        let outside = c.outside(at);
        // Fades to nothing at the rim of the field: no twitch as the pointer merely passes by.
        let hold = (1. - outside / REACH).clamp(0., 1.);
        out.lean[i] = (
            (((at.0 - c.x) / c.w).clamp(-1., 1.) * pull.0 * hold * hold).clamp(
                -room(i.checked_sub(1).map(|i| &row[i]), Some(c)),
                room(Some(c), row.get(i + 1)),
            ),
            ((at.1 - c.y) / c.h).clamp(-1., 1.) * pull.1 * hold * hold,
        );
        out.size[i] = idle + (1. - idle) * ease(hold * 1.15);
        out.glow[i] = hold.powi(4);
    }
    for i in 0..joined.len() {
        let Some(middle) = gap(&row[i], &row[i + 1]) else {
            joined[i] = false;
            continue;
        };
        if !live[i] || !live[i + 1] {
            joined[i] = false;
            continue;
        }
        let above = ((at.1 - row[i].y).abs() - row[i].h).max(0.);
        let away = (at.0 - middle).hypot(above * 2.5);
        // Without two different limits a pointer that creeps along would make them flicker.
        let (near, moving) = if joined[i] {
            (release, 0.12)
        } else {
            (feel.join(), 0.2)
        };
        joined[i] = away < near && stir > moving;
        if joined[i] {
            // Thinner with distance, yet still in one piece until it is let go.
            out.neck[i] = 1. - 0.26 * ease((away - 8.) / (release - 8.).max(1.));
        }
    }
    out
}
fn still(position: f32) -> SpringState {
    SpringState {
        position,
        velocity: 0.,
    }
}
#[derive(Default)]
pub struct State {
    feel: Feel,
    pointer: Option<(f32, f32)>,
    /// The pointer went down on one of the buttons and is still held.
    pressed: bool,
    row: Vec<Capsule>,
    live: Vec<bool>,
    /// The part of each button that is there, by its owner; missing ones are whole.
    full: Vec<f32>,
    flowing: bool,
    /// At rest the buttons have no body, but for those that are `solid`.
    ghost: bool,
    solid: Vec<bool>,
    holding: bool,
    chosen: Option<usize>,
    /// Front and back of the mark, each with its middle, from the start of the row, and half width.
    mark: Option<[(SpringState, SpringState); 2]>,
    joined: Vec<bool>,
    lean: Vec<(SpringState, SpringState)>,
    size: Vec<SpringState>,
    glow: Vec<SpringState>,
    /// How far each button is drawn out, and where the pointer that did it was last.
    pull: Vec<(SpringState, SpringState)>,
    last: (f32, f32),
    /// The other buttons of the window, and what is visible of it: left, right, top, bottom.
    others: Vec<Capsule>,
    clip: Option<[f32; 4]>,
    neck: Vec<SpringState>,
    /// What `HELD` comes to for each neck.
    held: Vec<SpringState>,
    /// Whether the neck is there to be seen, that is thick enough.
    fused: Vec<bool>,
    /// The pointer one step ago, its recent speed, and what the liquid makes of that: 0 to 1.
    before: Option<(f32, f32)>,
    speed: f32,
    stir: SpringState,
    /// What is left of `PASSING`.
    passing: f32,
    /// `None` while at rest, so waking up does not jump over the pause.
    stepped: Option<Instant>,
}
impl State {
    /// Moves everything on by `dt`; without one it is put straight where it belongs.
    /// Returns whether it came to rest.
    fn step(&mut self, idle: f32, dt: Option<f32>) -> bool {
        let calm = self.stir(dt);
        let mut to = aim(
            &self.row,
            &self.live,
            idle,
            self.feel,
            self.stir.position,
            &mut self.joined,
            self.pointer,
        );
        for n in 0..to.neck.len() {
            if self.joined[n] && self.left(n) {
                (self.joined[n], to.neck[n]) = (false, 0.);
            }
        }
        if self.flowing {
            to.neck.fill(1.);
        }
        let hold: Vec<_> = (0..to.neck.len())
            .map(|n| dt.map_or(0., |_| self.holds(n)))
            .collect();
        for (neck, hold) in to.neck.iter_mut().zip(&hold) {
            *neck = neck.max(*hold);
        }
        if self.pressed {
            for glow in to.glow.iter_mut().filter(|glow| **glow == 1.) {
                *glow = PRESSED;
            }
        }
        if let Some(size) = self.chosen.and_then(|i| to.size.get_mut(i)) {
            *size = 1.;
        }
        for (size, _) in to.size.iter_mut().zip(&self.solid).filter(|(_, s)| **s) {
            *size = 1.;
        }
        if self.hands_over() {
            // The one left behind stays until the neck snaps.
            for i in (0..self.joined.len()).filter(|i| self.joined[*i]) {
                to.size[i] = to.size[i].max(0.9);
                to.size[i + 1] = to.size[i + 1].max(0.9);
            }
        }
        let fresh = self.size.len() != self.row.len();
        if fresh {
            self.lean = vec![(still(0.), still(0.)); self.row.len()];
            self.size = (0..to.size.len())
                .map(|i| still(if self.is_solid(i) { 1. } else { idle }))
                .collect();
            if let Some(size) = self.chosen.and_then(|i| self.size.get_mut(i)) {
                *size = still(1.);
            }
            self.mark = None;
            self.glow = vec![still(0.); self.row.len()];
            self.pull = vec![(still(0.), still(0.)); self.row.len()];
            self.neck = vec![still(0.); to.neck.len()];
            self.held = self.neck.clone();
            self.fused = vec![false; to.neck.len()];
        }
        if let Some(at) = self.pointer {
            self.last = at;
        }
        let pulls: Vec<_> = (0..self.row.len())
            .map(|i| dt.map_or((0., 0.), |_| self.pulled(i)))
            .collect();
        let mut rest = calm;
        let mut go = |spring: SpringConfig, state: &mut SpringState, to: f32, near: f32| {
            *state = dt.map_or(still(to), |dt| spring.step(*state, to, dt));
            if spring.is_settled(*state, to, near) {
                *state = still(to);
            } else {
                rest = false;
            }
        };
        for (state, to) in self.lean.iter_mut().zip(&to.lean) {
            go(LEAN, &mut state.0, to.0, 0.02);
            go(LEAN, &mut state.1, to.1, 0.02);
        }
        for (state, to) in self.pull.iter_mut().zip(&pulls) {
            go(LEAN, &mut state.0, to.0, 0.02);
            go(LEAN, &mut state.1, to.1, 0.02);
        }
        for (state, to) in self.size.iter_mut().zip(&to.size) {
            go(FLOW, state, *to, 0.003);
        }
        for (state, to) in self.glow.iter_mut().zip(&to.glow) {
            go(GLOW, state, *to, 0.003);
        }
        for (i, (state, to)) in self.neck.iter_mut().zip(&to.neck).enumerate() {
            // What wells out of a neighbour, or dries up into it, hangs together from the start.
            if self.flowing && self.full.iter().skip(i).take(2).any(|full| *full < 1.) {
                *state = still(*to);
            }
            go(FLOW, state, *to, 0.003);
        }
        for (state, hold) in self.held.iter_mut().zip(&hold) {
            go(STIR, state, HELD * hold, 0.003);
        }
        self.mark = self.chosen.and_then(|i| self.row.get(i)).map(|c| {
            let to = (c.x - self.start(), c.w);
            let mut mark = self.mark.unwrap_or([(still(to.0), still(to.1)); 2]);
            for (end, spring) in mark.iter_mut().zip([FRONT, BACK]) {
                go(spring, &mut end.0, to.0, 0.05);
                go(spring, &mut end.1, to.1, 0.05);
            }
            mark
        });
        for (i, pair) in self.drops().windows(2).enumerate() {
            let least = if self.fused[i] { THIN } else { FORMED };
            self.fused[i] = self.flowing || self.neck_between(i, pair[0], pair[1]).1 > least;
        }
        rest
    }
    /// How far the pointer draws out a button, or a tab and the mark on it.
    fn pulled(&self, i: usize) -> (f32, f32) {
        let c = &self.row[i];
        let Some(at) = self
            .pointer
            .filter(|_| self.live[i] && c.w > 0. && !self.flowing)
        else {
            return (0., 0.);
        };
        let hold = (1. - c.outside(at) / REACH).clamp(0., 1.);
        if hold == 0. {
            return (0., 0.);
        }
        let mut room = c.room(self.others.iter());
        // Close neighbours in a row have the neck between them instead.
        for (side, other) in [i.checked_sub(1), Some(i + 1)].into_iter().enumerate() {
            if let Some(o) = other.and_then(|i| self.row.get(i)).filter(|o| o.w > 0.) {
                let free = (o.x - c.x).abs() - o.w - c.w - NEIGHBOURS;
                room[side] = room[side].min(free.max(0.) * 0.35);
            }
        }
        if let Some([left, right, top, bottom]) = self.clip {
            let free = [
                c.x - c.w - left,
                right - c.x - c.w,
                c.y - c.h - top,
                bottom - c.y - c.h,
            ];
            for (room, free) in room.iter_mut().zip(free) {
                *room = room.min((free - 1.).max(0.));
            }
        }
        if self.chosen.is_some() {
            let swollen = (self.size[i].position - 1.).max(0.) * (c.w.min(c.h) + 4.);
            room = room.map(|room| room.min((BEYOND - swollen).max(0.)));
        }
        c.pulled(at, hold, room)
    }
    fn is_solid(&self, i: usize) -> bool {
        self.solid.get(i).is_some_and(|solid| *solid)
    }
    /// How much of neck `n` stays under a resting pointer, 0 to 1: all of it on the tab next to the
    /// chosen one; in a row that is `holding` the more the closer the pointer is to the gap.
    fn holds(&self, n: usize) -> f32 {
        let (a, b) = (&self.row[n], &self.row[n + 1]);
        let (Some(at), Some(middle)) = (self.pointer, gap(a, b)) else {
            return 0.;
        };
        if !self.live[n] || !self.live[n + 1] {
            return 0.;
        }
        if let Some(chosen) = self.chosen {
            let other = if n == chosen { n + 1 } else { n };
            let next = n == chosen || n + 1 == chosen;
            return f32::from(next && self.row[other].outside(at) == 0.);
        }
        // One that is not there at rest wells up under the pointer only, not for its neighbour.
        let (own, other) = if at.0 < middle { (n, n + 1) } else { (n + 1, n) };
        let level = (at.1 - self.row[own].y).abs() <= self.row[own].h;
        if self.holding && level && (!self.ghost || self.is_solid(other)) {
            ease((REACHING - (at.0 - middle).abs()) / (REACHING - MET))
        } else {
            0.
        }
    }
    /// Whether the pointer has left the gap after button `n` behind and is on one of the two for
    /// good. Bare icons and tabs have ways of their own.
    fn left(&self, n: usize) -> bool {
        let (Some(at), Some(middle)) = (self.pointer, gap(&self.row[n], &self.row[n + 1])) else {
            return false;
        };
        let own = if at.0 < middle { n } else { n + 1 };
        let c = &self.row[own];
        self.chosen.is_none()
            && (!self.ghost || self.is_solid(own))
            && (at.0 - middle).abs() > (c.x - middle).abs() - c.w * (1. - LEFT)
    }
    /// How far the left and the right side of a tab draw back for the necks there.
    fn parted(&self, i: usize) -> (f32, f32) {
        if self.chosen.is_none() || self.flowing {
            return (0., 0.);
        }
        let side = |n: usize| {
            let Some(b) = self.row.get(n + 1) else {
                return 0.;
            };
            let a = &self.row[n];
            let free = b.x - b.w - a.x - a.w;
            let there = self.there(self.size[n].position.min(self.size[n + 1].position));
            ((PARTED - free) / 2.).clamp(0., PARTED / 2.)
                * self.neck[n].position.clamp(0., 1.)
                * there
        };
        (i.checked_sub(1).map_or(0., side), side(i))
    }
    /// A tab that dries up lets go of the next one before it is gone.
    fn there(&self, size: f32) -> f32 {
        if self.ghost {
            ease((size - 0.7) / 0.25)
        } else {
            1.
        }
    }
    /// Follows the speed of the pointer; returns whether that has died down.
    fn stir(&mut self, dt: Option<f32>) -> bool {
        let before = std::mem::replace(&mut self.before, self.pointer);
        let Some(dt) = dt.filter(|dt| *dt > 0.) else {
            // Where nothing may move, nothing flows either.
            (self.speed, self.stir, self.passing) = (0., still(0.), 0.);
            return true;
        };
        let way = before
            .zip(self.pointer)
            .map_or(0., |(a, b)| (b.0 - a.0).hypot(b.1 - a.1));
        self.speed += (way / dt - self.speed) * (1. - (-dt / RECENT).exp());
        if self.speed < 1. {
            self.speed = 0.;
        }
        self.passing = (self.passing - dt).max(0.);
        if self.hands_over()
            && let Some((a, b)) = before.zip(self.pointer)
            && (b.0 - a.0).abs() > SLOW * dt
            && self.row.windows(2).any(|pair| {
                let level = (b.1 - pair[0].y).abs() <= pair[0].h;
                gap(&pair[0], &pair[1])
                    .filter(|_| level)
                    .is_some_and(|middle| {
                        let (from, to) = (a.0 - middle, b.0 - middle);
                        from.abs() >= BETWEEN && (to.abs() < BETWEEN || from * to < 0.)
                    })
            })
        {
            self.passing = PASSING;
        }
        let (spring, to) = if self.passing > 0. {
            (LEAN, 1.)
        } else {
            (STIR, ease(self.speed / FAST))
        };
        self.stir = spring.step(self.stir, to, dt);
        let calm = self.speed == 0. && self.passing == 0. && STIR.is_settled(self.stir, 0., 0.003);
        if calm {
            self.stir = still(0.);
        }
        calm
    }
    /// Whether this is a row of bare icons, where the drop under the pointer is all there is.
    fn hands_over(&self) -> bool {
        self.ghost && self.chosen.is_none()
    }
    fn start(&self) -> f32 {
        self.row.first().map_or(0., |c| c.x - c.w)
    }
    /// The mark on the chosen tab: a plain drop at rest, on its way one with a tail behind it.
    fn mark(&self) -> Option<Mark> {
        let ([front, back], i) = self.mark.zip(self.chosen)?;
        let (c, lean) = (self.row.get(i)?, self.lean.get(i)?);
        let way = front.0.position - back.0.position;
        // At rest it has the shape of its tab, however that is drawn out.
        let calm = 1. - (way.abs() / 24.).min(1.);
        let (left, right) = self.parted(i);
        let end = |(x, w): (SpringState, SpringState), h: f32| {
            let w = (w.position - (left + right) / 2. * calm).max(1.);
            Capsule {
                x: self.start() + x.position + lean.0.position + (left - right) / 2. * calm,
                y: c.y + lean.1.position,
                w,
                h,
                r: c.r.min(w).min(h),
            }
        };
        // The further it is drawn out, the thinner the tail, though never a thread.
        let tail = (c.h * (1. - 0.62 * ease(way.abs() / 110.))).max(FORMED);
        Some(Mark {
            front: end(front, c.h),
            back: end(back, tail),
            ahead: way.signum(),
            blend: 8. * (1. - calm),
            tab: self.drops().get(i)?.0,
            pull: Pull {
                way: self.pull.get(i).map_or((0., 0.), |pull| {
                    (pull.0.position * calm, pull.1.position * calm)
                }),
                from: self.drops().get(i)?.0.heart(self.last),
            },
        })
    }
    /// Every button where it is right now, with its size.
    fn drops(&self) -> Vec<(Capsule, f32)> {
        self.row
            .iter()
            .zip(&self.lean)
            .zip(&self.size)
            .enumerate()
            .map(|(i, ((c, lean), size))| {
                let (left, right) = self.parted(i);
                let w = c.w - (left + right) / 2.;
                (
                    Capsule {
                        x: c.x + lean.0.position + (left - right) / 2.,
                        y: c.y + lean.1.position,
                        // One that gets narrower on its way into the next stays round.
                        h: if self.flowing { c.h.min(c.w) } else { c.h },
                        w,
                        r: c.r.min(w),
                    },
                    match size.position.clamp(0., 1.1) * self.full.get(i).unwrap_or(&1.) {
                        // What is left of a wide button would be a line through its label.
                        size if self.ghost && size < 0.7 => 0.,
                        size => size,
                    },
                )
            })
            .collect()
    }
    /// The blend radius between two buttons, half the thickness of the neck that makes, and the
    /// radius at which they would just touch.
    fn neck_between(&self, i: usize, a: (Capsule, f32), b: (Capsule, f32)) -> (f32, f32, f32) {
        let half = (b.0.x - b.0.w - a.0.x - a.0.w) / 2.;
        let r = a.0.r.min(b.0.r);
        // A drop that has yet to grow lies that much deeper.
        let deep = (2. - a.1 - b.1).max(0.) / 2. * (r + 4.);
        // Never more than 0.86, or the liquid stands out above two buttons that touch.
        let stir = if self.flowing {
            1.
        } else {
            self.stir.position.max(self.held[i].position)
        };
        let waist = self.feel.waist(stir);
        let most = (r + half).hypot(r * waist) - r + deep;
        // Nothing is left to hold on to a drop that has all but dried up.
        let whole = [i, i + 1].map(|i| *self.full.get(i).unwrap_or(&1.));
        let k = (NECK * self.neck[i].position.max(0.)).min(4. * most)
            * ease(whole[0].min(whole[1]) * 3.);
        let (long, short) = ((r + k / 4. - deep).max(0.), (r + half).max(0.));
        let thick = (long * long - short * short).max(0.).sqrt();
        (k, thick, 4. * (half + deep).max(0.))
    }
    fn shape(&self) -> Shape {
        let drops = self.drops();
        let (necks, ties) = drops
            .windows(2)
            .enumerate()
            .map(|(i, pair)| {
                let (k, thick, touch) = self.neck_between(i, pair[0], pair[1]);
                // Snapped, both ends are well apart at once and only their tips draw back slowly.
                if self.fused[i] {
                    let there = self.there(pair[0].1.min(pair[1].1));
                    (k, ease((thick - THIN) / 5.) * there)
                } else {
                    (k.min(touch * 0.5), 0.)
                }
            })
            .unzip();
        let pulls = self
            .pull
            .iter()
            .zip(&drops)
            .map(|(pull, (c, _))| Pull {
                way: (pull.0.position, pull.1.position),
                from: c.heart(self.last),
            })
            .collect();
        Shape {
            drops,
            pulls,
            necks,
            ties,
            mark: self.mark(),
        }
    }
}
/// What the renderer has to know to bend the label of a button along with it.
#[derive(Clone, Copy, Debug)]
struct Bend {
    button: Capsule,
    pull: Pull,
    /// How far around the button the label may come to lie.
    margin: f32,
}
impl State {
    /// `None` while the button has its own shape: its label is then painted as it is, sharp.
    fn bend(&self, i: usize) -> Option<Bend> {
        let pull = self.pull.get(i)?;
        let (button, _) = *self.drops().get(i)?;
        let way = (pull.0.position * ALONG, pull.1.position * ALONG);
        let long = way.0.hypot(way.1);
        (long > 0.05 && button.w > 0. && button.h > 0.).then(|| Bend {
            button,
            pull: Pull {
                way,
                from: button.heart(self.last),
            },
            margin: long.ceil() + 2.,
        })
    }
}
impl Bend {
    fn mark(&self, hue: f32, zoom: f32) -> PaintQuad {
        let (c, m) = (&self.button, self.margin);
        let from = (self.pull.from.0 - c.x, self.pull.from.1 - c.y);
        PaintQuad {
            bounds: Bounds::new(
                point(px((c.x - c.w - m) * zoom), px((c.y - c.h - m) * zoom)),
                size(px((c.w + m) * 2. * zoom), px((c.h + m) * 2. * zoom)),
            ),
            corner_radii: Corners {
                top_left: px(self.pull.way.0 * zoom),
                top_right: px(self.pull.way.1 * zoom),
                bottom_right: px(from.0 * zoom),
                bottom_left: px(from.1 * zoom),
            },
            background: black().into(),
            border_widths: Edges::default(),
            // `hsla` would clamp all of this. The shares are of half the height of the quad.
            border_color: Hsla {
                h: hue,
                s: m / (c.h + m),
                l: c.r / (c.h + m),
                a: 1.,
            },
            border_style: BorderStyle::default(),
        }
    }
    /// Paints a label as if it was printed on the button.
    fn around(bend: Option<Self>, zoom: f32, window: &mut Window, label: impl FnOnce(&mut Window)) {
        if let Some(bend) = bend {
            window.paint_quad(bend.mark(BEFORE, zoom));
        }
        label(window);
        if let Some(bend) = bend {
            window.paint_quad(bend.mark(AFTER, zoom));
        }
    }
}
struct Shape {
    drops: Vec<(Capsule, f32)>,
    pulls: Vec<Pull>,
    necks: Vec<f32>,
    /// How far two neighbours are one: 0 apart and just before the neck snaps, 1 as one drop.
    ties: Vec<f32>,
    mark: Option<Mark>,
}
#[derive(Clone, Copy)]
struct Mark {
    front: Capsule,
    back: Capsule,
    /// 1 on its way to the right and -1 to the left.
    ahead: f32,
    /// How far it reaches out to the buttons on its way. At rest it lies on one of them, and
    /// blending would only swell that.
    blend: f32,
    /// The tab it belongs to, and how that is drawn out.
    tab: Capsule,
    pull: Pull,
}
impl Mark {
    fn distance(&self, x: f32, y: f32) -> f32 {
        let (x, y) = self.tab.origin(&self.pull, x, y);
        let (front, back) = (&self.front, &self.back);
        let ends = front.distance(x, y).min(back.distance(x, y));
        // From the far end of the back to the near end of the front, evenly wider all the way.
        let from = back.x - self.ahead * (back.w - back.r);
        let long = (front.x - self.ahead * (front.w - front.r) - from) * self.ahead;
        let slope = (back.r - front.r) / long.max(0.001);
        if slope.abs() >= 1. || long <= 0. {
            return ends;
        }
        let (along, off) = ((x - from) * self.ahead, (y - back.y).abs());
        let side = (1. - slope * slope).sqrt();
        let at = along * side - off * slope;
        ends.min(if at < 0. {
            along.hypot(off) - back.r
        } else if at > side * long {
            (along - long).hypot(off) - front.r
        } else {
            off * side + along * slope - back.r
        })
    }
    fn trace(&self) -> Grid {
        let (a, b) = (self.front, self.back);
        Grid::new(
            (
                (a.x - a.w).min(b.x - b.w) - 10.,
                a.y - a.h.max(b.h) - 10.,
                (a.x + a.w).max(b.x + b.w) + 10.,
                a.y + a.h.max(b.h) + 10.,
            ),
            |x, y| self.distance(x, y),
        )
    }
}
/// Smooth minimum: what lies within `k` of both sides is filled in.
fn blend(a: f32, b: f32, k: f32) -> f32 {
    let near = (k - (a - b).abs()).max(0.);
    a.min(b) - if k > 0. { near * near / (4. * k) } else { 0. }
}
impl Shape {
    /// The middle of the gap after button `n`, and how far to either side the colours may run
    /// into one another. Never past the middle of a button: from there on it is the next one's.
    /// A swollen drop next to one that is not there reaches beyond the gap, and so does its colour.
    fn border(&self, n: usize, most: f32) -> (f32, f32) {
        let ((a, full), (b, next)) = (self.drops[n], self.drops[n + 1]);
        let less = |c: &Capsule, size: f32| (1. - size) * (c.w.min(c.h) + 4.);
        let cut = (a.x + a.w - less(&a, full) + b.x - b.w + less(&b, next)) / 2.;
        let cut = cut.min(b.x).max(a.x);
        (cut, (cut - a.x).min(b.x - cut).clamp(0., most))
    }
    /// How much of the mark on the chosen tab spreads over each of the tabs: one that flows
    /// together with it has its colour.
    fn stained(&self, chosen: usize) -> Vec<f32> {
        let calm = 1. - self.mark.map_or(0., |mark| (mark.blend / 8.).min(1.));
        let mut out = vec![0f32; self.drops.len()];
        for (n, tie) in self.ties.iter().enumerate() {
            if n == chosen || n + 1 == chosen {
                out[n] = out[n].max(tie * calm);
                out[n + 1] = out[n + 1].max(tie * calm);
            }
        }
        out
    }
    /// Below zero inside the liquid.
    fn distance(&self, x: f32, y: f32) -> f32 {
        let mut all = f32::MAX;
        for (i, (c, size)) in self.drops.iter().enumerate() {
            // A smaller drop is the same capsule further inwards, and at size 0 nothing at all.
            let d = c.drawn(&self.pulls[i], x, y) + (1. - size) * (c.w.min(c.h) + 4.);
            let k = i.checked_sub(1).map_or(0., |i| self.necks[i]);
            all = if i == 0 { d } else { blend(all, d, k) };
        }
        if let Some(mark) = &self.mark {
            all = blend(all, mark.distance(x, y), mark.blend);
        }
        all
    }
    fn trace(&self) -> Option<Grid> {
        let mut area = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        let marked = self.mark.iter().flat_map(|mark| [&mark.front, &mark.back]);
        let drops = self.drops.iter().filter(|(_, size)| *size > 0.);
        for c in drops.map(|(c, _)| c).chain(marked) {
            area = (
                area.0.min(c.x - c.w),
                area.1.min(c.y - c.h),
                area.2.max(c.x + c.w),
                area.3.max(c.y + c.h),
            );
        }
        let pulls = self.pulls.iter().map(|p| p.way.0.hypot(p.way.1));
        let edge = 10. + pulls.fold(0., f32::max);
        (area.2 > area.0).then(|| {
            Grid::new(
                (area.0 - edge, area.1 - edge, area.2 + edge, area.3 + edge),
                |x, y| self.distance(x, y),
            )
        })
    }
}
/// Distances sampled on a grid, from which outlines are traced (marching squares).
struct Grid {
    from: (f32, f32),
    columns: usize,
    values: Vec<f32>,
}
impl Grid {
    fn new(area: (f32, f32, f32, f32), f: impl Fn(f32, f32) -> f32) -> Self {
        let columns = ((area.2 - area.0) / STEP).ceil() as usize + 1;
        let rows = ((area.3 - area.1) / STEP).ceil() as usize + 1;
        let values = (0..rows * columns)
            .map(|n| {
                f(
                    area.0 + (n % columns) as f32 * STEP,
                    area.1 + (n / columns) as f32 * STEP,
                )
            })
            .collect();
        Self {
            from: (area.0, area.1),
            columns,
            values,
        }
    }
    /// Closed outlines of everything below zero.
    fn outlines(&self) -> Vec<Vec<(f32, f32)>> {
        const NONE: u32 = u32::MAX;
        let (w, rows) = (self.columns, self.values.len() / self.columns);
        // Edges are numbered by their first node: even ones go right, odd ones go down.
        let mut next = vec![NONE; self.values.len() * 2];
        for j in 0..rows - 1 {
            for i in 0..w - 1 {
                let n = j * w + i;
                let corner = [n, n + 1, n + w + 1, n + w];
                let inside = corner.map(|n| self.values[n] < 0.);
                if inside == [inside[0]; 4] {
                    continue;
                }
                let edge = [2 * n, 2 * (n + 1) + 1, 2 * (n + w), 2 * n + 1];
                let split = corner.iter().map(|&n| self.values[n]).sum::<f32>() >= 0.;
                for enter in (0..4).filter(|&e| !inside[e] && inside[(e + 1) % 4]) {
                    // Around the cell, the outline goes from where it is entered to where it is
                    // left: the next such edge, or in a filled saddle the one before.
                    let leave = (1..4)
                        .map(|s| if split { enter + s } else { enter + 4 - s } % 4)
                        .find(|&e| inside[e] && !inside[(e + 1) % 4])
                        .unwrap();
                    next[edge[enter]] = edge[leave] as u32;
                }
            }
        }
        let at = |edge: usize| {
            let a = edge / 2;
            let b = if edge.is_multiple_of(2) { a + 1 } else { a + w };
            let (va, vb) = (self.values[a], self.values[b]);
            let part = va / (va - vb);
            let place = |n: usize| {
                (
                    self.from.0 + (n % w) as f32 * STEP,
                    self.from.1 + (n / w) as f32 * STEP,
                )
            };
            let (a, b) = (place(a), place(b));
            (a.0 + (b.0 - a.0) * part, a.1 + (b.1 - a.1) * part)
        };
        let mut out = Vec::new();
        for start in 0..next.len() {
            let mut edge = start;
            let mut points: Vec<(f32, f32)> = Vec::new();
            while next[edge] != NONE {
                let p = at(edge);
                // Next to a node two crossings all but coincide, too close to give a direction.
                if points
                    .last()
                    .is_none_or(|q| (p.0 - q.0).hypot(p.1 - q.1) > STEP * 0.2)
                {
                    points.push(p);
                }
                edge = std::mem::replace(&mut next[edge], NONE) as usize;
            }
            if points.len() > 2 {
                out.push(points);
            }
        }
        out
    }
}
/// The same outlines, moved into the liquid by half of the edge's width. The edge has to follow
/// the body like this: a line of its own further inside would part before a thin neck does.
fn inset(outlines: &[Vec<(f32, f32)>], by: f32) -> Vec<Vec<(f32, f32)>> {
    outlines
        .iter()
        .map(|outline| {
            let count = outline.len();
            (0..count)
                .map(|i| {
                    let (a, b) = (outline[(i + count - 1) % count], outline[(i + 1) % count]);
                    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                    let part = by / dx.hypot(dy).max(0.01);
                    // On the screen outlines run anticlockwise: the liquid lies to their left.
                    (outline[i].0 + dy * part, outline[i].1 - dx * part)
                })
                .collect()
        })
        .collect()
}
fn path(mut builder: PathBuilder, outlines: &[Vec<(f32, f32)>], zoom: f32) -> Option<Path<Pixels>> {
    for outline in outlines {
        let points: Vec<_> = outline
            .iter()
            .map(|p| point(px(p.0 * zoom), px(p.1 * zoom)))
            .collect();
        builder.add_polygon(&points, true);
    }
    (!outlines.is_empty())
        .then(|| builder.build().ok())
        .flatten()
}
fn sweep(angle: f32, (a, from): (Hsla, f32), (b, to): (Hsla, f32)) -> Background {
    linear_gradient(angle, linear_color_stop(a, from), linear_color_stop(b, to))
}
impl Liquid {
    fn paint_body(&self, state: &State, window: &mut Window) {
        let zoom = self.zoom;
        let shape = state.shape();
        // The last drop of a row that shows nothing at rest fades as it dries up.
        let fullest = shape.drops.iter().fold(0f32, |most, d| most.max(d.1));
        let skin = self.skin.faded(ease(fullest * 1.3));
        let skins: Vec<Skin> = self
            .drops
            .iter()
            .map(|d| d.skin.map_or(skin, |own| own.faded(ease(fullest * 1.3))))
            .collect();
        let Some(grid) = shape.trace() else {
            return;
        };
        let outlines = grid.outlines();
        let Some(body) = path(PathBuilder::fill(), &outlines, zoom) else {
            return;
        };
        let clear = skins.iter().any(|s| s.body.0.a.min(s.body.1.a) < 0.99);
        if clear {
            // A shadow under clear glass would be seen through it as a grey fill: this one only
            // follows the edge, along the necks too.
            let below: Vec<Vec<(f32, f32)>> = outlines
                .iter()
                .map(|outline| outline.iter().map(|p| (p.0, p.1 + 0.8)).collect())
                .collect();
            let grounds = self.grounds(&shape, &skins);
            let mut trace = |wide: f32, along: &[Vec<(f32, f32)>], color: &dyn Fn(&Skin) -> Hsla| {
                if grounds.iter().all(|(_, _, skin)| color(skin).a <= 0.002) {
                    return;
                }
                let Some(edge) = path(PathBuilder::stroke(px(wide * zoom)), along, zoom) else {
                    return;
                };
                for (from, to, skin) in &grounds {
                    let color = color(skin);
                    if color.a > 0.002 {
                        within(*from, *to, zoom, window, |window| {
                            window.paint_path(edge.clone(), color)
                        });
                    }
                }
            };
            let there = ease(fullest * 1.3);
            for (wide, strong) in [(5., 0.18), (2.6, 0.34)] {
                trace(wide, &below, &|skin| skin.shadow.opacity(strong * there));
            }
            trace(1.6, &outlines, &|skin| skin.line.opacity(there));
        } else if skin.shadow.a > 0. || skin.line.a > 0. {
            for (c, full) in shape.drops.iter().filter(|d| d.0.w > 0. && d.1 > 0.) {
                let full = full.min(1.);
                let shadow = |color: Hsla, y: f32, blur: f32, spread: f32| BoxShadow {
                    color: color.opacity(full),
                    offset: point(px(0.), px(y)),
                    blur_radius: px(blur),
                    spread_radius: px(spread),
                    inset: false,
                };
                window.paint_drop_shadows(
                    Bounds::new(
                        point(px((c.x - c.w) * zoom), px((c.y - c.h) * zoom)),
                        size(px(c.w * 2. * zoom), px(c.h * 2. * zoom)),
                    ),
                    Corners::all(px(c.r * zoom)),
                    &[shadow(skin.shadow, 1., 3., 0.)],
                );
            }
            // The hairline follows a button that is drawn out; the body covers its inner half.
            let line = skin.line.opacity(fullest.min(1.));
            if line.a > 0.002
                && let Some(edge) = path(PathBuilder::stroke(px(zoom)), &outlines, zoom)
            {
                window.paint_path(edge, line);
            }
        }
        let spans = self.spans(&shape, &skins);
        for (from, to, skin) in &spans {
            within(*from, *to, zoom, window, |window| {
                window.paint_path(
                    body.clone(),
                    sweep(180., (skin.body.0, 0.), (skin.body.1, 1.)),
                )
            });
        }
        // The light flows through a neck along with the liquid. It is the same path once more,
        // cut from the middle of one button to the middle of the next.
        let (left, right) = outlines
            .iter()
            .flatten()
            .fold((f32::MAX, f32::MIN), |e, p| (e.0.min(p.0), e.1.max(p.0)));
        let mut light: Vec<f32> = state
            .glow
            .iter()
            .map(|glow| glow.position.clamp(0., 2.))
            .collect();
        let chosen = self.chosen.filter(|(i, _)| *i < shape.drops.len());
        let stained = chosen.map(|(i, _)| shape.stained(i)).unwrap_or_default();
        if chosen.is_some() {
            // Tabs that are one drop are lit as one.
            for (n, tie) in shape.ties.iter().enumerate() {
                let most = light[n].max(light[n + 1]);
                for i in [n, n + 1] {
                    light[i] += (most - light[i]) * tie;
                }
            }
        }
        let glow = |i: usize| Hsla {
            a: skins[i].lit.a * light[i],
            ..skins[i].lit
        };
        let stain = |i: usize| match chosen {
            Some((_, color)) => color.opacity(stained[i]),
            None => transparent_black(),
        };
        // The mark on its way joins the buttons it passes, so no light ends sharply there.
        let flow = shape.mark.map_or(0., |mark| mark.blend / 8.);
        // Half of the way over a neck belongs to each side; apart, the light stops short.
        let spread = |n: usize| {
            let (_, most) = shape.border(n, 20.);
            most * ease((shape.necks[n] - 6.) / 10.).max(flow)
        };
        for color in [&stain as &dyn Fn(usize) -> Hsla, &glow] {
            let mut from = left - 1.;
            for i in 0..shape.drops.len() {
                let last = i + 1 == shape.drops.len();
                let to = if last {
                    right + 1.
                } else {
                    shape.border(i, 0.).0
                };
                let own = color(i);
                let mut fill = |a: f32, b: f32, color: Background| {
                    within(a, b, zoom, window, |window| {
                        window.paint_path(body.clone(), color)
                    });
                };
                let start = if i == 0 { from } else { from + spread(i - 1) };
                let end = if last { to } else { to - spread(i) };
                if own.a > 0.001 {
                    fill(start, end, own.into());
                }
                if !last && (own.a > 0.001 || color(i + 1).a > 0.001) {
                    let far = to + spread(i);
                    // The renderer measures a gradient on what the mask leaves of the path.
                    fill(end, far, sweep(90., (own, 0.), (color(i + 1), 1.)));
                }
                from = to;
            }
        }
        // As much of the mark as has not spread over the whole drop still lies on its own tab.
        if let Some((mark, (i, color))) = shape.mark.zip(chosen)
            && let color = color.opacity(1. - stained[i])
            && color.a > 0.001
            && let ahead = mark.ahead
            && let Some(mark) = path(PathBuilder::fill(), &mark.trace().outlines(), zoom)
        {
            // Its head melts into the button it runs into.
            let head = Hsla {
                a: color.a * (1. - 0.85 * flow),
                ..color
            };
            let (a, b) = if ahead > 0. {
                (color, head)
            } else {
                (head, color)
            };
            window.paint_path(mark, sweep(90., (a, 0.), (b, 1.)));
        }
        if skins.iter().any(|skin| skin.rim.0.a > 0.)
            && let Some(rim) = path(PathBuilder::stroke(px(zoom)), &inset(&outlines, 0.5), zoom)
        {
            for (from, to, skin) in &spans {
                within(*from, *to, zoom, window, |window| {
                    window.paint_path(
                        rim.clone(),
                        sweep(180., (skin.rim.0, 0.), (skin.rim.1, 0.5)),
                    )
                });
            }
        }
    }
    /// The buttons from left to right with what lies around each of them, all in one if that is the
    /// same: it is too faint for a border to show.
    fn grounds(&self, shape: &Shape, skins: &[Skin]) -> Vec<(f32, f32, Skin)> {
        const FAR: f32 = 1e5;
        let around = |skin: &Skin| (skin.shadow, skin.line);
        if skins.iter().all(|skin| around(skin) == around(&skins[0])) {
            return vec![(-FAR, FAR, self.skin_of(skins))];
        }
        let cut = |n: usize| shape.border(n, 0.).0;
        (0..skins.len())
            .map(|i| {
                let from = i.checked_sub(1).map_or(-FAR, cut);
                let to = if i + 1 == skins.len() { FAR } else { cut(i) };
                (from, to, skins[i])
            })
            .collect()
    }
    /// What the row is made of from left to right. Between two buttons that flow together and are
    /// not made of the same, one runs into the other in steps too small to be seen.
    fn spans(&self, shape: &Shape, skins: &[Skin]) -> Vec<(f32, f32, Skin)> {
        const FAR: f32 = 1e5;
        const SLICE: f32 = 1.5;
        if self.drops.iter().all(|d| d.skin.is_none()) {
            return vec![(-FAR, FAR, self.skin_of(skins))];
        }
        let mut out = Vec::new();
        let mut from = -FAR;
        for (n, tie) in shape.ties.iter().enumerate() {
            let (cut, most) = shape.border(n, 44.);
            let far = most * tie;
            out.push((from, cut - far, skins[n]));
            let count = (2. * far / SLICE).ceil();
            for i in 0..count as usize {
                let at = |i: usize| cut - far + 2. * far * i as f32 / count;
                let x = ease((i as f32 + 0.5) / count);
                out.push((at(i), at(i + 1), skins[n].towards(skins[n + 1], x)));
            }
            from = cut + far;
        }
        out.push((from, FAR, skins[skins.len() - 1]));
        out
    }
    fn skin_of(&self, skins: &[Skin]) -> Skin {
        skins.first().copied().unwrap_or(self.skin)
    }
}
/// Paints only what lies between `from` and `to`, each on the border of two pixels: a pixel that
/// two pieces share would be left out by both and show as a seam.
fn within(from: f32, to: f32, zoom: f32, window: &mut Window, paint: impl FnOnce(&mut Window)) {
    if to <= from {
        return;
    }
    let scale = window.scale_factor();
    let edge = |x: f32| px((x * zoom * scale).round() / scale);
    if edge(to) <= edge(from) {
        return;
    }
    let mask = ContentMask {
        bounds: Bounds::from_corners(point(edge(from), px(-1e5)), point(edge(to), px(1e5))),
    };
    window.with_content_mask(Some(mask), paint);
}
impl IntoElement for Liquid {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}
type Shared = Rc<RefCell<State>>;
/// The buttons in the window that are not in this row. What is no longer drawn has dropped out.
fn others(window: WindowId, but: &Shared) -> Vec<Capsule> {
    ALL.with_borrow_mut(|all| {
        all.retain(|(_, state)| state.strong_count() > 0);
        all.iter()
            .filter(|(id, _)| *id == window)
            .filter_map(|(_, state)| state.upgrade())
            .filter(|state| !Rc::ptr_eq(state, but))
            .flat_map(|state| state.borrow().row.clone())
            .collect()
    })
}
impl Liquid {
    fn capsule(&self, b: Bounds<Pixels>) -> Capsule {
        let half = |p: Pixels| f32::from(p) / 2. / self.zoom;
        let (w, h) = (half(b.size.width), half(b.size.height));
        Capsule {
            x: f32::from(b.center().x) / self.zoom,
            y: f32::from(b.center().y) / self.zoom,
            w,
            h,
            r: self.radius.min(w).min(h),
        }
    }
    /// Takes in where the buttons are now and moves their liquid on.
    fn advance(
        &self,
        id: Option<&GlobalElementId>,
        row: Vec<Bounds<Pixels>>,
        feel: Feel,
        window: &mut Window,
        cx: &mut App,
    ) -> Shared {
        let here = window.window_handle().window_id();
        let state = window.with_element_state(id.unwrap(), |state, _| {
            let state: Shared = state.unwrap_or_else(|| {
                let state = Shared::default();
                ALL.with_borrow_mut(|all| all.push((here, Rc::downgrade(&state))));
                state
            });
            (state.clone(), state)
        });
        let others = if state.borrow().pointer.is_some() {
            others(here, &state)
        } else {
            Vec::new()
        };
        let clip = window.content_mask().bounds;
        let mut s = state.borrow_mut();
        s.others = others;
        s.clip = Some(
            [clip.left(), clip.right(), clip.top(), clip.bottom()]
                .map(|edge| f32::from(edge) / self.zoom),
        );
        s.feel = feel;
        s.live = self.drops.iter().map(|d| d.live && !self.still).collect();
        s.full = self.drops.iter().map(|d| d.full).collect();
        s.flowing = self.flowing;
        let ghost = self.drops.iter().any(|d| self.idle(d) == 0.);
        s.ghost = ghost;
        s.solid = self.drops.iter().map(|d| self.idle(d) == 1.).collect();
        s.holding = self.holding && !self.still;
        s.chosen = self.chosen.map(|(i, _)| i).filter(|_| !self.still);
        s.row = row.into_iter().map(|b| self.capsule(b)).collect();
        let now = Instant::now();
        let dt = s
            .stepped
            .map_or(1. / 120., |last| now.duration_since(last).as_secs_f32())
            .min(1. / 30.);
        let idle = if ghost { 0. } else { 1. };
        let rest = s.step(idle, (!cx.reduce_motion()).then_some(dt));
        s.stepped = (!rest).then_some(now);
        if !rest {
            window.request_animation_frame();
        }
        std::mem::drop(s);
        state
    }
    /// The area in which the pointer is felt. Whatever lies over the buttons shields them.
    fn field(&self, bounds: Bounds<Pixels>, window: &mut Window) -> Hitbox {
        window.insert_hitbox(
            bounds.dilate(px(REACH * self.zoom)),
            HitboxBehavior::Normal,
        )
    }
    fn follow_pointer(&self, state: &Shared, field: &Hitbox, window: &mut Window) {
        let (view, zoom) = (window.current_view(), self.zoom);
        let feel = {
            let state = state.clone();
            move |pointer: Option<Point<Pixels>>, cx: &mut App| {
                let mut s = state.borrow_mut();
                let pointer = pointer
                    .map(|p| (f32::from(p.x) / zoom, f32::from(p.y) / zoom))
                    .filter(|&p| s.row.iter().any(|c| c.outside(p) < REACH));
                if pointer != s.pointer {
                    s.pointer = pointer;
                    cx.notify(view);
                }
            }
        };
        let press = {
            let state = state.clone();
            move |down: Option<Point<Pixels>>, cx: &mut App| {
                let mut s = state.borrow_mut();
                let pressed = down
                    .map(|p| (f32::from(p.x) / zoom, f32::from(p.y) / zoom))
                    .is_some_and(|p| {
                        let mut row = s.row.iter().zip(&s.live);
                        row.any(|(c, live)| *live && c.outside(p) == 0.)
                    });
                if pressed != s.pressed {
                    s.pressed = pressed;
                    cx.notify(view);
                }
            }
        };
        let (leave, release) = (feel.clone(), press.clone());
        let (field, over) = (field.clone(), field.clone());
        let held = state.clone();
        window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
            if phase == DispatchPhase::Capture {
                // A drag moves the window or a row, not the buttons under it.
                let free = e.pressed_button.is_none() || held.borrow().pressed;
                feel(
                    (free && field.is_hovered(window)).then_some(e.position),
                    cx,
                );
            }
        });
        window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
            if phase == DispatchPhase::Capture
                && e.button == MouseButton::Left
                && over.is_hovered(window)
            {
                press(Some(e.position), cx);
            }
        });
        window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
            if phase == DispatchPhase::Capture {
                release(None, cx);
            }
        });
        window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
            if phase == DispatchPhase::Capture {
                leave(None, cx);
            }
        });
    }
}
impl Element for Liquid {
    type RequestLayoutState = Vec<LayoutId>;
    type PrepaintState = (Shared, Option<Hitbox>);
    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Vec<LayoutId>) {
        let children: Vec<_> = self
            .drops
            .iter_mut()
            .map(|d| d.child.request_layout(window, cx))
            .collect();
        let gap = px(self.gap * self.zoom).into();
        let style = Style {
            display: Display::Flex,
            align_items: Some(AlignItems::Center),
            flex_shrink: 0.,
            gap: size(gap, gap),
            ..Default::default()
        };
        (
            window.request_layout(style, children.iter().copied(), cx),
            children,
        )
    }
    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        children: &mut Vec<LayoutId>,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let row = children.iter().map(|&child| window.layout_bounds(child));
        let row = row.collect();
        let state = self.advance(id, row, Feel::chosen(), window, cx);
        let field = (!self.still).then(|| self.field(bounds, window));
        for (i, d) in self.drops.iter_mut().enumerate() {
            let lean = state.borrow().lean[i];
            let offset = point(
                px(lean.0.position * self.zoom),
                px(lean.1.position * self.zoom),
            );
            window.with_element_offset(offset, |window| {
                within_row(|| d.child.prepaint(window, cx));
            });
        }
        (state, field)
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Vec<LayoutId>,
        (state, field): &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if !self.still {
            self.paint_body(&state.borrow(), window);
        }
        for (i, d) in self.drops.iter_mut().enumerate() {
            let bend = state.borrow().bend(i).filter(|_| !self.still);
            Bend::around(bend, self.zoom, window, |window| {
                within_row(|| d.child.paint(window, cx))
            });
        }
        if let Some(field) = field {
            self.follow_pointer(state, field, window);
        }
    }
}
/// The liquid of a button that stands alone. As the first child of the button it lies right behind
/// the label; in a row it leaves that to the row. `edge` is the width of the button's border.
pub fn body(skin: Skin, live: bool, edge: f32, zoom: f32) -> Body {
    Body {
        liquid: liquid("body", skin, f32::MAX, 0., zoom, vec![drop(live, Empty)]),
        edge,
        bend: None,
    }
}
pub struct Body {
    liquid: Liquid,
    edge: f32,
    bend: Option<Rc<Cell<Option<Bend>>>>,
}
impl Body {
    /// Has to be the last child of the button: what lies between the two is its label, which is
    /// drawn out together with the button.
    pub fn end(&mut self) -> impl IntoElement + use<> {
        let bend = self.bend.get_or_insert_default().clone();
        let zoom = self.liquid.zoom;
        canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                if let Some(bend) = bend.take() {
                    window.paint_quad(bend.mark(AFTER, zoom));
                }
            },
        )
        .absolute()
        .inset_0()
    }
}
impl IntoElement for Body {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}
impl Element for Body {
    type RequestLayoutState = ();
    type PrepaintState = Option<(Shared, Hitbox)>;
    fn id(&self) -> Option<ElementId> {
        Some(self.liquid.id.clone())
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = Style {
            position: Position::Absolute,
            inset: Edges::all(px(-self.edge).into()),
            ..Default::default()
        };
        (window.request_layout(style, [], cx), ())
    }
    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        if IN_ROW.get() {
            return None;
        }
        // Its label would not come along if it leaned.
        let feel = Feel {
            pull: 0.,
            ..Feel::chosen()
        };
        let state = self.liquid.advance(id, vec![bounds], feel, window, cx);
        Some((state, self.liquid.field(bounds, window)))
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        state: &mut Self::PrepaintState,
        window: &mut Window,
        _: &mut App,
    ) {
        if let Some((state, field)) = state {
            self.liquid.paint_body(&state.borrow(), window);
            if let Some(end) = &self.bend
                && let Some(bend) = state.borrow().bend(0)
            {
                window.paint_quad(bend.mark(BEFORE, self.liquid.zoom));
                end.set(Some(bend));
            }
            self.liquid.follow_pointer(state, field, window);
        }
    }
}
/// One drop at rest, wherever that is: it neither moves nor feels the pointer.
fn glaze(skin: Skin, radius: f32, zoom: f32, bounds: Bounds<Pixels>, window: &mut Window) {
    let one = liquid("glaze", skin, radius, 0., zoom, vec![drop(false, Empty)]);
    let mut state = State {
        row: vec![one.capsule(bounds)],
        live: vec![false],
        ..Default::default()
    };
    state.step(1., None);
    one.paint_body(&state, window);
}
/// Glass that fills its parent and is only looked at, such as a key cap. As the first child it lies
/// behind the others.
pub fn glazed(skin: Skin, radius: f32, zoom: f32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| glaze(skin, radius, zoom, bounds, window),
    )
    .absolute()
    .inset_0()
}
/// How much narrower the plate of a list gets on each side while it is drawn out.
const SLIM: f32 = 5.;
/// The upper and the lower end of the plate, from the start of the list.
#[derive(Default)]
struct Glide {
    ends: Option<[SpringState; 2]>,
    stepped: Option<Instant>,
}
impl Glide {
    /// Moves on by `dt`, or without one to where it belongs. Returns whether it came to rest.
    fn step(&mut self, to: [f32; 2], dt: Option<f32>) -> bool {
        let ends = self.ends.get_or_insert(to.map(still));
        let down = to[0] + to[1] > ends[0].position + ends[1].position;
        let springs = if down { [BACK, FRONT] } else { [FRONT, BACK] };
        let mut rest = true;
        for ((end, to), spring) in ends.iter_mut().zip(to).zip(springs) {
            *end = dt.map_or(still(to), |dt| spring.step(*end, to, dt));
            if spring.is_settled(*end, to, 0.05) {
                *end = still(to);
            } else {
                rest = false;
            }
        }
        rest
    }
    /// The ends, and how much narrower it is on each side than a row `high` points high.
    fn shape(&self, high: f32) -> (f32, f32, f32) {
        let [top, bottom] = self.ends.map_or([0., high], |ends| ends.map(|end| end.position));
        let slim = SLIM * ease((bottom - top - high) / high.max(1.));
        (top, bottom, slim)
    }
}
/// The glass under the chosen row of a uniform list. It flows on to the next one that is chosen,
/// its front ahead and its back dragged along, and sticks to its row as the list is scrolled.
/// It must fill the same space as the list and lie below it.
pub struct Plate {
    pub id: ElementId,
    pub skin: Skin,
    pub radius: f32,
    pub zoom: f32,
    /// Where the chosen row begins in all of the list, padding included, and its height: points.
    pub top: f32,
    pub high: f32,
    pub scroll: UniformListScrollHandle,
}
impl IntoElement for Plate {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}
impl Element for Plate {
    type RequestLayoutState = ();
    type PrepaintState = ();
    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = Style {
            position: Position::Absolute,
            inset: Edges::all(px(0.).into()),
            ..Default::default()
        };
        (window.request_layout(style, [], cx), ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }
    /// Only now has the list settled how far it is scrolled.
    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let still = cx.reduce_motion();
        let ((top, bottom, slim), rest) = window.with_element_state(id.unwrap(), |glide, _| {
            let mut glide: Glide = glide.unwrap_or_default();
            let now = Instant::now();
            let dt = glide
                .stepped
                .map_or(1. / 120., |last| now.duration_since(last).as_secs_f32())
                .min(1. / 30.);
            let rest = glide.step([self.top, self.top + self.high], (!still).then_some(dt));
            glide.stepped = (!rest).then_some(now);
            ((glide.shape(self.high), rest), glide)
        });
        if !rest {
            window.request_animation_frame();
        }
        let from = bounds.top() + self.scroll.0.borrow().base_handle.offset().y;
        let plate = Bounds::from_corners(
            point(bounds.left() + px(slim * self.zoom), from + px(top * self.zoom)),
            point(bounds.right() - px(slim * self.zoom), from + px(bottom * self.zoom)),
        );
        // Its shadow may reach past the sides of the list, but not past its ends.
        let room = point(px(4. * self.zoom), px(0.));
        let mask = ContentMask {
            bounds: Bounds::from_corners(bounds.origin - room, bounds.bottom_right() + room),
        };
        window.with_content_mask(Some(mask), |window| {
            glaze(self.skin, self.radius, self.zoom, plate, window)
        });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use ::core::prelude::v1::test;
    /// Deep, Terminal and AI as they stand in the search bar.
    fn chips() -> State {
        let chip = |from: f32, to: f32| Capsule {
            x: (from + to) / 2.,
            y: 22.,
            w: (to - from) / 2.,
            h: 14.,
            r: 14.,
        };
        State {
            row: vec![chip(0., 71.), chip(77., 166.), chip(172., 252.)],
            live: vec![true; 3],
            ..Default::default()
        }
    }
    fn point_at(s: &mut State, x: Option<f32>) {
        s.pointer = x.map(|x| (x, 22.));
        for _ in 0..240 {
            if s.step(1., Some(1. / 60.)) {
                return;
            }
        }
        panic!("never came to rest");
    }
    /// Moves the pointer to and fro around `x`, fast.
    fn stir_at(s: &mut State, x: f32) {
        for n in 0..90 {
            s.pointer = Some((x + if n % 2 == 0 { 3. } else { -3. }, 22.));
            s.step(1., Some(1. / 60.));
        }
    }
    fn pieces(s: &State) -> usize {
        s.shape().trace().unwrap().outlines().len()
    }
    #[test]
    fn neighbours_flow_together_under_a_moving_pointer_and_part_again() {
        let mut s = chips();
        point_at(&mut s, None);
        assert_eq!(pieces(&s), 3);
        stir_at(&mut s, 74.);
        assert_eq!(pieces(&s), 2);
        assert!(s.lean[0].0.position > 0. && s.lean[1].0.position < 0.);
        stir_at(&mut s, 169.);
        assert_eq!(pieces(&s), 2);
        point_at(&mut s, None);
        assert_eq!(pieces(&s), 3);
    }
    #[test]
    fn neighbours_never_stick_to_a_resting_pointer() {
        for feel in [
            Feel::default(),
            Feel {
                pull: 10.,
                stick: 10.,
                speed: 10.,
            },
        ] {
            let mut s = chips();
            s.feel = feel;
            for x in [66., 74., 82., 169.] {
                stir_at(&mut s, x);
                assert_eq!(pieces(&s), 2, "{feel:?} {x}");
                // A hand that holds still trembles a little.
                for n in 0..45 {
                    s.pointer = Some((x + if n % 12 < 6 { 0.5 } else { -0.5 }, 22.));
                    s.step(1., Some(1. / 60.));
                }
                assert_eq!(pieces(&s), 3, "{feel:?} {x}");
                point_at(&mut s, Some(x));
                assert_eq!(pieces(&s), 3, "{feel:?} {x}");
            }
        }
    }
    #[test]
    fn a_neck_holds_on_for_longer_than_it_takes_to_form() {
        let mut s = chips();
        stir_at(&mut s, 38.);
        assert_eq!(pieces(&s), 3);
        stir_at(&mut s, 56.);
        assert_eq!(pieces(&s), 2);
        stir_at(&mut s, 50.);
        assert_eq!(pieces(&s), 2);
        // In the middle of a button nothing is left of it, however the pointer moves.
        stir_at(&mut s, 35.);
        assert_eq!(pieces(&s), 3);
    }
    fn alone(w: f32, h: f32) -> State {
        State {
            row: vec![Capsule {
                x: 100.,
                y: 100.,
                w,
                h,
                r: h,
            }],
            live: vec![true],
            ..Default::default()
        }
    }
    fn hold_at(s: &mut State, at: (f32, f32)) {
        s.pointer = Some(at);
        while !s.step(1., Some(1. / 60.)) {}
    }
    #[test]
    fn a_button_is_drawn_out_towards_the_pointer_all_around() {
        // A label, a large one and a round icon.
        for (w, h) in [(38., 14.), (45., 17.), (14., 14.)] {
            for n in 0..48 {
                let mut s = alone(w, h);
                // As a whole it leans as well.
                s.feel.pull = 0.;
                let c = s.row[0];
                let (sin, cos) = (n as f32 / 48. * std::f32::consts::TAU).sin_cos();
                // Just outside the edge, whichever way that is.
                let mut far = 0.;
                while c.distance(c.x + cos * far, c.y + sin * far) < 2. {
                    far += 0.1;
                }
                let at = (c.x + cos * far, c.y + sin * far);
                hold_at(&mut s, at);
                let from = c.heart(at);
                let (dx, dy) = (at.0 - from.0, at.1 - from.1);
                let (dx, dy) = (dx / dx.hypot(dy), dy / dx.hypot(dy));
                let shape = s.shape();
                let edge = |sign: f32| {
                    (0..400)
                        .map(|n| n as f32 / 10.)
                        .find(|d| {
                            shape.distance(from.0 + sign * dx * d, from.1 + sign * dy * d) >= 0.
                        })
                        .unwrap()
                };
                let most = c.furthest();
                let tip = edge(1.) - h;
                assert!(tip > most * 0.7 && tip <= most + 0.2, "{w} {n}: {tip}");
                // The side away from the pointer hardly gives way.
                let back = (from.0 - dx * h, from.1 - dy * h);
                let back = (c.x + (back.0 - c.x).min(w).max(-w), back.1);
                let gave = (shape.distance(back.0, back.1) - c.distance(back.0, back.1)).abs();
                assert!(gave < most * 0.3, "{w} {n}: {gave}");
                // One smooth outline, without a point or a dent in it.
                let outlines = shape.trace().unwrap().outlines();
                assert_eq!(outlines.len(), 1);
                let line = &outlines[0];
                let count = line.len();
                for i in 0..count {
                    let [a, b, d] = [0, 4, 8].map(|k| line[(i + k) % count]);
                    let (p, q) = ((b.0 - a.0, b.1 - a.1), (d.0 - b.0, d.1 - b.1));
                    let turn = (p.0 * q.1 - p.1 * q.0).atan2(p.0 * q.0 + p.1 * q.1).abs();
                    assert!(turn < 1., "{w} {n}: {turn} at {b:?}");
                }
                // And it all goes back.
                s.pointer = None;
                while !s.step(1., Some(1. / 60.)) {}
                for p in &s.shape().trace().unwrap().outlines()[0] {
                    assert!(c.distance(p.0, p.1).abs() < 0.05, "{w} {n} {p:?}");
                }
            }
        }
    }
    #[test]
    fn a_label_is_drawn_out_with_its_button() {
        for (w, h) in [(38., 14.), (62., 17.), (14., 14.)] {
            let mut s = alone(w, h);
            // At rest it is painted as it is, sharp.
            assert!(s.bend(0).is_none());
            hold_at(&mut s, (100., 100. - h - 2.));
            let bend = s.bend(0).unwrap();
            let (c, pull) = (bend.button, bend.pull);
            // What the renderer reads from the quad is the button that the outline is made of.
            let quad = bend.mark(BEFORE, 2.);
            let half = f32::from(quad.bounds.size.height) / 2.;
            let near = |a: f32, b: f32| assert!((a - b).abs() < 0.01, "{a} {b}");
            near(half - quad.border_color.s * half, c.h * 2.);
            near(quad.border_color.l * half, c.r * 2.);
            near(f32::from(quad.bounds.center().x), c.x * 2.);
            near(f32::from(quad.corner_radii.top_right), pull.way.1 * 2.);
            assert_eq!((quad.border_color.h, bend.mark(AFTER, 2.).border_color.h), (-11., -12.));
            // The middle of the label goes along a little, its upper edge more, its lower less.
            let moved = |y: f32| {
                let step = |n: i32| y - n as f32 / 50.;
                let n = (0..900).find(|n| c.origin(&pull, c.x, step(*n)).1 <= y);
                y - step(n.unwrap())
            };
            let (top, middle, bottom) = (moved(c.y - 5.), moved(c.y), moved(c.y + 5.));
            assert!(top > middle && middle > bottom && bottom >= 0., "{top} {middle} {bottom}");
            assert!(top - bottom > pull.way.1.abs() * 0.2, "{top} {bottom}");
            // It stays within the margin that is redrawn, and is never folded over.
            assert!(moved(c.y - c.h) < bend.margin);
            let mut before = f32::MIN;
            for n in 0..200 {
                let y = c.origin(&pull, c.x, c.y - h - 10. + n as f32 / 5.).1;
                assert!(y > before, "{w} {n}");
                before = y;
            }
            s.pointer = None;
            while !s.step(1., Some(1. / 60.)) {}
            assert!(s.bend(0).is_none());
        }
    }
    #[test]
    fn a_button_is_not_drawn_out_from_its_middle_nor_in_one_jump() {
        let mut s = alone(38., 14.);
        assert_eq!(s.pulled(0), (0., 0.));
        s.pointer = Some((100., 100.));
        assert_eq!(s.pulled(0), (0., 0.));
        // Anywhere: a small step of the pointer, a small change.
        for y in 60..140 {
            for x in 40..160 {
                let mut at = |x: f32, y: f32| {
                    s.pointer = Some((x, y));
                    s.pulled(0)
                };
                let (x, y) = (x as f32, y as f32);
                let (a, b, c) = (at(x, y), at(x + 0.5, y), at(x, y + 0.5));
                assert!((a.0 - b.0).hypot(a.1 - b.1) < 0.8, "{x} {y}");
                assert!((a.0 - c.0).hypot(a.1 - c.1) < 0.8, "{x} {y}");
            }
        }
    }
    #[test]
    fn a_button_that_is_drawn_out_keeps_clear_of_others_and_of_the_edge() {
        let (mut a, mut b) = (alone(38., 14.), alone(38., 14.));
        b.row[0].x = 184.;
        (a.others, b.others) = (b.row.clone(), a.row.clone());
        for x in [130., 137., 142., 147., 154.] {
            hold_at(&mut a, (x, 100.));
            hold_at(&mut b, (x, 100.));
            assert!(a.pull[0].0.position - b.pull[0].0.position < 6., "{x}");
        }
        // Upwards nothing is in its way.
        hold_at(&mut a, (100., 84.));
        assert!(a.pull[0].1.position < -4.5);
        a.clip = Some([0., 200., 84., 200.]);
        hold_at(&mut a, (100., 85.));
        assert!((a.pull[0].1.position + 1.).abs() < 0.05);
        // A round one stays round, even with a pointer at its corner.
        for (w, h) in [(14., 14.), (15., 14.), (17., 17.)] {
            for (x, y) in [(1., 0.), (0., 1.), (0.8, 0.8), (-0.8, 0.8)] {
                let mut icon = alone(w, h);
                hold_at(&mut icon, (100. + x * w, 100. + y * h));
                let way = &icon.pull[0];
                let long = way.0.position.hypot(way.1.position);
                assert!(long > 1.5 && long < 3., "{w} {x} {y}: {long}");
            }
        }
        // In a row the neck does that.
        let mut s = chips();
        point_at(&mut s, Some(70.));
        assert_eq!((s.pull[0].0.position, s.pull[1].0.position), (0., 0.));
        // With reduced motion, not at all.
        let mut s = alone(38., 14.);
        s.pointer = Some((100., 84.));
        s.step(1., None);
        assert_eq!(s.pull[0].1.position, 0.);
    }
    #[test]
    fn a_disabled_button_neither_moves_nor_joins() {
        let mut s = chips();
        s.live[1] = false;
        stir_at(&mut s, 74.);
        assert_eq!(pieces(&s), 3);
        assert_eq!(s.lean[1].0.position, 0.);
    }
    #[test]
    fn the_outline_follows_a_capsule_closely() {
        let mut s = chips();
        s.row.truncate(1);
        s.live.truncate(1);
        point_at(&mut s, None);
        let outlines = s.shape().trace().unwrap().outlines();
        assert_eq!(outlines.len(), 1);
        for p in &outlines[0] {
            assert!(s.row[0].distance(p.0, p.1).abs() < 0.05, "{p:?}");
        }
        for p in &inset(&outlines, 0.5)[0] {
            assert!((s.row[0].distance(p.0, p.1) + 0.5).abs() < 0.08, "{p:?}");
        }
    }
    #[test]
    fn the_edge_runs_along_even_the_thinnest_neck() {
        let mut s = chips();
        s.feel = Feel {
            stick: 1.,
            speed: 0.,
            ..s.feel
        };
        stir_at(&mut s, 74.);
        let edge = inset(&s.shape().trace().unwrap().outlines(), 0.5);
        assert_eq!(edge.len(), 2);
        // Both sides of the neck, all the way over the gap from 71 to 77.
        for x in [71., 73., 75., 77.] {
            let near = |p: &&(f32, f32)| (p.0 - x).abs() < 1.6 && (p.1 - 22.).abs() < 5.;
            assert!(edge.iter().flatten().filter(near).count() >= 2, "{x}");
        }
    }
    #[test]
    fn the_feel_ranges_from_nothing_to_a_lot() {
        assert_eq!(
            Feel::parse("2.5, 12, 0"),
            Some(Feel {
                pull: 2.5,
                stick: 10.,
                speed: 0.,
            })
        );
        assert_eq!(Feel::parse("much"), None);
        assert_eq!(Feel::parse("3,4"), None);
        let at = |pull: f32, stick: f32| {
            let mut s = chips();
            s.feel = Feel {
                pull,
                stick,
                speed: 0.,
            };
            stir_at(&mut s, 74.);
            (pieces(&s), s.lean[0].0.position)
        };
        assert_eq!(at(0., 0.), (3, 0.));
        assert_eq!(at(0., 1.).0, 2);
        assert_eq!(at(10., 10.).0, 2);
        assert!(at(10., 10.).1 > at(2., 4.).1);
    }
    #[test]
    fn the_faster_the_pointer_the_thicker_the_neck() {
        // To and fro over the gap, 6 points either way.
        let neck = |speed: f32, pace: f32| {
            let mut s = chips();
            s.feel.speed = speed;
            for n in 0..60 {
                let way = (n as f32 * pace) % 24.;
                s.pointer = Some((68. + way.min(24. - way), 22.));
                s.step(1., Some(1. / 60.));
            }
            s.shape().necks[0]
        };
        assert!(neck(5., 6.) > neck(5., 2.5) * 1.2 && neck(5., 2.5) > 6.);
        assert!(neck(10., 6.) > neck(0., 6.));
    }
    #[test]
    fn a_neck_is_never_a_thread() {
        // The least height of the liquid over the gap between the first two.
        let waist = |s: &State| {
            let shape = s.shape();
            (0..=30)
                .map(|x| {
                    let inside = |y: &i32| shape.distance(69. + x as f32 / 3., *y as f32 / 5.) < 0.;
                    (0..220).filter(inside).count() as f32 / 5.
                })
                .fold(f32::MAX, f32::min)
        };
        for (stick, pace) in [
            (6., 7.),
            (6., 3.),
            (6., 1.5),
            (10., 5.),
            (1.5, 6.),
            (3., 2.),
        ] {
            let mut s = chips();
            s.feel.stick = stick;
            let (mut formed, mut snaps, mut before) = (false, 0, 0.);
            for n in 0..400 {
                // Over the gap and back, a stop between the two, and off for good.
                let way = (n as f32 * pace) % 120.;
                s.pointer = match n {
                    0..200 => Some((44. + way.min(120. - way), 22.)),
                    200..300 => Some((74., 22.)),
                    _ => None,
                };
                s.step(1., Some(1. / 60.));
                let now = waist(&s);
                assert!(now == 0. || now > 4.3, "{stick} {pace} {n}: {now}");
                formed |= now > 0.;
                snaps += usize::from(now == 0. && before > 0.);
                before = now;
            }
            assert!(formed || pace < 2.5 || stick < 2., "{stick} {pace}");
            let passes = (200. * pace / 60.) as usize;
            assert!(snaps <= passes + 1, "flickers: {stick} {pace} {snaps}");
            assert_eq!(before, 0.);
        }
    }
    #[test]
    fn nothing_breaks_off_a_row_that_is_drawn_together() {
        let mut s = chips();
        s.flowing = true;
        for n in 0..=60 {
            // As in the search bar: narrower and closer, then dry, the last one stays where it is.
            let left = if n < 20 {
                1.
            } else {
                1. - (n - 20) as f32 / 40.
            };
            let mut end = 172.;
            for (i, wide) in [(1, 89.), (0, 71.)] {
                let w = wide * left / 2.;
                end -= 6. * left + 2. * w;
                (s.row[i].x, s.row[i].w, s.row[i].r) = (end + w, w, w.min(14.));
            }
            s.full = vec![(left * 4.).min(1.), (left * 4.).min(1.), 1.];
            s.step(1., Some(1. / 60.));
            assert!(n < 20 || pieces(&s) == 1, "{n}: {}", pieces(&s));
        }
    }
    #[test]
    fn what_wells_out_of_a_neighbour_hangs_on_to_it() {
        let mut s = chips();
        s.flowing = true;
        for n in 0..=30 {
            let there = n as f32 / 30.;
            let mut end = 172.;
            for (i, wide) in [(1, 89.), (0, 71.)] {
                let w = wide * there / 2.;
                end -= 6. * there + 2. * w;
                (s.row[i].x, s.row[i].w, s.row[i].r) = (end + w, w, w.min(14.));
            }
            s.full = vec![(there * 4.).min(1.), (there * 4.).min(1.), 1.];
            s.step(1., Some(1. / 60.));
            assert_eq!(pieces(&s), 1, "{n}");
        }
    }
    #[test]
    fn a_row_being_rearranged_runs_together_and_leaves_no_trace() {
        let mut s = chips();
        s.flowing = true;
        for _ in 0..60 {
            s.step(1., Some(1. / 60.));
        }
        assert_eq!(pieces(&s), 1);
        // The first two run into the last one and dry up.
        for i in 0..2 {
            s.full = vec![0., 0., 1.];
            s.live[i] = false;
            (s.row[i].x, s.row[i].w, s.row[i].r) = (160. + 6. * i as f32, 0., 0.);
        }
        s.step(1., Some(1. / 60.));
        let alone = Shape {
            drops: vec![s.shape().drops[2]],
            pulls: vec![s.shape().pulls[2]],
            necks: vec![],
            ties: vec![],
            mark: None,
        };
        for x in 150..260 {
            let (all, one) = (
                s.shape().distance(x as f32, 22.),
                alone.distance(x as f32, 22.),
            );
            assert_eq!(all < 0., one < 0., "{x}");
        }
        assert_eq!(pieces(&s), 1);
    }
    #[test]
    fn the_mark_flows_to_the_chosen_tab_in_one_piece() {
        let tab = |x: f32, w: f32| Capsule {
            x,
            y: 22.,
            w,
            h: 14.,
            r: 14.,
        };
        // All, Text, Image, URL, File
        let mut s = State {
            row: vec![
                tab(17., 17.),
                tab(60., 22.),
                tab(113., 27.),
                tab(166., 22.),
                tab(212., 20.),
            ],
            live: vec![true; 5],
            chosen: Some(0),
            ..Default::default()
        };
        let step = |s: &mut State| s.step(0., Some(1. / 60.));
        assert!(step(&mut s), "it starts at rest");
        let mark = |s: &State| s.shape().mark.unwrap();
        let alone = |s: &State, i: usize| {
            let mark = mark(s);
            (0..240).all(|x| {
                let (a, b) = (
                    mark.distance(x as f32, 22.),
                    s.row[i].distance(x as f32, 22.),
                );
                (a < 0.) == (b < 0.)
            })
        };
        assert!(alone(&s, 0) && pieces(&s) == 1);
        for to in [4, 1, 2, 0] {
            s.chosen = Some(to);
            let (mut longest, mut rest) = (0f32, false);
            for n in 0..120 {
                rest = step(&mut s);
                let mark = mark(&s);
                longest = longest.max((mark.front.x - mark.back.x).abs());
                assert_eq!(mark.trace().outlines().len(), 1, "{to} {n}");
                assert!(mark.back.h >= FORMED);
                if rest {
                    break;
                }
            }
            assert!(rest && alone(&s, to) && pieces(&s) == 1, "{to}");
            assert!(longest > 12., "it is drawn out on the way: {longest}");
        }
        // With reduced motion it is simply there.
        s.chosen = Some(3);
        s.step(0., None);
        assert!(alone(&s, 3));
    }
    #[test]
    fn a_tab_that_flows_together_with_the_chosen_one_has_its_colour() {
        let tab = |x: f32| Capsule {
            x,
            y: 22.,
            w: 22.,
            h: 21.,
            r: 21.,
        };
        let mut s = State {
            row: vec![tab(22.), tab(66.), tab(110.), tab(154.)],
            live: vec![true; 4],
            ghost: true,
            chosen: Some(0),
            ..Default::default()
        };
        s.step(0., Some(1. / 60.));
        assert_eq!(s.shape().stained(0), [0.; 4], "apart, only the mark is coloured");
        for n in 0..90 {
            s.pointer = Some((if n % 2 == 0 { 41. } else { 47. }, 22.));
            s.step(0., Some(1. / 60.));
        }
        let shape = s.shape();
        assert_eq!(pieces(&s), 1);
        let stained = shape.stained(0);
        assert!(stained[0] > 0.98 && stained[1] == stained[0], "{stained:?}");
        assert_eq!(stained[2..], [0., 0.]);
        // Swollen as it is, all of it has that colour: nothing is cut off at the next tab.
        for swollen in [1., 1.05, 1.1] {
            let mut shape = s.shape();
            shape.drops[1].1 = swollen;
            shape.drops[2].1 = 0.;
            let (c, _) = shape.drops[1];
            let edge = c.x + c.w + (swollen - 1.) * (c.h + 4.);
            assert!(shape.border(1, 0.).0 > edge + 1., "{swollen}");
        }
        // Drying up, it loses the colour first: nothing bright is left to vanish at once.
        s.pointer = None;
        let mut before = stained[1];
        while !s.step(0., Some(1. / 120.)) {
            let shape = s.shape();
            let now = shape.stained(0)[1];
            assert!(now <= before + 0.01, "{before} {now}");
            if shape.drops[1].1 == 0. {
                assert!(before < 0.35 && now == 0., "{before} {now}");
            }
            before = now;
        }
        assert_eq!(s.shape().stained(0), [0.; 4]);
    }
    #[test]
    fn tabs_are_drawn_out_like_buttons_and_the_mark_with_them() {
        let tab = |x: f32| Capsule {
            x,
            y: 22.,
            w: 22.,
            h: 21.,
            r: 21.,
        };
        let mut s = State {
            row: vec![tab(22.), tab(66.), tab(110.)],
            live: vec![true; 3],
            ghost: true,
            chosen: Some(0),
            ..Default::default()
        };
        let outline = |s: &State| s.shape().trace().unwrap().outlines();
        // Up to the edge of the chosen tab: it follows, yet stays within the bar.
        s.pointer = Some((22., 2.));
        while !s.step(0., Some(1. / 60.)) {}
        let up = s.pull[0].1.position;
        assert!((-BEYOND..-1.).contains(&up), "{up}");
        assert!(s.bend(0).is_some(), "and so does its icon");
        // The mark is exactly the tab, or its edge would show within it.
        let mark = s.shape().mark.unwrap();
        for p in &outline(&s)[0] {
            assert!(mark.distance(p.0, p.1).abs() < 0.3, "{p:?}");
        }
        // As they flow together all the way the neck is a long curve and no notch.
        for n in 0..90 {
            s.pointer = Some((if n % 2 == 0 { 41. } else { 47. }, 22.));
            s.step(0., Some(1. / 60.));
            let top = outline(&s).iter().flatten().fold(f32::MAX, |m, p| m.min(p.1));
            assert!(top > 1. - BEYOND - 0.5, "{n}: {top}");
        }
        assert_eq!(pieces(&s), 1);
        let (left, right) = (s.parted(0).1, s.parted(1).0);
        assert!(left == right && left > 2., "{left}");
        assert!(s.shape().necks[0] > 14., "{}", s.shape().necks[0]);
        // And at rest each is whole again.
        s.pointer = None;
        while !s.step(0., Some(1. / 60.)) {}
        assert_eq!(s.parted(0), (0., 0.));
        for p in &outline(&s)[0] {
            assert!(s.row[0].distance(p.0, p.1).abs() < 0.05, "{p:?}");
        }
    }
    #[test]
    fn the_chosen_tab_holds_on_to_the_next_one_while_the_pointer_rests_there() {
        let tab = |x: f32| Capsule {
            x,
            y: 22.,
            w: 22.,
            h: 21.,
            r: 21.,
        };
        for (chosen, at, neck) in [(0, 66., 0), (2, 66., 1), (1, 22., 0)] {
            let mut s = State {
                row: vec![tab(22.), tab(66.), tab(110.), tab(154.)],
                live: vec![true; 4],
                ghost: true,
                chosen: Some(chosen),
                ..Default::default()
            };
            let rest = |s: &mut State, x: Option<f32>| {
                s.pointer = x.map(|x| (x, 22.));
                assert!((0..240).any(|_| s.step(0., Some(1. / 60.))), "comes to rest");
            };
            rest(&mut s, Some(at));
            let shape = s.shape();
            assert_eq!(pieces(&s), 1, "{chosen}");
            assert!(shape.ties[neck] > 0.98, "{chosen}: {:?}", shape.ties);
            let stained = shape.stained(chosen);
            assert!(stained[neck] > 0.98 && stained[neck + 1] > 0.98, "one colour");
            // On the chosen one itself, or away, nothing is held.
            let own = s.row[chosen].x;
            rest(&mut s, Some(own));
            assert_eq!(s.shape().ties, [0.; 3]);
            rest(&mut s, Some(at));
            rest(&mut s, None);
            assert_eq!(s.shape().ties, [0.; 3]);
            // The other tabs do not join by themselves.
            rest(&mut s, Some(154.));
            assert_eq!(s.shape().ties[2] > 0., chosen == 2);
            // With reduced motion none of it.
            s.pointer = Some((at, 22.));
            s.step(0., None);
            assert_eq!(s.shape().ties, [0.; 3]);
        }
    }
    #[test]
    fn buttons_that_hold_are_one_drop_only_while_the_pointer_is_between_them() {
        // Two that are only there under the pointer, the main one and the menu, as in a footer.
        let button = |from: f32, to: f32, h: f32| Capsule {
            x: (from + to) / 2.,
            y: 22.,
            w: (to - from) / 2.,
            h,
            r: h,
        };
        let mut s = State {
            row: vec![
                button(0., 90., 17.),
                button(90., 180., 17.),
                button(186., 260., 21.),
                button(266., 370., 21.),
            ],
            live: vec![true; 4],
            ghost: true,
            solid: vec![false, false, true, true],
            holding: true,
            ..Default::default()
        };
        let rest = |s: &mut State, x: Option<f32>| {
            s.pointer = x.map(|x| (x, 22.));
            assert!((0..240).any(|_| s.step(0., Some(1. / 60.))), "comes to rest");
            s.shape()
        };
        let there = |shape: &Shape| shape.drops.iter().map(|d| d.1 > 0.5).collect::<Vec<_>>();
        let shape = rest(&mut s, None);
        assert_eq!(there(&shape), [false, false, true, true]);
        assert_eq!(pieces(&s), 2);
        for (x, ties, shown, count) in [
            (45., [false, false, false], [true, false, true, true], 3),
            (135., [false, false, false], [false, true, true, true], 3),
            (178., [false, true, false], [false, true, true, true], 2),
            // In the middle of the main one, between the two, and in the middle of the menu.
            (223., [false, false, false], [false, false, true, true], 2),
            (258., [false, false, true], [false, false, true, true], 1),
            (263., [false, false, true], [false, false, true, true], 1),
            (268., [false, false, true], [false, false, true, true], 1),
            (290., [false, false, false], [false, false, true, true], 2),
            (318., [false, false, false], [false, false, true, true], 2),
        ] {
            let shape = rest(&mut s, Some(x));
            let tied: Vec<_> = shape.ties.iter().map(|tie| *tie > 0.98).collect();
            assert_eq!(tied, ties, "{x}: {:?}", shape.ties);
            assert_eq!(there(&shape), shown, "{x}");
            assert_eq!(pieces(&s), count, "{x}");
            rest(&mut s, None);
            assert_eq!(pieces(&s), 2, "{x}");
        }
        // The closer the pointer comes, the further they reach for one another before they meet.
        let mut before = 0.;
        for x in [283., 281., 279., 277.] {
            let shape = rest(&mut s, Some(x));
            assert!(shape.necks[2] >= before, "{x}: {:?}", shape.necks);
            before = shape.necks[2];
        }
        assert!(before > 0. && pieces(&s) == 2, "{before}");
        // With reduced motion none of it.
        s.pointer = Some((178., 22.));
        s.step(0., None);
        assert_eq!(s.shape().ties, [0.; 3]);
    }
    #[test]
    fn two_colours_run_into_one_another_only_where_the_buttons_do() {
        let blue = Skin::solid(hsla(0.6, 1., 0.5, 0.8), transparent_black());
        let grey = Skin::solid(white().opacity(0.1), transparent_black());
        let drops = vec![drop(true, Empty).of(blue), drop(true, Empty)];
        let row = liquid("row", grey, 21., 8., 1., drops);
        let button = |x: f32, w: f32| Capsule {
            x,
            y: 22.,
            w,
            h: 21.,
            r: 21.,
        };
        let mut s = State {
            row: vec![button(34., 34.), button(140., 64.)],
            live: vec![true; 2],
            ..Default::default()
        };
        s.step(1., Some(1. / 60.));
        let spans = |s: &State| row.spans(&s.shape(), &[blue, grey]);
        let apart = spans(&s);
        assert_eq!(apart.len(), 2);
        assert_eq!((apart[0].1, apart[1].0), (72., 72.));
        stir_at(&mut s, 72.);
        assert_eq!(pieces(&s), 1);
        let one = spans(&s);
        assert!(one.len() > 20, "{}", one.len());
        for pair in one.windows(2) {
            assert!((pair[0].1 - pair[1].0).abs() < 0.001, "no gap and no overlap");
            let step = pair[0].2.body.0.a - pair[1].2.body.0.a;
            assert!((0. ..0.08).contains(&step), "{step}");
        }
        // Halfway it is still blue, only thinner.
        let half = Rgba::from(mixed(blue.body.0, grey.body.0, 0.5));
        assert!(half.b > 0.9 && half.r < 0.3 && (half.a - 0.45).abs() < 0.01, "{half:?}");
    }
    #[test]
    fn round_icons_flow_together_as_well() {
        let icon = |x: f32| Capsule {
            x,
            y: 22.,
            w: 14.,
            h: 14.,
            r: 14.,
        };
        let mut s = State {
            row: vec![icon(14.), icon(50.)],
            live: vec![true; 2],
            ..Default::default()
        };
        stir_at(&mut s, 32.);
        assert_eq!(pieces(&s), 1);
    }
    #[test]
    fn icons_flow_together_as_the_pointer_goes_from_one_to_the_next() {
        let icon = |x: f32| Capsule {
            x,
            y: 22.,
            w: 14.,
            h: 14.,
            r: 14.,
        };
        // Points a second, from a slow hand to a fast one.
        for speed in [90., 150., 300., 600.] {
            let mut s = State {
                row: vec![icon(14.), icon(44.)],
                live: vec![true; 2],
                ghost: true,
                ..Default::default()
            };
            let mut joined = 0;
            let mut step = |s: &mut State, x: f32| {
                s.pointer = Some((x, 22.));
                let rest = s.step(0., Some(1. / 60.));
                let both = s.drops().iter().all(|d| d.1 > 0.);
                joined += usize::from(both && pieces(s) == 1);
                rest
            };
            for _ in 0..60 {
                step(&mut s, 14.);
            }
            let mut x = 14.;
            while x < 44. {
                x = f32::min(x + speed / 60., 44.);
                step(&mut s, x);
            }
            while !step(&mut s, 44.) {}
            assert!((6..40).contains(&joined), "{speed}: {joined} frames");
            // Only the one under the pointer is left.
            assert!(s.drops()[0].1 == 0. && s.drops()[1].1 > 0.9);
        }
    }
    #[test]
    fn an_idle_ghost_leaves_nothing_behind() {
        let mut s = chips();
        s.step(0., None);
        assert!(s.shape().trace().is_none());
    }
    #[test]
    fn the_plate_of_a_list_flows_to_the_chosen_row_and_is_drawn_out_on_the_way() {
        let row = |n: f32| [6. + 48. * n, 54. + 48. * n];
        let mut glide = Glide::default();
        assert!(glide.step(row(0.), Some(1. / 60.)), "it starts at rest");
        assert_eq!(glide.shape(48.), (6., 54., 0.));
        for (from, to) in [(0., 1.), (1., 6.), (6., 2.)] {
            let (mut longest, mut slimmest, mut rest) = (0f32, 0f32, false);
            for _ in 0..90 {
                rest = glide.step(row(to), Some(1. / 60.));
                let (top, bottom, slim) = glide.shape(48.);
                assert!(bottom - top > 30., "{from} {to}: never squashed");
                longest = longest.max(bottom - top);
                slimmest = slimmest.max(slim);
                if rest {
                    break;
                }
            }
            assert!(rest && longest > 52. && slimmest > 0., "{from} {to}: {longest}");
            assert_eq!(glide.shape(48.), (row(to)[0], row(to)[1], 0.));
        }
        // With reduced motion it is simply there.
        assert!(glide.step(row(5.), None));
        assert_eq!(glide.shape(48.).0, row(5.)[0]);
    }
}
