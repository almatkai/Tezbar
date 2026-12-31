use super::*;
use tezbar_ui::{
    controls::{self, ButtonTone},
    roll,
    tokens::{self, Tokens},
};
const COPY: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect width="14" height="14" x="8" y="8" rx="2"/><path d="M4 16a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2"/></svg>"#;
/// The light from above along the upper edge of a glass card.
fn glint(t: Tokens) -> BoxShadow {
    BoxShadow {
        color: white().opacity(if t.light { 0.8 } else { 0.16 }),
        offset: point(px(0.), px(t.zoom)),
        blur_radius: px(t.zoom),
        spread_radius: px(0.),
        inset: true,
    }
}
#[derive(Clone)]
pub(super) struct Row {
    pub id: String,
    pub node: Node,
    pub section: Option<String>,
}
pub(super) fn rows(s: &RuntimeSession) -> Vec<Row> {
    use std::collections::{HashMap, HashSet};
    // Hash lookups: a linear `contains` per row made large lists quadratic.
    let ids: HashSet<String> = s.filtered_ids().into_iter().collect();
    let mut all = vec![];
    s.root.visit(&mut all);
    let indices: HashMap<usize, usize> = all
        .iter()
        .enumerate()
        .map(|(i, n)| (*n as *const Node as usize, i))
        .collect();
    fn walk(
        n: &Node,
        section: Option<String>,
        indices: &HashMap<usize, usize>,
        ids: &HashSet<String>,
        out: &mut Vec<Row>,
    ) {
        let section = if matches!(
            n.kind,
            NodeKind::ListSection
                | NodeKind::GridSection
                | NodeKind::MenuSection
                | NodeKind::MenuSubmenu
        ) {
            Some(
                [
                    n.string("title").unwrap_or(""),
                    n.string("subtitle").unwrap_or(""),
                ]
                .join(" ")
                .trim()
                .to_owned(),
            )
        } else {
            section
        };
        if n.kind.row() {
            let id = n
                .string("id")
                .map(str::to_owned)
                .unwrap_or_else(|| format!("row:{}", indices[&(n as *const Node as usize)]));
            if ids.contains(&id) {
                out.push(Row {
                    id,
                    node: n.clone(),
                    section,
                });
            }
            return;
        }
        for child in &n.children {
            walk(child, section.clone(), indices, ids, out);
        }
    }
    let mut out = vec![];
    walk(&s.root, None, &indices, &ids, &mut out);
    out
}
pub(super) fn item_detail(n: &Node) -> Option<Node> {
    n.children
        .iter()
        .find(|n| n.kind == NodeKind::ListItemDetail)
        .cloned()
        .or_else(|| {
            n.props
                .get("detail")
                .and_then(|v| serde_json::from_value::<Node>(v.clone()).ok())
                .filter(|n| n.kind == NodeKind::ListItemDetail && n.validate().is_ok())
        })
}
pub(super) fn document_id(n: &Node) -> String {
    let text = n.string("markdown").unwrap_or("");
    format!(
        "markdown:{}",
        text.bytes()
            .fold(0u64, |h, b| h.wrapping_mul(31).wrapping_add(b as u64))
    )
}
pub(super) fn documents(root: &Node) -> BTreeMap<String, String> {
    let mut nodes = vec![];
    root.visit(&mut nodes);
    let mut out = BTreeMap::new();
    for node in nodes {
        if let Some(text) = node.string("markdown") {
            out.insert(document_id(node), text.to_owned());
        }
        if let Some(detail) = item_detail(node) {
            if let Some(text) = detail.string("markdown") {
                out.insert(document_id(&detail), text.to_owned());
            }
        }
    }
    out
}

fn scalar(v: &Value) -> String {
    match v {
        Value::String(v) => v.clone(),
        Value::Number(_) | Value::Bool(_) => v.to_string(),
        Value::Array(v) => v.iter().map(scalar).collect::<Vec<_>>().join(", "),
        _ => v
            .get("text")
            .or_else(|| v.get("value"))
            .map(scalar)
            .unwrap_or_default(),
    }
}
fn source(v: &Value, light: bool) -> Option<String> {
    v.as_str()
        .map(|raw| {
            if raw.chars().next().is_some_and(char::is_uppercase)
                && raw.chars().all(char::is_alphanumeric)
            {
                format!("raycast-{raw}")
            } else {
                raw.to_owned()
            }
        })
        .or_else(|| v.get("source").and_then(|v| source(v, light)))
        .or_else(|| {
            v.get(if light { "light" } else { "dark" })
                .or_else(|| v.get(if light { "dark" } else { "light" }))
                .and_then(|v| v.as_str())
                .map(str::to_owned)
        })
}
pub(super) fn node_images(
    n: &Node,
    id: &str,
    light: bool,
) -> Vec<(String, String, tezbar_ui_model::extensions::images::Variant)> {
    use tezbar_ui_model::extensions::images::Variant;
    let mut out = vec![];
    for (field, variant) in [("icon", Variant::Icon), ("content", Variant::Artwork)] {
        if let Some(v) = n.props.get(field) {
            let v = if field == "content" {
                v.get("value").unwrap_or(v)
            } else {
                v
            };
            if let Some(raw) = source(v, light) {
                out.push((format!("{id}:{field}"), raw, variant));
            }
        }
    }
    out
}
pub(super) fn shows_search(n: &Node) -> bool {
    fn has_rows(n: &Node) -> bool {
        n.kind.row() || n.children.iter().any(has_rows)
    }
    n.kind == NodeKind::Grid
        || n.kind == NodeKind::List
            && (n.props.contains_key("searchBarPlaceholder")
                || n.props.contains_key("searchText")
                || n.props.contains_key("searchBarAccessory")
                || n.props.get("__hasServerSearch") == Some(&Value::Bool(true))
                || has_rows(n)
                || n.string("navigationTitle").is_none())
}
pub(super) fn field_id(n: &Node, index: usize) -> String {
    n.string("id")
        .filter(|id| !id.trim().is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| {
            format!(
                "{}:{index}",
                serde_json::to_value(n.kind).unwrap().as_str().unwrap()
            )
        })
}

pub(super) fn form_label<'a>(n: &'a Node, id: &'a str) -> &'a str {
    n.string("title").unwrap_or_else(|| {
        if matches!(n.kind, NodeKind::Description | NodeKind::FormSeparator) { "" } else { id }
    })
}

pub(super) fn selected_option_title<'a>(options: &[&'a Node], value: &Value) -> Option<&'a str> {
    options.iter().find(|n| matches!(n.kind, NodeKind::DropdownItem | NodeKind::TagPickerItem)
        && n.props.get("value") == Some(value)).and_then(|n| n.string("title"))
}

