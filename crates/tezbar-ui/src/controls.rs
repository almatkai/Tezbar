//! Small native control constructors share visual and semantic state.
use crate::{
    glass,
    liquid::{self, Drop, Liquid, Skin},
    plate,
    tokens::{self, Tokens},
};
use gpui::{prelude::*, *};
actions!(
    window_chrome,
    [
        /// A press on empty header/footer chrome; the window owner may turn it
        /// into a window move once the pointer travels.
        ArmWindowMove
    ]
);
/// Presses that no focusable control claimed (text fields focus and prevent
/// default) ask the window owner to arm a move. Screens with their own chrome
/// attach it to empty regions (`.on_mouse_down(MouseButton::Left, arm_window_move)`).
pub fn arm_window_move(_: &MouseDownEvent, w: &mut Window, cx: &mut App) {
    if !w.default_prevented() {
        w.dispatch_action(Box::new(ArmWindowMove), cx);
    }
}
#[derive(Clone, Copy)]
pub enum ButtonTone {
    Primary,
    Quiet,
    Ghost,
    Danger,
}
/// Height of every control on glass; the capsules around them leave the same room on all sides.
pub const CONTROL: f32 = 28.;
pub fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    tone: ButtonTone,
    disabled: bool,
    t: Tokens,
) -> Stateful<Div> {
    build(id.into(), label.into(), tone, disabled, 0., true, t)
}
fn skin(tone: ButtonTone, disabled: bool, t: Tokens) -> Skin {
    let skin = match tone {
        ButtonTone::Primary => Skin::prominent(t, t.accent_strong),
        ButtonTone::Quiet => Skin::glass(t),
        ButtonTone::Ghost => Skin::ghost(t),
        ButtonTone::Danger => Skin::tinted(t, t.danger),
    };
    if disabled { skin.dimmed() } else { skin }
}
/// Behaves like a button but looks like nothing: rows, cells and tiles bring a look of their own.
pub fn plain_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    disabled: bool,
    t: Tokens,
) -> Stateful<Div> {
    build(
        id.into(),
        label.into(),
        ButtonTone::Ghost,
        disabled,
        0.,
        false,
        t,
    )
}
fn build(
    id: ElementId,
    label: SharedString,
    tone: ButtonTone,
    disabled: bool,
    edge: f32,
    body: bool,
    t: Tokens,
) -> Stateful<Div> {
    let mut glass = (t.glass && body)
        .then(|| liquid::body(skin(tone, disabled, t), !disabled, edge, t.zoom));
    let end = glass.as_mut().map(|glass| glass.end());
    div()
        .id(id)
        .role(Role::Button)
        .a11y_synthetic_children(move |b| {
            if disabled {
                b.parent_node().set_disabled();
            }
        })
        .aria_label(label.clone())
        .tab_index(0)
        .flex()
        .items_center()
        .justify_center()
        .px(px(13.6 * t.zoom))
        .py(px(6.4 * t.zoom))
        .rounded(px(t.capsule(8.) * t.zoom))
        .text_size(px(12. * t.zoom))
        .line_height(px(12. * t.zoom))
        .font_weight(FontWeight::MEDIUM)
        .text_color(if disabled {
            t.text4
        } else if matches!(tone, ButtonTone::Primary) {
            rgb(0xffffff).into()
        } else if matches!(tone, ButtonTone::Danger) {
            t.danger
        } else {
            t.text1
        })
        .when(!t.glass, |d| {
            d.bg(match tone {
                ButtonTone::Primary => t.accent_strong,
                ButtonTone::Quiet => t.pill,
                ButtonTone::Ghost | ButtonTone::Danger => transparent_black(),
            })
        })
        .when_some(glass, |d, glass| {
            d.h(px(CONTROL * t.zoom))
                .py_0()
                .when(!disabled, |d| d.cursor_pointer())
                .child(glass)
        })
        .child(label)
        .children(end)
}
/// Gives a control that is built by hand the body and the height of a button. `label` adds all of
/// its children, which are drawn out together with the body.
pub fn bodied(
    d: Stateful<Div>,
    tone: ButtonTone,
    t: Tokens,
    label: impl FnOnce(Stateful<Div>) -> Stateful<Div>,
) -> Stateful<Div> {
    if !t.glass {
        return label(d);
    }
    let skin = match tone {
        ButtonTone::Ghost => Skin::ghost(t),
        _ => Skin::glass(t),
    };
    let mut glass = liquid::body(skin, true, 0., t.zoom);
    let end = glass.end();
    let d = d
        .h(px(CONTROL * t.zoom))
        .px(px(12. * t.zoom))
        .py_0()
        .rounded(px(t.capsule(0.)))
        .child(glass);
    label(d).child(end)
}
/// How far the last button of a header or a footer reaches into its padding on glass: there it
/// ends as far from the end of the capsule as from its top; in a footer, right at its end.
pub fn header_end(t: Tokens) -> Pixels {
    px(if t.glass { -5. } else { 0. } * t.zoom)
}
pub fn footer_end(t: Tokens) -> Pixels {
    px(if t.glass { -14. } else { 0. } * t.zoom)
}
/// A button as high as the footer it stands in on glass.
pub fn footer_button(button: Stateful<Div>, t: Tokens) -> Stateful<Div> {
    button.when(t.glass, |d| {
        d.flex_shrink_0()
            .h(px(tokens::GLASS_FOOTER * t.zoom))
            .px(px(18. * t.zoom))
            .text_size(px(14. * t.zoom))
    })
}
/// A line of a menu. On glass the chosen one lies on the plate, see `plate`.
pub fn menu_item(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    chosen: bool,
    disabled: bool,
    t: Tokens,
) -> Stateful<Div> {
    if !t.glass {
        let tone = if chosen {
            ButtonTone::Primary
        } else {
            ButtonTone::Ghost
        };
        return button(id, label, tone, disabled, t);
    }
    let id = id.into();
    let key = SharedString::from(format!("{id:?}"));
    plain_button(id, label, disabled, t)
        .h(px(30. * t.zoom))
        .flex_shrink_0()
        .py_0()
        .px(px(12. * t.zoom))
        .justify_start()
        .rounded(px(t.capsule(0.)))
        .when(chosen || !disabled, |d| plate::line(d, key, chosen, t.capsule(0.), t))
}
pub fn keycap(label: impl Into<SharedString>, t: Tokens) -> Div {
    let (high, side, text) = if t.glass {
        (20., 8., 10.5)
    } else {
        (16., 4., 9.5)
    };
    div()
        .h(px(high * t.zoom))
        .min_w(px(high * t.zoom))
        .flex_shrink_0()
        .px(px(side * t.zoom))
        .rounded(px(t.capsule(4.) * t.zoom))
        .map(|d| match t.glass {
            true => d
                .relative()
                .child(liquid::glazed(Skin::glass(t), t.capsule(4.), t.zoom)),
            false => d.bg(t.pill_strong),
        })
        .line_height(px(high * t.zoom))
        .text_size(px(text * t.zoom))
        .text_color(t.text3)
        .child(label.into())
}
/// Size of a round button in a header on glass, and how far the first or last one reaches into
/// the padding there, which leaves it as far from the end of the bar as from its top.
pub const HEADER_ICON: f32 = 34.;
pub const HEADER_ICON_END: f32 = -8.;
/// Keep an existing Back action's listeners and accessibility while showing a compact chevron.
/// It stands alone at the start of a header.
pub fn back_button(control: Stateful<Div>, t: Tokens) -> Liquid {
    let start = if t.glass { HEADER_ICON_END } else { -4. };
    let button = chevron(control, t)
        .ml(px(start * t.zoom))
        .mr(px(-6. * t.zoom));
    let radius = t.capsule(7.);
    let drops = vec![liquid::drop(true, button)];
    liquid::liquid("back-liquid", Skin::ghost(t), radius, 0., t.zoom, drops).still(!t.glass)
}
/// The same button to go into a row with others, of whose liquid it is then a part.
pub fn chevron(control: Stateful<Div>, t: Tokens) -> Stateful<Div> {
    let (edge, glyph) = if t.glass { (HEADER_ICON, 18.) } else { (24., 14.) };
    control
        .aria_label("Back")
        .text_size(px(0.))
        .size(px(edge * t.zoom))
        .p_0()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .rounded(px(t.capsule(7.) * t.zoom))
        .border_1()
        .border_color(transparent_black())
        .bg(transparent_black())
        .cursor_pointer()
        .child(svg().data(b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"black\" stroke-width=\"2.5\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"m15 18-6-6 6-6\"/></svg>" as &[u8])
            .size(px(glyph * t.zoom)).text_color(t.text2))
}
pub fn checkbox(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    checked: bool,
    t: Tokens,
) -> Stateful<Div> {
    let label = label.into();
    div()
        .id(id)
        .role(Role::CheckBox)
        .aria_label(label.clone())
        .aria_toggled(if checked {
            Toggled::True
        } else {
            Toggled::False
        })
        .tab_index(0)
        .flex()
        .items_center()
        .gap(px(8. * t.zoom))
        .text_size(px(12. * t.zoom))
        .text_color(t.text1)
        .child(
            div()
                .size(px(14. * t.zoom))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(3. * t.zoom))
                .border_1()
                .border_color(t.rim)
                .bg(if checked { t.accent_strong } else { t.field })
                .when(checked, |d| {
                    d.child(
                        svg()
                            .data(br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12" fill="none" stroke="black" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="m2.5 6 2.5 2.5 4.5-5"/></svg>"#.as_slice())
                            .size(px(12. * t.zoom))
                            .text_color(rgb(0xffffff)),
                    )
                }),
        )
        .child(label)
}
pub fn switch(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    checked: bool,
    t: Tokens,
) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Switch)
        .aria_label(label.into())
        .aria_toggled(if checked {
            Toggled::True
        } else {
            Toggled::False
        })
        .tab_index(0)
        .w(px(28. * t.zoom))
        .h(px(16. * t.zoom))
        .rounded(px(8. * t.zoom))
        .bg(if checked {
            t.accent_strong
        } else {
            t.pill_strong
        })
        .flex()
        .items_center()
        .when(checked, |d| d.justify_end())
        .px(px(2. * t.zoom))
        .child(
            div()
                .size(px(12. * t.zoom))
                .rounded_full()
                .bg(rgb(0xffffff)),
        )
}
pub fn sheet(t: Tokens) -> Div {
    div()
        .line_height(relative(1.5))
        .size_full()
        .flex()
        .flex_col()
        .rounded(px(tokens::SHEET_RADIUS))
        .border_1()
        // Glass brings its own lit rim.
        .border_color(if t.glass { transparent_black() } else { t.rim })
        .bg(t.sheet)
        .text_color(t.text1)
        .overflow_hidden()
}
pub fn header(t: Tokens) -> Div {
    let header = div()
        .debug_selector(|| "surface-header".into())
        .flex()
        .items_center()
        .h(px(tokens::HEADER * t.zoom))
        .flex_shrink_0()
        .px(px(14. * t.zoom))
        .border_b_1()
        .border_color(t.hairline)
        .on_mouse_down(MouseButton::Left, arm_window_move);
    if !t.glass {
        return header;
    }
    // A capsule that floats on the sheet.
    header
        .relative()
        .h(px(tokens::GLASS_HEADER * t.zoom))
        .mt(px(tokens::GLASS_EDGE * t.zoom))
        .mx(px(tokens::GLASS_EDGE * t.zoom))
        .mb(px(tokens::GLASS_GAP * t.zoom))
        .px(px(16. * t.zoom))
        .border_b_0()
        .child(under("header-body", Skin::field(t), t))
}
pub fn footer(t: Tokens) -> Div {
    let footer = div()
        .debug_selector(|| "surface-footer".into())
        .flex()
        .items_center()
        .gap(px(8. * t.zoom))
        .h(px(tokens::FOOTER * t.zoom))
        .flex_shrink_0()
        .px(px(12. * t.zoom))
        // Content masks are rectangular: without its own radius the footer fill
        // pokes square corners past the sheet's rounded border (visible wherever the
        // OS does not mask the window shape, e.g. Windows).
        .rounded_b(px(tokens::SHEET_RADIUS - 1.))
        .bg(t.bar_float)
        .text_size(px(10.5 * t.zoom))
        .text_color(t.text3)
        // Lists scroll under the translucent footer; presses must not reach the
        // rows beneath it (scrolling still does).
        .block_mouse_except_scroll()
        .on_mouse_down(MouseButton::Left, arm_window_move);
    if !t.glass {
        return footer;
    }
    footer
        .relative()
        .h(px(tokens::GLASS_FOOTER * t.zoom))
        .mt(px(tokens::GLASS_GAP * t.zoom))
        .mx(px(tokens::GLASS_EDGE * t.zoom))
        .mb(px(tokens::GLASS_EDGE * t.zoom))
        .px(px(14. * t.zoom))
}
/// A body of glass that fills its parent and does not answer to the pointer.
pub fn under(id: &'static str, skin: Skin, t: Tokens) -> impl IntoElement {
    div()
        .id(id)
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .child(liquid::body(skin, false, 0., t.zoom))
}
pub fn popover(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    t: Tokens,
) -> Stateful<Div> {
    let popover = div()
        .id(id)
        .role(Role::Dialog)
        .aria_label(label.into())
        .rounded(px(10. * t.zoom))
        .border_1()
        .border_color(t.rim)
        .bg(t.popover)
        .p(px(4. * t.zoom));
    raised(popover, t)
}
/// Corners of whatever floats over the content, and its padding: rows in it are concentric.
pub const RAISED_RADIUS: f32 = 20.;
pub const RAISED_PADDING: f32 = 5.;
/// Menus and dialogs: a second sheet of glass over the first. They float over text, which must not
/// show through, so they cut it out and the window puts the glass there. Off glass: as given.
pub fn raised(d: Stateful<Div>, t: Tokens) -> Stateful<Div> {
    if !t.glass {
        return d;
    }
    let shadow = |y: f32, blur: f32, spread: f32, color: Hsla, inset: bool| BoxShadow {
        color,
        offset: point(px(0.), px(y * t.zoom)),
        blur_radius: px(blur * t.zoom),
        spread_radius: px(spread * t.zoom),
        inset,
    };
    let (rim, line, cast) = if t.light {
        (0.85, 0.10, 0.14)
    } else {
        (0.14, 0.55, 0.45)
    };
    d.rounded(px(RAISED_RADIUS * t.zoom))
        .p(px(RAISED_PADDING * t.zoom))
        .border_0()
        .bg(glass::HOLE)
        .shadow(vec![
            shadow(10., 16., -4., black().opacity(cast), false),
            shadow(0., 0., 0.5, black().opacity(line), false),
            shadow(0.5, 0., 0.5, white().opacity(rim), true),
        ])
        .occlude()
        .child(glass::mark_cover(t))
        .child(plate::ground(t))
}
/// Several buttons side by side: on glass they are one liquid and flow together.
pub fn group(
    id: impl Into<ElementId>,
    tone: ButtonTone,
    gap: f32,
    t: Tokens,
    buttons: Vec<Stateful<Div>>,
) -> Liquid {
    let skin = match tone {
        ButtonTone::Ghost => Skin::ghost(t),
        _ => Skin::glass(t),
    };
    let buttons = buttons.into_iter().map(|b| liquid::drop(true, b)).collect();
    let row = liquid::liquid(id, skin, t.capsule(8.), gap, t.zoom, buttons).still(!t.glass);
    match tone {
        ButtonTone::Ghost => row,
        _ => row.holding(),
    }
}
/// A button on its way into `joined`, with the tone it was made in.
pub fn piece(tone: ButtonTone, disabled: bool, button: Stateful<Div>, t: Tokens) -> Drop {
    liquid::drop(!disabled, button).of(skin(tone, disabled, t))
}
/// Buttons side by side that are not of the same tone. On glass they are one liquid as well, and
/// where they join one colour runs into the other; elsewhere they stand `gap` apart.
pub fn joined(id: impl Into<ElementId>, gap: f32, t: Tokens, pieces: Vec<Drop>) -> Liquid {
    let gap = if t.glass { JOINED } else { gap };
    liquid::liquid(id, Skin::glass(t), t.capsule(8.), gap, t.zoom, pieces)
        .holding()
        .still(!t.glass)
}
/// The same for more of them than may fit side by side, see `wrapping`.
pub fn joined_wrapping(id: &'static str, by: usize, t: Tokens, pieces: Vec<Drop>) -> Div {
    let mut rows: Vec<Vec<Drop>> = Vec::new();
    for piece in pieces {
        match rows.last_mut().filter(|row| row.len() < by) {
            Some(row) => row.push(piece),
            None => rows.push(vec![piece]),
        }
    }
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(JOINED * t.zoom))
        .children(rows.into_iter().enumerate().map(|(n, row)| joined((id, n), JOINED, t, row)))
}
/// The gap that a neck spans best.
pub const JOINED: f32 = 6.;
pub fn segment(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
    t: Tokens,
) -> Stateful<Div> {
    let label = label.into();
    div()
        .id(id)
        .role(Role::Tab)
        .aria_label(label.clone())
        .aria_selected(selected)
        .tab_index(0)
        .px(px(10. * t.zoom))
        .py(px(5. * t.zoom))
        .rounded(px(t.capsule(5.) * t.zoom))
        .bg(if selected {
            t.pill_strong
        } else {
            transparent_black()
        })
        .child(label)
}
/// Keeps a button in a column as wide as its label: on glass it is a capsule and not a bar.
pub fn hugging(button: Stateful<Div>, t: Tokens) -> AnyElement {
    if t.glass {
        div()
            .flex()
            .flex_shrink_0()
            .child(button.flex_shrink_0())
            .into_any_element()
    } else {
        button.into_any_element()
    }
}
/// More buttons than fit side by side. They flow together `by` at a time, and what does not fit
/// goes to the next line.
pub fn wrapping(
    id: &'static str,
    gap: f32,
    by: usize,
    t: Tokens,
    buttons: Vec<Stateful<Div>>,
) -> Div {
    let line = div().flex().flex_wrap().items_center();
    if !t.glass {
        return line.gap(px(gap * t.zoom)).children(buttons);
    }
    let mut rows: Vec<Vec<Stateful<Div>>> = Vec::new();
    for button in buttons {
        match rows.last_mut().filter(|row| row.len() < by) {
            Some(row) => row.push(button),
            None => rows.push(vec![button]),
        }
    }
    line.gap(px(6. * t.zoom))
        .children(rows.into_iter().enumerate().map(|(n, row)| {
            group((id, n), ButtonTone::Quiet, 6., t, row)
        }))
}
/// One choice out of a few: on glass a capsule in which the mark flows to the chosen one.
pub fn segmented(
    id: impl Into<ElementId>,
    chosen: Option<usize>,
    t: Tokens,
    segments: Vec<Stateful<Div>>,
) -> Div {
    let segments = segments.into_iter().map(|segment| {
        segment.when(t.glass, |d| {
            d.flex()
                .items_center()
                .h(px((CONTROL - 4.) * t.zoom))
                .px(px(12. * t.zoom))
                .py_0()
                .line_height(px(14. * t.zoom))
        })
    });
    let row = liquid::tabs(id, t, 2., chosen, segments.collect());
    // The row must not be stretched by the column it stands in.
    div().flex().child(
        div()
            .flex()
            .text_size(px(12. * t.zoom))
            .when(t.glass, |d| {
                d.p(px(2. * t.zoom))
                    .rounded_full()
                    .bg(t.pill)
                    .border_1()
                    .border_color(t.hairline)
            })
            .child(row),
    )
}
pub fn dropdown(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    expanded: bool,
    t: Tokens,
) -> Stateful<Div> {
    button(id, label, ButtonTone::Quiet, false, t)
        .role(Role::ComboBox)
        .aria_expanded(expanded)
}
/// Own this alongside the popover. Closing restores the originating focus; no focus leaks to a hidden view.
pub struct FocusScope {
    restore: FocusHandle,
    pub focus: FocusHandle,
}
impl FocusScope {
    pub fn new(restore: FocusHandle, cx: &mut App) -> Self {
        Self {
            restore,
            focus: cx.focus_handle(),
        }
    }
    pub fn open(&self, w: &mut Window, cx: &mut App) {
        w.focus(&self.focus, cx);
    }
    pub fn close(self, w: &mut Window, cx: &mut App) {
        w.focus(&self.restore, cx);
    }
}
/// Activation follows the same callback for pointer, keyboard and AccessKit. Held keys do not repeat.
pub fn action_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    tone: ButtonTone,
    disabled: bool,
    t: Tokens,
    activate: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    acting(ringed_button(id, label, tone, disabled, t), disabled, activate)
}
/// A button with the ring of `action_button` whose listeners are up to the caller.
pub fn ringed_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    tone: ButtonTone,
    disabled: bool,
    t: Tokens,
) -> Stateful<Div> {
    ringed(
        build(id.into(), label.into(), tone, disabled, 1., true, t),
        disabled,
        t,
    )
}
fn ringed(button: Stateful<Div>, disabled: bool, t: Tokens) -> Stateful<Div> {
    button
        .when(disabled, |d| d.tab_index(-1).aria_description("Disabled"))
        .border_1()
        .border_color(transparent_black())
        .map(|d| {
            // On glass a click shows itself; the ring is there for the keyboard.
            if t.glass {
                d.focus_visible(move |d| d.border_color(t.accent_strong))
            } else {
                d.focus(move |d| d.border_color(t.accent_strong))
            }
        })
}
/// A failure at the top of a screen. It is not a row: arrows and Enter never reach it,
/// and only its close button takes the pointer.
pub fn error_banner(
    id: &'static str,
    message: impl Into<SharedString>,
    t: Tokens,
    dismiss: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let message = message.into();
    div()
        .id(id)
        .debug_selector(move || id.into())
        .role(Role::Alert)
        .aria_label(message.clone())
        .flex()
        .flex_shrink_0()
        .items_start()
        .gap(px(8. * t.zoom))
        .mx(px(8. * t.zoom))
        .mt(px(8. * t.zoom))
        .pl(px(12. * t.zoom))
        .pr(px(6. * t.zoom))
        .py(px(6. * t.zoom))
        .rounded(px(t.card(tokens::ROW_RADIUS)))
        .border_1()
        .border_color(Hsla { a: 0.35, ..t.danger })
        .bg(Hsla { a: 0.12, ..t.danger })
        .text_size(px(12.5 * t.zoom))
        .line_height(px(18. * t.zoom))
        .text_color(t.text1)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .py(px(2. * t.zoom))
                .line_clamp(4)
                .child(message),
        )
        .child(
            action_button(
                SharedString::from(format!("{id}-dismiss")),
                "",
                ButtonTone::Ghost,
                false,
                t,
                dismiss,
            )
            .debug_selector(move || format!("{id}-dismiss"))
            .aria_label("Dismiss error")
            .flex_shrink_0()
            .size(px(22. * t.zoom))
            .p_0()
            .child(
                svg()
                    .data(br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="2.5" stroke-linecap="round"><path d="M6 6l12 12M18 6L6 18"/></svg>"#.as_slice())
                    .size(px(12. * t.zoom))
                    .text_color(t.text2),
            ),
        )
}
/// `plain_button` that acts like `action_button`.
pub fn plain_action(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    disabled: bool,
    t: Tokens,
    activate: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let button = ringed(plain_button(id, label, disabled, t), disabled, t);
    acting(button, disabled, activate)
}
fn acting(
    button: Stateful<Div>,
    disabled: bool,
    activate: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    button.on_click(move |_, w, cx| {
        if !disabled {
            activate(w, cx);
        }
    })
}
impl FocusScope {
    pub fn cycle(handles: &[FocusHandle], backwards: bool, w: &mut Window, cx: &mut App) {
        if handles.is_empty() {
            return;
        }
        let current = handles.iter().position(|f| f.is_focused(w));
        let next = match current {
            Some(i) if backwards => (i + handles.len() - 1) % handles.len(),
            Some(i) => (i + 1) % handles.len(),
            None => 0,
        };
        w.focus(&handles[next], cx);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use ::core::prelude::v1::test;
    /// A focusable, clickable row with the surface footer floated over it, as
    /// in launcher lists that scroll under the translucent footer.
    struct ChromeTest {
        row_clicks: std::rc::Rc<std::cell::Cell<usize>>,
        arms: std::rc::Rc<std::cell::Cell<usize>>,
        row_focus: FocusHandle,
        input_focus: FocusHandle,
    }
    impl Render for ChromeTest {
        fn render(&mut self, w: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let t = crate::tokens::tokens(w);
            let (clicks, arms) = (self.row_clicks.clone(), self.arms.clone());
            sheet(t)
                .relative()
                .on_action(move |_: &ArmWindowMove, _, _| arms.set(arms.get() + 1))
                .child(
                    header(t).child(
                        div()
                            .debug_selector(|| "chrome-input".into())
                            .flex_1()
                            .h_full()
                            .track_focus(&self.input_focus),
                    ),
                )
                .child(
                    div()
                        .id("row")
                        .debug_selector(|| "chrome-row".into())
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .h(px(80.))
                        .track_focus(&self.row_focus)
                        .on_click(move |_, _, _| clicks.set(clicks.get() + 1)),
                )
                .child(
                    footer(t)
                        .debug_selector(|| "chrome-footer".into())
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .right_0(),
                )
                .size(px(400.))
        }
    }
    #[gpui::test]
    fn footer_press_arms_a_move_and_never_reaches_rows_beneath(cx: &mut gpui::TestAppContext) {
        let (clicks, arms) = Default::default();
        let (_view, cx) = cx.add_window_view(|_, cx| ChromeTest {
            row_clicks: std::rc::Rc::clone(&clicks),
            arms: std::rc::Rc::clone(&arms),
            row_focus: cx.focus_handle(),
            input_focus: cx.focus_handle(),
        });
        cx.run_until_parked();
        let row: std::rc::Rc<std::cell::Cell<usize>> = clicks;
        let arms: std::rc::Rc<std::cell::Cell<usize>> = arms;
        // The row is reachable above the footer.
        let row_bounds = cx.debug_bounds("chrome-row").unwrap();
        cx.simulate_click(row_bounds.origin + point(px(20.), px(10.)), Modifiers::default());
        cx.run_until_parked();
        assert_eq!(row.get(), 1);
        assert_eq!(arms.get(), 0);
        // A press on the footer arms a window move and does not click the row.
        let footer = cx.debug_bounds("chrome-footer").unwrap();
        cx.simulate_click(footer.center(), Modifiers::default());
        cx.run_until_parked();
        assert_eq!(row.get(), 1);
        assert_eq!(arms.get(), 1);
        // Header chrome arms too, but a focusable control inside it (the text field) does not.
        let input = cx.debug_bounds("chrome-input").unwrap();
        cx.simulate_click(input.center(), Modifiers::default());
        cx.run_until_parked();
        assert_eq!(arms.get(), 1);
        let header = cx.debug_bounds("surface-header").unwrap();
        cx.simulate_click(header.origin + point(px(5.), px(10.)), Modifiers::default());
        cx.run_until_parked();
        assert_eq!(arms.get(), 2);
    }
    struct ButtonTest {
        hits: std::rc::Rc<std::cell::Cell<usize>>,
        focus: FocusHandle,
        disabled: bool,
    }
    impl Render for ButtonTest {
        fn render(&mut self, w: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let hits = self.hits.clone();
            action_button(
                "action",
                "Run",
                ButtonTone::Quiet,
                self.disabled,
                crate::tokens::tokens(w),
                move |_, _| hits.set(hits.get() + 1),
            )
            .track_focus(&self.focus)
        }
    }
    #[gpui::test]
    fn keyboard_activation_uses_one_guarded_callback(cx: &mut gpui::TestAppContext) {
        let hits = std::rc::Rc::new(std::cell::Cell::new(0));
        let (view, cx) = cx.add_window_view(|_, cx| ButtonTest {
            hits: hits.clone(),
            focus: cx.focus_handle(),
            disabled: false,
        });
        cx.update(|w, cx| {
            let focus = view.read(cx).focus.clone();
            w.focus(&focus, cx);
        });
        cx.run_until_parked();
        for (index, key) in ["enter", "space"].into_iter().enumerate() {
            let keystroke = Keystroke::parse(key).unwrap();
            cx.simulate_event(KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: false,
                prefer_character_input: false,
            });
            assert_eq!(hits.get(), index);
            for _ in 0..3 {
                cx.simulate_event(KeyDownEvent {
                    keystroke: keystroke.clone(),
                    is_held: true,
                    prefer_character_input: false,
                });
            }
            assert_eq!(hits.get(), index);
            cx.simulate_event(KeyUpEvent { keystroke });
            assert_eq!(hits.get(), index + 1);
        }
        view.update(cx, |v, cx| {
            v.disabled = true;
            cx.notify();
        });
        cx.run_until_parked();
        let keystroke = Keystroke::parse("enter").unwrap();
        cx.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.simulate_event(KeyUpEvent { keystroke });
        assert_eq!(hits.get(), 2);
    }
    #[gpui::test]
    fn focus_scope_cycles_and_restores(cx: &mut gpui::TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, cx| ButtonTest {
            hits: Default::default(),
            focus: cx.focus_handle(),
            disabled: false,
        });
        cx.update(|w, cx| {
            let restore = cx.focus_handle();
            let a = cx.focus_handle();
            let b = cx.focus_handle();
            let scope = FocusScope::new(restore.clone(), cx);
            w.focus(&a, cx);
            FocusScope::cycle(&[a.clone(), b.clone()], false, w, cx);
            assert!(b.is_focused(w));
            FocusScope::cycle(&[a.clone(), b.clone()], true, w, cx);
            assert!(a.is_focused(w));
            scope.close(w, cx);
            assert!(restore.is_focused(w));
        });
    }
}

