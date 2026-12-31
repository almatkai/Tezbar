//! The plate of glass under the chosen line of a menu. There is one in every menu, and it flows
//! from line to line like a drop: its front runs ahead and its back is dragged along.
//!
//! The lines tell where they are as they are laid out, and the `ground`, which comes before them
//! in the menu, paints the plate below all of them. The line under the pointer takes it, or else
//! the one that the keyboard has chosen.
use crate::{
    liquid::{self, Skin},
    tokens::Tokens,
};
use gpui::{prelude::*, *};
use std::{
    cell::RefCell,
    rc::{Rc, Weak},
    time::Instant,
};

/// How much narrower the plate gets on each side while it is drawn out.
const SLIM: f32 = 5.;
/// Fainter than this it does not flow to a line but comes up there.
const GONE: f32 = 0.3;

struct Line {
    key: SharedString,
    bounds: Bounds<Pixels>,
    /// What its list leaves to be seen of it.
    clip: Bounds<Pixels>,
    radius: f32,
    chosen: bool,
    hitbox: Hitbox,
}
type Lines = RefCell<Vec<Line>>;
thread_local! {
    /// The grounds that are being drawn, each with what it lies in.
    static GROUNDS: RefCell<Vec<(Vec<ElementId>, Weak<Lines>)>> = const { RefCell::new(Vec::new()) };
}
/// The innermost ground around an element.
fn around(id: &[ElementId]) -> Option<Rc<Lines>> {
    GROUNDS.with_borrow(|grounds| {
        let inside = |home: &[ElementId]| id.starts_with(home);
        grounds
            .iter()
            .filter(|(home, _)| inside(home))
            .filter_map(|(home, lines)| Some((home.len(), lines.upgrade()?)))
            // Of two in the same place the last one is the one of this frame.
            .max_by_key(|(depth, _)| *depth)
            .map(|(_, lines)| lines)
    })
}

/// A line of a menu that the plate comes to when it is pointed at or `chosen`. Off glass it is
/// left as it is.
pub fn line(
    d: Stateful<Div>,
    key: impl Into<SharedString>,
    chosen: bool,
    radius: f32,
    t: Tokens,
) -> Stateful<Div> {
    if !t.glass {
        return d;
    }
    d.child(Mark {
        key: key.into(),
        chosen,
        radius,
        t,
    })
}
/// Where the plate of a menu is painted. `raised` and the lists of `roll` bring their own; anything
/// else with a `line` in it needs one as its first child, and an id.
pub fn ground(t: Tokens) -> impl IntoElement {
    Ground::new(t, false)
}
/// The same in a list whose ends roll away: these are cut off by the renderer.
pub(crate) fn rolled(t: Tokens) -> impl IntoElement {
    Ground::new(t, true)
}
fn filling() -> Style {
    Style {
        position: Position::Absolute,
        inset: Edges::all(px(0.).into()),
        ..Default::default()
    }
}

struct Mark {
    key: SharedString,
    chosen: bool,
    radius: f32,
    t: Tokens,
}
impl IntoElement for Mark {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}
impl Element for Mark {
    type RequestLayoutState = ();
    /// A line that lies on no ground paints a plate of its own.
    type PrepaintState = Option<Hitbox>;
    fn id(&self) -> Option<ElementId> {
        Some("line".into())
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
        (window.request_layout(filling(), [], cx), ())
    }
    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        _: &mut App,
    ) -> Option<Hitbox> {
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let Some(lines) = id.and_then(|id| around(id)) else {
            return Some(hitbox);
        };
        lines.borrow_mut().push(Line {
            key: self.key.clone(),
            bounds,
            clip: window.content_mask().bounds,
            radius: self.radius,
            chosen: self.chosen,
            hitbox,
        });
        None
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        alone: &mut Option<Hitbox>,
        window: &mut Window,
        _: &mut App,
    ) {
        if let Some(hitbox) = alone
            && (self.chosen || hitbox.is_hovered(window))
        {
            liquid::glaze(Skin::glass(self.t), self.radius, self.t.zoom, bounds, window);
        }
    }
}

