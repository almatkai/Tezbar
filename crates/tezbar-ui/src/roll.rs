//! Lists on Liquid Glass end the way paper goes round a drum: a row that is scrolled past the end
//! bends away and gets thin and faint there, instead of being cut.
//!
//! `vendor/gpui_apple` does the bending, between two quads that this module paints around the list.
//! A drum shows more paper than a flat sheet of the same height, so the list is laid out `HIDDEN`
//! longer at both ends than it looks. Its first and last rows need that much padding.
use crate::{
    glass, plate,
    tokens::{GLASS_GAP, Tokens},
};
use gpui::{prelude::*, *};
/// The radius of the drum, in points.
const RADIUS: f32 = 54.;
/// A quarter of its girth less its radius: what the bend shows on top of a flat list.
const HIDDEN: f32 = RADIUS * (std::f32::consts::FRAC_PI_2 - 1.);
/// The two quads. No colour has these hues; keep in step with `ROLL_BEFORE` and `ROLL_AFTER` in
/// `vendor/gpui_apple/src/metal_renderer.rs`.
const BEFORE: f32 = -8.;
const AFTER: f32 = -9.;

/// Between a list at rest and the capsules at its ends, or its chosen row would stick to them.
/// It scrolls away with the rows.
pub const REST: f32 = 6.;

