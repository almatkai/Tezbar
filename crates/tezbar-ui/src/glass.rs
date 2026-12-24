//! Where this frame painted what the window's Liquid Glass has to follow. Any surface built from
//! `controls::header` and `controls::footer` reports itself, so each gets the same capsules, and
//! any list whose chosen row calls `mark_row` gets the same lens.
use crate::tokens::Tokens;
use gpui::{
    Bounds, Div, Hsla, IntoElement, ParentElement, Pixels, SharedString, Stateful, Styled, canvas,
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
    pub bar: Option<Bounds<Pixels>>,
    pub foot: Option<Bounds<Pixels>>,
    pub row: Option<Row>,
    /// A menu or a dialog floats over the content.
    pub covered: bool,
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
pub(crate) fn mark_bar() -> impl IntoElement {
    mark(|bounds, chrome| chrome.bar = Some(bounds))
}
pub(crate) fn mark_foot() -> impl IntoElement {
    mark(|bounds, chrome| chrome.foot = Some(bounds))
}
pub(crate) fn mark_cover() -> impl IntoElement {
    mark(|_, chrome| chrome.covered = true)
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
