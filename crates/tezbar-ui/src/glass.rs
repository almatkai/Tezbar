//! Where this frame painted what the window's Liquid Glass has to follow: any list whose chosen
//! row calls `mark_row` gets the same lens.
use crate::{controls::RAISED_RADIUS, tokens::Tokens};
use gpui::{
    BorderStyle, Bounds, Corners, Div, Edges, Hsla, InteractiveElement, IntoElement, PaintQuad,
    ParentElement, Pixels, SharedString, Stateful, Styled, black, canvas, div, px,
    transparent_black,
};
use std::{
    cell::RefCell,
    sync::atomic::{AtomicBool, Ordering},
};
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub key: SharedString,
    pub bounds: Bounds<Pixels>,
    /// What its list leaves to be seen of it.
    pub clip: Bounds<Pixels>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chrome {
    pub row: Option<Row>,
    /// The menus and dialogs that float over the content.
    pub panes: Vec<Pane>,
}
/// A menu or a dialog: a second sheet of glass, behind a `HOLE` in what the window painted.
#[derive(Clone, Debug, PartialEq)]
pub struct Pane {
    pub bounds: Bounds<Pixels>,
    pub radius: Pixels,
}
/// A background that takes away what was painted under it, so that the glass behind the content
/// shows there. No colour has this hue; `vendor/gpui_apple` gives it its meaning.
pub const HOLE: Hsla = Hsla {
    h: -7.,
    s: 0.,
    l: 1.,
    a: 1.,
};
/// A quad that frosts what was painted under it. No colour has this hue; keep in step with `FROST`
/// in `vendor/gpui_apple/src/metal_renderer.rs`.
const FROST: f32 = -10.;
/// How much what lies under a card is blurred, and how far below its edge all of that is reached.
const BLUR: f32 = 3.;
const REACH: f32 = 20.;
/// A card in the content that text scrolls under from above: `d` with its corners, without a
/// background. The text is seen through it as through frosted glass, blurred enough to not disturb
/// what the card has to say.
pub fn over(d: Div, radius: f32, fill: Hsla, t: Tokens) -> Div {
    frosted(d, radius, fill, (BLUR, REACH), t)
}
/// `over` for what is written in: nothing under it can be read any more, be it text of the window or
/// of the one behind.
pub fn dense(d: Div, radius: f32, t: Tokens) -> Div {
    let fill = t.popover_solid.opacity(if t.light { 0.84 } else { 0.86 });
    frosted(d, radius, fill, (10., 6.), t)
}
fn frosted(d: Div, radius: f32, fill: Hsla, (blur, reach): (f32, f32), t: Tokens) -> Div {
    let radius = px(radius * t.zoom);
    let frost = canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            window.paint_quad(PaintQuad {
                bounds,
                corner_radii: Corners {
                    top_left: radius,
                    top_right: px(blur * t.zoom),
                    bottom_right: px(reach * t.zoom),
                    bottom_left: px(0.),
                },
                background: black().into(),
                border_widths: Edges::default(),
                // `hsla` would clamp the hue.
                border_color: Hsla { h: FROST, ..black() },
                border_style: BorderStyle::default(),
            });
        },
    );
    let body = div().absolute().inset_0().rounded(radius).bg(fill);
    d.relative()
        .rounded(radius)
        .occlude()
        .child(frost.absolute().inset_0())
        .child(body)
}
thread_local! {
    static CHROME: RefCell<Chrome> = RefCell::default();
}
static LENS: AtomicBool = AtomicBool::new(false);
/// Tells the lists that the window draws the highlight of their chosen row.
pub fn set_lens(there: bool) {
    LENS.store(there, Ordering::Relaxed);
}
/// Whether a chosen row must report itself with `mark_row` instead of painting a highlight.
pub fn lens(t: Tokens) -> bool {
    t.glass && LENS.load(Ordering::Relaxed)
}
/// The chrome painted since the last call.
pub fn take_chrome() -> Chrome {
    CHROME.take()
}
/// An invisible child that reports where its parent was painted.
fn mark(paint: impl FnOnce(Bounds<Pixels>, &mut Chrome) + 'static) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, _, _| CHROME.with_borrow_mut(|chrome| paint(bounds, chrome)),
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}
/// `RAISED_RADIUS`, or the ends of a capsule where there is no room for it.
pub(crate) fn mark_cover(t: Tokens) -> impl IntoElement {
    mark(move |bounds, chrome| {
        let radius = px(RAISED_RADIUS * t.zoom).min(bounds.size.height / 2.);
        chrome.panes.push(Pane { bounds, radius });
    })
}
/// The chosen row of a list. `key` tells one row from another: the lens glides to a new row and
/// sticks to one that is scrolled.
pub fn mark_row(key: impl Into<SharedString>) -> impl IntoElement {
    let key = key.into();
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let clip = window.content_mask().bounds;
            CHROME.with_borrow_mut(|chrome| chrome.row = Some(Row { key, bounds, clip }));
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}
/// Moves the chosen row that `paint` reports, or takes it out of sight.
pub(crate) fn bend_row(bend: impl FnOnce(&mut Row) -> Option<()>, paint: impl FnOnce()) {
    let before = CHROME.with_borrow_mut(|chrome| chrome.row.take());
    paint();
    CHROME.with_borrow_mut(|chrome| {
        chrome.row = match chrome.row.take() {
            Some(mut row) => bend(&mut row).map(|()| row),
            None => before,
        }
    });
}
/// The highlight of the chosen row of a list: the lens, or else a painted one.
pub fn highlight(
    d: Stateful<Div>,
    chosen: bool,
    key: impl Into<SharedString>,
    t: Tokens,
) -> Stateful<Div> {
    match chosen {
        true if lens(t) => d.bg(transparent_black()).child(mark_row(key)),
        true => d.bg(t.selected),
        false => d.bg(transparent_black()),
    }
}
/// What a chosen row that reports itself elsewhere is filled with.
pub fn fill(t: Tokens) -> Hsla {
    if lens(t) {
        transparent_black()
    } else {
        t.selected
    }
}