/// The padding of a uniform list that is rolled: what is hidden, and room at rest.
pub fn padding(t: Tokens) -> f32 {
    hidden(t) + REST * t.zoom
}
/// The padding of the first and of the last row of a rolled list, in whole points as layout has it.
pub fn hidden(t: Tokens) -> f32 {
    (HIDDEN * t.zoom).ceil()
}
/// What a rolled list is scrolled with, which must be what the list itself tracks.
#[derive(Clone)]
pub enum Scroll {
    Rows(ListState),
    /// And how many rows there are.
    Uniform(UniformListScrollHandle, usize),
    /// Anything else that scrolls.
    Free(ScrollHandle),
}
impl Scroll {
    /// How much of the list there is above and below what is laid out of it.
    fn beyond(&self) -> (f32, f32) {
        match self {
            Self::Rows(list) => {
                let top = list.logical_scroll_top();
                let above = match top.item_ix {
                    0 => f32::from(top.offset_in_item),
                    _ => f32::INFINITY,
                };
                let below = list.item_count().checked_sub(1).map_or(0., |last| {
                    // A row that is far below has not been measured.
                    list.bounds_for_item(last).map_or(f32::INFINITY, |row| {
                        f32::from(row.bottom() - list.viewport_bounds().bottom())
                    })
                });
                (above, below)
            }
            Self::Uniform(handle, _) => Self::past(&handle.0.borrow().base_handle),
            Self::Free(handle) => Self::past(handle),
        }
    }
    fn past(handle: &ScrollHandle) -> (f32, f32) {
        let above = -f32::from(handle.offset().y);
        (above, f32::from(handle.max_offset().y) - above)
    }
    /// Answers a call for the nearest row: into sight, and clear of the bend.
    fn answer(&self, t: Tokens) {
        let Self::Uniform(handle, count) = self else {
            return;
        };
        let mut state = handle.0.borrow_mut();
        let high = f32::from(state.base_handle.bounds().size.height) - 2. * hidden(t);
        let (Some(call), Some(size)) = (state.deferred_scroll_to_item, state.last_item_size) else {
            return;
        };
        let row = f32::from(size.contents.height) / (*count).max(1) as f32;
        if call.strategy != ScrollStrategy::Nearest || high <= 0. {
            return;
        }
        state.deferred_scroll_to_item = None;
        let offset = state.base_handle.offset();
        let at = REST * t.zoom + call.item_index as f32 * row;
        let top = clear(-f32::from(offset.y), at, row, high, t.zoom);
        state.base_handle.set_offset(point(offset.x, px(-top)));
    }
}
/// The nearest scroll position to `now` that shows a row flat.
fn clear(now: f32, row: f32, tall: f32, high: f32, zoom: f32) -> f32 {
    let bend = (RADIUS * zoom).min((high - tall) / 2.).max(0.);
    now.max(row + tall + bend - high).min(row - bend).max(0.)
}
/// Scrolls to a row of a rolled list as far as it takes to see it flat.
pub fn reveal(list: &ListState, index: usize, t: Tokens) {
    list.scroll_to_reveal_item(index);
    let (Some(row), view) = (list.bounds_for_item(index), list.viewport_bounds()) else {
        return;
    };
    // The first and the last row bring the padding along.
    let last = index + 1 == list.item_count();
    let from = if index == 0 { hidden(t) } else { 0. };
    let tall = f32::from(row.size.height) - from - if last { hidden(t) } else { 0. };
    let high = f32::from(view.size.height) - 2. * hidden(t);
    if high <= 0. {
        return;
    }
    let bend = (RADIUS * t.zoom).min((high - tall) / 2.).max(0.);
    // Where the row is in the visible list.
    let at = f32::from(row.top() - view.top()) + from - hidden(t);
    if at < bend {
        list.scroll_by(px(at - bend));
    } else if at + tall + bend > high {
        list.scroll_by(px(at + tall + bend - high));
    }
}
/// The two bends of a list, in window points.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Bends {
    /// The visible ends.
    top: f32,
    bottom: f32,
    /// The radii: a drum grows out of a flat end as rows are scrolled past it, no faster than
    /// there are hidden rows to show on it.
    above: f32,
    below: f32,
    middle: f32,
}
impl Bends {
    fn new(visible: Bounds<Pixels>, beyond: (f32, f32), zoom: f32) -> Self {
        let room = Self::room(visible, zoom);
        let radius = |beyond: f32| (beyond * RADIUS / HIDDEN).clamp(0., room);
        Self {
            top: visible.top().into(),
            bottom: visible.bottom().into(),
            above: radius(beyond.0),
            below: radius(beyond.1),
            middle: visible.center().x.into(),
        }
    }
    fn room(visible: Bounds<Pixels>, zoom: f32) -> f32 {
        (RADIUS * zoom).min(f32::from(visible.size.height) / 2.).max(0.)
    }
    /// Where the paper at `y` is seen, and how much it still faces the eye.
    fn seen(self, y: f32) -> (f32, f32) {
        let bent = |inside: f32, radius: f32| {
            if inside >= radius || radius <= 0. {
                return (inside.max(0.), if inside < 0. { 0. } else { 1. });
            }
            let turned = ((radius - inside) / radius).min(std::f32::consts::FRAC_PI_2);
            (radius - radius * turned.sin(), turned.cos())
        };
        if y - self.top < self.bottom - y {
            let (inside, facing) = bent(y - self.top, self.above);
            (self.top + inside, facing)
        } else {
            let (inside, facing) = bent(self.bottom - y, self.below);
            (self.bottom - inside, facing)
        }
    }
    /// The same for a row. `None` if it is out of sight.
    fn row(self, row: Bounds<Pixels>) -> Option<Bounds<Pixels>> {
        let (top, _) = self.seen(row.top().into());
        let (bottom, _) = self.seen(row.bottom().into());
        let (_, facing) = self.seen(row.center().y.into());
        // As narrow as the shader draws the paper there.
        let narrow = 1. + 0.03 * (1. - facing);
        let x = |x: Pixels| px(self.middle + (f32::from(x) - self.middle) / narrow);
        (bottom - top > 3.).then(|| {
            Bounds::from_corners(point(x(row.left()), px(top)), point(x(row.right()), px(bottom)))
        })
    }
}
/// A list whose ends roll away. The list must fill its parent, track `scroll`, and have `hidden`
/// padding or more before its first and after its last row. Only for windows with Liquid Glass.
pub fn rolled(scroll: Scroll, t: Tokens, list: impl IntoElement) -> Div {
    let rolled = Rolled::new(scroll, t, true, list);
    div().relative().flex_1().min_w_0().min_h_0().child(rolled)
}
/// The same for a list that rolls away at its upper end only and is cut at the lower one, where
/// it needs no padding.
pub fn rolled_above(scroll: Scroll, t: Tokens, list: impl IntoElement) -> Div {
    let rolled = Rolled::new(scroll, t, false, list);
    div().relative().flex_1().min_w_0().min_h_0().child(rolled)
}
/// Lets `content` scroll in `frame`, which needs a height of its own and no padding. On glass its
/// ends roll away.
pub fn scrolling(frame: Stateful<Div>, content: impl IntoElement, t: Tokens) -> Stateful<Div> {
    if !t.glass {
        return frame.overflow_y_scroll().child(content);
    }
    let content = content.into_any_element();
    frame.relative().min_h_0().child(Free { content, t })
}
/// `scrolling` for what fills the sheet between header and footer: on glass it rolls right up to
/// their capsules.
pub fn page(frame: Stateful<Div>, content: impl IntoElement, t: Tokens) -> Stateful<Div> {
    if !t.glass {
        return scrolling(frame, content, t);
    }
    let gap = px(GLASS_GAP * t.zoom);
    let content = div().py(gap).child(content).into_any_element();
    let room = div().absolute().left_0().right_0().top(-gap).bottom(-gap);
    frame.relative().min_h_0().child(room.child(Free { content, t }))
}
/// The rows of a menu, `high` points of them. On glass their ends roll away.
pub fn menu(
    handle: &UniformListScrollHandle,
    count: usize,
    high: f32,
    list: UniformList,
    t: Tokens,
) -> AnyElement {
    let list = list.track_scroll(handle);
    if !t.glass {
        return list.h(px((high * t.zoom).max(1.))).into_any_element();
    }
    let past = px(padding(t));
    let list = list.flex_1().min_h_0().py(past);
    div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .h(px((high + 2. * REST) * t.zoom))
        .child(rolled(Scroll::Uniform(handle.clone(), count), t, list))
        .into_any_element()
}
#[derive(IntoElement)]
struct Free {
    content: AnyElement,
    t: Tokens,
}
impl RenderOnce for Free {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let handle = w.use_keyed_state("rolled", cx, |_, _| ScrollHandle::new());
        let handle = handle.read(cx).clone();
        let past = px(hidden(self.t));
        let list = div()
            .id("rolled-content")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&handle)
            .py(past)
            .child(self.content);
        Rolled::new(Scroll::Free(handle), self.t, true, list)
    }
}
struct Rolled {
    list: AnyElement,
    scroll: Scroll,
    t: Tokens,
    /// Whether the lower end rolls away, too.
    below: bool,
}
impl IntoElement for Rolled {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}
impl Rolled {
    fn new(scroll: Scroll, t: Tokens, below: bool, list: impl IntoElement) -> Self {
        let past = px(-hidden(t));
        Self {
            list: div()
                .id("rolled")
                .absolute()
                .left_0()
                .right_0()
                .top(past)
                .bottom(if below { past } else { px(0.) })
                .flex()
                .flex_col()
                .child(plate::rolled(t))
                .child(list)
                .into_any_element(),
            scroll,
            t,
            below,
        }
    }
    /// The bounds of the list as if both of its ends went on past what is seen.
    fn whole(&self, mut laid_out: Bounds<Pixels>) -> Bounds<Pixels> {
        if !self.below {
            laid_out.size.height += px(hidden(self.t));
        }
        laid_out
    }
    fn visible(&self, laid_out: Bounds<Pixels>) -> Bounds<Pixels> {
        let whole = self.whole(laid_out);
        let past = point(px(0.), px(hidden(self.t)));
        Bounds::from_corners(whole.origin + past, whole.bottom_right() - past)
    }
}
impl Element for Rolled {
    type RequestLayoutState = ();
    type PrepaintState = ();
    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        w: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.list.request_layout(w, cx), ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) {
        self.scroll.answer(self.t);
        // The pointer meets only what is seen: past the ends lie the controls.
        let mask = ContentMask {
            bounds: self.visible(bounds),
        };
        w.with_content_mask(Some(mask), |w| self.list.prepaint(w, cx));
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) {
        let visible = self.visible(bounds);
        let (above, below) = self.scroll.beyond();
        let beyond = (above, if self.below { below } else { 0. });
        let bends = Bends::new(visible, beyond, self.t.zoom);
        let bounds = self.whole(bounds);
        let mark = |hue: f32| PaintQuad {
            bounds,
            corner_radii: Corners {
                top_left: px(hidden(self.t)),
                top_right: px(Bends::room(visible, self.t.zoom)),
                bottom_right: px(bends.above),
                bottom_left: px(bends.below),
            },
            background: black().into(),
            border_widths: Edges::default(),
            // `hsla` would clamp the hue.
            border_color: Hsla { h: hue, ..black() },
            border_style: BorderStyle::default(),
        };
        w.paint_quad(mark(BEFORE));
        glass::bend_row(
            |row| {
                row.bounds = bends.row(row.bounds)?;
                row.clip = row.clip.intersect(&visible);
                Some(())
            },
            || self.list.paint(w, cx),
        );
        w.paint_quad(mark(AFTER));
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use ::core::prelude::v1::test;
    const T: f32 = RADIUS;
    fn list(beyond: (f32, f32)) -> Bends {
        let visible = Bounds::new(point(px(0.), px(100.)), size(px(700.), px(400.)));
        Bends::new(visible, beyond, 1.)
    }
    #[test]
    fn a_list_at_rest_lies_flat_and_its_drum_grows_with_what_is_scrolled_past_it() {
        let flat = list((0., 0.));
        assert_eq!((flat.above, flat.below), (0., 0.));
        assert_eq!(flat.seen(101.), (101., 1.));
        let half = list((HIDDEN / 2., 0.));
        assert_eq!((half.above, half.below), (T / 2., 0.));
        let full = list((f32::INFINITY, f32::INFINITY));
        assert_eq!((full.above, full.below), (T, T));
    }
    #[test]
    fn the_bend_shows_what_is_hidden_past_the_end_and_nothing_further() {
        for (beyond, hidden) in [(HIDDEN / 3., HIDDEN / 3.), (900., HIDDEN)] {
            let bends = list((beyond, beyond));
            for (y, end) in [(100. - hidden, 100.), (500. + hidden, 500.)] {
                let (seen, facing) = bends.seen(y);
                assert!((seen - end).abs() < 0.01 && facing.abs() < 0.01, "{seen} {facing}");
            }
            // Rows keep their order, and past the bend they are where they were.
            let seen: Vec<_> = (80..=520).map(|y| bends.seen(y as f32).0).collect();
            assert!(seen.is_sorted());
            assert_eq!(bends.seen(300.), (300., 1.));
        }
    }
    #[test]
    fn a_row_in_the_bend_is_thin_and_one_beyond_it_is_gone() {
        let bends = list((900., 900.));
        let row = |y: f32| Bounds::new(point(px(14.), px(y)), size(px(672.), px(44.)));
        assert_eq!(bends.row(row(200.)), Some(row(200.)));
        let bent = bends.row(row(90.)).unwrap();
        assert!(bent.size.height < px(44.) && bent.size.width < px(672.), "{bent:?}");
        assert!(bent.top() >= px(100.));
        assert_eq!(bends.row(row(20.)), None);
    }
    #[test]
    fn a_row_called_for_comes_to_lie_flat() {
        // Already there; below; above; the first one, which has no bend before it.
        assert_eq!(clear(100., 200., 44., 400., 1.), 100.);
        assert_eq!(clear(0., 440., 44., 400., 1.), 440. + 44. + T - 400.);
        assert_eq!(clear(300., 220., 44., 400., 1.), 220. - T);
        assert_eq!(clear(300., 0., 44., 400., 1.), 0.);
    }
}