/// Left, right, top and bottom in points.
type Ends = [f32; 4];
/// Where the plate is and where it is going.
#[derive(Default)]
struct Glide {
    ends: Option<[SpringState; 4]>,
    to: Option<(SharedString, Ends)>,
    /// How much of it there is.
    there: SpringState,
    radius: f32,
    clip: Bounds<Pixels>,
    stepped: Option<Instant>,
}
impl Glide {
    /// Moves on by `dt`, or without one to where it belongs: on a line, or gone. Returns whether
    /// it came to rest.
    fn step(&mut self, line: Option<(SharedString, Ends)>, dt: Option<f32>) -> bool {
        let there = f32::from(line.is_some());
        if let Some((key, to)) = line {
            self.ends = match (&self.to, self.ends) {
                // Scrolled, or the menu itself moves: it sticks to its line.
                (Some((old, was)), Some(mut ends)) if *old == key => {
                    for (end, (was, to)) in ends.iter_mut().zip(was.iter().zip(to)) {
                        end.position += to - was;
                    }
                    Some(ends)
                }
                (_, Some(ends)) if self.there.position > GONE => Some(ends),
                _ => Some(to.map(liquid::still)),
            };
            self.to = Some((key, to));
        }
        let mut rest = true;
        let mut go = |spring: SpringConfig, state: &mut SpringState, to: f32, near: f32| {
            *state = dt.map_or(liquid::still(to), |dt| spring.step(*state, to, dt));
            if spring.is_settled(*state, to, near) {
                *state = liquid::still(to);
            } else {
                rest = false;
            }
        };
        go(liquid::GLOW, &mut self.there, there, 0.01);
        if let (Some(ends), Some((_, to))) = (&mut self.ends, &self.to) {
            for side in [0, 2] {
                let on = to[side] + to[side + 1] > ends[side].position + ends[side + 1].position;
                let springs = match on {
                    true => [liquid::BACK, liquid::FRONT],
                    false => [liquid::FRONT, liquid::BACK],
                };
                for (i, spring) in springs.into_iter().enumerate() {
                    go(spring, &mut ends[side + i], to[side + i], 0.05);
                }
            }
        }
        rest
    }
    fn shape(&self) -> Option<Ends> {
        let [left, right, top, bottom] = self.ends?.map(|end| end.position);
        let (_, to) = self.to.as_ref()?;
        let high = (to[3] - to[2]).max(1.);
        let slim = SLIM * liquid::ease((bottom - top - high) / high);
        Some([left + slim, right - slim, top, bottom])
    }
}

