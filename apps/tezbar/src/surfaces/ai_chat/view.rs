use super::elements::{self, Icon};
use super::*;
use tezbar_ui::{
    controls::{self, ButtonTone},
    liquid::{Skin, drop, liquid},
    plate, roll,
    tokens::{self, Tokens},
};
/// The corners of the composer on glass, concentric with the sheet it lies in. The transcript goes
/// on under it, down to where the lower ones would let its text out again.
const CORNER: f32 = tokens::GLASS_RADIUS - tokens::GLASS_EDGE;
pub(super) const SHORT: f32 = 9.;
/// The buttons of the composer on glass, and what is left between them and its edge.
const ROUND: f32 = 32.;
const INSET: f32 = 6.;
const ATTACH_SCREEN: &str = if cfg!(target_os = "macos") { "⌘⇧S" } else { "Ctrl+Shift+S" };
const NEW_LINE: &str = if cfg!(target_os = "macos") { "⇧↵" } else { "Shift+↵" };

#[derive(Clone)]
pub(super) enum Row {
    Header(Arc<Turn>),
    Stage(Arc<Turn>, usize),
    Text {
        id: String,
        turn: Arc<Turn>,
        range: std::ops::Range<usize>,
        settled: bool,
    },
    End(Arc<Turn>, bool),
}
impl Row {
    /// Same turn allocation and same slice of it. A settled turn keeps its Arc, so
    /// an unchanged prefix of the transcript compares equal without reading text.
    pub(super) fn same(&self, other: &Row) -> bool {
        match (self, other) {
            (Row::Header(a), Row::Header(b)) => Arc::ptr_eq(a, b),
            (Row::Stage(a, i), Row::Stage(b, j)) => Arc::ptr_eq(a, b) && i == j,
            (
                Row::Text {
                    id: a_id,
                    turn: a,
                    range: a_range,
                    settled: a_settled,
                },
                Row::Text {
                    id: b_id,
                    turn: b,
                    range: b_range,
                    settled: b_settled,
                },
            ) => Arc::ptr_eq(a, b) && a_id == b_id && a_range == b_range && a_settled == b_settled,
            (Row::End(a, x), Row::End(b, y)) => Arc::ptr_eq(a, b) && x == y,
            _ => false,
        }
    }
}
pub(super) fn project(
    turns: &[Arc<Turn>],
    live: Option<&str>,
    timeline: &[chat::TimelineItem],
) -> Vec<Row> {
    let mut rows = vec![];
    for t in turns {
        rows.push(Row::Header(t.clone()));
        let streaming = live == Some(t.id.as_str());
        // Live turns follow the conversation timeline; settled turns keep their own
        // copy so tools, reasoning and text stay in the order they happened.
        let order = if streaming { timeline } else { &t.timeline[..] };
        if !order.is_empty() {
            for item in order {
                match item {
                    chat::TimelineItem::Stage(index) => {
                        if let Some(n) = t.stages.iter().position(|s| s.index == *index) {
                            rows.push(Row::Stage(t.clone(), n));
                        }
                    }
                    chat::TimelineItem::Text { start, end } => {
                        if t.text.get(*start..*end).is_some() {
                            rows.push(Row::Text {
                                id: format!("{}-text-{start}", t.id),
                                turn: t.clone(),
                                range: *start..*end,
                                settled: !streaming,
                            });
                        }
                    }
                }
            }
        } else {
            for n in 0..t.stages.len() {
                rows.push(Row::Stage(t.clone(), n));
            }
            if !t.text.is_empty() {
                rows.push(Row::Text {
                    id: t.id.clone(),
                    turn: t.clone(),
                    range: 0..t.text.len(),
                    settled: true,
                });
            }
        }
        rows.push(Row::End(t.clone(), streaming));
    }
    rows
}
fn relative(at: u64) -> String {
    let seconds = now().saturating_sub(at) / 1000;
    match seconds {
        0..=59 => "Just now".into(),
        60..=3599 => format!("{}m ago", seconds / 60),
        3600..=86399 => format!("{}h ago", seconds / 3600),
        _ => format!("{}d ago", seconds / 86400),
    }
}
impl ChatView {
    pub(super) fn b(
        &self,
        id: impl Into<String>,
        label: impl Into<SharedString>,
        action: Action,
        t: Tokens,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.toned(id, label, ButtonTone::Quiet, action, t, cx)
    }
    /// A button of another weight on glass. Elsewhere its callers paint all of them.
    fn toned(
        &self,
        id: impl Into<String>,
        label: impl Into<SharedString>,
        tone: ButtonTone,
        action: Action,
        t: Tokens,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let view = cx.entity().downgrade();
        let tone = if t.glass { tone } else { ButtonTone::Quiet };
        controls::action_button(id.into(), label, tone, false, t, move |w, cx| {
            let _ = view.update(cx, |v, cx| v.action(action.clone(), w, cx));
        })
    }
    /// A row that acts like a button and brings a look of its own.
    fn plain(
        &self,
        id: impl Into<String>,
        action: Action,
        t: Tokens,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let view = cx.entity().downgrade();
        controls::plain_action(id.into(), "", false, t, move |w, cx| {
            let _ = view.update(cx, |v, cx| v.action(action.clone(), w, cx));
        })
    }
    /// shadcn `Button variant="ghost" size="icon"`: the label is the accessible name only.
    fn icon_button(
        &self,
        id: impl Into<String>,
        glyph: Icon,
        label: &'static str,
        action: Action,
        t: Tokens,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.icon_button_sized(id, (28., 15., t.text3), glyph, label, action, t, cx)
    }
    fn icon_button_sized(
        &self,
        id: impl Into<String>,
        (edge, size, color): (f32, f32, Hsla),
        glyph: Icon,
        label: &'static str,
        action: Action,
        t: Tokens,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.toned(id, "", ButtonTone::Ghost, action, t, cx)
            .aria_label(label)
            .p_0()
            .size(px(edge * t.zoom))
            .flex_shrink_0()
            .cursor_pointer()
            .when(!t.glass, |d| {
                d.rounded(px(7. * t.zoom))
                    .bg(transparent_black())
                    .hover(|d| d.bg(t.hover))
            })
            .child(elements::icon(glyph, size * t.zoom, color))
    }
    /// The buttons at the end of the header. On glass all three are of one size and one liquid.
    fn header_buttons(&self, t: Tokens, cx: &mut Context<Self>) -> Div {
        let look = if t.glass {
            (controls::HEADER_ICON, 16., t.text2)
        } else {
            (28., 15., t.text3)
        };
        let history = self
            .icon_button_sized(
                "history",
                look,
                Icon::History,
                "Chat history",
                Action::History,
                t,
                cx,
            )
            .debug_selector(|| "chat-history".into())
            .aria_expanded(self.history_open)
            .when(self.history_open, |d| {
                d.bg(t.selected).rounded(px(t.capsule(7.) * t.zoom))
            });
        let new = self
            .icon_button_sized("new", look, Icon::NewChat, "New chat", Action::New, t, cx)
            .debug_selector(|| "chat-new".into());
        let back = self
            .b("back", "Back", Action::Back, t, cx)
            .debug_selector(|| "chat-back".into());
        let row = div().flex().flex_shrink_0().items_center();
        if t.glass {
            return row
                .mr(px(controls::HEADER_ICON_END * t.zoom))
                .child(controls::group(
                    "header-liquid",
                    ButtonTone::Ghost,
                    2.,
                    t,
                    vec![history, new, controls::chevron(back, t)],
                ));
        }
        row.gap(px(6. * t.zoom))
            .child(history)
            .child(new)
            .child(controls::back_button(back, t))
    }
    /// shadcn `Button variant="ghost" size="sm"`.
    fn ghost(
        &self,
        id: impl Into<String>,
        label: impl Into<SharedString>,
        action: Action,
        t: Tokens,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.toned(id, label, ButtonTone::Ghost, action, t, cx)
            .h(px(28. * t.zoom))
            .px(px(9. * t.zoom))
            .py_0()
            .gap(px(6. * t.zoom))
            .when(!t.glass, |d| {
                d.rounded(px(7. * t.zoom))
                    .bg(transparent_black())
                    .hover(|d| d.bg(t.hover))
            })
            .text_color(t.text2)
            .cursor_pointer()
    }
    /// shadcn `Button variant="outline" size="sm"`.
    fn outline(
        &self,
        id: impl Into<String>,
        label: impl Into<SharedString>,
        action: Action,
        t: Tokens,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.b(id, label, action, t, cx)
            .when(!t.glass, |d| {
                d.h(px(30. * t.zoom))
                    .px(px(12. * t.zoom))
                    .py_0()
                    .rounded(px(8. * t.zoom))
                    .border_color(t.rim)
                    .bg(elements::surface(t))
                    .hover(|d| d.bg(t.hover))
            })
            .cursor_pointer()
    }
    /// shadcn `Button` (default/primary): neutral fill, inverse text; on glass the accent.
    fn primary(
        &self,
        id: impl Into<String>,
        label: impl Into<SharedString>,
        action: Action,
        t: Tokens,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.toned(id, label, ButtonTone::Primary, action, t, cx)
            .when(!t.glass, |d| {
                d.h(px(30. * t.zoom))
                    .px(px(12. * t.zoom))
                    .py_0()
                    .rounded(px(8. * t.zoom))
                    .bg(t.text1)
                    .text_color(elements::on_primary(t))
                    .hover(|d| d.opacity(0.9))
            })
            .cursor_pointer()
    }
    /// A content-sized floating menu anchored above the composer.
    fn menu(id: &'static str, label: &'static str, t: Tokens) -> Stateful<Div> {
        controls::popover(id, label, t)
            .occlude()
            .absolute()
            .bottom(gpui::relative(1.))
            .mb(px(6. * t.zoom))
            .when(!t.glass, |d| {
                d.rounded(px(12. * t.zoom))
                    .border_color(t.hairline)
                    .bg(t.popover_solid)
                    .shadow_lg()
            })
            .flex()
            .flex_col()
            .gap(px(1. * t.zoom))
    }
    /// A full-width menu row: leading glyph, title, optional trailing hint.
    fn menu_item(
        &self,
        id: impl Into<String>,
        label: impl Into<SharedString>,
        action: Action,
        chosen: bool,
        t: Tokens,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let id = id.into();
        self.plain(id.clone(), action, t, cx)
            .aria_label(label)
            .w_full()
            .h_auto()
            .min_h(px(30. * t.zoom))
            .px(px(8. * t.zoom))
            .py(px(5. * t.zoom))
            .justify_start()
            .gap(px(8. * t.zoom))
            .rounded(px(if t.glass { 15. } else { 7. } * t.zoom))
            .when(t.glass, |d| d.px(px(12. * t.zoom)))
            .line_height(gpui::relative(1.35))
            .font_weight(FontWeight::NORMAL)
            .bg(transparent_black())
            .map(|d| match t.glass {
                true => plate::line(d, id, chosen, 15., t),
                false if chosen => d.bg(t.selected),
                false => d.hover(|d| d.bg(t.hover)),
            })
            .cursor_pointer()
    }
    fn history_rows(&self, cx: &App) -> Vec<chat::HistoryRow> {
        let q = self.filter.read(cx).content.to_lowercase();
        self.controller
            .history
            .as_ref()
            .into_iter()
            .flatten()
            .filter(|r| {
                format!("{} {}", r.title, r.preview)
                    .to_lowercase()
                    .contains(&q)
            })
            .cloned()
            .collect()
    }
    fn history(&mut self, t: Tokens, cx: &mut Context<Self>) -> AnyElement {
        let rows = self.history_rows(cx);
        let count = rows.len();
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8. * t.zoom))
                    .h(px(40. * t.zoom))
                    .px(px(12. * t.zoom))
                    .border_b_1()
                    .border_color(t.hairline)
                    .child(elements::icon(Icon::Search, 14. * t.zoom, t.text3))
                    .child(div().flex_1().min_w_0().child(self.filter.clone())),
            )
            .when(count == 0, |d| {
                d.child(
                    div()
                        .id("history-status")
                        .role(Role::Status)
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(8. * t.zoom))
                        .p(px(24. * t.zoom))
                        .text_size(px(12. * t.zoom))
                        .text_color(t.text3)
                        .child(elements::icon(Icon::History, 18. * t.zoom, t.text4))
                        .child(if self.history_error {
                            "Could not load conversations."
                        } else {
                            chat::history_placeholder(self.loading)
                        }),
                )
            })
            .child(
                uniform_list(
                    "past-chats",
                    count,
                    cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                        range
                            .map(|i| {
                                let row = &rows[i];
                                let open = this.controller.active.as_ref() == Some(&row.id);
                                div()
                                    .id(format!("chat-history-{}", row.id))
                                    .role(Role::ListBoxOption)
                                    .aria_label(row.title.clone())
                                    .aria_position_in_set(i + 1)
                                    .aria_size_of_set(count)
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .h(px(52. * t.zoom))
                                    .px(px(6. * t.zoom))
                                    .gap(px(2. * t.zoom))
                                    .child(
                                        this.plain(
                                            format!("resume-{}", row.id),
                                            Action::Resume(row.id.clone()),
                                            t,
                                            cx,
                                        )
                                        .aria_label(row.title.clone())
                                        .flex_1()
                                        .min_w_0()
                                        .h(px(46. * t.zoom))
                                        .px(px(8. * t.zoom))
                                        .rounded(px(if t.glass { 14. } else { 8. } * t.zoom))
                                        .bg(transparent_black())
                                        .map(|d| match t.glass {
                                            true => plate::line(d, row.id.clone(), open, 14., t),
                                            false => d.hover(|d| d.bg(t.hover)),
                                        })
                                        .cursor_pointer()
                                        // One column next to the button's own empty label: stacked with
                                        // it, the two lines are squeezed until the text is cut off.
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .flex()
                                                .flex_col()
                                                .gap(px(3. * t.zoom))
                                                .child(
                                                    div()
                                                        .w_full()
                                                        .truncate()
                                                        .text_size(px(12.5 * t.zoom))
                                                        .line_height(px(16. * t.zoom))
                                                        .text_color(t.text1)
                                                        .child(row.title.clone()),
                                                )
                                                .child(
                                                    div()
                                                        .w_full()
                                                        .truncate()
                                                        .text_size(px(11. * t.zoom))
                                                        .line_height(px(14. * t.zoom))
                                                        .font_weight(FontWeight::NORMAL)
                                                        .text_color(t.text3)
                                                        .child(format!(
                                                            "{} · {}",
                                                            relative(row.updated_at),
                                                            row.preview
                                                        )),
                                                ),
                                        ),
                                    )
                                    .child(this.icon_button(
                                        format!("delete-{}", row.id),
                                        Icon::Trash,
                                        "Delete",
                                        Action::Delete(row.id.clone()),
                                        t,
                                        cx,
                                    ))
                                    .into_any_element()
                            })
                            .collect()
                    }),
                )
                .flex_1()
                .min_h_0()
                .map(|list| {
                    if !t.glass {
                        return list.py(px(4. * t.zoom)).into_any_element();
                    }
                    let scroll = roll::Scroll::Uniform(self.history_scroll.clone(), count);
                    let list = list.track_scroll(&self.history_scroll).py(px(roll::padding(t)));
                    roll::rolled(scroll, t, list).into_any_element()
                }),
            )
            .into_any_element()
    }
    fn row(&mut self, index: usize, t: Tokens, cx: &mut Context<Self>) -> AnyElement {
        let Some(row) = self.projection.get(index).cloned() else {
            return div().into_any_element();
        };
        let gutter = px(20. * t.zoom);
        match row {
            Row::Header(turn) => {
                let session = self.controller.active.clone().unwrap_or_default();
                let user = turn.role == chat::Role::User;
                let mut row = div()
                    .flex()
                    .flex_col()
                    .gap(px(6. * t.zoom))
                    .px(gutter)
                    .pt(px((if user { 16. } else { 6. }) * t.zoom))
                    .when(user, |d| d.items_end());
                for (index, r) in turn.references.iter().enumerate() {
                    if let Reference::Image { name, .. } = r {
                        let key = references::thumbnail_key(&session, &turn.id, index, r);
                        row = row.child(if let Some(image) = self.images.get(&key) {
                            div()
                                .rounded(px(10. * t.zoom))
                                .border_1()
                                .border_color(t.hairline)
                                .overflow_hidden()
                                .child(
                                    img(image)
                                        .max_h(px(140. * t.zoom))
                                        .max_w(px(220. * t.zoom))
                                        .id(format!("history-image-{}-{index}", turn.id))
                                        .aria_label(name.clone()),
                                )
                        } else {
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6. * t.zoom))
                                .h(px(28. * t.zoom))
                                .px(px(10. * t.zoom))
                                .rounded(px(8. * t.zoom))
                                .border_1()
                                .border_color(t.hairline)
                                .text_size(px(11.5 * t.zoom))
                                .text_color(t.text3)
                                .child(elements::icon(Icon::Image, 13. * t.zoom, t.text3))
                                .child(format!("{name} · preview unavailable or loading"))
                        });
                    }
                }
                row.into_any_element()
            }
            // AI Elements `Message`: user turns are right-aligned secondary bubbles,
            // assistant turns are unframed full-width prose.
            Row::Text { id, turn, .. } => {
                let user = turn.role == chat::Role::User;
                let selector = format!("chat-message-{id}");
                div()
                    .w_full()
                    .flex()
                    .px(gutter)
                    .py(px(4. * t.zoom))
                    .when(user, |d| d.justify_end())
                    .child(
                        div()
                            .debug_selector(move || selector.clone())
                            .when(user, |d| {
                                d.max_w(gpui::relative(0.82))
                                    .min_w_0()
                                    .map(|d| match t.glass {
                                        true => d
                                            .rounded(px(18. * t.zoom))
                                            .border_1()
                                            .map(|d| elements::own_words(d, t)),
                                        false => d.rounded(px(14. * t.zoom)).bg(t.pill_strong),
                                    })
                                    .px(px(14. * t.zoom))
                                    .py(px(7. * t.zoom))
                            })
                            .when(!user, |d| d.w_full())
                            .children(self.documents.get(&id).map(|d| d.view.clone())),
                    )
                    .into_any_element()
            }
            Row::Stage(turn, n) => {
                let stage = &turn.stages[n];
                let key = format!("{}-{}", turn.id, stage.index);
                let expanded = self.expanded.contains(&key);
                let running = matches!(stage.status, chat::StageStatus::Running);
                let failed = matches!(stage.status, chat::StageStatus::Failed);
                let thinking = stage.tool_name.as_deref().is_none_or(|n| n == "thinking")
                    && stage.label.to_lowercase().starts_with("thinking");
                // AI Elements `Reasoning`: a quiet status line, not a card.
                if thinking && stage.detail.is_none() && stage.output.is_none() {
                    let label = match stage.status {
                        chat::StageStatus::Running => "Thinking…".to_string(),
                        chat::StageStatus::Done => stage
                            .duration_ms
                            .map(|ms| format!("Thought for {}", elements::duration(ms)))
                            .unwrap_or_else(|| "Thought".into()),
                        chat::StageStatus::Failed => "Thinking stopped".into(),
                    };
                    return div()
                        .id(format!("stage-{key}"))
                        .role(Role::Status)
                        .aria_label(label.clone())
                        .flex()
                        .items_center()
                        .gap(px(7. * t.zoom))
                        .px(gutter)
                        .py(px(4. * t.zoom))
                        .text_size(px(12.5 * t.zoom))
                        .text_color(if failed { t.danger } else { t.text3 })
                        .child(if running {
                            elements::spinner(format!("thinking-{key}"), 14. * t.zoom, t.text3)
                                .into_any_element()
                        } else {
                            elements::icon(Icon::Brain, 14. * t.zoom, t.text3).into_any_element()
                        })
                        .child(label)
                        .into_any_element();
                }
                // AI Elements `Tool`: bordered collapsible with a status badge.
                let title = if stage.label.is_empty() {
                    stage.tool_name.clone().unwrap_or_else(|| "Tool".into())
                } else {
                    stage.label.clone()
                };
                let status = match stage.status {
                    chat::StageStatus::Running => "Running",
                    chat::StageStatus::Done => "Completed",
                    chat::StageStatus::Failed => "Error",
                };
                let mut header = self
                    .plain(
                        format!("stage-{key}"),
                        Action::Expand(key.clone()),
                        t,
                        cx,
                    )
                    .aria_label(format!("{title} · {status}"))
                    .aria_expanded(expanded)
                    .w_full()
                    .h_auto()
                    .justify_start()
                    .gap(px(8. * t.zoom))
                    .px(px(12. * t.zoom))
                    .py(px(9. * t.zoom))
                    // Its hover keeps to the corners of the card around it.
                    .rounded(px(if t.glass && !expanded { 15. } else { 0. } * t.zoom))
                    .line_height(px(18. * t.zoom))
                    .bg(transparent_black())
                    .hover(|d| d.bg(t.hover))
                    .cursor_pointer()
                    .child(elements::icon(Icon::Wrench, 14. * t.zoom, t.text3))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.5 * t.zoom))
                            .text_color(t.text1)
                            .child(title),
                    );
                header = header.child(
                    elements::badge(t)
                        .when(running, |d| {
                            d.child(elements::spinner(
                                format!("tool-spin-{key}"),
                                11. * t.zoom,
                                t.text2,
                            ))
                        })
                        .when(!running, |d| {
                            d.child(elements::icon(
                                if failed {
                                    Icon::CircleX
                                } else {
                                    Icon::CircleCheck
                                },
                                11. * t.zoom,
                                if failed { t.danger } else { t.success },
                            ))
                        })
                        .child(status),
                );
                if let Some(ms) = stage.duration_ms {
                    header = header.child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(11. * t.zoom))
                            .font_weight(FontWeight::NORMAL)
                            .text_color(t.text4)
                            .child(elements::duration(ms)),
                    );
                }
                header = header.child(elements::icon(
                    if expanded {
                        Icon::ChevronDown
                    } else {
                        Icon::ChevronRight
                    },
                    14. * t.zoom,
                    t.text3,
                ));
                div()
                    .px(gutter)
                    .py(px(4. * t.zoom))
                    .child(
                        div()
                            .w_full()
                            .rounded(px(if t.glass { 16. } else { 10. } * t.zoom))
                            .border_1()
                            .border_color(t.hairline)
                            .bg(elements::surface(t))
                            .overflow_hidden()
                            .child(header)
                            .when(expanded, |d| {
                                d.child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(10. * t.zoom))
                                        .p(px(12. * t.zoom))
                                        .border_t_1()
                                        .border_color(t.hairline)
                                        .when_some(stage.detail.clone(), |d, detail| {
                                            d.child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .gap(px(6. * t.zoom))
                                                    .child(elements::caption("Parameters", t))
                                                    .child(elements::code_block(
                                                        format!("detail-{key}"),
                                                        detail,
                                                        t,
                                                    )),
                                            )
                                        })
                                        .when_some(stage.output.clone(), |d, output| {
                                            d.child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .gap(px(6. * t.zoom))
                                                    .child(
                                                        div()
                                                            .flex()
                                                            .items_center()
                                                            .h(px(22. * t.zoom))
                                                            .child(
                                                                elements::caption(
                                                                    if failed {
                                                                        "Error"
                                                                    } else {
                                                                        "Result"
                                                                    },
                                                                    t,
                                                                )
                                                                .flex_1(),
                                                            )
                                                            .child(
                                                                self.icon_button(
                                                                    format!("copy-{key}"),
                                                                    Icon::Copy,
                                                                    "Copy output",
                                                                    Action::Copy(output.clone()),
                                                                    t,
                                                                    cx,
                                                                )
                                                                .size(px(22. * t.zoom)),
                                                            ),
                                                    )
                                                    .child(
                                                        elements::code_block(
                                                            format!("output-{key}"),
                                                            output.chars().take(32768).collect(),
                                                            t,
                                                        )
                                                        .when(failed, |d| d.text_color(t.danger)),
                                                    )
                                                    .when(stage.output_truncated, |d| {
                                                        d.child(
                                                            div()
                                                                .text_size(px(11. * t.zoom))
                                                                .text_color(t.text4)
                                                                .child("Output truncated"),
                                                        )
                                                    }),
                                            )
                                        })
                                        .when(
                                            stage.detail.is_none() && stage.output.is_none(),
                                            |d| {
                                                d.child(
                                                    div()
                                                        .text_size(px(11.5 * t.zoom))
                                                        .text_color(t.text3)
                                                        .child(if running {
                                                            "Waiting for output…"
                                                        } else {
                                                            "No output"
                                                        }),
                                                )
                                            },
                                        ),
                                )
                            }),
                    )
                    .into_any_element()
            }
            // AI Elements `Actions` + `Loader`: icon-only ghost actions under the message.
            Row::End(turn, live) => {
                let user = turn.role == chat::Role::User;
                let retry = self.active().is_some_and(|c| {
                    !c.busy() && c.context.back().is_some_and(|t| t.id == turn.id)
                }) && turn.role == chat::Role::Assistant
                    && turn.error.is_some();
                let actions = !live || retry;
                let delete_selector = format!("chat-delete-{}", turn.id);
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(6. * t.zoom))
                    .px(if user { gutter } else { px(16. * t.zoom) })
                    .pt(px(2. * t.zoom))
                    .pb(px((if user { 4. } else { 14. }) * t.zoom))
                    .when(user, |d| d.items_end())
                    .when(live, |d| {
                        d.child(
                            div()
                                .id(format!("working-{}", turn.id))
                                .role(Role::Status)
                                .flex()
                                .items_center()
                                .gap(px(7. * t.zoom))
                                .px(px(4. * t.zoom))
                                .text_size(px(12.5 * t.zoom))
                                .text_color(t.text3)
                                .child(elements::spinner(
                                    format!("working-spin-{}", turn.id),
                                    14. * t.zoom,
                                    t.text3,
                                ))
                                .child("Working…"),
                        )
                    })
                    .when_some(turn.error.clone(), |d, e| {
                        let text = chat::format_error(
                            &e,
                            turn.response_meta
                                .as_ref()
                                .map(|m| m.provider.as_str())
                                .unwrap_or(""),
                        );
                        // On glass the card offers what can be done about it.
                        let mut remedies = Vec::new();
                        if t.glass && text.contains("AI settings") {
                            remedies.push(self.b(
                                format!("error-settings-{}", turn.id),
                                "AI settings",
                                Action::Settings,
                                t,
                                cx,
                            ));
                        }
                        if t.glass && retry {
                            let again = format!("chat-retry-{}", turn.id);
                            remedies.push(
                                self.b(
                                    format!("retry-{}", turn.id),
                                    "Try again",
                                    Action::Retry(turn.id.clone()),
                                    t,
                                    cx,
                                )
                                .debug_selector(move || again.clone()),
                            );
                        }
                        let id = format!("turn-error-{}", turn.id);
                        d.child(
                            div().px(px(4. * t.zoom)).child(
                                elements::alert(id.clone(), text, t)
                                    .debug_selector(move || id.clone())
                                    .when(!remedies.is_empty(), |d| {
                                        d.child(div().flex_shrink_0().ml_auto().child(
                                            controls::group(
                                                format!("turn-remedies-{}", turn.id),
                                                ButtonTone::Quiet,
                                                6.,
                                                t,
                                                remedies,
                                            ),
                                        ))
                                    }),
                            ),
                        )
                    })
                    .when(actions, |d| {
                        d.child(
                            div()
                                .w_full()
                                .flex()
                                .when(user, |d| d.justify_end())
                                .items_center()
                                .gap(px(2. * t.zoom))
                                .child({
                                    let mut row = Vec::new();
                                    if retry && !t.glass {
                                        row.push(self.icon_button(
                                            format!("retry-{}", turn.id),
                                            Icon::Retry,
                                            "Try again",
                                            Action::Retry(turn.id.clone()),
                                            t,
                                            cx,
                                        ));
                                    }
                                    if !live && !turn.text.is_empty() {
                                        row.push(self.icon_button(
                                            format!("copy-{}", turn.id),
                                            Icon::Copy,
                                            "Copy",
                                            Action::Copy(turn.text.clone()),
                                            t,
                                            cx,
                                        ));
                                    }
                                    if !live {
                                        let delete = self.icon_button(
                                            format!("remove-{}", turn.id),
                                            Icon::Trash,
                                            "Delete message",
                                            Action::DeleteTurn(turn.id.clone()),
                                            t,
                                            cx,
                                        );
                                        row.push(
                                            delete
                                                .debug_selector(move || delete_selector.clone()),
                                        );
                                    }
                                    controls::group(
                                        format!("turn-actions-{}", turn.id),
                                        ButtonTone::Ghost,
                                        2.,
                                        t,
                                        row,
                                    )
                                })
                                .when_some(turn.response_meta.clone(), |d, m| {
                                    d.child(
                                        div()
                                            .ml(px(6. * t.zoom))
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(11. * t.zoom))
                                            .text_color(t.text4)
                                            .child(format!(
                                                "{} · {}{}",
                                                m.provider_title,
                                                m.model,
                                                m.token_count
                                                    .map(|n| format!(" · {n} tokens"))
                                                    .unwrap_or_default()
                                            )),
                                    )
                                }),
                        )
                    })
                    .into_any_element()
            }
        }
    }
    fn diagnostics_view(&self, t: Tokens, cx: &mut Context<Self>) -> AnyElement {
        let lines = self
            .controller
            .active
            .as_ref()
            .and_then(|id| self.diagnostics.get(id));
        let key = "diagnostics".to_string();
        let expanded = self.expanded.contains(&key);
        div()
            .when_some(lines, |d, lines| {
                d.px(px(12. * t.zoom))
                    .pb(px(4. * t.zoom))
                    .child(
                        self.ghost("diagnostics", "", Action::Expand(key.clone()), t, cx)
                            .aria_label(format!("Diagnostics ({})", lines.len()))
                            .aria_expanded(expanded)
                            .text_size(px(11. * t.zoom))
                            .text_color(t.text3)
                            .child(elements::icon(Icon::Terminal, 13. * t.zoom, t.text3))
                            .child(format!("Diagnostics ({})", lines.len()))
                            .child(elements::icon(
                                if expanded {
                                    Icon::ChevronDown
                                } else {
                                    Icon::ChevronRight
                                },
                                12. * t.zoom,
                                t.text3,
                            )),
                    )
                    .when(expanded, |d| {
                        d.child(
                            elements::code_block("diagnostics-text", lines.join("\n"), t)
                                .max_h(px(100. * t.zoom))
                                .text_size(px(11. * t.zoom))
                                .text_color(t.text3),
                        )
                    })
            })
            .into_any_element()
    }
    /// Core ai/ext formats and scrubs tool JSON before emitting `command`.
    /// Keep this exact body at the rendered data seam, including indentation.
    pub(crate) fn approval_body(&self) -> Option<String> {
        self.active()
            .and_then(|c| c.approval.as_ref())
            .map(|a| a.command.clone())
    }
    /// AI Elements `Confirmation`: the tool request, its exact command, and the decision.
    pub(super) fn approval(&self, t: Tokens, cx: &mut Context<Self>) -> Stateful<Div> {
        let Some(approval) = self.active().and_then(|c| c.approval.clone()) else {
            return div().id("no-tool-approval");
        };
        div()
            .id("tool-approval")
            .role(Role::AlertDialog)
            .aria_label(approval.title.clone())
            .mx(px(12. * t.zoom))
            .mb(px(8. * t.zoom))
            .p(px(12. * t.zoom))
            .rounded(px(if t.glass { 18. } else { 12. } * t.zoom))
            .border_1()
            .border_color(t.warning.opacity(0.4))
            .map(|d| match t.glass {
                true => d.bg(t.panel),
                false => d.bg(t.popover_solid).shadow_md(),
            })
            .flex()
            .flex_col()
            .gap(px(10. * t.zoom))
            .text_size(px(12.5 * t.zoom))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8. * t.zoom))
                    .child(elements::icon(Icon::ShieldAlert, 15. * t.zoom, t.warning))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.text1)
                            .child(approval.title),
                    ),
            )
            .child(
                elements::code_block(
                    "approval-command",
                    self.approval_body().unwrap_or_default(),
                    t,
                )
                .max_h(px(112. * t.zoom)),
            )
            .child(
                div()
                    .text_size(px(11. * t.zoom))
                    .text_color(t.text3)
                    .child("Only approve commands you expect this task to run."),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_end()
                    .gap(px(6. * t.zoom))
                    .when(approval.can_remember != Some(false), |d| {
                        d.child(
                            self.ghost(
                                "allow-always",
                                if approval.remember_kind.as_deref() == Some("tool") {
                                    "Always allow this tool"
                                } else {
                                    "Always allow this command"
                                },
                                Action::Decide(Decision::Always),
                                t,
                                cx,
                            )
                            .when(!t.glass, |d| d.h(px(30. * t.zoom)))
                            .track_focus(&self.always_focus),
                        )
                    })
                    .child(div().flex_1())
                    .child({
                        let deny = self
                            .outline("deny", "Deny", Action::Decide(Decision::Deny), t, cx)
                            .track_focus(&self.deny_focus);
                        let allow = self
                            .primary(
                                "allow-once",
                                "Allow once",
                                Action::Decide(Decision::Once),
                                t,
                                cx,
                            )
                            .track_focus(&self.allow_focus);
                        let pieces = vec![
                            controls::piece(ButtonTone::Quiet, false, deny, t),
                            controls::piece(ButtonTone::Primary, false, allow, t),
                        ];
                        controls::joined("approval-ways", 6., t, pieces)
                    }),
            )
    }
    /// The transcript scrolls under the composer, unless something without a ground of its own
    /// stands between the two.
    fn runs_under(&self, t: Tokens) -> bool {
        let id = self.controller.active.as_ref();
        t.glass
            && self.active().is_some_and(|c| c.approval.is_none())
            && id.is_none_or(|id| !self.diagnostics.contains_key(id))
    }
    /// AI Elements `PromptInput`: one bordered surface with the textarea on top and a
    /// tool row (attachments, folder, model, permission mode, submit) underneath.
    fn composer(&mut self, t: Tokens, cx: &mut Context<Self>) -> AnyElement {
        let s = self.selection();
        let busy = self.active().is_some_and(|c| c.busy());
        let attachments = self
            .active()
            .map(|c| c.attachments.clone())
            .unwrap_or_default();
        let unsaved = self.active().is_some_and(|c| c.unsaved());
        let draft = !self.input.read(cx).content.trim().is_empty();
        let mut body = div()
            .debug_selector(|| "chat-composer".into())
            .relative()
            .mx(px(if t.glass { tokens::GLASS_EDGE } else { 12. } * t.zoom))
            .mb(px(if t.glass { tokens::GLASS_EDGE } else { 10. } * t.zoom))
            .border_1()
            .map(|d| match t.glass {
                true => tezbar_ui::glass::dense(d, CORNER, t).border_color(t.hairline),
                false => d
                    .rounded(px(16. * t.zoom))
                    .border_color(t.rim)
                    .bg(elements::surface(t))
                    .shadow_sm(),
            })
            .flex()
            .flex_col();

        if t.glass {
            let (known, view) = (self.composer.clone(), cx.entity_id());
            let measure = canvas(
                move |bounds, w, cx| {
                    if known.replace(bounds.size.height) != bounds.size.height {
                        w.defer(cx, move |_, cx| cx.notify(view));
                    }
                },
                |_, _, _, _| (),
            );
            body = body.child(measure.absolute().inset_0());
        }

        // Floating menus share the composer as their anchor.
        let slash = self.slash_items(cx);
        if !slash.is_empty() {
            let mut commands = Self::menu("ai-commands", "AI commands", t)
                .role(Role::ListBox)
                .left(px(0.))
                .right(px(0.))
                .max_h(px(220. * t.zoom))
                .overflow_y_scroll();
            for (n, i) in slash.iter().enumerate() {
                let item = &self.items[*i];
                let name = item["name"].as_str().unwrap_or("");
                let title = item["title"].as_str().unwrap_or("");
                let extension = item["extensionName"].as_str().unwrap_or("");
                let selected = n == self.slash_index;
                commands = commands.child(
                    self.menu_item(
                        format!("command-{i}"),
                        format!("/{name}  {title} · {extension}"),
                        Action::ChoosePrompt(*i),
                        selected,
                        t,
                        cx,
                    )
                    .role(Role::ListBoxOption)
                    .aria_selected(selected)
                    .when(selected, |d| d.aria_active_descendant())
                    .when(t.glass, |d| {
                        d.on_mouse_move(cx.listener(move |this, _: &MouseMoveEvent, _, cx| {
                            if this.slash_index != n {
                                this.slash_index = n;
                                cx.notify();
                            }
                        }))
                    })
                    .child(
                        div()
                            .flex_shrink_0()
                            .font_family(tezbar_ui::tokens::mono_family())
                            .text_color(t.text1)
                            .child(format!("/{name}")),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(t.text2)
                            .child(title.to_string()),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(11. * t.zoom))
                            .text_color(t.text4)
                            .child(extension.to_string()),
                    ),
                );
            }
            body = body.child(commands);
        }
        if self.adding {
            let ways = [
                ("choose-image", Icon::Paperclip, "Attach image", "", Action::ChooseImages),
                ("clipboard-image", Icon::Clipboard, "Paste image", "", Action::ClipboardImage),
                ("capture", Icon::Monitor, "Attach active screen", ATTACH_SCREEN, Action::Capture),
                ("add-folder", Icon::Folder, "Choose folder", "", Action::DirectoryMenu),
            ];
            let mut menu = Self::menu("chat-add", "Add to the message", t)
                .debug_selector(|| "chat-add-menu".into())
                .left(px(0.))
                .w(px(250. * t.zoom));
            for (id, glyph, label, keys, action) in ways {
                menu = menu.child(
                    self.menu_item(id, label, action, false, t, cx)
                        .debug_selector(move || format!("chat-{id}"))
                        .child(elements::icon(glyph, 14. * t.zoom, t.text3))
                        .child(div().flex_1().text_color(t.text1).child(label))
                        .child(
                            div().text_size(px(11.5 * t.zoom)).text_color(t.text3).child(keys),
                        ),
                );
            }
            body = body.child(menu);
        }
        if self.directories_open {
            let mut menu = Self::menu("chat-directories", "Choose working folder", t)
                .left(px(0.))
                .w(px(320. * t.zoom))
                .max_w_full();
            for (n, p) in self.recent_directories.iter().enumerate() {
                menu = menu.child(
                    self.menu_item(
                        format!("recent-cwd-{n}"),
                        p.clone(),
                        Action::SetDirectory(p.clone()),
                        t.glass && s.cwd.as_ref() == Some(p),
                        t,
                        cx,
                    )
                    .child(elements::icon(Icon::Folder, 14. * t.zoom, t.text3))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(t.text1)
                            .child(tezbar_ui_model::terminal::compact_path(p)),
                    ),
                );
            }
            menu = menu.child(
                self.menu_item(
                    "choose-directory",
                    "Choose another folder…",
                    Action::Directory,
                    false,
                    t,
                    cx,
                )
                .child(elements::icon(Icon::Search, 14. * t.zoom, t.text3))
                .child(div().text_color(t.text2).child("Choose another folder…")),
            );
            body = body.child(menu);
        }
        let modes = [
            (
                ApprovalMode::Review,
                "Request Review",
                "Ask before every tool and command.",
            ),
            (
                ApprovalMode::Default,
                "Default",
                "Read in the working folder; ask before writes and other commands.",
            ),
            (
                ApprovalMode::Auto,
                "Auto (Preview)",
                "Read outside the folder and change files inside it.",
            ),
            (
                ApprovalMode::Turbo,
                "Turbo",
                "Change files anywhere and run commands. Still asks to delete, force push, use sudo or \
                 secrets, and when it can't check a command.",
            ),
        ];
        let selected_mode = s.approval_mode.as_ref().unwrap_or(&ApprovalMode::Default);
        let mode_title = modes
            .iter()
            .find(|(mode, _, _)| mode == selected_mode)
            .map(|(_, title, _)| *title)
            .unwrap_or("Default");
        if self.modes_open {
            body = body.child(
                Self::menu("chat-permission-modes", "Choose permission mode", t)
                    .right(px(0.))
                    .w(px(340. * t.zoom))
                    .max_w_full()
                    .children(modes.iter().map(|(mode, title, subtitle)| {
                        let selected = mode == selected_mode;
                        self.menu_item(
                            format!("mode-{title}"),
                            *title,
                            Action::Mode(mode.clone()),
                            t.glass && selected,
                            t,
                            cx,
                        )
                        .role(Role::ListBoxOption)
                        .aria_selected(selected)
                        .items_start()
                        .py(px(7. * t.zoom))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2. * t.zoom))
                                .child(div().text_color(t.text1).child(*title))
                                .child(
                                    div()
                                        .text_size(px(11. * t.zoom))
                                        .text_color(t.text3)
                                        .child(*subtitle),
                                ),
                        )
                        .child(
                            div()
                                .size(px(14. * t.zoom))
                                .flex_shrink_0()
                                .when(selected, |d| {
                                    d.child(elements::icon(
                                        Icon::CircleCheck,
                                        14. * t.zoom,
                                        t.text1,
                                    ))
                                }),
                        )
                    })),
            );
        }
        if self.models_open {
            let options = tezbar_ui_model::settings::providers::model_options(
                &self.config,
                self.model_filter.read(cx).content.as_ref(),
            );
            let current = s.model.clone();
            let count = options.len();
            body = body.child(
                Self::menu("chat-models", "Choose model", t)
                    .role(Role::ListBox)
                    .right(px(0.))
                    .w(px(340. * t.zoom))
                    .max_w_full()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8. * t.zoom))
                            .h(px(34. * t.zoom))
                            .px(px(8. * t.zoom))
                            .mb(px(2. * t.zoom))
                            .border_b_1()
                            .border_color(t.hairline)
                            .child(elements::icon(Icon::Search, 14. * t.zoom, t.text3))
                            .child(div().flex_1().min_w_0().child(self.model_filter.clone())),
                    )
                    .child(
                        uniform_list(
                            "chat-model-options",
                            count,
                            cx.processor(move |v, range: std::ops::Range<usize>, _, cx| {
                                range
                                    .map(|n| {
                                        let m = &options[n];
                                        let provider =
                                            runtime::provider_title(&v.config, &m.provider);
                                        let selected = current.as_deref() == Some(m.model.as_str());
                                        v.menu_item(
                                            format!("model-{n}"),
                                            format!("{provider} · {}", m.title),
                                            Action::Model(m.provider.clone(), m.model.clone()),
                                            t.glass && selected,
                                            t,
                                            cx,
                                        )
                                        .h(px(30. * t.zoom))
                                        .min_h(px(30. * t.zoom))
                                        .py_0()
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .text_color(t.text1)
                                                .child(m.title.clone()),
                                        )
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .text_size(px(11. * t.zoom))
                                                .text_color(t.text4)
                                                .child(provider),
                                        )
                                        .child(div().size(px(14. * t.zoom)).flex_shrink_0().when(
                                            selected,
                                            |d| {
                                                d.child(elements::icon(
                                                    Icon::CircleCheck,
                                                    14. * t.zoom,
                                                    t.text1,
                                                ))
                                            },
                                        ))
                                        .into_any_element()
                                    })
                                    .collect()
                            }),
                        )
                        .h(px(180. * t.zoom)),
                    )
                    .child(
                        div()
                            .pt(px(2. * t.zoom))
                            .border_t_1()
                            .border_color(t.hairline)
                            .child(
                                self.menu_item(
                                    "manage-models",
                                    "Manage providers",
                                    Action::Settings,
                                    false,
                                    t,
                                    cx,
                                )
                                .child(elements::icon(Icon::Wrench, 14. * t.zoom, t.text3))
                                .child(div().text_color(t.text2).child("Manage providers")),
                            ),
                    ),
            );
        }

        // Notices and context chips sit above the textarea, inside the input surface.
        let mut chips = div()
            .flex()
            .flex_col()
            .gap(px(8. * t.zoom))
            .px(px(10. * t.zoom))
            .pt(px(10. * t.zoom));
        let mut has_chips = false;
        if let Some(error) = self.active().and_then(|c| c.input_error.clone()) {
            has_chips = true;
            chips = chips.child(elements::alert("chat-error", error, t));
        }
        if let Some(cwd) = &self.project {
            has_chips = true;
            chips = chips.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6. * t.zoom))
                    .px(px(10. * t.zoom))
                    .py(px(4. * t.zoom))
                    .rounded(px(if t.glass { 14. } else { 8. } * t.zoom))
                    .border_1()
                    .border_color(t.warning.opacity(0.35))
                    .bg(t.warning.opacity(0.08))
                    .text_size(px(11.5 * t.zoom))
                    .text_color(t.text2)
                    .child(elements::icon(Icon::ShieldAlert, 13. * t.zoom, t.warning))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child("This folder has AI extensions. Not running."),
                    )
                    .child(
                        self.ghost(
                            format!("review-{cwd}"),
                            "Review",
                            Action::ReviewProject,
                            t,
                            cx,
                        )
                        .when(!t.glass, |d| d.h(px(24. * t.zoom)))
                        .text_color(t.text1),
                    )
                    .child(
                        self.icon_button(
                            "dismiss-project",
                            Icon::Close,
                            "Dismiss",
                            Action::DismissProject,
                            t,
                            cx,
                        )
                        .size(px(24. * t.zoom)),
                    ),
            );
        }
        if let Some(prompt) = &self.prompt {
            has_chips = true;
            let mut form = div()
                .flex()
                .flex_col()
                .gap(px(8. * t.zoom))
                .p(px(10. * t.zoom))
                .rounded(px(if t.glass { 14. } else { 10. } * t.zoom))
                .border_1()
                .border_color(t.hairline)
                .bg(t.bar);
            for name in prompt["arguments"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|a| a["name"].as_str())
            {
                let Some(input) = self.arguments.get(name) else {
                    continue;
                };
                form = form.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4. * t.zoom))
                        .text_size(px(11. * t.zoom))
                        .child(div().text_color(t.text3).child(name.to_string()))
                        .child(input.clone()),
                );
            }
            chips = chips.child(
                form.child(
                    div()
                        .flex()
                        .justify_end()
                        .child({
                            let cancel =
                                self.ghost("cancel-prompt", "Cancel", Action::CancelPrompt, t, cx);
                            let insert = self.primary(
                                "insert-prompt",
                                "Insert in draft",
                                Action::ResolvePrompt,
                                t,
                                cx,
                            );
                            let pieces = vec![
                                controls::piece(ButtonTone::Ghost, false, cancel, t),
                                controls::piece(ButtonTone::Primary, false, insert, t),
                            ];
                            controls::joined("prompt-ways", 6., t, pieces)
                        }),
                ),
            );
        }
        let mut tags = div().flex().flex_wrap().items_center().gap(px(6. * t.zoom));
        let mut has_tags = false;
        if let Some(profile) = s.profile {
            has_tags = true;
            let title = self
                .items
                .iter()
                .find(|i| i["kind"] == "agents" && i["id"] == profile)
                .and_then(|i| i["title"].as_str().or_else(|| i["name"].as_str()))
                .map(str::to_string)
                .unwrap_or_else(|| format!("{profile} (unavailable)"));
            tags = tags.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4. * t.zoom))
                    .h(px(26. * t.zoom))
                    .pl(px(8. * t.zoom))
                    .pr(px(2. * t.zoom))
                    .rounded(px(t.capsule(7.) * t.zoom))
                    .border_1()
                    .border_color(t.hairline)
                    .bg(t.pill)
                    .text_size(px(11.5 * t.zoom))
                    .text_color(t.text2)
                    .child(format!("Profile · {title}"))
                    .child(
                        self.icon_button(
                            "clear-profile",
                            Icon::Close,
                            "Remove profile",
                            Action::ClearProfile,
                            t,
                            cx,
                        )
                        .size(px(20. * t.zoom)),
                    ),
            );
        }
        for (n, r) in attachments.iter().enumerate() {
            let Reference::Image { blob_id, name, .. } = r else {
                continue;
            };
            has_tags = true;
            let preview = self.images.get(blob_id).map(|image| {
                img(image)
                    .size(px(20. * t.zoom))
                    .rounded(px(t.capsule(4.) * t.zoom))
                    .id(format!("image-preview-{n}"))
                    .aria_label(name.clone())
                    .into_any_element()
            });
            tags = tags.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6. * t.zoom))
                    .h(px(28. * t.zoom))
                    .max_w(px(220. * t.zoom))
                    .pl(px(4. * t.zoom))
                    .pr(px(2. * t.zoom))
                    .rounded(px(t.capsule(7.) * t.zoom))
                    .border_1()
                    .border_color(t.hairline)
                    .bg(t.pill)
                    .text_size(px(11.5 * t.zoom))
                    .text_color(t.text2)
                    .child(preview.unwrap_or_else(|| {
                        div()
                            .size(px(20. * t.zoom))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(elements::icon(Icon::Image, 13. * t.zoom, t.text3))
                            .into_any_element()
                    }))
                    .child(div().min_w_0().truncate().child(name.clone()))
                    .child(
                        self.toned(
                            format!("remove-image-{n}"),
                            "",
                            ButtonTone::Ghost,
                            Action::RemoveImage(n),
                            t,
                            cx,
                        )
                        .aria_label(format!("Remove {name}"))
                        .p_0()
                        .size(px(20. * t.zoom))
                        .flex_shrink_0()
                        .cursor_pointer()
                        .when(!t.glass, |d| {
                            d.rounded(px(5. * t.zoom))
                                .bg(transparent_black())
                                .hover(|d| d.bg(t.hover))
                        })
                        .child(elements::icon(
                            Icon::Close,
                            12. * t.zoom,
                            t.text3,
                        )),
                    ),
            );
        }
        if !attachments.is_empty() {
            has_tags = true;
            tags = tags.child(
                self.ghost("retry-images", "Retry previews", Action::RetryImages, t, cx)
                    .h(px(26. * t.zoom))
                    .text_size(px(11. * t.zoom))
                    .text_color(t.text3),
            );
        }
        if has_tags {
            has_chips = true;
            chips = chips.child(tags);
        }
        if has_chips {
            body = body.child(chips);
        }

        let can_send = busy || draft || !attachments.is_empty();
        let attach: Vec<_> = [
            ("choose-image", Icon::Paperclip, "Attach image", Action::ChooseImages),
            ("clipboard-image", Icon::Clipboard, "Paste image", Action::ClipboardImage),
            ("capture", Icon::Monitor, "Attach active screen", Action::Capture),
        ]
        .into_iter()
        .map(|(id, glyph, label, action)| {
            drop(true, self.icon_button(id, glyph, label, action, t, cx))
        })
        .collect();
        let folder = self.ghost("cwd", "", Action::DirectoryMenu, t, cx)
                        .aria_label(
                            s.cwd
                                .as_deref()
                                .map(tezbar_ui_model::terminal::compact_path)
                                .unwrap_or_else(|| "Choose folder".into()),
                        )
                        .aria_expanded(self.directories_open)
                        .min_w_0()
                        .px(px(7. * t.zoom))
                        .gap(px(5. * t.zoom))
                        .text_size(px(11.5 * t.zoom))
                        .text_color(t.text3)
                        .child(elements::icon(Icon::Folder, 13. * t.zoom, t.text3))
                        .child(
                            div().min_w_0().truncate().child(
                                s.cwd
                                    .as_deref()
                                    .map(tezbar_ui_model::terminal::compact_path)
                                    .unwrap_or_else(|| "Choose folder".into()),
                            ),
                        );
        let models = self.ghost("models", "", Action::Models, t, cx)
                        .aria_label(s.model.clone().unwrap_or_else(|| "Choose model".into()))
                        .aria_expanded(self.models_open)
                        .min_w_0()
                        .max_w(px(180. * t.zoom))
                        .px(px(7. * t.zoom))
                        .gap(px(4. * t.zoom))
                        .text_size(px(11.5 * t.zoom))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                // That of a button cuts off what reaches below the line.
                                .line_height(px(17. * t.zoom))
                                .child(s.model.clone().unwrap_or_else(|| "Choose model".into())),
                        )
                        .child(elements::icon(Icon::ChevronDown, 12. * t.zoom, t.text3));
        let mode = self.ghost("permission-mode", "", Action::Modes, t, cx)
                        .aria_label("Agent permission mode")
                        .aria_description(mode_title)
                        .aria_expanded(self.modes_open)
                        .flex_shrink_0()
                        .px(px(7. * t.zoom))
                        .gap(px(4. * t.zoom))
                        .text_size(px(11.5 * t.zoom))
                        .when(
                            matches!(selected_mode, ApprovalMode::Turbo | ApprovalMode::Auto),
                            |d| d.text_color(t.warning),
                        )
                        .child(elements::icon(Icon::Shield, 12. * t.zoom, t.text3))
                        .child(mode_title)
                        .child(elements::icon(Icon::ChevronDown, 12. * t.zoom, t.text3));
        if t.glass {
            let choices = controls::group("choice-liquid", ButtonTone::Ghost, 2., t, vec![models, mode]);
            return self.line(body, has_chips, choices, s.cwd.as_deref(), t, cx);
        }
        body.child(
            div()
                .px(px(14. * t.zoom))
                .pt(px(12. * t.zoom))
                .pb(px(4. * t.zoom))
                .min_h(px(44. * t.zoom))
                .max_h(px(172. * t.zoom))
                .text_size(px(13.5 * t.zoom))
                .child(self.input.clone()),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(2. * t.zoom))
                .px(px(6. * t.zoom))
                .pt(px(2. * t.zoom))
                .pb(px(6. * t.zoom))
                .child(liquid(
                    "attach-liquid",
                    Skin::ghost(t),
                    t.capsule(7.),
                    2.,
                    t.zoom,
                    attach,
                )
                .still(true))
                .child(folder)
                .child(div().flex_1().min_w(px(4. * t.zoom)))
                .when(unsaved, |d| {
                    d.child(
                        self.ghost("save-response", "Retry saving", Action::Save, t, cx)
                            .text_size(px(11.5 * t.zoom))
                            .text_color(t.warning),
                    )
                })
                .child(models)
                .child(mode)
                .child(
                    self.toned(
                        "send",
                        "",
                        if can_send {
                            ButtonTone::Primary
                        } else {
                            ButtonTone::Quiet
                        },
                        if busy { Action::Stop } else { Action::Send },
                        t,
                        cx,
                    )
                    .aria_label(if busy { "Stop agent" } else { "Send message" })
                    .debug_selector(|| "chat-send".into())
                    .ml(px(4. * t.zoom))
                    .p_0()
                    .size(px(30. * t.zoom))
                    .flex_shrink_0()
                    .when(can_send, |d| d.cursor_pointer())
                    .rounded(px(9. * t.zoom))
                    .bg(if can_send { t.text1 } else { t.pill_strong })
                    .when(can_send, |d| d.hover(|d| d.opacity(0.9)))
                    .child(elements::icon(
                        if busy { Icon::Stop } else { Icon::ArrowUp },
                        15. * t.zoom,
                        if can_send { elements::on_primary(t) } else { t.text4 },
                    )),
                ),
        )
        .into_any_element()
    }
    /// The composer on glass: one line, until the message does not fit beside the buttons and gets
    /// rows of its own above them.
    fn line(
        &mut self,
        body: Div,
        chips: bool,
        choices: impl IntoElement,
        cwd: Option<&str>,
        t: Tokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let z = t.zoom;
        let conversation = self.active();
        let busy = conversation.is_some_and(|c| c.busy());
        let unsaved = conversation.is_some_and(|c| c.unsaved());
        let attached = conversation.is_some_and(|c| !c.attachments.is_empty());
        let (content, size) = {
            let input = self.input.read(cx);
            (input.content.clone(), input.options.size)
        };
        let can_send = busy || attached || !content.trim().is_empty();
        let (wide, room) = self.slot.get();
        let tall = chips || wide > room - px(6. * z);
        let (slot, view) = (self.slot.clone(), cx.entity_id());
        let measure = canvas(
            move |bounds, w, cx| {
                // Too long for one line without a look at every character of it.
                let wide = if content.contains('\n') || content.len() > 1000 {
                    Pixels::MAX
                } else {
                    let style = w.text_style();
                    let run = TextRun {
                        len: content.len(),
                        font: style.font(),
                        color: style.color,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    let line = w.text_system().shape_line(content, px(size * z), &[run], None);
                    line.width
                };
                let room = if tall { slot.get().1 } else { bounds.size.width };
                if slot.replace((wide, room)) != (wide, room) {
                    w.defer(cx, move |_, cx| cx.notify(view));
                }
            },
            |_, _, _, _| (),
        );
        let text = div()
            .relative()
            .flex_1()
            .min_w_0()
            .child(measure.absolute().inset_0())
            .child(self.input.clone());
        let plus = self
            .icon_button_sized("add", (ROUND, 18., t.text2), Icon::Plus, "Add", Action::Add, t, cx)
            .debug_selector(|| "chat-add".into())
            .aria_expanded(self.adding);
        let mut start = vec![drop(true, plus)];
        if let Some(cwd) = cwd {
            let name = std::path::Path::new(cwd).file_name();
            let name = name.map_or_else(|| cwd.to_owned(), |name| name.to_string_lossy().into_owned());
            let folder = self
                .ghost("cwd", "", Action::DirectoryMenu, t, cx)
                .debug_selector(|| "chat-folder".into())
                .aria_label(tezbar_ui_model::terminal::compact_path(cwd))
                .aria_expanded(self.directories_open)
                .h(px(ROUND * z))
                .max_w(px(150. * z))
                .text_size(px(11.5 * z))
                .child(elements::icon(Icon::Folder, 13. * z, t.text3))
                .child(div().min_w_0().truncate().line_height(px(17. * z)).child(name));
            start.push(drop(true, folder));
        }
        let start = liquid("attach-liquid", Skin::ghost(t), t.capsule(7.), 2., z, start);
        let tone = if can_send { ButtonTone::Primary } else { ButtonTone::Quiet };
        let action = if busy { Action::Stop } else { Action::Send };
        let send = self
            .toned("send", "", tone, action, t, cx)
            .aria_label(if busy { "Stop agent" } else { "Send message" })
            .debug_selector(|| "chat-send".into())
            .p_0()
            .size(px(ROUND * z))
            .flex_shrink_0()
            .on_hover(cx.listener(|this, there: &bool, _, cx| this.point_at_send(*there, cx)))
            .child(elements::icon(
                if busy { Icon::Stop } else { Icon::ArrowUp },
                16. * z,
                if can_send { rgb(0xffffff).into() } else { t.text4 },
            ));
        let row = div().flex().items_center().gap(px(4. * z)).p(px(INSET * z)).child(start);
        let (above, row) = if tall {
            let above = div().flex().px(px(16. * z)).pt(px(12. * z)).pb(px(2. * z)).child(text);
            (Some(above), row.child(div().flex_1()))
        } else {
            (None, row.child(text.px(px(4. * z))))
        };
        let menus = self.adding || self.modes_open || self.models_open || self.directories_open;
        let keys = (self.send_tip.is_some_and(|shown| shown) && !busy && !menus).then(|| {
            let key = |keys: &'static str, what: &'static str| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(7. * z))
                    .child(controls::keycap(keys, t))
                    .child(what)
            };
            Self::menu("send-keys", "Keys", t)
                .debug_selector(|| "chat-send-keys".into())
                .role(Role::Tooltip)
                .right(px(0.))
                .flex_row()
                .gap(px(14. * z))
                .p(px(9. * z))
                .pr(px(14. * z))
                .whitespace_nowrap()
                .text_size(px(12. * z))
                .text_color(t.text1)
                .child(key("↵", "Send"))
                .child(key(NEW_LINE, "New line"))
        });
        body.children(above)
            .child(
                row.children(self.footer.clone())
                    .when(unsaved, |d| {
                        d.child(
                            self.ghost("save-response", "Retry saving", Action::Save, t, cx)
                                .text_size(px(11.5 * z))
                                .text_color(t.warning),
                        )
                    })
                    .child(choices)
                    .child(send),
            )
            .children(keys)
            .into_any_element()
    }
    /// Like a tooltip, but GPUI paints those after the window has gathered its panes of glass.
    fn point_at_send(&mut self, there: bool, cx: &mut Context<Self>) {
        self.send_tip = there.then_some(false);
        self.send_wait = there.then(|| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(500)).await;
                let _ = this.update(cx, |this, cx| {
                    this.send_tip = this.send_tip.map(|_| true);
                    cx.notify();
                });
            })
        });
        cx.notify();
    }
    fn bound_key(&mut self, key: &str, w: &mut Window, cx: &mut Context<Self>) {
        cx.propagate();
        self.key(
            &KeyDownEvent {
                keystroke: Keystroke {
                    key: key.into(),
                    key_char: None,
                    modifiers: w.modifiers(),
                },
                is_held: false,
                prefer_character_input: false,
            },
            w,
            cx,
        );
    }
    fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if !self.controller.visible || self.disposed || e.is_held {
            return;
        }
        let composing = std::iter::once(&self.input)
            .chain(std::iter::once(&self.filter))
            .chain(std::iter::once(&self.model_filter))
            .chain(self.arguments.values())
            .any(|input| {
                input.focus_handle(cx).is_focused(w) && input.read(cx).marked_range.is_some()
            });
        if composing && matches!(e.keystroke.key.as_str(), "enter" | "escape") {
            return;
        }
        let key = e.keystroke.key.as_str();
        let modifiers = e.keystroke.modifiers;
        if self.delete_pending.is_some() {
            if key == "escape" {
                cx.stop_propagation();
                self.action(Action::CancelDelete, w, cx);
                return;
            }
            if key == "tab" {
                cx.stop_propagation();
                controls::FocusScope::cycle(
                    &[self.cancel_focus.clone(), self.confirm_focus.clone()],
                    modifiers.shift,
                    w,
                    cx,
                );
                return;
            }
            if self.input.focus_handle(cx).is_focused(w) {
                cx.stop_propagation();
                return;
            }
        }
        if key == "escape"
            && self.input.read(cx).marked_range.is_some()
            && self.input.focus_handle(cx).is_focused(w)
        {
            return;
        }
        if self.delete_pending.is_some() {
            return;
        }
        if key == "escape"
            && (self.models_open
                || self.history_open
                || self.modes_open
                || self.directories_open
                || self.adding
                || self.prompt.is_some())
        {
            self.close_menus();
            self.history_open = false;
            self.prompt = None;
            self.arguments.clear();
            self.prompt_generation += 1;
            self.input.focus_handle(cx).focus(w, cx);
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if key == "enter" && !modifiers.shift {
            if let Some(prompt) = &self.prompt {
                let names = prompt["arguments"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|a| a["name"].as_str())
                    .collect::<Vec<_>>();
                if let Some(index) = names.iter().position(|n| {
                    self.arguments.get(*n).is_some_and(|f| {
                        f.focus_handle(cx).is_focused(w) && f.read(cx).marked_range.is_none()
                    })
                }) {
                    cx.stop_propagation();
                    if let Some(next) = names.get(index + 1).and_then(|n| self.arguments.get(*n)) {
                        next.focus_handle(cx).focus(w, cx);
                    } else {
                        self.resolve_prompt(cx);
                    }
                    return;
                }
            }
        }
        if key == "tab"
            && self.active().is_some_and(|c| c.approval.is_some())
            && [
                self.allow_focus.clone(),
                self.deny_focus.clone(),
                self.always_focus.clone(),
            ]
            .iter()
            .any(|f| f.is_focused(w))
        {
            let mut handles = vec![self.allow_focus.clone(), self.deny_focus.clone()];
            if self
                .active()
                .and_then(|c| c.approval.as_ref())
                .is_some_and(|a| a.can_remember != Some(false))
            {
                handles.push(self.always_focus.clone());
            }
            handles.push(self.input.focus_handle(cx));
            controls::FocusScope::cycle(&handles, modifiers.shift, w, cx);
            cx.stop_propagation();
            return;
        }
        if key == "escape" && self.slash_items(cx).is_empty() {
            cx.stop_propagation();
            self.action(Action::Back, w, cx);
            return;
        }
        if (modifiers.platform || modifiers.control) && !composing {
            let action = match key {
                "n" => Some(Action::New),
                "." => Some(Action::Stop),
                "," => Some(Action::Settings),
                _ => None,
            };
            if let Some(action) = action {
                cx.stop_propagation();
                self.action(action, w, cx);
                return;
            }
        }
        if key == "s" && modifiers.shift && (modifiers.platform || modifiers.control) {
            cx.stop_propagation();
            self.action(Action::Capture, w, cx);
            return;
        }
        if !self.input.focus_handle(cx).is_focused(w) {
            return;
        }
        if self.input.read(cx).marked_range.is_some() {
            return;
        }
        if key == "enter" && modifiers.shift {
            cx.stop_propagation();
            self.input.update(cx, |input, cx| {
                input.replace_text_in_range(None, "\n", w, cx)
            });
            return;
        }
        let items = self.slash_items(cx);
        if !items.is_empty() {
            match key {
                "up" | "down" => {
                    self.slash_index = (self.slash_index
                        + if key == "down" { 1 } else { items.len() - 1 })
                        % items.len();
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                "enter" if !modifiers.shift => {
                    cx.stop_propagation();
                    self.action(
                        Action::ChoosePrompt(items[self.slash_index.min(items.len() - 1)]),
                        w,
                        cx,
                    );
                    return;
                }
                "escape" => {
                    self.slash_dismissed = true;
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                _ => {}
            }
        }
        if key == "enter" && !modifiers.shift {
            cx.stop_propagation();
            self.action(Action::Send, w, cx);
        }
    }
}
impl Render for ChatView {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens::tokens(w);
        let mut root = controls::sheet(t)
            .id("native-ai-chat")
            .font_family(tezbar_ui::tokens::font_family(cx, false))
            .relative()
            .track_focus(&self.focus)
            // GPUI resolves TextInput actions before low-level key capture. Intercept only
            // the shared actions whose focused chat meaning differs from ordinary editing.
            .capture_action(cx.listener(|v, _: &tezbar_ui::text_input::Newline, w, cx| {
                v.bound_key("enter", w, cx)
            }))
            .capture_action(
                cx.listener(|v, _: &tezbar_ui::text_input::Up, w, cx| v.bound_key("up", w, cx)),
            )
            .capture_action(
                cx.listener(|v, _: &tezbar_ui::text_input::Down, w, cx| v.bound_key("down", w, cx)),
            )
            .capture_key_down(cx.listener(|v, e, w, cx| v.key(e, w, cx)))
            // The composer and its menus keep the pointer from the sheet, so this is beside them.
            .when(t.glass, |d| {
                d.capture_any_mouse_down(cx.listener(|v, _, _, cx| {
                    v.close_menus();
                    cx.notify();
                }))
            })
            .child(
                controls::header(t)
                    .gap(px(6. * t.zoom))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(13. * t.zoom))
                            .font_weight(FontWeight::MEDIUM)
                            .child(
                                self.active()
                                    .map(|c| {
                                        self.metadata
                                            .get(&c.id)
                                            .map(|m| m.0.clone())
                                            .unwrap_or_else(|| c.title.clone())
                                    })
                                    .unwrap_or_else(|| "Past chats".into()),
                            ),
                    )
                    .child(self.header_buttons(t, cx)),
            );
        if let Some(error) = &self.error {
            root = root.child(
                div().px(px(12. * t.zoom)).pt(px(8. * t.zoom)).child(
                    elements::alert("chat-error", error.clone(), t).child(
                        self.icon_button(
                            "dismiss-error",
                            Icon::Close,
                            "Dismiss",
                            Action::DismissError,
                            t,
                            cx,
                        )
                        .size(px(20. * t.zoom)),
                    ),
                ),
            );
        }
        if self.clear_inflight {
            root = root.child(
                div()
                    .id("chat-clearing")
                    .role(Role::Status)
                    .flex()
                    .items_center()
                    .gap(px(7. * t.zoom))
                    .px(px(16. * t.zoom))
                    .py(px(8. * t.zoom))
                    .text_size(px(12. * t.zoom))
                    .text_color(t.text3)
                    .child(elements::spinner(
                        "chat-clearing-spin",
                        13. * t.zoom,
                        t.text3,
                    ))
                    .child("Clearing conversations…"),
            );
        }
        if self.controller.active.is_none() {
            root = root.child(self.history(t, cx));
        } else {
            let empty = self.projection.is_empty() && !self.active().is_some_and(|c| c.busy());
            let transcript = if empty {
                // AI Elements `ConversationEmptyState` + `Suggestions`.
                div()
                    .id("chat-empty-transcript")
                    .debug_selector(|| "chat-empty-transcript".into())
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(14. * t.zoom))
                    .px(px(24. * t.zoom))
                    .py(px(24. * t.zoom))
                    .child(
                        div()
                            .max_w(px(400. * t.zoom))
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(6. * t.zoom))
                            .text_center()
                            .child(
                                div()
                                    .text_size(px(16. * t.zoom))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("What do you want to check?"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.5 * t.zoom))
                                    .line_height(gpui::relative(1.5))
                                    .text_color(t.text3)
                                    .child("The agent can inspect this computer and use tools to get real answers. Commands that need permission appear here before they run."),
                            ),
                    )
                    .child(
                        controls::wrapping(
                            "suggestions",
                            8.,
                            3,
                            t,
                                [
                                    "What is using the most CPU?",
                                    "Show listening ports",
                                    "Find a file on my computer",
                                ]
                                .into_iter()
                                .enumerate()
                                .map(|(i, text)| {
                                    self.b(
                                        format!("suggestion-{i}"),
                                        text,
                                        Action::Draft(text.into()),
                                        t,
                                        cx,
                                    )
                                    .px(px(14. * t.zoom))
                                    .when(!t.glass, |d| {
                                        d.h(px(30. * t.zoom))
                                            .py_0()
                                            .rounded_full()
                                            .border_color(t.rim)
                                            .bg(elements::surface(t))
                                            .hover(|d| d.bg(t.hover))
                                    })
                                    .font_weight(FontWeight::NORMAL)
                                    .text_color(t.text2)
                                    .cursor_pointer()
                                })
                                .collect(),
                        )
                        .justify_center(),
                    )
                    .child(
                        self.ghost(
                            "configure-provider",
                            "Configure a provider",
                            Action::Settings,
                            t,
                            cx,
                        )
                        .text_size(px(11.5 * t.zoom))
                        .text_color(t.text3),
                    )
                    .into_any_element()
            } else {
                let list = list(
                    self.transcript.clone(),
                    cx.processor(move |v, index, _, cx| v.row(index, t, cx)),
                )
                .flex_1()
                .min_h_0();
                if t.glass {
                    let under = match self.runs_under(t) {
                        true => (self.composer.get() - px(SHORT * t.zoom)).max(px(0.)),
                        false => px(0.),
                    };
                    let gap = tezbar_ui::tokens::GLASS_GAP;
                    let list = list
                        .pt(px(roll::hidden(t) + (gap + 4.) * t.zoom))
                        .when(under > px(0.), |d| d.pb(under + px(10. * t.zoom)));
                    roll::rolled_above(roll::Scroll::Rows(self.transcript.clone()), t, list)
                        .mt(px(-gap * t.zoom))
                        .mb(-under)
                        .into_any_element()
                } else {
                    list.pt(px(4. * t.zoom)).into_any_element()
                }
            };
            root = root
                .child(transcript)
                .child(self.diagnostics_view(t, cx))
                .child(self.approval(t, cx))
                .child(self.composer(t, cx));
        }
        if self.history_open {
            root = root.child(
                div()
                    .id("chat-history-popover")
                    .occlude()
                    .absolute()
                    .right(px(12. * t.zoom))
                    .top(px((t.header_space() + 6.) * t.zoom))
                    .w(px(360. * t.zoom))
                    .h(px(320. * t.zoom))
                    .rounded(px(12. * t.zoom))
                    .border_1()
                    .border_color(t.hairline)
                    .bg(t.popover_solid)
                    .shadow_lg()
                    .map(|d| controls::raised(d, t))
                    .p_0()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .items_center()
                            .h(px(36. * t.zoom))
                            .pl(px(12. * t.zoom))
                            .pr(px(if t.glass { 5. } else { 4. } * t.zoom))
                            .when(t.glass, |d| {
                                d.h(px(38. * t.zoom)).pl(px(16. * t.zoom)).flex_shrink_0()
                            })
                            .border_b_1()
                            .border_color(t.hairline)
                            .child(
                                div()
                                    .text_size(px(12. * t.zoom))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.text2)
                                    .child("Conversations"),
                            )
                            .child(self.icon_button(
                                "close-history",
                                Icon::Close,
                                "Close",
                                Action::History,
                                t,
                                cx,
                            )),
                    )
                    .child(self.history(t, cx)),
            );
        }
        // AI Elements has no dialog; this mirrors shadcn `AlertDialog`.
        if self.delete_pending.is_some() {
            root = root.child(
                div()
                    .id("chat-delete-scrim")
                    .occlude()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .p(px(24. * t.zoom))
                    // A dimmed rectangle would show between the glass capsules.
                    .when(!t.glass, |d| {
                        d.bg(hsla(0., 0., 0., if t.light { 0.18 } else { 0.45 }))
                    })
                    .child(
                        div()
                            .id("chat-delete-confirmation")
                            .role(Role::AlertDialog)
                            .aria_label("Delete conversations?")
                            .w(px(320. * t.zoom))
                            .max_w_full()
                            .rounded(px(14. * t.zoom))
                            .border_1()
                            .border_color(t.rim)
                            .bg(t.popover_solid)
                            .shadow_lg()
                            .map(|d| controls::raised(d, t))
                            .p(px(16. * t.zoom))
                            .flex()
                            .flex_col()
                            .gap(px(6. * t.zoom))
                            .child(
                                div()
                                    .text_size(px(14. * t.zoom))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(if self.clear_pending {
                                        "Delete all saved conversations?"
                                    } else {
                                        "Delete this conversation?"
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(px(12. * t.zoom))
                                    .text_color(t.text3)
                                    .child("This can't be undone."),
                            )
                            .child(
                                div()
                                    .mt(px(10. * t.zoom))
                                    .flex()
                                    .justify_end()
                                    .child({
                                        let cancel = self.outline(
                                            "cancel-delete",
                                            "Cancel",
                                            Action::CancelDelete,
                                            t,
                                            cx,
                                        )
                                        .track_focus(&self.cancel_focus);
                                        let delete = if t.glass {
                                            self.toned(
                                                "confirm-delete",
                                                "Delete",
                                                ButtonTone::Danger,
                                                Action::ConfirmDelete,
                                                t,
                                                cx,
                                            )
                                        } else {
                                            self.primary(
                                                "confirm-delete",
                                                "Delete",
                                                Action::ConfirmDelete,
                                                t,
                                                cx,
                                            )
                                            .bg(t.danger)
                                            .text_color(rgb(0xffffff))
                                        }
                                        .track_focus(&self.confirm_focus);
                                        let pieces = vec![
                                            controls::piece(ButtonTone::Quiet, false, cancel, t),
                                            controls::piece(ButtonTone::Danger, false, delete, t),
                                        ];
                                        controls::joined("delete-ways", 8., t, pieces)
                                    }),
                            ),
                    ),
            );
        }
        if t.glass {
            // The composer is what ends the sheet. Only a list of past chats has none.
            return match self.controller.active {
                Some(_) => root,
                None => root.child(controls::footer(t).pl_0().children(self.footer.clone())),
            };
        }
        let statuses = self.controller.background();
        let mut footer = controls::footer(t)
            .child(div().flex_1().child("AI"))
            .child(div().text_size(px(10. * t.zoom)).text_color(t.text4).child(format!(
                "Attach screen  {ATTACH_SCREEN}    Send  ↵    New line  {NEW_LINE}"
            )));
        // In parent composition the shared footer owns these statuses and routing.
        for status in statuses
            .into_iter()
            .take(if self.footer.is_some() { 0 } else { 8 })
        {
            footer = footer.child(
                self.ghost(
                    format!("background-{}", status.session_id),
                    format!(
                        "{} · {}",
                        self.metadata
                            .get(&status.session_id)
                            .map(|m| m.0.as_str())
                            .unwrap_or("Chat"),
                        status.activity.label()
                    ),
                    Action::Resume(status.session_id),
                    t,
                    cx,
                )
                .h(px(22. * t.zoom))
                .text_size(px(10.5 * t.zoom))
                .when(
                    status.activity == chat::RunActivity::WaitingForApproval,
                    |d| d.text_color(t.warning),
                ),
            );
        }
        if let Some(indicator) = self.footer.clone() {
            footer = footer.child(indicator);
        }
        root.child(footer)
    }
}
