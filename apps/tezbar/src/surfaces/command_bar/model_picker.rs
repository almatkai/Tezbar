//! Native provider preview and model search; no provider discovery or network in paint.
use super::*;
use tezbar_ui::{glass, roll};
impl Launcher {
    pub(super) fn rebuild_models(&mut self, cx: &mut Context<Self>) {
        self.model_providers = presentation::picker_providers(&self.model_config);
        let (models, hidden) = presentation::picker_models(
            &self.model_config,
            &self.model_provider,
            &self.model_query,
        );
        self.model_choices = models
            .iter()
            .filter_map(|m| {
                m["id"]
                    .as_str()
                    .map(|id| (self.model_provider.clone(), id.to_owned()))
            })
            .collect();
        self.model_details = models
            .iter()
            .map(|m| {
                let mut parts = m["capabilities"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect::<Vec<_>>();
                if let Some(context) = m["contextWindow"]
                    .as_f64()
                    .filter(|n| n.is_finite() && *n > 0.)
                {
                    let thousands = (context / 1000.).round();
                    parts.push(if thousands < 1000. {
                        format!("{thousands}k context")
                    } else {
                        // Tenths only where there are any: 1M, 1.5M.
                        format!("{}M context", (thousands / 100.).round() / 10.)
                    });
                }
                parts.join(" · ")
            })
            .collect();
        self.model_hidden = hidden;
        self.model_choice = 0;
        cx.notify();
    }
    pub(super) fn preview_model_provider(
        &mut self,
        provider: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.model_preview_epoch += 1;
        self.model_provider = provider;
        self.model_query.clear();
        self.model_search
            .update(cx, |field, cx| field.clear_silently(w, cx));
        self.rebuild_models(cx);
        self.model_search.focus_handle(cx).focus(w, cx);
    }
    pub(super) fn close_models(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.model_menu = false;
        self.input.focus_handle(cx).focus(w, cx);
        cx.notify();
    }
    /// On glass the picker is a screen like any other: its search takes the place of the query
    /// in the bar and the providers and models that of the results.
    pub(super) fn picking_model(&self, t: tokens::Tokens) -> bool {
        t.glass && self.model_menu && self.navigation.is_none()
    }
    pub(super) fn model_panel(&self, t: tokens::Tokens, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id("model-menu")
            .debug_selector(|| "model-menu".into())
            .role(Role::Dialog)
            .aria_label("Choose model")
            .flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(self.model_columns(t, cx))
            .into_any_element()
    }
    pub(super) fn model_popover(&self, t: tokens::Tokens, cx: &mut Context<Self>) -> AnyElement {
        controls::popover("model-menu", "Choose model", t)
            // Floats over the results list: without occluding, hover and clicks fall
            // through and move the selection of the rows underneath.
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _, w, cx| this.close_models(w, cx)))
            .absolute()
            .right(px(12.))
            .top(px(44. * t.zoom))
            .w(px(520. * t.zoom))
            .max_w(relative(0.94))
            .h(px(400. * t.zoom))
            .max_h(relative(0.8))
            .p_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(px(40. * t.zoom))
                    .px(px(14. * t.zoom))
                    .border_b_1()
                    .border_color(t.hairline)
                    .child(div().flex_1().min_w_0().child(self.model_search.clone()))
                    .child(controls::keycap("esc", t)),
            )
            .child(self.model_columns(t, cx))
            .into_any_element()
    }
    /// Providers on the left, the models of the one looked at on the right.
    fn model_columns(&self, t: tokens::Tokens, cx: &mut Context<Self>) -> impl IntoElement {
        let ready =
            |id: &str| tezbar_ui_model::settings::providers::configured(&self.model_config, id);
        let configured = ready(&self.model_provider);
        let title = self
            .model_providers
            .iter()
            .find(|(id, _)| id == &self.model_provider)
            .map(|(_, title)| title.clone())
            .unwrap_or(self.model_provider.clone());
        let radius = px(t.capsule(8.) * t.zoom);
        let frame = div()
            .id("model-providers")
            .role(Role::ListBox)
            .aria_label("AI providers")
            .w(px(if t.glass { 204. } else { 160. } * t.zoom))
            .flex_shrink_0();
        let providers = div()
            .flex()
            .flex_col()
            .gap(px(2. * t.zoom))
            .p(px(6. * t.zoom))
            // In line with the search field above.
            .when(t.glass, |d| d.pl(px(tokens::GLASS_EDGE * t.zoom)).pt_0())
            .children(
                self.model_providers
                    .iter()
                    .enumerate()
                    .map(|(index, (id, title))| {
                        let selected = id == &self.model_provider;
                        let configured = ready(id);
                        let id = id.clone();
                        div()
                            .id(SharedString::from(format!("provider-{index}")))
                            .role(Role::ListBoxOption)
                            .aria_label(if configured {
                                title.clone()
                            } else {
                                format!("{title}, not set up")
                            })
                            .aria_selected(selected)
                            .tab_index(0)
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap(px(8. * t.zoom))
                            .h(px(if t.glass { 36. } else { 34. } * t.zoom))
                            .px(px(12. * t.zoom))
                            .rounded(radius)
                            .when(t.glass, |d| {
                                // The rim of the lens, which is on the chosen model.
                                d.pl(px(7. * t.zoom)).border_1().border_color(if selected {
                                    t.hairline
                                } else {
                                    transparent_black()
                                })
                            })
                            .text_size(px(12.5 * t.zoom))
                            .text_color(if selected || configured {
                                t.text1
                            } else {
                                t.text3
                            })
                            .cursor_pointer()
                            .when(selected, |d| {
                                d.bg(t.selected).font_weight(FontWeight::MEDIUM)
                            })
                            .when(!selected, |d| d.hover(|s| s.bg(t.hover)))
                            .when(t.glass, |d| {
                                d.child(
                                    model_icons::provider_disc(&id, 22. * t.zoom, t)
                                        .when(!configured && !selected, |d| d.opacity(0.6)),
                                )
                            })
                            .child(div().flex_1().min_w_0().truncate().child(title.clone()))
                            // Ready to use, as opposed to those that still need a key.
                            .when(configured, |d| {
                                d.child(
                                    div()
                                        .size(px(6. * t.zoom))
                                        .flex_shrink_0()
                                        .rounded_full()
                                        .bg(t.success),
                                )
                            })
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.preview_model_provider(id.clone(), w, cx)
                            }))
                    }),
            );
        let tag = move |text: String| {
            div()
                .flex_shrink_0()
                .px(px(6. * t.zoom))
                .py(px(2. * t.zoom))
                .rounded(px(5. * t.zoom))
                .bg(t.pill)
                .text_size(px(10.5 * t.zoom))
                .line_height(px(14. * t.zoom))
                .text_color(t.text3)
                .child(text)
        };
        let list = uniform_list(
            "model-choice-list",
            self.model_choices.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|index| {
                        let (provider, model) = &this.model_choices[index];
                        let active = this.model_config["provider"].as_str().unwrap_or("ollama");
                        let selected = provider == active
                            && this.model_config["providerSelectedModels"][provider]
                                .as_str()
                                .or_else(|| this.model_config["model"].as_str())
                                == Some(model.as_str());
                        let details = this.model_details.get(index).cloned().unwrap_or_default();
                        div()
                            .id(SharedString::from(format!("model-{index}")))
                            .debug_selector(move || format!("model-{index}"))
                            .role(Role::ListBoxOption)
                            .aria_label(model.clone())
                            .aria_selected(selected)
                            .flex()
                            .items_center()
                            .gap(px(6. * t.zoom))
                            .w_full()
                            .h(px(36. * t.zoom))
                            .px(px(12. * t.zoom))
                            .rounded(radius)
                            .text_size(px(13. * t.zoom))
                            .when(configured, |d| {
                                d.cursor_pointer()
                                    .when(index == this.model_choice, |d| {
                                        glass::highlight(d, true, format!("{provider}/{model}"), t)
                                    })
                            })
                            .when(t.glass, |d| {
                                d.relative()
                                    .pl(px(8. * t.zoom))
                                    .gap(px(10. * t.zoom))
                                    .child(model_icons::model_disc(model, 22. * t.zoom, t))
                            })
                            .when(!configured, |d| d.opacity(0.55))
                            // Pointer movement moves the highlight, as in the results list,
                            // so Enter and the hovered row always agree.
                            .on_mouse_move(cx.listener(move |this, _: &MouseMoveEvent, _, cx| {
                                if this.model_choice != index {
                                    this.model_choice = index;
                                    cx.notify();
                                }
                            }))
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.select_model(index, cx)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(model.clone()),
                            )
                            .child(
                                div().flex().flex_shrink_0().gap(px(6. * t.zoom)).children(
                                    details
                                        .split(" · ")
                                        .filter(|part| !part.is_empty())
                                        .map(|part| tag(part.to_owned())),
                                ),
                            )
                            .child(
                                div()
                                    .size(px(16. * t.zoom))
                                    .ml(px(4. * t.zoom))
                                    .flex_shrink_0()
                                    .when(selected, |d| {
                                        d.child(
                                            svg()
                                                .data(br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="black" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="m3.5 8.5 3 3 6-7"/></svg>"#.as_slice())
                                                .size(px(16. * t.zoom))
                                                .text_color(t.text1),
                                        )
                                    }),
                            )
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.model_scroll);
        let list = if t.glass {
            let past = px(roll::padding(t));
            let scroll = roll::Scroll::Uniform(self.model_scroll.clone(), self.model_choices.len());
            roll::rolled(scroll, t, list.flex_1().min_h_0().py(past))
                .size_full()
                .into_any_element()
        } else {
            list.size_full().into_any_element()
        };
        let count = self.model_choices.len();
        let state = if !configured {
            "Not set up yet".into()
        } else if self.model_hidden > 0 {
            format!("{count} shown · {} hidden in Settings", self.model_hidden)
        } else if count == 1 {
            "1 model".into()
        } else {
            format!("{count} models")
        };
        let configure = controls::button(
            "configure-models",
            if configured { "Configure" } else { "Set up" },
            if configured {
                controls::ButtonTone::Quiet
            } else {
                controls::ButtonTone::Primary
            },
            false,
            t,
        )
        .debug_selector(|| "configure-models".into())
        .flex_shrink_0()
        .h(px(28. * t.zoom))
        .py_0()
        .cursor_pointer()
        .when(!t.glass, |d| {
            d.hover(move |s| {
                s.bg(if configured {
                    t.selected
                } else {
                    t.accent_hover
                })
            })
        })
        .on_click(cx.listener(|this, _, _, cx| {
            this.model_menu = false;
            this.navigate(
                Surface::Settings("ai".into()),
                Payload::Settings { tab: "ai".into() },
                cx,
            );
        }));
        let models = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .p(px(6. * t.zoom))
            .when(t.glass, |d| d.pr(px(tokens::GLASS_EDGE * t.zoom)).pt_0())
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(12. * t.zoom))
                    .pl(px(if t.glass { 8. } else { 12. } * t.zoom))
                    .pr(px(if t.glass { 0. } else { 6. } * t.zoom))
                    .pt(px(4. * t.zoom))
                    .pb(px(8. * t.zoom))
                    .when(t.glass, |d| {
                        let disc = model_icons::provider_disc(&self.model_provider, 32. * t.zoom, t);
                        d.child(disc.when(!configured, |d| d.opacity(0.6)))
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(15. * t.zoom))
                                    .line_height(px(20. * t.zoom))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(title),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(11. * t.zoom))
                                    .line_height(px(16. * t.zoom))
                                    .text_color(t.text3)
                                    .child(state),
                            ),
                    )
                    .child(configure),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .when(self.model_choices.is_empty(), |d| {
                        d.child(
                            div()
                                .p(px(12. * t.zoom))
                                .text_size(px(12. * t.zoom))
                                .text_color(t.text3)
                                .child(if self.model_query.trim().is_empty() {
                                    "No models yet"
                                } else {
                                    "No matching models"
                                }),
                        )
                    })
                    .child(list),
            );
        div()
            .flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(roll::page(frame, providers, t))
            .child(
                div()
                    .w(px(1.))
                    .flex_shrink_0()
                    .my(px(if t.glass { 14. } else { 0. } * t.zoom))
                    .bg(t.hairline),
            )
            .child(models)
    }
}