struct Ground {
    lines: Rc<Lines>,
    t: Tokens,
    rolled: bool,
}
impl Ground {
    fn new(t: Tokens, rolled: bool) -> Self {
        Self {
            lines: Rc::default(),
            t,
            rolled,
        }
    }
}
impl IntoElement for Ground {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}
impl Element for Ground {
    type RequestLayoutState = ();
    type PrepaintState = ();
    fn id(&self) -> Option<ElementId> {
        Some("plate".into())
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
        (window.request_layout(filling(), [], cx), ())
    }
    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
        let id = id.unwrap();
        let home = id[..id.len() - 1].to_vec();
        GROUNDS.with_borrow_mut(|grounds| {
            grounds.retain(|(old, lines)| *old != home && lines.strong_count() > 0);
            grounds.push((home, Rc::downgrade(&self.lines)));
        });
    }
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
        let zoom = self.t.zoom;
        let lines = self.lines.take();
        let pointed = lines.iter().position(|line| line.hitbox.is_hovered(window));
        let on = pointed.or_else(|| lines.iter().position(|line| line.chosen));
        let on = on.map(|i| &lines[i]);
        let still = cx.reduce_motion();
        let (plate, rest) = window.with_element_state(id.unwrap(), |glide, _| {
            let mut glide: Glide = glide.unwrap_or_default();
            let now = Instant::now();
            let dt = glide
                .stepped
                .map_or(1. / 120., |last| now.duration_since(last).as_secs_f32())
                .min(1. / 30.);
            if let Some(line) = on {
                glide.radius = line.radius;
                glide.clip = if self.rolled { bounds } else { line.clip };
            }
            let to = on.map(|line| {
                let b = line.bounds;
                let ends = [b.left(), b.right(), b.top(), b.bottom()];
                (line.key.clone(), ends.map(|end| f32::from(end) / zoom))
            });
            let rest = glide.step(to, (!still).then_some(dt));
            glide.stepped = (!rest).then_some(now);
            let there = glide.there.position.clamp(0., 1.);
            let plate = glide
                .shape()
                .filter(|_| there > 0.01)
                .map(|ends| (ends, there, glide.radius, glide.clip));
            ((plate, rest), glide)
        });
        if !rest {
            window.request_animation_frame();
        }
        if let Some((ends, there, radius, clip)) = plate {
            let [left, right, top, bottom] = ends.map(|end| px(end * zoom));
            // Its shadow may reach past the sides of the list, but not past its ends.
            let room = point(px(4. * zoom), px(0.));
            let mask = ContentMask {
                bounds: Bounds::from_corners(clip.origin - room, clip.bottom_right() + room),
            };
            window.with_content_mask(Some(mask), |window| {
                let plate = Bounds::from_corners(point(left, top), point(right, bottom));
                let skin = Skin::glass(self.t).thinned(there);
                liquid::glaze(skin, radius, zoom, plate, window);
            });
        }
        if !lines.is_empty() {
            let view = window.current_view();
            window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture
                    && lines.iter().position(|line| line.hitbox.is_hovered(window)) != pointed
                {
                    cx.notify(view);
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::core::prelude::v1::test;
    const FRAME: Option<f32> = Some(1. / 60.);
    fn row(n: usize) -> Option<(SharedString, Ends)> {
        let top = 48. * n as f32;
        Some((n.to_string().into(), [5., 315., top, top + 48.]))
    }
    fn ends(n: usize) -> Option<Ends> {
        row(n).map(|(_, ends)| ends)
    }
    fn settle(glide: &mut Glide, line: Option<(SharedString, Ends)>) {
        assert!((0..120).any(|_| glide.step(line.clone(), FRAME)), "comes to rest");
    }
    #[test]
    fn the_plate_flows_to_the_chosen_line_and_is_drawn_out_on_the_way() {
        let mut glide = Glide::default();
        glide.step(row(0), FRAME);
        assert_eq!(glide.shape(), ends(0), "it comes up in its place");
        settle(&mut glide, row(0));
        for to in [1, 6, 2] {
            let (mut longest, mut slimmest, mut rest) = (0f32, f32::MAX, false);
            for _ in 0..120 {
                rest = glide.step(row(to), FRAME);
                let [left, right, top, bottom] = glide.shape().unwrap();
                assert!(bottom - top > 30., "{to}: never squashed");
                longest = longest.max(bottom - top);
                slimmest = slimmest.min(right - left);
                if rest {
                    break;
                }
            }
            assert!(rest && longest > 52. && slimmest < 310., "{to}: {longest} {slimmest}");
            assert_eq!(glide.shape(), ends(to));
        }
    }
    #[test]
    fn the_plate_sticks_to_a_line_that_is_scrolled() {
        let mut glide = Glide::default();
        settle(&mut glide, row(3));
        let (key, mut to) = row(3).unwrap();
        to[2] -= 70.;
        to[3] -= 70.;
        assert!(glide.step(Some((key, to)), FRAME));
        assert_eq!(glide.shape(), Some(to));
    }
    #[test]
    fn the_plate_fades_where_it_was_and_comes_up_where_it_is_called() {
        let mut glide = Glide::default();
        settle(&mut glide, row(2));
        glide.step(None, FRAME);
        assert!(glide.there.position < 1. && glide.shape() == ends(2));
        // Over the gap between two lines it is still there, and flows on.
        glide.step(row(3), FRAME);
        assert_ne!(glide.shape(), ends(3));
        settle(&mut glide, row(3));
        settle(&mut glide, None);
        assert_eq!(glide.there.position, 0.);
        glide.step(row(7), FRAME);
        assert_eq!(glide.shape(), ends(7));
        // With reduced motion it is simply there.
        assert!(glide.step(row(1), None));
        assert_eq!((glide.shape(), glide.there.position), (ends(1), 1.));
    }
}