impl RuntimeView {
    fn button(
        &self,
        id: String,
        label: String,
        event: UiEvent,
        t: Tokens,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.toned(id, label, ButtonTone::Quiet, event, t, cx)
    }
    fn toned(
        &self,
        id: String,
        label: String,
        tone: ButtonTone,
        event: UiEvent,
        t: Tokens,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let owner = cx.entity().downgrade();
        controls::action_button(id, label, tone, false, t, move |w, cx| {
            let _ = owner.update(cx, |v, cx| v.event(event.clone(), w, cx));
        })
    }
    fn plain(
        &self,
        id: String,
        label: String,
        event: UiEvent,
        t: Tokens,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let owner = cx.entity().downgrade();
        controls::plain_action(id, label, false, t, move |w, cx| {
            let _ = owner.update(cx, |v, cx| v.event(event.clone(), w, cx));
        })
    }
    /// A line of a menu; off glass it looks like any other button here.
    fn line(
        &self,
        id: String,
        label: String,
        event: UiEvent,
        chosen: bool,
        t: Tokens,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        if !t.glass {
            return self
                .button(id, label, event, t, cx)
                .when(chosen, |d| d.bg(t.selected));
        }
        self.plain(id.clone(), label, event, t, cx)
            .w_full()
            .h(px(30. * t.zoom))
            .flex_shrink_0()
            .px(px(12. * t.zoom))
            .py_0()
            .justify_start()
            .rounded(px(t.capsule(0.)))
            .map(|d| tezbar_ui::plate::line(d, id, chosen, t.capsule(0.), t))
    }
    fn text_field(&self, id: &str) -> AnyElement {
        self.fields
            .get(id)
            .map(|e| {
                div()
                    .min_h(px(32.))
                    .child(e.input.clone())
                    .into_any_element()
            })
            .unwrap_or_else(|| div().child("Field unavailable").into_any_element())
    }
    fn image(&self, key: &str, raw: Option<&Value>, t: Tokens, size: f32) -> AnyElement {
        if let Some(image) = self.image_state.get(key) {
            return img(image)
                .size(px(size * t.zoom))
                .object_fit(ObjectFit::Contain)
                .into_any_element();
        }
        let tint = raw
            .and_then(|v| v.get("tintColor"))
            .and_then(Value::as_str)
            .and_then(|v| {
                parse_color(v).or_else(|| match v.to_lowercase().as_str() {
                    "red" => Some(t.danger),
                    "green" => Some(t.success),
                    "yellow" | "orange" => Some(t.warning),
                    "primarytext" => Some(t.text1),
                    "secondarytext" => Some(t.text3),
                    _ => None,
                })
            })
            .unwrap_or(t.text3);
        let raw = raw.and_then(|v| source(v, t.light)).unwrap_or_default();
        // Built-ins/glyphs remain native text; paths and URLs are never echoed.
        let glyph = if raw.chars().count() <= 4 && !raw.is_ascii() {
            raw.clone()
        } else if raw.starts_with("raycast-")
            || raw.starts_with("tezbar-")
            || raw.chars().next().is_some_and(char::is_uppercase)
                && raw.chars().all(char::is_alphanumeric)
        {
            match raw.rsplit('-').next().unwrap_or("").to_lowercase().as_str() {
                "checkmark" => "✓",
                "star" => "☆",
                "folder" => "▱",
                "plus" => "+",
                "arrowright" => "→",
                "arrowleft" => "←",
                "arrowup" => "↑",
                "arrowdown" => "↓",
                "magnifyingglass" => "⌕",
                "document" | "textdocument" => "▤",
                "trash" => "⌫",
                "gear" => "⚙",
                "heart" => "♡",
                "link" => "↗",
                "globe" => "◎",
                "calendar" => "▦",
                "clock" => "◷",
                "person" => "♙",
                "warning" | "exclamationmark" => "!",
                "code" => "‹›",
                "terminal" => ">_",
                "clipboard" => "▣",
                "download" => "⇩",
                "upload" => "⇧",
                "xmark" => "×",
                "minus" => "−",
                "circle" => "○",
                "square" => "□",
                _ => "",
            }
            .to_owned()
        } else {
            "◇".into()
        };
        let label = if raw.starts_with("raycast-") || raw.starts_with("tezbar-") {
            format!(
                "{} icon",
                raw.split_once('-').map_or(raw.as_str(), |(_, name)| name)
            )
        } else {
            "Extension image".into()
        };
        let glyph = if glyph.is_empty() {
            let name = raw.rsplit('-').next().unwrap_or("");
            let capitals = name
                .chars()
                .filter(|c| c.is_uppercase())
                .take(2)
                .collect::<String>();
            if capitals.is_empty() {
                name.chars().take(2).collect()
            } else {
                capitals
            }
        } else {
            glyph
        };
        div()
            .id(format!("extension-image-{key}"))
            .role(Role::Image)
            .aria_label(label)
            .size(px(size * t.zoom))
            .text_color(tint)
            .child(glyph)
            .into_any_element()
    }
    /// One click selects; a double click, or Enter on a row reached with Tab, opens it.
    /// Focus goes back to the search field: left on the row, Enter would only select it again.
    fn row_clicked(
        &mut self,
        id: String,
        e: &ClickEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.event(UiEvent::Select(id), w, cx);
        self.focus_content(w, cx);
        if e.is_keyboard() || e.click_count() == 2 {
            self.event(UiEvent::Primary, w, cx);
        }
    }
    fn row_view(&self, index: usize, t: Tokens, cx: &mut Context<Self>) -> AnyElement {
        let row = &self.rows[index];
        let selected = self.session.as_ref().and_then(|s| s.selection.as_ref()) == Some(&row.id);
        let id = row.id.clone();
        let owner = cx.entity().downgrade();
        let mut d = div()
            .id(format!("extension-row-{id}"))
            .debug_selector({
                let id = id.clone();
                move || format!("extension-row-{id}")
            })
            .role(Role::ListBoxOption)
            .aria_selected(selected)
            .aria_position_in_set(index + 1)
            .aria_size_of_set(self.rows.len())
            .tab_index(0)
            .w_full()
            .h(px(tokens::ROW * t.zoom))
            .px(px(10.))
            .when(t.glass, |d| d.text_size(px(13. * t.zoom)))
            .rounded(px(if t.glass { tokens::GLASS_ROW_RADIUS } else { tokens::ROW_RADIUS }))
            .map(|d| tezbar_ui::glass::highlight(d, selected, row.id.clone(), t))
            .when(t.glass && !selected, |d| d.hover(|d| d.bg(t.hover)))
            .flex()
            .items_center()
            .gap(px(8.))
            .on_click(move |e, w, cx| {
                let _ = owner.update(cx, |v, cx| v.row_clicked(id.clone(), e, w, cx));
            });
        d = d
            .child(self.image(
                &format!("{}:icon", row.id),
                row.node.props.get("icon"),
                t,
                20.,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(row.node.string("title").unwrap_or("Untitled").to_owned()),
            )
            .child(
                div()
                    .text_color(t.text3)
                    .child(row.node.string("subtitle").unwrap_or("").to_owned()),
            );
        for accessory in row
            .node
            .props
            .get("accessories")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let label = accessory
                .get("text")
                .or_else(|| accessory.get("tag"))
                .map(scalar)
                .or_else(|| {
                    accessory.get("date").and_then(Value::as_str).map(|raw| {
                        use tezbar_core::instant::transform::PresentationFormatter;
                        tezbar_core::instant::transform::parse_timestamp_data(raw, 0)
                            .map(|stamp| {
                                super::super::command_bar::locale::NativeLocale
                                    .local_timestamp(stamp.ms)
                            })
                            .unwrap_or_else(|_| raw.to_owned())
                    })
                })
                .unwrap_or_default();
            d = d.child(div().text_color(t.text3).child(label));
        }
        d.into_any_element()
    }
    /// What the list shows, line by line: a row, or the title of the section that starts there.
    /// All lines of a uniform list are equally high, so a title cannot be part of a row.
    pub(super) fn lines(&self) -> Vec<Result<usize, String>> {
        let mut lines = Vec::with_capacity(self.rows.len());
        for (i, row) in self.rows.iter().enumerate() {
            if i == 0 || self.rows[i - 1].section != row.section {
                if let Some(title) = row.section.as_ref().filter(|title| !title.is_empty()) {
                    lines.push(Err(title.clone()));
                }
            }
            lines.push(Ok(i));
        }
        lines
    }
    /// The rows among `count` lines from line `top` on.
    pub(super) fn rows_among(&self, top: usize, count: usize) -> std::ops::Range<usize> {
        let lines = self.lines();
        let mut rows = lines.iter().skip(top).take(count).flatten().copied();
        let start = rows.next().unwrap_or(self.rows.len());
        let last = rows.last().unwrap_or(start);
        start..(last + 1).min(self.rows.len())
    }
    fn section_line(title: String, t: Tokens) -> AnyElement {
        div()
            .h(px(tokens::ROW * t.zoom))
            .px(px(10.))
            .pb(px(5. * t.zoom))
            .flex()
            .items_end()
            .text_size(px(11. * t.zoom))
            .text_color(t.text3)
            .child(title)
            .into_any_element()
    }
    fn grid_row(
        &self,
        range: std::ops::Range<usize>,
        t: Tokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let start = range.start;
        let rows = &self.rows[range];
        let mut d = div().flex().gap(px(12. * t.zoom)).h(px(156. * t.zoom));
        for row in rows {
            let id = row.id.clone();
            let owner = cx.entity().downgrade();
            let selected = self.session.as_ref().and_then(|s| s.selection.as_ref()) == Some(&id);
            let mut tile = div()
                .id(format!("extension-grid-{id}"))
                .role(Role::ListBoxOption)
                .aria_selected(selected)
                .tab_index(0)
                .flex_1()
                .h_full()
                .p(px(12. * t.zoom))
                .rounded(px(t.card(10.) * t.zoom))
                .when(!t.glass, |d| d.border_1().border_color(t.hairline))
                .map(|d| tezbar_ui::glass::highlight(d, selected, id.clone(), t))
                .when(t.glass && !selected, |d| d.hover(|d| d.bg(t.hover)))
                .on_click(move |e, w, cx| {
                    let _ = owner.update(cx, |v, cx| v.row_clicked(id.clone(), e, w, cx));
                });
            if let Some(color) = row
                .node
                .props
                .get("content")
                .and_then(tezbar_ui_model::extensions::runtime::color_from_grid_content)
                .and_then(parse_color)
            {
                tile = tile.child(div().h(px(92. * t.zoom)).w_full().bg(color));
            } else {
                tile = tile.child(self.image(
                    &format!("{}:content", row.id),
                    row.node.props.get("content"),
                    t,
                    92.,
                ));
            }
            d = d.child(
                tile.child(
                    div()
                        .text_size(px(12.))
                        .child(row.node.string("title").unwrap_or("").to_owned()),
                )
                .child(
                    div()
                        .text_color(t.text3)
                        .text_size(px(11.))
                        .child(row.node.string("subtitle").unwrap_or("").to_owned()),
                ),
            );
        }
        let heading = rows
            .first()
            .filter(|row| start == 0 || self.rows[start - 1].section != row.section)
            .and_then(|r| r.section.clone());
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(18. * t.zoom))
                    .text_color(t.text3)
                    .text_size(px(11.))
                    .child(heading.unwrap_or_default()),
            )
            .child(d)
            .into_any_element()
    }
    fn metadata(&self, n: &Node, t: Tokens, cx: &mut Context<Self>) -> AnyElement {
        let mut d = div()
            .flex()
            .flex_col()
            .gap(px(if t.glass { 12. } else { 8. }))
            .when(t.glass, |d| d.text_size(px(13. * t.zoom)));
        // On glass every kind of entry has the same small caption.
        let caption = |label: String| {
            div()
                .when(t.glass, |d| {
                    d.w_full()
                        .pb(px(3. * t.zoom))
                        .text_color(t.text3)
                        .text_size(px(11. * t.zoom))
                })
                .child(label)
        };
        for (i, n) in n.children.iter().enumerate() {
            let label = n
                .string("title")
                .or_else(|| n.string("label"))
                .unwrap_or("")
                .to_owned();
            let row = match n.kind {
                NodeKind::MetadataSeparator | NodeKind::ItemMetadataSeparator => {
                    div().h(px(1.)).bg(t.hairline).into_any_element()
                }
                NodeKind::MetadataLink | NodeKind::ItemMetadataLink => {
                    let text = n
                        .string("text")
                        .or_else(|| n.string("title"))
                        .unwrap_or("Open link")
                        .to_owned();
                    // The button is as wide as its text, which must not leave the panel.
                    let shown = match text.char_indices().nth(35) {
                        Some((end, _)) if t.glass => format!("{}…", &text[..end]),
                        _ => text.clone(),
                    };
                    let link = self
                        .button(
                            format!("metadata-{i}-{label}"),
                            shown,
                            UiEvent::Link(n.string("target").unwrap_or("").into()),
                            t,
                            cx,
                        )
                        .aria_label(text);
                    div()
                        .child(caption(label))
                        .child(controls::hugging(link, t))
                        .into_any_element()
                }
                NodeKind::MetadataTags | NodeKind::ItemMetadataTags => {
                    let mut tags = div().flex().flex_wrap().gap(px(5.)).child(caption(label));
                    if t.glass {
                        tags = tags.gap_y(px(2. * t.zoom));
                    }
                    for tag in &n.children {
                        tags = tags.child(
                            div()
                                .text_color(t.text2)
                                .when(t.glass, |d| {
                                    d.h(px(20. * t.zoom))
                                        .px(px(8. * t.zoom))
                                        .flex()
                                        .items_center()
                                        .rounded(px(10. * t.zoom))
                                        .bg(t.pill)
                                        .text_size(px(11. * t.zoom))
                                })
                                .child(tag.string("text").unwrap_or("").to_owned()),
                        );
                    }
                    tags.into_any_element()
                }
                _ => div()
                    .child(div().text_color(t.text3).text_size(px(11.)).child(label))
                    .child(
                        n.props
                            .get("text")
                            .or_else(|| n.props.get("value"))
                            .map(scalar)
                            .unwrap_or_default(),
                    )
                    .into_any_element(),
            };
            d = d.child(row);
        }
        d.into_any_element()
    }
    fn detail(&self, n: &Node, t: Tokens, cx: &mut Context<Self>) -> AnyElement {
        if color_wheel::legacy(n) {
            let mut formats = div()
                .flex()
                .flex_col()
                .w(relative(0.45))
                .max_w(px(320. * t.zoom))
                .min_w_0()
                .rounded(px(t.card(tokens::ROW_RADIUS)))
                .border_1()
                .border_color(t.hairline)
                .bg(t.bar)
                .overflow_hidden()
                .child(
                    div()
                        .border_b_1()
                        .border_color(t.hairline)
                        .px(px(16.))
                        .py(px(12.))
                        .text_size(px(13.))
                        .child("Color Formats"),
                );
            for row in self.color_formats() {
                let owner = cx.entity().downgrade();
                let key = row.key;
                formats = formats.child(
                    controls::plain_action(
                        format!("color-format-{key}"),
                        "",
                        false,
                        t,
                        move |_, cx| {
                            let _ = owner.update(cx, |v, cx| v.copy_color_format(key, cx));
                        },
                    )
                    .aria_label(format!("Copy {}", row.title))
                    .when(t.glass, |d| d.rounded(px(12.)).hover(|d| d.bg(t.hover)))
                    .px(px(12.))
                    .py(px(10.))
                    .w_full()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_start()
                            .gap(px(4.))
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(t.text4)
                                    .child(row.title),
                            )
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .font_family(tezbar_ui::tokens::mono_family())
                                    .child(row.value),
                            ),
                    ),
                );
            }
            return div()
                .flex()
                .gap(px(16.))
                .p(px(16.))
                .h(px(420. * t.zoom))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .rounded(px(t.card(tokens::ROW_RADIUS)))
                        .border_1()
                        .border_color(t.hairline)
                        .bg(t.bar)
                        .flex()
                        .items_center()
                        .justify_center()
                        .p(px(24.))
                        .child(self.wheel(240., t, cx)),
                )
                .child(formats)
                .into_any_element();
        }
        let mut body = div().flex().flex_col().gap(px(12.)).flex_1().min_w_0();
        if let Some(doc) = self.documents.get(&document_id(n)) {
            body = body.child(doc.view.clone());
        }
        let mut d = div().flex().gap(px(16.)).p(px(16.)).child(body);
        if let Some(metadata) = n.metadata.as_deref().or_else(|| {
            n.children
                .iter()
                .find(|n| matches!(n.kind, NodeKind::Metadata | NodeKind::ItemMetadata))
        }) {
            d = d.child(
                div()
                    .w(px(280. * t.zoom))
                    .border_l_1()
                    .border_color(t.hairline)
                    .pl(px(16. * t.zoom))
                    .child(self.metadata(metadata, t, cx)),
            );
        }
        d.into_any_element()
    }
    /// `compact`: a narrower label column and tighter rows, for the card beside the
    /// colour wheel.
    fn field(
        &self,
        n: &Node,
        id: String,
        compact: bool,
        t: Tokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if n.kind == NodeKind::FormSeparator {
            return div().w_full().my(px(8. * t.zoom)).h(px(1.)).bg(t.hairline).into_any_element();
        }
        let title = form_label(n, &id).to_owned();
        let value = self
            .session
            .as_ref()
            .and_then(|s| s.form.values().get(&id))
            .cloned()
            .unwrap_or(Value::Null);
        let control = match n.kind {
            NodeKind::Checkbox => {
                let owner = cx.entity().downgrade();
                let field = id.clone();
                controls::checkbox(
                    format!("field-{id}"),
                    n.string("label").unwrap_or(&title).to_owned(),
                    value == true,
                    t,
                )
                .on_click(move |_, w, cx| {
                    let _ = owner.update(cx, |v, cx| {
                        v.event(
                            UiEvent::ChangeField {
                                id: field.clone(),
                                value: json!(value != true),
                            },
                            w,
                            cx,
                        )
                    });
                })
                .into_any_element()
            }
            NodeKind::FilePicker => div()
                .child(
                    value
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(scalar)
                        .collect::<Vec<_>>()
                        .join(", "),
                )
                .child(self.button(
                    format!("field-{id}"),
                    "Choose files…".into(),
                    UiEvent::PickFiles(id.clone()),
                    t,
                    cx,
                ))
                .into_any_element(),
            NodeKind::Dropdown | NodeKind::TagPicker => {
                let data = n
                    .props
                    .get("data")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v.as_object())
                    .map(|props| Node {
                        kind: if n.kind == NodeKind::TagPicker {
                            NodeKind::TagPickerItem
                        } else {
                            NodeKind::DropdownItem
                        },
                        props: props.clone(),
                        children: vec![],
                        metadata: None,
                    })
                    .collect::<Vec<_>>();
                let mut options = vec![];
                n.visit(&mut options);
                options.extend(data.iter());
                let open = self.field_picker.as_deref() == Some(&id);
                let title = if n.kind == NodeKind::TagPicker {
                    value
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", ")
                } else {
                    selected_option_title(&options, &value)
                        .or(value.as_str())
                        .unwrap_or("Choose…")
                        .to_owned()
                };
                let owner = cx.entity().downgrade();
                let field = id.clone();
                let trigger = controls::action_button(
                    format!("field-picker-{id}"),
                    format!("{title}  ⌄"),
                    ButtonTone::Quiet,
                    false,
                    t,
                    move |_, cx| {
                        let _ = owner.update(cx, |v, cx| {
                            v.field_picker = if v.field_picker.as_deref() == Some(&field) {
                                None
                            } else {
                                Some(field.clone())
                            };
                            cx.notify();
                        });
                    },
                )
                .aria_expanded(open)
                .aria_label(n.string("title").unwrap_or(&id).to_owned());
                let mut d = div()
                    .relative()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(trigger);
                let mut choices = div()
                    .id(format!("field-options-{id}"))
                    .flex()
                    .flex_col()
                    .gap(px(if t.glass { 1. } else { 4. }))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(t.hairline)
                    .bg(t.popover_solid)
                    .p(px(6.));
                choices = controls::raised(choices, t);
                for (i, option) in options.iter().enumerate() {
                    if matches!(option.kind, NodeKind::DropdownSection) {
                        choices = choices.child(
                            div()
                                .text_color(t.text3)
                                .child(option.string("title").unwrap_or("").to_owned()),
                        );
                    }
                    if !matches!(
                        option.kind,
                        NodeKind::DropdownItem | NodeKind::TagPickerItem
                    ) {
                        continue;
                    }
                    let v = option
                        .string("value")
                        .or_else(|| option.string("title"))
                        .unwrap_or("")
                        .to_owned();
                    let selected = if n.kind == NodeKind::TagPicker {
                        value.as_array().is_some_and(|a| a.contains(&json!(v)))
                    } else {
                        value == json!(v)
                    };
                    let next = if n.kind == NodeKind::TagPicker {
                        let mut a = value.as_array().cloned().unwrap_or_default();
                        if selected {
                            a.retain(|x| x != &json!(v));
                        } else {
                            a.push(json!(v));
                        }
                        json!(a)
                    } else {
                        json!(v)
                    };
                    choices = choices.child(self.line(
                        format!("option-{id}-{i}"),
                        format!(
                            "{}{}",
                            if selected { "✓ " } else { "" },
                            option.string("title").unwrap_or(&v)
                        ),
                        UiEvent::ChangeField {
                            id: id.clone(),
                            value: next,
                        },
                        false,
                        t,
                        cx,
                    ));
                }
                if open {
                    d = d.child(choices);
                }
                d.into_any_element()
            }
            NodeKind::Description => div()
                .text_color(t.text2)
                .child(n.string("text").unwrap_or("").to_owned())
                .into_any_element(),
            NodeKind::FormSeparator => div().h(px(1.)).bg(t.hairline).into_any_element(),
            _ => self.text_field(&id),
        };
        div()
            .flex()
            .items_start()
            .gap(px(if compact { 12. } else { 20. } * t.zoom))
            .py(px(if compact { 3. } else { 8. } * t.zoom))
            .child(
                div()
                    .w(px(if compact { 104. } else { 132. } * t.zoom))
                    .flex_shrink_0()
                    .py(px(8.))
                    .text_size(px(12.))
                    .text_color(t.text3)
                    .child(title),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(control)
                    .when(n.string("error").is_some(), |d| {
                        d.child(
                            div()
                                .id(format!("field-error-{id}"))
                                .role(Role::Alert)
                                .text_size(px(11.))
                                .text_color(t.danger)
                                .child(n.string("error").unwrap_or("").to_owned()),
                        )
                    }),
            )
            .into_any_element()
    }
    fn menu(&self, n: &Node, t: Tokens, cx: &mut Context<Self>) -> AnyElement {
        let mut d = div().flex().flex_col().gap(px(6.)).p(px(8.));
        for (i, child) in n.children.iter().enumerate() {
            d = d.child(match child.kind {
                NodeKind::MenuSeparator => div().h(px(1.)).bg(t.hairline).into_any_element(),
                NodeKind::MenuSection | NodeKind::MenuSubmenu => div()
                    .child(
                        div()
                            .text_color(t.text3)
                            .child(child.string("title").unwrap_or("").to_owned()),
                    )
                    .child(self.menu(child, t, cx))
                    .into_any_element(),
                NodeKind::MenuItem => {
                    let id = child
                        .props
                        .get("actionIds")
                        .and_then(Value::as_array)
                        .and_then(|v| v.first())
                        .and_then(Value::as_str)
                        .or_else(|| child.string("actionId"));
                    if let Some(id) = id {
                        self.button(
                            format!("menu-item-{i}-{id}"),
                            child.string("title").unwrap_or("Item").into(),
                            UiEvent::Menu(id.into()),
                            t,
                            cx,
                        )
                        .into_any_element()
                    } else {
                        div()
                            .text_color(t.text3)
                            .child(child.string("title").unwrap_or("").to_owned())
                            .into_any_element()
                    }
                }
                _ => div().into_any_element(),
            });
        }
        d.into_any_element()
    }
    /// A form that only asks for a password: a lock, what is locked, the field and the button.
    fn lock(&self, nodes: &[&Node], t: Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        const LOCK: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect width="16" height="11" x="4" y="10.5" rx="2.5"/><path d="M8 10.5V7a4 4 0 0 1 8 0v3.5M12 15v2.5"/></svg>"#;
        const EYE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7S2 12 2 12Z"/><circle cx="12" cy="12" r="3"/></svg>"#;
        const EYE_OFF: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7S2 12 2 12Z"/><circle cx="12" cy="12" r="3"/><path d="M4 3l16 18"/></svg>"#;
        let mut fields = nodes.iter().filter(|n| n.kind.field());
        let field = fields.next().filter(|n| n.kind == NodeKind::PasswordField)?;
        if !t.glass || fields.next().is_some() {
            return None;
        }
        let id = field_id(field, 0);
        let error = field.string("error").filter(|error| !error.is_empty());
        let mut texts = nodes
            .iter()
            .filter(|n| n.kind == NodeKind::Description)
            .filter_map(|n| n.string("text"));
        // "am.rar is locked. Enter its password to continue." is a title and what to do.
        let first = texts.next().or(field.string("title")).unwrap_or("Password");
        let (title, rest) = match first.rsplit_once(". ") {
            Some((title, rest)) => (title, Some(rest)),
            None => (first.trim_end_matches('.'), None),
        };
        let color: Hsla = if error.is_some() { t.danger } else { t.accent_strong };
        let this = (self.session.as_ref()?.key.clone(), id.clone());
        let shown = self.password_shown.as_ref() == Some(&this);
        let owner = cx.entity().downgrade();
        let (eye, submit) = (cx.entity().downgrade(), self.active_actions(cx).first().map(|a| a.title.clone()));
        let hint = |text: String| {
            div()
                .text_center()
                .text_size(px(12.5 * t.zoom))
                .line_height(px(18. * t.zoom))
                .text_color(t.text3)
                .child(text)
        };
        Some(
            div()
                .debug_selector(|| "extension-lock".into())
                .w_full()
                .max_w(px(400. * t.zoom))
                .mx_auto()
                .px(px(16. * t.zoom))
                .pt(px(72. * t.zoom))
                .pb(px(24. * t.zoom))
                .flex()
                .flex_col()
                .items_center()
                .child(
                    div()
                        .size(px(64. * t.zoom))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .border_1()
                        .border_color(white().opacity(if t.light { 0.8 } else { 0.18 }))
                        .bg(linear_gradient(
                            180.,
                            linear_color_stop(color.opacity(if t.light { 0.26 } else { 0.55 }), 0.),
                            linear_color_stop(color.opacity(if t.light { 0.12 } else { 0.25 }), 1.),
                        ))
                        .shadow(vec![
                            BoxShadow {
                                color: color.opacity(if t.light { 0.22 } else { 0.35 }),
                                offset: point(px(0.), px(0.)),
                                blur_radius: px(26. * t.zoom),
                                spread_radius: px(0.),
                                inset: false,
                            },
                            glint(t),
                        ])
                        .child(
                            svg()
                                .data(LOCK)
                                .size(px(28. * t.zoom))
                                .text_color(if t.light { color } else { white() }),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .mt(px(16. * t.zoom))
                        .mb(px(4. * t.zoom))
                        .text_center()
                        .text_size(px(17. * t.zoom))
                        .line_height(px(23. * t.zoom))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.text1)
                        .child(title.to_owned()),
                )
                .children(rest.into_iter().chain(texts).map(|text| hint(text.to_owned())))
                .child(
                    div()
                        .w_full()
                        .mt(px(20. * t.zoom))
                        .flex()
                        .items_center()
                        .gap(px(8. * t.zoom))
                        .child(
                            div()
                                .relative()
                                .flex_1()
                                .min_w_0()
                                .child(self.text_field(&id))
                                .child(
                                    controls::plain_action(
                                        "show-password",
                                        "",
                                        false,
                                        t,
                                        move |w, cx| {
                                            let _ = eye.update(cx, |v, cx| {
                                                v.password_shown = (!shown).then(|| this.clone());
                                                v.prepare(w, cx);
                                                cx.notify();
                                            });
                                        },
                                    )
                                    .debug_selector(|| "show-password".into())
                                    .aria_label(if shown { "Hide password" } else { "Show password" })
                                    .absolute()
                                    .right(px(4. * t.zoom))
                                    .top(px(4. * t.zoom))
                                    .size(px(24. * t.zoom))
                                    .p_0()
                                    .rounded_full()
                                    .cursor_pointer()
                                    .hover(move |d| d.bg(t.hover))
                                    .child(
                                        svg()
                                            .data(if shown { EYE_OFF } else { EYE })
                                            .size(px(15. * t.zoom))
                                            .text_color(t.text3),
                                    ),
                                ),
                        )
                        .child(
                            controls::action_button(
                                "submit-form",
                                submit.unwrap_or_else(|| "Submit".into()),
                                ButtonTone::Primary,
                                false,
                                t,
                                move |w, cx| {
                                    let _ = owner
                                        .update(cx, |v, cx| v.event(UiEvent::Primary, w, cx));
                                },
                            )
                            .flex_shrink_0()
                            .h(px(32. * t.zoom))
                            .px(px(18. * t.zoom)),
                        ),
                )
                .when_some(error.map(str::to_owned), |d, error| {
                    d.child(
                        div()
                            .id(format!("field-error-{id}"))
                            .role(Role::Alert)
                            .w_full()
                            .mt(px(8. * t.zoom))
                            .pl(px(13. * t.zoom))
                            .text_size(px(12. * t.zoom))
                            .text_color(t.danger)
                            .child(error),
                    )
                })
                .into_any_element(),
        )
    }
    fn form(&self, n: &Node, t: Tokens, cx: &mut Context<Self>) -> AnyElement {
        let mut nodes = vec![];
        n.visit(&mut nodes);
        if let Some(lock) = self.lock(&nodes, t, cx) {
            return lock;
        }
        let mut d = div()
            .w_full()
            .max_w(px(704. * t.zoom))
            .mx_auto()
            .px(px(32. * t.zoom))
            .py(px(20. * t.zoom))
            .flex()
            .flex_col();
        let wheel = n.props.get("nativeColorWheel");
        let bars = t.glass && self.has_bars();
        let mut fields = vec![];
        if bars {
            fields.extend((0..4).map(|index| self.bar_row(index, t, cx)));
        }
        let mut field_index = 0;
        for n in nodes {
            let id = field_id(n, field_index);
            if n.kind.field() {
                field_index += 1;
            }
            // On glass these are the bars beside the wheel.
            if bars && color_wheel::FIELDS.iter().any(|(field, _)| *field == id) {
                continue;
            }
            if n.kind.field() || matches!(n.kind, NodeKind::Description | NodeKind::FormSeparator) {
                fields.push(self.field(n, id, wheel.is_some(), t, cx));
            }
        }
        // With a colour wheel the fields sit in the card beside it and the (long)
        // format list gets the full width below.
        d = match wheel {
            Some(wheel) => d.child(self.wheel_panel(wheel, fields, t, cx)),
            None => d.children(fields),
        };
        // The wheel's save callback is the footer's primary action ("Use Color"); a
        // second copy in the body only pushes the form further down.
        if wheel.is_some_and(|w| w["saveActionId"].is_string()) {
            return d.into_any_element();
        }
        let title = self
            .active_actions(cx)
            .first()
            .map(|a| a.title.clone())
            .unwrap_or_else(|| "Submit".into());
        if t.glass {
            // As wide as its name, below the fields rather than below their names.
            let owner = cx.entity().downgrade();
            return d
                .child(
                    div().flex().pt(px(8. * t.zoom)).pl(px(152. * t.zoom)).child(
                        controls::action_button(
                            "submit-form",
                            title,
                            ButtonTone::Primary,
                            false,
                            t,
                            move |w, cx| {
                                let _ =
                                    owner.update(cx, |v, cx| v.event(UiEvent::Primary, w, cx));
                            },
                        )
                        .px(px(18. * t.zoom)),
                    ),
                )
                .into_any_element();
        }
        d.child(self.button("submit-form".into(), title, UiEvent::Primary, t, cx))
            .into_any_element()
    }
    /// A value of the colour: its name, a bar to drag and the number, which can be typed too.
    fn bar_row(&self, index: usize, t: Tokens, cx: &mut Context<Self>) -> AnyElement {
        let (id, _) = color_wheel::FIELDS[index];
        let (label, unit) = [
            ("Hue", "°"),
            ("Saturation", "%"),
            ("Brightness", "%"),
            ("Opacity", "%"),
        ][index];
        div()
            .flex()
            .items_center()
            .gap(px(8. * t.zoom))
            .h(px(40. * t.zoom))
            .child(
                div()
                    .w(px(66. * t.zoom))
                    .flex_shrink_0()
                    .text_size(px(12. * t.zoom))
                    .text_color(t.text3)
                    .child(label),
            )
            .child(self.bar(index, t, cx))
            .child(
                div()
                    .w(px(56. * t.zoom))
                    .flex_shrink_0()
                    .child(self.text_field(id)),
            )
            .child(
                div()
                    .w(px(10. * t.zoom))
                    .flex_shrink_0()
                    .text_size(px(11. * t.zoom))
                    .text_color(t.text4)
                    .child(unit),
            )
            .into_any_element()
    }
    /// Form `nativeColorWheel`: the wheel on the left and, beside it, a live swatch over
    /// the numeric fields. Every colour format follows below at full width as a grid of
    /// tiles; clicking a tile copies the colour in that format.
    fn wheel_panel(
        &self,
        wheel: &Value,
        fields: Vec<AnyElement>,
        t: Tokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let values = self.wheel_values();
        // Local rows follow the pointer at once; the worker's rows supply titles and callbacks.
        let local = self.color_formats();
        let hex = local
            .iter()
            .find(|r| r.key == "hex")
            .map(|r| r.value.clone())
            .unwrap_or_default();
        let color = color_wheel::swatch(values);
        // On glass the picked colour shines into the cards from above.
        let panel = || {
            div()
                .min_w_0()
                .rounded(px(t.card(tokens::ROW_RADIUS)))
                .border_1()
                .border_color(t.hairline)
                .map(|d| {
                    if !t.glass {
                        return d.bg(t.bar);
                    }
                    d.bg(linear_gradient(
                        180.,
                        linear_color_stop(color.opacity(if t.light { 0.22 } else { 0.20 }), 0.),
                        linear_color_stop(color.opacity(0.04), 1.),
                    ))
                    .shadow(vec![glint(t)])
                })
        };
        let mut tiles = vec![];
        let rows = wheel["formats"].as_array().into_iter().flatten().take(16);
        for (i, row) in rows.enumerate() {
            let (Some(title), Some(action)) = (row["title"].as_str(), row["actionId"].as_str())
            else {
                continue;
            };
            let value = row["key"]
                .as_str()
                .and_then(|key| local.iter().find(|r| r.key == key))
                .map(|r| r.value.clone())
                .or_else(|| row["value"].as_str().map(str::to_owned))
                .unwrap_or_default();
            let owner = cx.entity().downgrade();
            let action = action.to_owned();
            tiles.push(
                controls::plain_action(
                    format!("wheel-format-{i}"),
                    "",
                    false,
                    t,
                    move |w, cx| {
                        let _ = owner
                            .update(cx, |v, cx| v.event(UiEvent::Action(action.clone()), w, cx));
                    },
                )
                .debug_selector(move || format!("wheel-format-{i}"))
                .group("wheel-format")
                .aria_label(format!("Copy as {title}"))
                .flex_1()
                .min_w_0()
                .justify_start()
                .items_start()
                .px(px(12. * t.zoom))
                .py(px(9. * t.zoom))
                .rounded(px(t.card(tokens::ROW_RADIUS)))
                .border_1()
                .border_color(t.hairline)
                .bg(t.bar)
                .hover(move |d| {
                    if t.glass {
                        d.bg(color.opacity(0.22)).border_color(color.opacity(0.55))
                    } else {
                        d.bg(t.hover)
                    }
                })
                .when(t.glass, |d| {
                    d.items_center()
                        .px(px(14. * t.zoom))
                        .shadow(vec![glint(t)])
                })
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_start()
                        .map(|d| if t.glass { d.flex_1() } else { d.w_full() })
                        .min_w_0()
                        .gap(px(3. * t.zoom))
                        .child(
                            div()
                                .text_size(px(10.5 * t.zoom))
                                .line_height(px(13. * t.zoom))
                                .text_color(t.text4)
                                .child(title.to_owned()),
                        )
                        .child(
                            div()
                                .w_full()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_size(px(12. * t.zoom))
                                .line_height(px(16. * t.zoom))
                                .text_color(t.text1)
                                .font_family(tezbar_ui::tokens::mono_family())
                                .child(value),
                        ),
                )
                .when(t.glass, |d| {
                    d.child(
                        svg()
                            .data(COPY)
                            .size(px(14. * t.zoom))
                            .flex_shrink_0()
                            .text_color(t.text4)
                            .opacity(0.55)
                            .group_hover("wheel-format", move |s| {
                                s.text_color(t.text1).opacity(1.)
                            }),
                    )
                })
                .into_any_element(),
            );
        }
        // Equal columns; the last row keeps that width with empty cells. Two hold the longest
        // value on glass, where the tiles also carry a sign for copying.
        let columns = if t.glass { 2 } else { 3 };
        let mut grid = div()
            .id("wheel-formats")
            .debug_selector(|| "extension-wheel-formats".into())
            .flex()
            .flex_col()
            .gap(px(8. * t.zoom));
        let mut tiles = tiles.into_iter().peekable();
        while tiles.peek().is_some() {
            let mut row = div().flex().gap(px(8. * t.zoom));
            for _ in 0..columns {
                row = row.child(match tiles.next() {
                    Some(tile) => tile,
                    None => div().flex_1().min_w_0().into_any_element(),
                });
            }
            grid = grid.child(row);
        }
        let size = 168. * t.zoom;
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(16. * t.zoom))
            .mb(px(16. * t.zoom))
            .child(
                div()
                    .debug_selector(|| "extension-wheel-panel".into())
                    .flex()
                    .w_full()
                    .gap(px(12. * t.zoom))
                    .child(
                        panel()
                            .flex_1()
                            .min_h(px(size + if t.glass { 48. } else { 24. } * t.zoom))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(if t.glass {
                                // Set into a ring of glass that glows with the picked colour.
                                let ring = 12. * t.zoom;
                                div()
                                    .size(px(size + 2. * ring))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded_full()
                                    .border_1()
                                    .border_color(white().opacity(if t.light { 0.8 } else { 0.18 }))
                                    .bg(white().opacity(if t.light { 0.45 } else { 0.08 }))
                                    .shadow(vec![
                                        BoxShadow {
                                            color: color.opacity(if t.light { 0.30 } else { 0.38 }),
                                            offset: point(px(0.), px(0.)),
                                            blur_radius: px(28. * t.zoom),
                                            spread_radius: px(0.),
                                            inset: false,
                                        },
                                        glint(t),
                                    ])
                                    .child(self.wheel(size, t, cx))
                                    .into_any_element()
                            } else {
                                self.wheel(size, t, cx)
                            }),
                    )
                    .child(
                        panel()
                            .debug_selector(|| "extension-wheel-fields".into())
                            .w(relative(if t.glass { 0.57 } else { 0.5 }))
                            .flex_shrink_0()
                            .flex()
                            .flex_col()
                            .overflow_hidden()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(10. * t.zoom))
                                    .px(px(12. * t.zoom))
                                    .py(px(8. * t.zoom))
                                    .border_b_1()
                                    .border_color(t.hairline)
                                    .child(
                                        div()
                                            .debug_selector(|| "extension-wheel-swatch".into())
                                            .size(px(28. * t.zoom))
                                            .flex_shrink_0()
                                            .rounded(px(t.capsule(6.) * t.zoom))
                                            .border_1()
                                            .border_color(if t.glass {
                                                white().opacity(0.35)
                                            } else {
                                                t.hairline
                                            })
                                            .bg(color)
                                            .when(t.glass, |d| d.shadow(vec![glint(t)])),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(if t.glass { 16. } else { 13. } * t.zoom))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .font_family(tezbar_ui::tokens::mono_family())
                                            .text_color(t.text1)
                                            .child(hex),
                                    ),
                            )
                            .child(
                                div()
                                    .px(px(12. * t.zoom))
                                    .py(px(4. * t.zoom))
                                    .children(fields),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(8. * t.zoom))
                    .child(
                        div()
                            .text_size(px(12.5 * t.zoom))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text1)
                            .child("Color Formats"),
                    )
                    .child(
                        div()
                            .text_size(px(11. * t.zoom))
                            .text_color(t.text4)
                            .child("Click a format to copy it"),
                    ),
            )
            .child(grid)
            .into_any_element()
    }
    fn setup(&self, t: Tokens, cx: &mut Context<Self>) -> AnyElement {
        let title = self
            .session
            .as_ref()
            .and_then(|s| {
                s.root
                    .string("title")
                    .or_else(|| s.root.string("navigationTitle"))
            })
            .unwrap_or("Extension");
        let mut d = div().w_full().max_w(px(760. * t.zoom)).mx_auto()
            .px(px(32. * t.zoom)).py(px(24. * t.zoom)).flex().flex_col().gap(px(12.))
            .child(div().flex().items_start().gap(px(16.)).mb(px(12.))
                .child(div().size(px(56. * t.zoom)).rounded(px(14.)).border_1().border_color(t.hairline).bg(t.pill)
                    .flex().items_center().justify_center().text_size(px(18.)).text_color(t.text3)
                    .child(title.chars().next().unwrap_or(' ').to_uppercase().to_string()))
                .child(div().flex_1().flex().flex_col().gap(px(6.))
                    .child(div().text_size(px(11.)).text_color(t.accent_strong).child("One-time setup"))
                    .child(div().text_size(px(22. * t.zoom)).child(format!("Welcome to {title}")))
                    .child(div().text_size(px(12.)).text_color(t.text3).child("Add the settings below to start using this extension. You can change them later from Extensions in Settings."))))
            .child(div().border_b_1().border_color(t.hairline).px(px(16.)).py(px(12.))
                .child(div().text_size(px(12.)).child("Configuration"))
                .child(div().text_size(px(10.5)).text_color(t.text4).child("Required fields are marked with an asterisk.")));
        for f in &self.preference.model.fields {
            let key = f.key();
            let schema = self.preference.schema.iter().find(|v| v["name"] == f.name);
            let label = schema
                .and_then(|v| v["title"].as_str())
                .unwrap_or(&f.name)
                .to_owned();
            let mut row = div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .px(px(16.))
                .py(px(10.))
                .text_size(px(12.))
                .child(label.clone());
            if let Some(description) = schema
                .and_then(|v| v["description"].as_str())
                .filter(|v| !v.is_empty())
            {
                row = row.child(
                    div()
                        .text_size(px(11.))
                        .text_color(t.text4)
                        .child(description.to_owned()),
                );
            }
            let value = self
                .preference
                .values
                .get(&key)
                .cloned()
                .unwrap_or(Value::Null);
            if f.kind == "checkbox" {
                let owner = cx.entity().downgrade();
                row = row.child(
                    controls::checkbox(format!("preference-{key}"), label, value == true, t)
                        .on_click(move |_, _, cx| {
                            let _ = owner.update(cx, |v, cx| {
                                v.edit_preference(key.clone(), json!(value != true), cx)
                            });
                        }),
                );
            } else if f.kind == "dropdown" {
                let mut options = Vec::new();
                for option in &f.options {
                    let owner = cx.entity().downgrade();
                    let key = key.clone();
                    let next = option.clone();
                    let chosen = value.as_str() == Some(option.as_str());
                    let tone = if chosen && t.glass {
                        ButtonTone::Primary
                    } else {
                        ButtonTone::Quiet
                    };
                    options.push((
                        tone,
                        controls::action_button(
                            format!("preference-{key}-{option}"),
                            schema
                                .and_then(|f| f["data"].as_array())
                                .and_then(|a| a.iter().find(|x| x["value"] == *option))
                                .and_then(|x| x["title"].as_str())
                                .unwrap_or(option)
                                .to_owned(),
                            tone,
                            self.preference.saving,
                            t,
                            move |_, cx| {
                                let _ = owner.update(cx, |v, cx| {
                                    v.edit_preference(key.clone(), json!(next), cx)
                                });
                            },
                        )
                        .aria_selected(chosen)
                        .when(chosen && !t.glass, |d| d.bg(t.selected)),
                    ));
                }
                row = if t.glass {
                    let saving = self.preference.saving;
                    let pieces = options
                        .into_iter()
                        .map(|(tone, option)| controls::piece(tone, saving, option, t));
                    // One after the other, each of these rows has a name of its own.
                    row.child(
                        div()
                            .id(format!("preference-options-{key}"))
                            .child(controls::joined_wrapping("options", 4, t, pieces.collect())),
                    )
                } else {
                    row.children(options.into_iter().map(|(_, option)| option))
                };
            } else if let Some(field) = self.preference.fields.get(&key) {
                row = row.child(field.input.clone());
            }
            d = d.child(row);
        }
        let owner = cx.entity().downgrade();
        let save = controls::action_button(
            "save-extension-preferences",
            "Save and continue",
            ButtonTone::Primary,
            self.preference.saving,
            t,
            move |_, cx| {
                let _ = owner.update(cx, |v, cx| v.save_setup(cx));
            },
        );
        d.child(save.when(t.glass, |d| d.self_start()))
            .into_any_element()
    }
    fn active_actions(&self, cx: &App) -> Vec<tezbar_ui_model::extensions::runtime::Action> {
        let Some(s) = &self.session else {
            return vec![];
        };
        s.action_filter(self.action_search.read(cx).content.as_ref())
            .into_iter()
            .cloned()
            .collect()
    }
    fn action_rows(
        &self,
        cx: &App,
    ) -> Vec<Result<tezbar_ui_model::extensions::runtime::Action, String>> {
        let mut out = Vec::new();
        let mut previous = None;
        for action in self.active_actions(cx) {
            if action.section != previous {
                if let Some(section) = &action.section {
                    if !section.is_empty() {
                        out.push(Err(section.clone()));
                    }
                }
                previous = action.section.clone();
            }
            out.push(Ok(action));
        }
        out
    }
    #[cfg(test)]
    pub(super) fn action_rows_for_test_index(&self, cx: &App) -> usize {
        let Some(action) = self
            .active_actions(cx)
            .get(self.action_index)
            .map(|a| a.id.clone())
        else {
            return 0;
        };
        self.action_rows(cx)
            .iter()
            .position(|r| r.as_ref().is_ok_and(|a| a.id == action))
            .unwrap()
    }
    fn actions(&self, t: Tokens, cx: &mut Context<Self>) -> AnyElement {
        let count = self.action_rows(cx).len();
        controls::popover("extension-actions", "Extension actions", t)
            .flex()
            .flex_col()
            .w(px(330. * t.zoom))
            .child(if t.glass {
                div()
                    .h(px(36. * t.zoom))
                    .flex_shrink_0()
                    .mb(px(4. * t.zoom))
                    .px(px(12. * t.zoom))
                    .flex()
                    .items_center()
                    .border_b_1()
                    .border_color(t.hairline)
                    .child(div().flex_1().min_w_0().child(self.action_search.clone()))
                    .into_any_element()
            } else {
                self.action_search.clone().into_any_element()
            })
            .when(count == 0, |d| {
                d.child(
                    div()
                        .when(t.glass, |d| {
                            d.px(px(12. * t.zoom))
                                .py(px(6. * t.zoom))
                                .text_size(px(12. * t.zoom))
                                .text_color(t.text3)
                        })
                        .child("No matching actions"),
                )
            })
            .child(roll::menu(
                &self.action_scroll,
                count,
                count.min(8) as f32 * tokens::ROW,
                uniform_list(
                    "extension-action-rows",
                    count,
                    cx.processor(move |v, range: std::ops::Range<usize>, _, cx| {
                        let actions = v.action_rows(cx);
                        let selected = v
                            .active_actions(cx)
                            .get(v.action_index)
                            .map(|a| a.id.clone());
                        range
                            .filter_map(|i| {
                                actions.get(i).map(|row| {
                                    let a = match row {
                                        Ok(action) => action,
                                        Err(section) => {
                                            return div()
                                                .h(px(tokens::ROW * t.zoom))
                                                .px(px(10.))
                                                .py(px(6.))
                                                .text_size(px(11.))
                                                .text_color(t.text3)
                                                .child(section.clone())
                                                .into_any_element();
                                        }
                                    };
                                    let label = a
                                        .shortcut
                                        .as_ref()
                                        .map(|k| {
                                            format!(
                                                "{}  {} {}",
                                                a.title,
                                                k.modifiers.join("+"),
                                                k.key.as_deref().unwrap_or("")
                                            )
                                        })
                                        .unwrap_or_else(|| a.title.clone());
                                    let keys = a.shortcut.as_ref().filter(|_| t.glass);
                                    v.line(
                                        format!("extension-action-{}", a.id),
                                        if keys.is_some() { a.title.clone() } else { label.clone() },
                                        UiEvent::Action(a.id.clone()),
                                        selected.as_ref() == Some(&a.id),
                                        t,
                                        cx,
                                    )
                                    .aria_label(label)
                                    .h(px(tokens::ROW * t.zoom))
                                    .when(t.glass, |d| {
                                        let id = a.id.clone();
                                        d.on_mouse_move(cx.listener(move |v, _: &MouseMoveEvent, _, cx| {
                                            let actions = v.active_actions(cx);
                                            let index = actions.iter().position(|a| a.id == id);
                                            if let Some(index) = index.filter(|i| *i != v.action_index) {
                                                v.action_index = index;
                                                cx.notify();
                                            }
                                        }))
                                    })
                                    .when_some(keys, |d, k| {
                                        d.child(div().flex_1()).child(controls::keycap(
                                            shortcut_glyphs(&k.modifiers, k.key.as_deref()),
                                            t,
                                        ))
                                    })
                                    .when(a.style.as_deref() == Some("destructive"), |d| {
                                        d.text_color(t.danger)
                                    })
                                    .into_any_element()
                                })
                            })
                            .collect()
                    }),
                ),
                t,
            ))
            .into_any_element()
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
    pub(super) fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let key = e.keystroke.key.as_str();
        if key == "escape" && self.field_picker.take().is_some() {
            cx.stop_propagation();
            cx.notify();
            return;
        }
        let m = e.keystroke.modifiers;
        let primary = if cfg!(target_os = "macos") {
            m.platform
        } else {
            m.control
        };
        // Focused native buttons own their keyboard click through GPUI's
        // paired key-down/key-up path. Do not replace it with Primary/Submit.
        if matches!(key, "enter" | "space")
            && !self.dropdown_open
            && !self.focus.is_focused(w)
            && !self.search.focus_handle(cx).is_focused(w)
            && !self.action_search.focus_handle(cx).is_focused(w)
            && !self
                .fields
                .values()
                .any(|f| f.input.focus_handle(cx).is_focused(w))
        {
            return;
        }
        let field = self
            .fields
            .values()
            .find(|f| f.input.focus_handle(cx).is_focused(w))
            .map(|f| f.input.read(cx));
        let composing = field.is_some_and(|f| f.marked_range.is_some())
            || self.search.read(cx).marked_range.is_some()
            || self.action_search.read(cx).marked_range.is_some();
        if composing {
            return;
        }
        if self.dropdown_open && matches!(key, "escape" | "up" | "down" | "enter") {
            if !e.is_held || key != "enter" {
                if key == "escape" {
                    self.dropdown_open = false;
                    cx.notify();
                } else if key == "enter" {
                    self.choose_dropdown(w, cx);
                } else if let Some((_, _, items)) = self.dropdown_choices() {
                    if !items.is_empty() {
                        self.dropdown_index = if key == "down" {
                            (self.dropdown_index + 1) % items.len()
                        } else {
                            (self.dropdown_index + items.len() - 1) % items.len()
                        };
                        self.scroll_dropdown();
                        cx.notify();
                    }
                }
            }
            cx.stop_propagation();
            return;
        }
        let textarea = field.is_some_and(|f| f.options.multiline);
        let panel = self.session.as_ref().is_some_and(|s| s.action_panel);
        if key == "escape" {
            if !e.is_held {
                self.event(
                    if panel {
                        UiEvent::CloseActions
                    } else {
                        UiEvent::Back
                    },
                    w,
                    cx,
                );
                self.focus_content(w, cx);
            }
            cx.stop_propagation();
            return;
        }
        if primary && key == "k" && !m.shift && !m.alt {
            if !e.is_held {
                self.event(
                    if panel {
                        UiEvent::CloseActions
                    } else {
                        UiEvent::OpenActions
                    },
                    w,
                    cx,
                );
                if panel {
                    self.focus_content(w, cx);
                } else {
                    self.action_search.focus_handle(cx).focus(w, cx);
                }
            }
            cx.stop_propagation();
            return;
        }
        if panel && matches!(key, "up" | "down" | "enter") {
            let actions = self
                .active_actions(cx)
                .into_iter()
                .map(|a| a.id)
                .collect::<Vec<_>>();
            if key == "enter" {
                if !e.is_held {
                    if let Some(id) = actions.get(self.action_index) {
                        self.event(UiEvent::Action(id.clone()), w, cx);
                    }
                }
            } else if !actions.is_empty() {
                self.action_index = if key == "down" {
                    (self.action_index + 1) % actions.len()
                } else {
                    (self.action_index + actions.len() - 1) % actions.len()
                };
                let id = &actions[self.action_index];
                if let Some(row) = self
                    .action_rows(cx)
                    .iter()
                    .position(|r| r.as_ref().is_ok_and(|a| &a.id == id))
                {
                    self.action_scroll
                        .scroll_to_item(row, ScrollStrategy::Nearest);
                }
                cx.notify();
            }
            cx.stop_propagation();
            return;
        }
        let form = self
            .session
            .as_ref()
            .is_some_and(|s| s.root.kind == NodeKind::Form);
        if key == "enter" {
            if form && m.shift && self.dispatch_shortcut(e, w, cx) {
                return;
            }
            if form {
                if !tezbar_ui_model::extensions::forms::should_submit(
                    tezbar_ui_model::extensions::forms::SubmitKey {
                        enter: true,
                        command: m.platform,
                        control: m.control,
                        alt: m.alt,
                        shift: m.shift,
                        repeat: e.is_held,
                        composing,
                        textarea,
                        mac: cfg!(target_os = "macos"),
                    },
                ) {
                    return;
                }
            } else if e.is_held {
                return;
            }
            self.event(
                if primary && !form {
                    UiEvent::Secondary
                } else {
                    UiEvent::Primary
                },
                w,
                cx,
            );
            cx.stop_propagation();
            return;
        }
        let horizontal = matches!(key, "left" | "right");
        let grid = self
            .session
            .as_ref()
            .is_some_and(|s| s.root.kind == NodeKind::Grid);
        if horizontal && (!grid || self.search.focus_handle(cx).is_focused(w)) {
            return;
        }
        if !form && !primary && !m.alt && matches!(key, "up" | "down" | "left" | "right") {
            let step = if self
                .session
                .as_ref()
                .is_some_and(|s| s.root.kind == NodeKind::Grid)
                && matches!(key, "up" | "down")
            {
                self.columns()
            } else {
                1
            };
            let selected = self.session.as_ref().and_then(|s| s.selection.as_ref());
            let current = self
                .rows
                .iter()
                .position(|r| Some(&r.id) == selected)
                .unwrap_or(0);
            let next = if grid && matches!(key, "up" | "down") {
                let ranges = self.grid_ranges();
                let row = ranges
                    .iter()
                    .position(|r| r.contains(&current))
                    .unwrap_or(0);
                let col = current.saturating_sub(ranges.get(row).map(|r| r.start).unwrap_or(0));
                let next = if key == "up" {
                    row.saturating_sub(1)
                } else {
                    (row + 1).min(ranges.len().saturating_sub(1))
                };
                ranges
                    .get(next)
                    .map(|r| r.start + col.min(r.len().saturating_sub(1)))
                    .unwrap_or(current)
            } else if matches!(key, "up" | "left") {
                current.saturating_sub(step)
            } else {
                (current + step).min(self.rows.len().saturating_sub(1))
            };
            if let Some(row) = self.rows.get(next) {
                self.event(UiEvent::Select(row.id.clone()), w, cx);
                self.list_scroll.scroll_to_item(
                    if self.columns() > 1 {
                        self.grid_ranges()
                            .iter()
                            .position(|r| r.contains(&next))
                            .unwrap_or(0)
                    } else {
                        self.lines()
                            .iter()
                            .position(|line| *line == Ok(next))
                            .unwrap_or(0)
                    },
                    ScrollStrategy::Nearest,
                );
            }
            cx.stop_propagation();
            return;
        }
        self.dispatch_shortcut(e, w, cx);
    }
    fn dispatch_shortcut(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) -> bool {
        if e.is_held {
            return false;
        }
        let key = e.keystroke.key.as_str();
        let m = e.keystroke.modifiers;
        let mut mods = vec![];
        if m.platform {
            mods.push("cmd".into());
        }
        if m.control {
            mods.push("ctrl".into());
        }
        if m.alt {
            mods.push("opt".into());
        }
        if m.shift {
            mods.push("shift".into());
        }
        let id = self
            .session
            .as_ref()
            .and_then(|session| session.shortcut_action_id(key, &mods))
            .map(str::to_owned);
        if let Some(id) = id {
            self.event(UiEvent::Action(id), w, cx);
            cx.stop_propagation();
            return true;
        }
        false
    }
    fn columns(&self) -> usize {
        self.session
            .as_ref()
            .map(|s| grid_columns(&s.root))
            .unwrap_or(1)
    }
    pub(super) fn dropdown_choices(
        &self,
    ) -> Option<(String, String, Vec<(Option<String>, String, String)>)> {
        let root = &self.session.as_ref()?.root;
        let node: Node =
            serde_json::from_value(root.props.get("searchBarAccessory")?.clone()).ok()?;
        let callback = node.string("actionId")?.to_owned();
        let mut choices = Vec::new();
        fn walk(
            node: &Node,
            section: Option<String>,
            out: &mut Vec<(Option<String>, String, String)>,
        ) {
            let section = if node.kind == NodeKind::ListDropdownSection {
                node.string("title").map(str::to_owned)
            } else {
                section
            };
            if node.kind == NodeKind::ListDropdownItem {
                let value = node
                    .string("value")
                    .or_else(|| node.string("title"))
                    .unwrap_or("")
                    .to_owned();
                out.push((
                    section.clone(),
                    node.string("title").unwrap_or(&value).to_owned(),
                    value,
                ));
            }
            for child in &node.children {
                walk(child, section.clone(), out);
            }
        }
        walk(&node, None, &mut choices);
        let selected = node
            .string("value")
            .map(str::to_owned)
            .or_else(|| {
                self.dropdown_value
                    .as_ref()
                    .filter(|value| choices.iter().any(|c| &c.2 == *value))
                    .cloned()
            })
            .or_else(|| node.string("defaultValue").map(str::to_owned))
            .or_else(|| choices.first().map(|c| c.2.clone()))
            .unwrap_or_default();
        Some((callback, selected, choices))
    }
    fn choose_dropdown(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some((callback, _, items)) = self.dropdown_choices() {
            if let Some((_, _, value)) = items.get(self.dropdown_index) {
                let value = value.clone();
                self.dropdown_open = false;
                self.dropdown_value = Some(value.clone());
                self.event(UiEvent::Dropdown { callback, value }, w, cx);
                self.search.focus_handle(cx).focus(w, cx);
            }
        }
    }
    fn dropdown_rows(&self) -> Vec<Result<(usize, String, String), String>> {
        let mut rows = Vec::new();
        let mut previous = None;
        if let Some((_, _, choices)) = self.dropdown_choices() {
            for (i, (section, label, value)) in choices.into_iter().enumerate() {
                if section != previous {
                    if let Some(title) = &section {
                        rows.push(Err(title.clone()));
                    }
                    previous = section;
                }
                rows.push(Ok((i, label, value)));
            }
        }
        rows
    }
    fn scroll_dropdown(&self) {
        if let Some(row) = self
            .dropdown_rows()
            .iter()
            .position(|r| r.as_ref().is_ok_and(|(i, _, _)| *i == self.dropdown_index))
        {
            self.dropdown_scroll
                .scroll_to_item(row, ScrollStrategy::Nearest);
        }
    }
    fn dropdown(&self, t: Tokens, cx: &mut Context<Self>) -> AnyElement {
        let Some((_, selected, choices)) = self.dropdown_choices() else {
            return div().into_any_element();
        };
        let label = choices
            .iter()
            .find(|c| c.2 == selected)
            .map(|c| c.1.clone())
            .unwrap_or_else(|| "Filter".into());
        let owner = cx.entity().downgrade();
        let mut container = div().relative().child(
            controls::action_button(
                "extension-dropdown",
                format!("{label} ▾"),
                ButtonTone::Quiet,
                false,
                t,
                move |_, cx| {
                    let _ = owner.update(cx, |v, cx| {
                        v.dropdown_open = !v.dropdown_open;
                        v.dropdown_index = v
                            .dropdown_choices()
                            .and_then(|(_, selected, items)| {
                                items.iter().position(|c| c.2 == selected)
                            })
                            .unwrap_or(0);
                        v.scroll_dropdown();
                        cx.notify();
                    });
                },
            )
            .track_focus(&self.dropdown_focus)
            .role(Role::ComboBox)
            .aria_expanded(self.dropdown_open),
        );
        if self.dropdown_open {
            let count = self.dropdown_rows().len();
            let menu = controls::popover("extension-dropdown-options", "Filter extension", t)
                .absolute()
                // Below the bar, from the button on: that is 8 lower than the top of the bar.
                .top(px(if t.glass { 40. } else { t.header_space() } * t.zoom))
                .right_0()
                .w(px(260. * t.zoom))
                .child(roll::menu(
                    &self.dropdown_scroll,
                    count,
                    count.clamp(1, 8) as f32 * tokens::ROW,
                    uniform_list(
                        "extension-dropdown-rows",
                        count,
                        cx.processor(move |v, range: std::ops::Range<usize>, _, cx| {
                            let rows = v.dropdown_rows();
                            let selected =
                                v.dropdown_choices().map(|(_, s, _)| s).unwrap_or_default();
                            range
                                .filter_map(|i| {
                                    rows.get(i).map(|row| match row {
                                        Err(section) => div()
                                            .h(px(tokens::ROW * t.zoom))
                                            .text_color(t.text3)
                                            .px(px(10.))
                                            .child(section.clone())
                                            .into_any_element(),
                                        Ok((index, label, value)) => {
                                            let index = *index;
                                            let owner = cx.entity().downgrade();
                                            let choose = move |w: &mut Window, cx: &mut App| {
                                                let _ = owner.update(cx, |v, cx| {
                                                    v.dropdown_index = index;
                                                    v.choose_dropdown(w, cx)
                                                });
                                            };
                                            let id = format!("extension-dropdown-option-{index}");
                                            let label = label.clone();
                                            let chosen = index == v.dropdown_index;
                                            if t.glass {
                                                let key = id.clone();
                                                controls::plain_action(id, label, false, t, choose)
                                                    .w_full()
                                                    .justify_start()
                                                    .px(px(12. * t.zoom))
                                                    .map(|d| {
                                                        let radius = t.capsule(0.);
                                                        tezbar_ui::plate::line(d, key, chosen, radius, t)
                                                    })
                                                    .on_mouse_move(cx.listener(
                                                        move |v, _: &MouseMoveEvent, _, cx| {
                                                            if v.dropdown_index != index {
                                                                v.dropdown_index = index;
                                                                cx.notify();
                                                            }
                                                        },
                                                    ))
                                            } else {
                                                controls::action_button(
                                                    id,
                                                    label,
                                                    ButtonTone::Quiet,
                                                    false,
                                                    t,
                                                    choose,
                                                )
                                            }
                                            .h(px(tokens::ROW * t.zoom))
                                            .role(Role::ListBoxOption)
                                            .aria_selected(selected == *value)
                                            .when(chosen && !t.glass, |d| d.bg(t.selected))
                                            .into_any_element()
                                        }
                                    })
                                })
                                .collect()
                        }),
                    ),
                    t,
                ));
            // The list comes after the header and would be drawn over its menu.
            container = container.child(deferred(menu).with_priority(1));
        }
        container.into_any_element()
    }
    pub(super) fn grid_ranges(&self) -> Vec<std::ops::Range<usize>> {
        let columns = self.columns();
        let mut ranges = Vec::new();
        let mut start = 0;
        while start < self.rows.len() {
            let section = &self.rows[start].section;
            let end = (start + 1..self.rows.len())
                .find(|&i| self.rows[i].section != *section)
                .unwrap_or(self.rows.len());
            for i in (start..end).step_by(columns) {
                ranges.push(i..(i + columns).min(end));
            }
            start = end;
        }
        ranges
    }
}
/// "cmd", "shift" and "r" as it is printed on a Mac: ⇧⌘R.
pub(super) fn shortcut_glyphs(modifiers: &[String], key: Option<&str>) -> String {
    let held = |names: &[&str]| modifiers.iter().any(|m| names.contains(&m.as_str()));
    let mut keys = String::new();
    for (names, glyph) in [
        (&["ctrl", "control"][..], "⌃"),
        (&["opt", "option", "alt"][..], "⌥"),
        (&["shift"][..], "⇧"),
        (&["cmd", "command"][..], "⌘"),
    ] {
        if held(names) {
            keys.push_str(glyph);
        }
    }
    keys.push_str(&match key.unwrap_or("") {
        "return" | "enter" => "↵".to_owned(),
        "backspace" | "delete" => "⌫".to_owned(),
        "arrowUp" => "↑".to_owned(),
        "arrowDown" => "↓".to_owned(),
        "arrowLeft" => "←".to_owned(),
        "arrowRight" => "→".to_owned(),
        key => key.to_uppercase(),
    });
    keys
}
fn parse_color(raw: &str) -> Option<Hsla> {
    let hex = raw.strip_prefix('#')?;
    if hex.len() != 6 {
        return None;
    }
    u32::from_str_radix(hex, 16).ok().map(|v| rgb(v).into())
}
impl Render for RuntimeView {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens::tokens(w);
        let root = self.session.as_ref().map(|s| s.root.clone());
        let title = root
            .as_ref()
            .and_then(|n| n.string("navigationTitle").or_else(|| n.string("title")))
            .unwrap_or("Extension")
            .to_owned();
        let mut header = controls::header(t).gap(px(8.)).child(controls::back_button(
            self.button("extension-back".into(), "Back".into(), UiEvent::Back, t, cx),
            t,
        ));
        if root.as_ref().is_some_and(|root| shows_search(root)) {
            header = header
                .child(div().flex_1().child(self.search.clone()))
                .child(div().mr(controls::header_end(t)).child(self.dropdown(t, cx)));
        } else {
            header = header.child(div().flex_1().child(title.clone()));
        }
        let body = if let Some(root) = &root {
            match root.kind {
                NodeKind::Detail | NodeKind::ListItemDetail => roll::page(
                    div().id("extension-detail").flex_1(),
                    self.detail(root, t, cx),
                    t,
                )
                .into_any_element(),
                NodeKind::Form => roll::page(
                    div().id("extension-form").flex_1(),
                    self.form(root, t, cx),
                    t,
                )
                .into_any_element(),
                NodeKind::MenuBarExtra => roll::page(
                    div().id("extension-menu").flex_1(),
                    self.menu(root, t, cx),
                    t,
                )
                .into_any_element(),
                NodeKind::PreferenceSetup => roll::page(
                    div().id("extension-preferences").flex_1(),
                    self.setup(t, cx),
                    t,
                )
                .into_any_element(),
                _ => {
                    let count = if root.kind == NodeKind::Grid {
                        self.grid_ranges().len()
                    } else {
                        self.lines().len()
                    };
                    let mut body = div()
                        .flex()
                        .flex_1()
                        .min_h_0()
                        .p(px(8. * t.zoom))
                        .when(t.glass, |d| d.px(px(tokens::GLASS_EDGE * t.zoom)).py_0())
                        .gap(px(8. * t.zoom));
                    if count == 0 {
                        let mut all = vec![];
                        root.visit(&mut all);
                        let empty = all
                            .iter()
                            .find(|n| matches!(n.kind, NodeKind::ListEmpty | NodeKind::GridEmpty));
                        body = body.child(
                            div()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .items_center()
                                .justify_center()
                                .gap(px(8.))
                                .p(px(24.))
                                .text_size(px(12. * t.zoom))
                                .text_color(t.text3)
                                .child(
                                    empty
                                        .and_then(|n| n.string("title"))
                                        .unwrap_or("No items")
                                        .to_owned(),
                                )
                                .child(
                                    empty
                                        .and_then(|n| n.string("description"))
                                        .unwrap_or("")
                                        .to_owned(),
                                ),
                        );
                        if self.session.as_ref().is_some_and(|s| s.can_load_more()) {
                            body = body.child(controls::hugging(self.button(
                                "extension-load-more".into(),
                                "Load more".into(),
                                UiEvent::LoadMore,
                                t,
                                cx,
                            ), t));
                        }
                    } else {
                        let list =
                            uniform_list(
                                "extension-items",
                                count,
                                cx.processor(move |v, range: std::ops::Range<usize>, _w, cx| {
                                    // Lay the grid out once per pass, not once per visible row.
                                    let grid = v
                                        .session
                                        .as_ref()
                                        .is_some_and(|s| s.root.kind == NodeKind::Grid)
                                        .then(|| v.grid_ranges());
                                    let lines = if grid.is_some() { vec![] } else { v.lines() };
                                    range
                                        .filter_map(|i| match &grid {
                                            Some(ranges) => {
                                                Some(v.grid_row(ranges[i].clone(), t, cx))
                                            }
                                            None => lines.get(i).map(|line| match line {
                                                Ok(row) => v.row_view(*row, t, cx),
                                                Err(title) => Self::section_line(title.clone(), t),
                                            }),
                                        })
                                        .collect()
                                }),
                            )
                            .track_scroll(&self.list_scroll.clone())
                            .flex_1();
                        body = body.child(if t.glass {
                            let past = px(tezbar_ui::roll::padding(t));
                            let scroll =
                                tezbar_ui::roll::Scroll::Uniform(self.list_scroll.clone(), count);
                            tezbar_ui::roll::rolled(scroll, t, list.pt(past).pb(past))
                                .my(px(-tokens::GLASS_GAP * t.zoom))
                                .into_any_element()
                        } else {
                            list.into_any_element()
                        });
                    }
                    if root.props.get("isShowingDetail") == Some(&json!(true)) {
                        if let Some(row) = self.rows.iter().find(|r| {
                            self.session.as_ref().and_then(|s| s.selection.as_ref()) == Some(&r.id)
                        }) {
                            if let Some(detail) = item_detail(&row.node) {
                                body = body.child(roll::page(
                                    div()
                                        .id("extension-item-detail")
                                        .w(relative(0.5))
                                        .min_w_0()
                                        .border_l_1()
                                        .border_color(t.hairline),
                                    self.detail(&detail, t, cx),
                                    t,
                                ));
                            }
                        }
                    }
                    body.into_any_element()
                }
            }
        } else {
            div()
                .flex_1()
                .p(px(24.))
                .child("Run an extension command to open its view.")
                .into_any_element()
        };
        // A failure has its own banner under the header; the footer does not repeat it.
        let failure = self.failure();
        let status = self
            .session
            .as_ref()
            .filter(|s| s.failure().is_none())
            .and_then(|s| s.notice_message.clone())
            .unwrap_or_else(|| {
                if self.session.as_ref().is_some_and(|s| {
                    s.notice == Some(tezbar_ui_model::extensions::runtime::Notice::Working)
                }) {
                    return "Working…".into();
                }
                if root
                    .as_ref()
                    .is_some_and(|n| n.props.get("isLoading") == Some(&json!(true)))
                {
                    "Loading…".into()
                } else {
                    if root
                        .as_ref()
                        .is_some_and(|r| matches!(r.kind, NodeKind::List | NodeKind::Grid))
                    {
                        format!("{title} · {} items", self.rows.len())
                    } else {
                        title
                    }
                }
            });
        controls::sheet(t)
            .id("extension-runtime")
            .font_family(tezbar_ui::tokens::font_family(cx, false))
            .relative()
            .track_focus(&self.focus)
            .capture_action(cx.listener(|v, _: &tezbar_ui::text_input::Newline, w, cx| {
                v.bound_key("enter", w, cx)
            }))
            .capture_action(
                cx.listener(|v, _: &tezbar_ui::text_input::Up, w, cx| v.bound_key("up", w, cx)),
            )
            .capture_action(
                cx.listener(|v, _: &tezbar_ui::text_input::Down, w, cx| v.bound_key("down", w, cx)),
            )
            .on_scroll(cx.listener(|v, _, w, cx| v.schedule_viewport(w, cx)))
            .capture_action(
                cx.listener(|v, _: &tezbar_ui::text_input::Right, w, cx| {
                    v.bound_key("right", w, cx)
                }),
            )
            .capture_action(
                cx.listener(|v, _: &tezbar_ui::text_input::Left, w, cx| v.bound_key("left", w, cx)),
            )
            .capture_key_down(cx.listener(|v, e, w, cx| v.key(e, w, cx)))
            .child(header)
            .when(
                root.as_ref()
                    .is_some_and(|n| n.props.get("isLoading") == Some(&json!(true))),
                |d| {
                    d.child(
                        div()
                            .id("extension-loading")
                            .role(Role::ProgressIndicator)
                            .aria_label("Loading extension")
                            .h(px(2.))
                            .w_full()
                            .bg(t.accent_strong),
                    )
                },
            )
            .when_some(failure, |d, message| {
                let owner = cx.entity().downgrade();
                d.child(controls::error_banner(
                    "extension-error",
                    message,
                    t,
                    move |w, cx| {
                        let _ = owner.update(cx, |v, cx| v.dismiss_failure(w, cx));
                    },
                ))
            })
            .child(body)
            .child(
                controls::footer(t)
                    .child(
                        div()
                            .id("extension-status")
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .role(Role::Status)
                            .child(status),
                    )
                    .when_some(self.footer.clone(), |d, footer| d.child(footer))
                    .when(!self.active_actions(cx).is_empty(), |d| {
                        let tone = match t.glass {
                            true => ButtonTone::Primary,
                            false => ButtonTone::Quiet,
                        };
                        let primary = self.toned(
                            "extension-primary".into(),
                            format!("{}  ↵", self.active_actions(cx)[0].title),
                            tone,
                            UiEvent::Primary,
                            t,
                            cx,
                        );
                        let actions = self.button(
                            "extension-actions-toggle".into(),
                            if cfg!(target_os = "macos") {
                                "Actions  ⌘K"
                            } else {
                                "Actions  Ctrl+K"
                            }
                            .into(),
                            UiEvent::OpenActions,
                            t,
                            cx,
                        );
                        if t.glass {
                            // As in the footer of the main screen.
                            let [primary, actions] = [
                                (ButtonTone::Primary, primary),
                                (ButtonTone::Quiet, actions),
                            ]
                            .map(|(tone, button)| {
                                controls::piece(tone, false, controls::footer_button(button, t), t)
                            });
                            let pieces = vec![primary, actions];
                            d.child(
                                div()
                                    .flex_shrink_0()
                                    .mr(controls::footer_end(t))
                                    .child(controls::joined("extension-ways", 8., t, pieces)),
                            )
                        } else {
                            d.child(primary).child(actions)
                        }
                    }),
            )
            .when(self.session.as_ref().is_some_and(|s| s.action_panel), |d| {
                d.child(
                    div()
                        .absolute()
                        .right(px(if t.glass { tokens::GLASS_EDGE * t.zoom } else { 12. }))
                        .bottom(px(if t.glass { t.footer_space() * t.zoom } else { t.footer_space() + 8. }))
                        .child(self.actions(t, cx)),
                )
            })
    }
}

/// One layout policy for rendering, keyboard navigation and viewport leases.
pub(super) fn grid_columns(root: &Node) -> usize {
    if root.kind != NodeKind::Grid {
        return 1;
    }
    root.props
        .get("columns")
        .and_then(Value::as_u64)
        .unwrap_or(4)
        .clamp(2, 8) as usize
}