/// The product pin marker from ClipboardView, shared by native rows.
pub fn pin(t: Tokens) -> impl IntoElement {
    div().id("pin-marker").role(Role::Image).aria_label("Pinned")
        .child(gpui::svg().data(br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><path fill="white" d="M5 .5 6 3l2.6.4-1.9 1.8.5 2.6L5 6.6 2.8 7.8l.5-2.6L1.4 3.4 4 3 5 .5Z"/></svg>"#.as_slice()).size(px(10. * t.zoom)).text_color(t.text3))
}
/// Where shimmering status text sits; each surface gets its own palette.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ShimmerTone {
    /// Light theme, on the sheet.
    Light,
    /// Dark theme, on the sheet: deep blue, indigo and violet, never near-white.
    Dark,
    /// On a selected (accent-filled) row: white, pink, violet and sky, so the
    /// sweep stays visible against the indigo fill.
    Accent,
}
/// Status text whose letters shimmer through blue and violet, like the React
/// "Generating…" label. Callers show plain text instead when reduce motion is on.
pub fn shimmer_text(
    id: impl Into<ElementId>,
    label: &'static str,
    tone: ShimmerTone,
) -> impl IntoElement {
    let palette: &[u32] = match tone {
        ShimmerTone::Light => &[0x1d4ed8, 0x0369a1, 0x6d28d9, 0x9d174d],
        ShimmerTone::Dark => &[0x4f6fb8, 0x6a5fc4, 0x8a5bbf, 0x3f7f9f, 0x7480c4],
        ShimmerTone::Accent => &[0xffffff, 0xf9a8d4, 0xc4b5fd, 0x7dd3fc, 0xa5b4fc],
    };
    let count = label.chars().count() as f32;
    StyledText::new(label).with_animation(
        id,
        Animation::new(std::time::Duration::from_millis(2200))
            .repeat()
            .with_max_fps(30.0),
        move |text, progress| {
            text.with_highlights(label.char_indices().enumerate().map(|(i, (start, ch))| {
                let stop =
                    (progress - 0.5 * i as f32 / count).rem_euclid(1.0) * palette.len() as f32;
                let index = stop as usize % palette.len();
                let next = rgb(palette[(index + 1) % palette.len()]).alpha(stop.fract());
                let color = rgb(palette[index]).blend(next);
                (
                    start..start + ch.len_utf8(),
                    HighlightStyle {
                        color: Some(color.into()),
                        ..Default::default()
                    },
                )
            }))
        },
    )
}
