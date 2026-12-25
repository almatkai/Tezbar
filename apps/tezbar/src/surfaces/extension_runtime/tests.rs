//! Surface tests exercise the retained GPUI entity and authoritative model.
use super::*;
use ::core::prelude::v1::test;
use std::sync::Mutex;
#[derive(Default)]
struct Fake {
    calls: Mutex<Vec<(&'static str, Vec<Value>)>>,
}
impl ExtensionTransport for Fake {
    fn send(&self, r: ExtensionRequest) -> ExtensionFuture {
        self.calls.lock().unwrap().push(r.wire());
        Box::pin(async { Ok(json!({"ok":true,"mode":"unchanged"})) })
    }
    fn drain(&self) -> ExtensionFuture {
        Box::pin(async { Ok(json!(true)) })
    }
}
struct NoAssets;
impl ExtensionAssets for NoAssets {
    fn scope(&self, _: String) -> assets::AssetFuture<AssetScope> {
        Box::pin(async { Err("No fixture assets".into()) })
    }
    fn load(
        &self,
        _: AssetScope,
        _: tezbar_ui_model::extensions::images::Source,
        _: tezbar_ui_model::extensions::images::Effect,
    ) -> assets::AssetFuture<assets::AssetResult> {
        Box::pin(async { Err("No fixture assets".into()) })
    }
}
fn reply(root: Value) -> Value {
    json!({"ok":true,"mode":"view","extensionId":"fixture","commandName":"run","sessionId":"session","generation":"generation","refreshMs":null,"root":root,"actions":[]})
}
fn runtime(cx: &mut TestAppContext) -> tokio::runtime::Runtime {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    cx.update(|cx| {
        gpui_tokio::init_from_handle(cx, rt.handle().clone());
        tezbar_ui::text_input::bind_keys(cx);
    });
    rt
}
fn settle(rt: &tokio::runtime::Runtime, cx: &mut VisualTestContext) {
    rt.block_on(async {
        for _ in 0..128 {
            cx.run_until_parked();
            tokio::task::yield_now().await;
        }
    });
}
#[gpui::test]
fn failed_activation_and_duplicate_nonce_preserve_live_screen(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let fake = Arc::new(Fake::default());
    let (view, cx) =
        cx.add_window_view(|w, cx| RuntimeView::new(fake.clone(), Arc::new(NoAssets), w, cx));
    cx.update(|w,cx|view.update(cx,|v,cx|{v.activate(reply(json!({"type":"List","children":[{"type":"List.Item","props":{"id":"a","title":"Actual row"}}]})),1,w,cx).unwrap();let old=v.session.as_ref().unwrap().key.clone();assert!(v.activate(json!({"ok":false}),2,w,cx).is_err());assert_eq!(v.session.as_ref().unwrap().key,old);v.activate(json!({"ok":false}),1,w,cx).unwrap();assert_eq!(v.rows[0].node.string("title"),Some("Actual row"));}));
    settle(&rt, cx);
    assert!(fake.calls.lock().unwrap().is_empty());
    cx.update(|_, cx| {
        view.update(cx, |v, cx| {
            v.dispose(cx);
            v.dispose(cx);
        })
    });
    settle(&rt, cx);
    assert_eq!(
        fake.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|(c, _)| *c == "extension:dispose-session")
            .count(),
        1
    );
}
/// Holds the explicit Run reply until the test has delivered the worker's disposal of
/// the replaced same-command session (the worker emits it before returning the reply).
struct GatedRun {
    calls: Mutex<Vec<&'static str>>,
    gate: Mutex<Option<tokio::sync::oneshot::Receiver<()>>>,
    run_reply: Value,
}
impl ExtensionTransport for GatedRun {
    fn send(&self, r: ExtensionRequest) -> ExtensionFuture {
        let (channel, _) = r.wire();
        self.calls.lock().unwrap().push(channel);
        let run = channel == "extension:run-command";
        let gate = run.then(|| self.gate.lock().unwrap().take()).flatten();
        let run_reply = self.run_reply.clone();
        Box::pin(async move {
            if let Some(gate) = gate {
                let _ = gate.await;
            }
            Ok(if run { run_reply } else { json!({"ok":true}) })
        })
    }
    fn drain(&self) -> ExtensionFuture {
        Box::pin(async { Ok(json!(true)) })
    }
}
fn disposed(id: &str) -> CoreEvent {
    CoreEvent::Other {
        channel: "extension:session-disposed".into(),
        payload: json!({"sessionId":id}),
    }
}
fn setup_save_with_disposal_first(cx: &mut TestAppContext, run_reply: Value) -> (Entity<RuntimeView>, &mut VisualTestContext, tokio::runtime::Runtime) {
    let rt = runtime(cx);
    let (open, gate) = tokio::sync::oneshot::channel();
    let transport = Arc::new(GatedRun {
        calls: Default::default(),
        gate: Mutex::new(Some(gate)),
        run_reply,
    });
    let (view, cx) =
        cx.add_window_view(|w, cx| RuntimeView::new(transport.clone(), Arc::new(NoAssets), w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.activate(reply(json!({"type":"List","children":[{"type":"List.Item","props":{"id":"a","title":"Setup"}}]})), 1, w, cx).unwrap();
            v.preference.identity = Some(("fixture".into(), "run".into()));
            v.save_setup(cx);
            assert!(v.preference.saving);
        })
    });
    settle(&rt, cx);
    assert!(transport.calls.lock().unwrap().contains(&"extension:run-command"));
    // The worker's same-command replacement disposes the setup session first.
    cx.update(|w, cx| view.update(cx, |v, cx| v.core_event(&disposed("session"), w, cx)));
    let _ = open.send(());
    settle(&rt, cx);
    (view, cx, rt)
}
#[gpui::test]
fn setup_save_activates_replacement_when_old_session_disposal_arrives_first(
    cx: &mut TestAppContext,
) {
    let (view, cx, _rt) = setup_save_with_disposal_first(
        cx,
        json!({"ok":true,"mode":"view","extensionId":"fixture","commandName":"run","sessionId":"replacement","generation":"g2","refreshMs":null,"root":{"type":"List","children":[{"type":"List.Item","props":{"id":"b","title":"Replacement"}}]},"actions":[]}),
    );
    view.read_with(cx, |v, _| {
        assert_eq!(
            v.session.as_ref().map(|s| s.key.session_id.as_str()),
            Some("replacement")
        );
        assert!(v.error.is_none(), "{:?}", v.error);
        assert!(!v.preference.saving);
    });
}
#[gpui::test]
fn setup_save_failure_after_disposal_retires_the_superseded_session(cx: &mut TestAppContext) {
    let (view, cx, _rt) =
        setup_save_with_disposal_first(cx, json!({"ok":false,"message":"synthetic run failure"}));
    view.read_with(cx, |v, _| {
        assert!(v.session.is_none());
        assert_eq!(v.error, Some("Extension session ended. Run the command again."));
    });
}
#[gpui::test]
fn setup_save_invalid_replacement_after_disposal_retires_the_superseded_session(
    cx: &mut TestAppContext,
) {
    // ok:true but no renderable root: activate() rejects before it would retire.
    let (view, cx, _rt) = setup_save_with_disposal_first(cx, json!({"ok":true,"mode":"view"}));
    view.read_with(cx, |v, _| {
        assert!(v.session.is_none(), "disposed setup session must not be retained");
        assert_eq!(v.error, Some("The extension returned an invalid view."));
        assert!(!v.preference.saving);
    });
}
#[gpui::test]
fn session_disposal_outside_a_setup_save_still_retires(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let fake = Arc::new(Fake::default());
    let (view, cx) =
        cx.add_window_view(|w, cx| RuntimeView::new(fake.clone(), Arc::new(NoAssets), w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.activate(reply(json!({"type":"List","children":[{"type":"List.Item","props":{"id":"a","title":"Row"}}]})), 1, w, cx).unwrap();
            v.core_event(&disposed("session"), w, cx);
        })
    });
    settle(&rt, cx);
    view.read_with(cx, |v, _| {
        assert!(v.session.is_none());
        assert_eq!(v.error, Some("Extension session ended. Run the command again."));
    });
}
#[gpui::test]
fn back_leaves_placeholder_after_worker_stop_without_worker_requests(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let fake = Arc::new(Fake::default());
    let (view, cx) =
        cx.add_window_view(|w, cx| RuntimeView::new(fake.clone(), Arc::new(NoAssets), w, cx));
    let backs = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = backs.clone();
    let _subscription = cx.update(|_, cx| {
        cx.subscribe(&view, move |_, e: &ExtensionEffectEmission, _| {
            if matches!(e.effect, ExtensionEffect::Back) {
                seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
        })
    });
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.activate(reply(json!({"type":"List","children":[{"type":"List.Item","props":{"id":"a","title":"Row"}}]})), 1, w, cx).unwrap();
            v.core_event(
                &CoreEvent::Other {
                    channel: "extension-worker-status".into(),
                    payload: json!({"phase":"stopped"}),
                },
                w,
                cx,
            );
            assert!(v.session.is_none(), "a stopped worker retires the session");
        })
    });
    settle(&rt, cx);
    let before = fake.calls.lock().unwrap().len();
    cx.update(|w, cx| view.update(cx, |v, cx| v.event(UiEvent::Back, w, cx)));
    settle(&rt, cx);
    assert_eq!(backs.load(std::sync::atomic::Ordering::SeqCst), 1);
    // Leaving the dead placeholder must not reach (and so revive) the worker.
    assert_eq!(fake.calls.lock().unwrap().len(), before);
}
#[gpui::test]
fn native_page_and_root_actions_follow_the_selected_row(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let fake = Arc::new(Fake::default());
    let (view, cx) =
        cx.add_window_view(|w, cx| RuntimeView::new(fake.clone(), Arc::new(NoAssets), w, cx));
    let mut page = reply(json!({
        "type":"List","props":{"actionIds":["refresh"]},"children":[
            {"type":"List.Item","props":{"id":"a","title":"First","actionIds":["open-a"]}},
            {"type":"List.Item","props":{"id":"b","title":"Second","actionIds":["open-b","refresh"]}}
        ]
    }));
    page["actions"] = json!([
        {"id":"refresh","title":"Refresh"},{"id":"open-a","title":"Open first"},
        {"id":"open-b","title":"Open second"}
    ]);
    page["hasMore"] = json!(true);
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.activate(page, 1, w, cx).unwrap();
            v.event(UiEvent::Select("b".into()), w, cx);
            v.event(UiEvent::Select("b".into()), w, cx);
            let ids: Vec<_> = v.session.as_ref().unwrap().action_filter("")
                .into_iter().map(|a| a.id.as_str()).collect();
            assert_eq!(ids, ["open-b", "refresh"]);
        })
    });
    settle(&rt, cx);
    cx.update(|w, cx| view.update(cx, |v, cx| v.event(UiEvent::OpenActions, w, cx)));
    cx.simulate_input("Refresh");
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    settle(&rt, cx);
    let calls = fake.calls.lock().unwrap();
    let pages: Vec<_> = calls
        .iter()
        .filter(|(c, _)| *c == "extension:load-more")
        .collect();
    assert_eq!(pages.len(), 1);
    assert_eq!(pages[0].1[0]["sessionId"], "session");
    assert!(
        calls
            .iter()
            .any(|(c, args)| *c == "extension:invoke-action" && args[0]["actionId"] == "refresh")
    );
}

#[gpui::test]
fn plain_form_action_keeps_edits_local_until_submit(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let fake = Arc::new(Fake::default());
    let (view, cx) =
        cx.add_window_view(|w, cx| RuntimeView::new(fake.clone(), Arc::new(NoAssets), w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            let mut form = reply(json!({"type":"Form","children":[
                {"type":"Form.TextField","props":{"id":"tag","title":"Tag"}}
            ]}));
            form["actions"] = json!([
                {"id":"help","title":"Help","kind":"action"},
                {"id":"generate","title":"Generate","kind":"submit-form"}
            ]);
            v.activate(form, 1, w, cx).unwrap();
            v.event(
                UiEvent::ChangeField {
                    id: "tag".into(),
                    value: json!("v2"),
                },
                w,
                cx,
            );
            v.event(UiEvent::Action("help".into()), w, cx);
        })
    });
    settle(&rt, cx);
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.event(UiEvent::Action("generate".into()), w, cx)
        })
    });
    settle(&rt, cx);
    let calls = fake.calls.lock().unwrap();
    let actions: Vec<_> = calls
        .iter()
        .filter(|(c, _)| *c == "extension:invoke-action")
        .map(|(_, args)| &args[0])
        .collect();
    assert_eq!(actions.len(), 2);
    assert_eq!(actions[0]["actionId"], "help");
    assert!(actions[0]["formValues"].is_null());
    assert_eq!(actions[1]["actionId"], "generate");
    assert_eq!(actions[1]["formValues"]["tag"], "v2");
}

#[gpui::test]
fn form_password_local_values_validation_and_action_submit(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let fake = Arc::new(Fake::default());
    let (view, cx) =
        cx.add_window_view(|w, cx| RuntimeView::new(fake.clone(), Arc::new(NoAssets), w, cx));
    cx.update(|w,cx|view.update(cx,|v,cx|{
        let mut wire=reply(json!({"type":"Form","children":[{"type":"Form.PasswordField","props":{"id":"secret","title":"Password","required":true}},{"type":"Form.TagPicker","props":{"id":"tags"},"children":[{"type":"Form.TagPicker.Item","props":{"title":"One","value":"one"}}]}]}));wire["actions"]=json!([{"id":"submit","title":"Submit","kind":"submit-form"}]);v.activate(wire,1,w,cx).unwrap();assert!(v.fields["secret"].input.read(cx).options.password);
        v.event(UiEvent::Action("submit".into()),w,cx);assert!(v.error.is_some());assert!(v.job.is_none());
        v.event(UiEvent::ChangeField{id:"secret".into(),value:json!("synthetic-password")},w,cx);v.event(UiEvent::ChangeField{id:"tags".into(),value:json!(["one"])},w,cx);v.event(UiEvent::Action("submit".into()),w,cx);
    }));
    settle(&rt, cx);
    let calls = fake.calls.lock().unwrap();
    let a = &calls
        .iter()
        .find(|(c, _)| *c == "extension:invoke-action")
        .unwrap()
        .1[0];
    assert_eq!(a["formValues"]["secret"], "synthetic-password");
    assert_eq!(a["formValues"]["tags"], json!(["one"]));
}
#[test]
fn diagnostics_are_not_desktop_commands_through_sixty_sliding_records() {
    use tezbar_ui_model::extensions::runtime::WireEffect;
    let mut s = RuntimeSession::new(
        TreeReply::from_wire(reply(
            json!({"type":"Detail","props":{"markdown":"Records"}}),
        ))
        .unwrap(),
        0,
    )
    .unwrap();
    for end in 1u64..=60 {
        let mut updated = reply(json!({"type":"Detail","props":{"markdown":"Records"}}));
        updated["effectSequence"] = json!(end);
        updated["effects"] = serde_json::to_value(
            (end.saturating_sub(49)..=end)
                .map(|n| WireEffect::Clipboard {
                    value: format!("copy:{n}"),
                })
                .collect::<Vec<_>>(),
        )
        .unwrap();
        let Effect::Refresh(token) = s.invalidate("session", Some("generation"), end).unwrap()
        else {
            panic!("refresh")
        };
        s.refresh_finished(&token, Some(TreeReply::from_wire(updated).unwrap()), end)
            .unwrap();
        assert_eq!(s.drain_effects().count(), 0);
    }
}
#[test]
fn row_projection_preserves_production_fallback_ids_and_section_values() {
    let s=RuntimeSession::new(TreeReply::from_wire(reply(json!({"type":"List","children":[{"type":"List.Section","props":{"title":"Group"},"children":[{"type":"List.Item","props":{"title":"No id"}}]}]}))).unwrap(),0).unwrap();
    let rows = view::rows(&s);
    assert_eq!(rows[0].id, s.filtered_ids()[0]);
    assert_eq!(rows[0].section.as_deref(), Some("Group"));
}

#[gpui::test]
fn actual_search_keys_filter_rows_and_actions_without_render_requests(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let fake = Arc::new(Fake::default());
    let (view, cx) =
        cx.add_window_view(|w, cx| RuntimeView::new(fake.clone(), Arc::new(NoAssets), w, cx));
    cx.update(|w,cx|view.update(cx,|v,cx|{
        let mut wire=reply(json!({"type":"List","props":{"searchBarPlaceholder":"Find native rows"},"children":[{"type":"List.Item","props":{"id":"a","title":"Alpha","keywords":["one"]}},{"type":"List.Item","props":{"id":"b","title":"Beta"}}]}));
        wire["actions"]=json!([{"id":"copy","title":"Copy result","kind":"copy"},{"id":"remove","title":"Remove result","style":"destructive","kind":"action"}]);v.activate(wire,1,w,cx).unwrap();
    }));
    settle(&rt, cx);
    cx.simulate_input("Beta");
    cx.run_until_parked();
    cx.read(|cx| assert_eq!(view.read(cx).rows.len(), 1));
    cx.read(|cx| assert_eq!(view.read(cx).rows[0].id, "b"));
    assert!(fake.calls.lock().unwrap().is_empty());
    cx.update(|w, cx| view.update(cx, |v, cx| v.event(UiEvent::OpenActions, w, cx)));
    cx.simulate_input("Remove");
    cx.run_until_parked();
    cx.update(|w, cx| assert!(view.read(cx).action_search.focus_handle(cx).is_focused(w)));
    cx.simulate_keystrokes("enter");
    settle(&rt, cx);
    assert_eq!(
        fake.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|(c, _)| *c == "extension:invoke-action")
            .count(),
        1
    );
}

#[gpui::test]
fn large_lists_reuse_rows_on_selection_and_rebuild_on_search(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let fake = Arc::new(Fake::default());
    let (view, cx) =
        cx.add_window_view(|w, cx| RuntimeView::new(fake.clone(), Arc::new(NoAssets), w, cx));
    let items: Vec<Value> = (0..1500)
        .map(|i| json!({"type":"List.Item","props":{"id":format!("r{i}"),"title":format!("Row {i}")}}))
        .collect();
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            let root = json!({"type":"List","children":[{"type":"List.Section","props":{"title":"All"},"children":items}]});
            v.activate(reply(root), 1, w, cx).unwrap()
        })
    });
    settle(&rt, cx);
    let built = cx.read(|cx| view.read(cx).rows.as_ptr());
    cx.update(|w, cx| view.update(cx, |v, cx| v.event(UiEvent::Select("r7".into()), w, cx)));
    cx.simulate_keystrokes("down down");
    cx.run_until_parked();
    cx.read(|cx| {
        let v = view.read(cx);
        assert_eq!(v.rows.len(), 1500);
        assert_eq!(v.rows.as_ptr(), built, "moving the selection must not rebuild rows");
        assert_eq!(v.session.as_ref().unwrap().selection.as_deref(), Some("r9"));
        assert_eq!(v.rows[0].section.as_deref(), Some("All"));
    });
    cx.simulate_input("Row 149");
    cx.run_until_parked();
    cx.read(|cx| {
        let v = view.read(cx);
        let ids: Vec<_> = v.rows.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids.len(), 11, "Row 149 and Row 1490..1499");
        assert_eq!(ids[0], "r149");
    });
    assert!(fake.calls.lock().unwrap().is_empty());
}

#[gpui::test]
fn hidden_runtime_releases_owned_images_and_has_no_event_driven_timer(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let fake = Arc::new(Fake::default());
    let (view, cx) =
        cx.add_window_view(|w, cx| RuntimeView::new(fake.clone(), Arc::new(NoAssets), w, cx));
    cx.update(|w,cx|view.update(cx,|v,cx|{v.activate(reply(json!({"type":"Detail","props":{"markdown":"![Image](https://example.invalid/image.png)"}})),1,w,cx).unwrap();assert!(v.timer.is_none());v.set_visible(false,w,cx);assert!(v.scope.is_none());v.core_event(&CoreEvent::Other{channel:"extension:session-invalidated".into(),payload:json!({"sessionId":"session","generation":"generation","revision":1})},w,cx);assert!(v.job.is_none());assert!(v.timer.is_none());v.set_visible(true,w,cx);}));
    settle(&rt, cx);
    assert_eq!(
        fake.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|(c, _)| *c == "extension:refresh-session")
            .count(),
        1
    );
}

#[gpui::test]
fn queued_native_controls_keep_emit_source_and_reject_prior_visibility(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let fake = Arc::new(Fake::default());
    let (view, cx) = cx.add_window_view(|w, cx| RuntimeView::new(fake, Arc::new(NoAssets), w, cx));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let record = seen.clone();
    let _sub = cx.update(|_, cx| {
        cx.subscribe(&view, move |_, e: &ExtensionEffectEmission, _| {
            record.lock().unwrap().push(e.generation);
        })
    });
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.activate(
                reply(json!({"type":"Detail","props":{"markdown":"Fixture"}})),
                1,
                w,
                cx,
            )
            .unwrap();
            let old = v.host_generation();
            v.set_visible(false, w, cx);
            v.set_visible(true, w, cx);
            v.core_event(
                &CoreEvent::Other {
                    channel: "extension:ui".into(),
                    payload: json!({"sessionId":"session","source":old,"kind":"close"}),
                },
                w,
                cx,
            );
        })
    });
    settle(&rt, cx);
    assert!(seen.lock().unwrap().is_empty());
    let expected = cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            let source = v.host_generation();
            v.core_event(
                &CoreEvent::Other {
                    channel: "extension:ui".into(),
                    payload: json!({"sessionId":"session","source":source,"kind":"preferences"}),
                },
                w,
                cx,
            );
            v.set_visible(false, w, cx);
            v.set_visible(true, w, cx);
            source
        })
    });
    settle(&rt, cx);
    assert_eq!(*seen.lock().unwrap(), vec![expected]);
}
#[gpui::test]
fn native_wheel_callbacks_from_root_props_are_admitted_and_render_compactly(
    cx: &mut TestAppContext,
) {
    let rt = runtime(cx);
    let fake = Arc::new(Fake::default());
    let (view, cx) =
        cx.add_window_view(|w, cx| RuntimeView::new(fake.clone(), Arc::new(NoAssets), w, cx));
    // The real colour picker: callbacks live only in `nativeColorWheel`, never in `actions`
    // except the save action that the footer shows as "Use Color".
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            let mut wire = reply(json!({"type":"Form","props":{"nativeColorWheel":{
                "hue":26,"saturation":31,"value":100,"alpha":100,"preview":"#FFCDB0",
                "changeActionId":"color-picker:wheel-change","saveActionId":"color-picker:wheel-submit",
                "formats":[{"key":"hex","title":"HEX","value":"#FFCDB0","actionId":"color-picker:wheel-copy:hex"}]}},
                "children":[{"type":"Form.TextField","props":{"id":"hue","title":"Hue (degrees)","value":"26"}}]}));
            wire["actions"] = json!([{"id":"color-picker:wheel-submit","title":"Use Color"}]);
            v.activate(wire, 1, w, cx).unwrap();
            v.wheel_update([120., 30., 100., 100.], w, cx);
            assert_eq!(v.error, None, "wheel change must not report an unavailable action");
        })
    });
    settle(&rt, cx);
    assert!(fake.calls.lock().unwrap().iter().any(|(c, a)| *c == "extension:invoke-action"
        && a[0]["actionId"] == "color-picker:wheel-change"
        && a[0]["formValues"]["hue"] == 120.));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            assert_eq!(v.session.as_ref().unwrap().form.values()["hue"], json!("120"));
            v.event(UiEvent::Action("color-picker:wheel-copy:hex".into()), w, cx);
            assert_eq!(v.error, None, "format copy callback must be admitted");
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("extension-wheel-panel").is_some());
    assert!(cx.debug_bounds("extension-wheel-swatch").is_some());
}
#[test]
fn run_requests_carry_a_launch_context_only_when_given() {
    let run = |launch_context| ExtensionRequest::Run {
        extension: "com.tezbar.native.color-picker".into(),
        command: "color-wheel".into(),
        arguments: Default::default(),
        launch_context,
    };
    let (channel, args) = run(Some(json!({"color":"#3849FF"}))).wire();
    assert_eq!(channel, "extension:run-command");
    assert_eq!(args[0]["launchContext"]["color"], "#3849FF");
    let (_, args) = run(None).wire();
    assert!(args[0].get("launchContext").is_none());
}
#[gpui::test]
fn wheel_fields_sit_beside_the_wheel_and_formats_are_copy_tiles_below(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let fake = Arc::new(Fake::default());
    let (view, cx) =
        cx.add_window_view(|w, cx| RuntimeView::new(fake.clone(), Arc::new(NoAssets), w, cx));
    let formats: Vec<Value> = ["hex", "hex-lower-case", "hex-no-prefix", "rgb", "rgba"]
        .iter()
        .map(|k| json!({"key":k,"title":k.to_uppercase(),"value":"x","actionId":format!("color-picker:wheel-copy:{k}")}))
        .collect();
    let fields: Vec<Value> = ["hue", "saturation", "value", "alpha"]
        .iter()
        .map(|k| json!({"type":"Form.TextField","props":{"id":k,"title":k,"value":"1"}}))
        .collect();
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            let mut wire = reply(json!({"type":"Form","props":{"nativeColorWheel":{
                "hue":235,"saturation":78,"value":100,"alpha":100,"preview":"#3849FF",
                "changeActionId":"color-picker:wheel-change","saveActionId":"color-picker:wheel-submit",
                "formats":formats}},"children":fields}));
            wire["actions"] = json!([{"id":"color-picker:wheel-submit","title":"Use Color"}]);
            v.activate(wire, 1, w, cx).unwrap();
        })
    });
    settle(&rt, cx);
    let bounds = |cx: &mut VisualTestContext, s: &'static str| cx.debug_bounds(s).expect(s);
    let wheel = bounds(cx, "extension-wheel-panel");
    let card = bounds(cx, "extension-wheel-fields");
    let grid = bounds(cx, "extension-wheel-formats");
    // The four fields fill the card beside the wheel (it grows to hold them), and
    // nothing but the format grid follows the wheel row.
    assert!(card.left() > wheel.left() && card.bottom() <= wheel.bottom());
    assert!(f32::from(card.size.height) > 4. * 36., "fields live in the side card: {card:?}");
    assert!(grid.top() >= wheel.bottom(), "formats come after the wheel row");
    assert!(f32::from(grid.top() - wheel.bottom()) < 60., "no fields between wheel and formats");
    // Three tiles per row, equal widths; the fifth starts a second row.
    let tile = |cx: &mut VisualTestContext, i: usize| {
        cx.debug_bounds(Box::leak(format!("wheel-format-{i}").into_boxed_str()))
            .unwrap()
    };
    let (a, b, c, d) = (tile(cx, 0), tile(cx, 1), tile(cx, 2), tile(cx, 3));
    assert_eq!(a.top(), c.top());
    assert!(a.right() < b.left() && b.right() < c.left());
    assert!((f32::from(a.size.width) - f32::from(c.size.width)).abs() < 1.);
    assert!(d.top() > a.bottom() && (f32::from(d.left()) - f32::from(a.left())).abs() < 1.);
    // Clicking a tile copies in that format.
    cx.simulate_click(d.center(), Modifiers::none());
    settle(&rt, cx);
    assert!(fake.calls.lock().unwrap().iter().any(|(c, a)| *c == "extension:invoke-action"
        && a[0]["actionId"] == "color-picker:wheel-copy:rgb"));
}
#[gpui::test]
fn dragging_the_wheel_sends_every_step_without_an_unavailable_banner(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let fake = Arc::new(Fake::default());
    let (view, cx) =
        cx.add_window_view(|w, cx| RuntimeView::new(fake.clone(), Arc::new(NoAssets), w, cx));
    // Exactly what Color Picker 1.0.x sends: both wheel callbacks declared as form submits.
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            let mut wire = reply(json!({"type":"Form","props":{"nativeColorWheel":{
                "hue":0,"saturation":100,"value":100,"alpha":100,"preview":"#FF0000",
                "changeActionId":"color-picker:wheel-change","saveActionId":"color-picker:wheel-submit",
                "formats":[]}},
                "children":[{"type":"Form.TextField","props":{"id":"hue","title":"Hue (degrees)","value":"0"}}]}));
            wire["actions"] = json!([
                {"id":"color-picker:wheel-submit","title":"Use Color","kind":"submit-form"},
                {"id":"color-picker:wheel-change","title":"Update Color Wheel","kind":"submit-form"}]);
            v.activate(wire, 1, w, cx).unwrap();
            // Pointer moves arrive faster than the extension answers.
            for hue in [10., 20., 30., 40.] {
                v.wheel_update([hue, 50., 100., 100.], w, cx);
                assert_eq!(v.error, None, "drag step {hue} was refused");
                assert_eq!(v.wheel_values()[0], hue, "the marker follows the pointer");
            }
        })
    });
    settle(&rt, cx);
    let calls = fake.calls.lock().unwrap();
    let last = calls
        .iter()
        .filter(|(c, a)| *c == "extension:invoke-action" && a[0]["actionId"] == "color-picker:wheel-change")
        .last()
        .expect("drag steps reach the extension");
    assert_eq!(last.1[0]["formValues"]["hue"], 40., "the final position is never dropped");
}
#[gpui::test]
fn bars_of_the_glass_wheel_are_dragged_and_typed_numbers_move_the_colour(cx: &mut TestAppContext) {
    use super::color_wheel::bar_value;
    assert_eq!(bar_value(-5., 120., 20., 100.), 0.);
    assert_eq!(bar_value(60., 120., 20., 100.), 50.);
    assert_eq!(bar_value(500., 120., 20., 359.), 359.);

    let rt = runtime(cx);
    let fake = Arc::new(Fake::default());
    let (view, cx) =
        cx.add_window_view(|w, cx| RuntimeView::new(fake.clone(), Arc::new(NoAssets), w, cx));
    cx.update(|w, _| tezbar_ui::tokens::set_glass_window(Some(w)));
    let fields: Vec<Value> = [("hue", "10"), ("saturation", "80"), ("value", "90"), ("alpha", "100")]
        .iter()
        .map(|(k, v)| json!({"type":"Form.TextField","props":{"id":k,"title":k,"value":v}}))
        .collect();
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            let mut wire = reply(json!({"type":"Form","props":{"nativeColorWheel":{
                "hue":10,"saturation":80,"value":90,"alpha":100,"preview":"#E6432E",
                "changeActionId":"color-picker:wheel-change","saveActionId":"color-picker:wheel-submit",
                "formats":[{"key":"hex","title":"HEX","value":"x","actionId":"color-picker:wheel-copy:hex"}]}},
                "children":fields}));
            wire["actions"] = json!([
                {"id":"color-picker:wheel-submit","title":"Use Color","kind":"submit-form"},
                {"id":"color-picker:wheel-change","title":"Update","kind":"submit-form"}]);
            v.activate(wire, 1, w, cx).unwrap();
        })
    });
    settle(&rt, cx);
    let bar = cx.debug_bounds("wheel-bar-alpha").expect("bars on glass");
    cx.simulate_mouse_down(bar.center(), MouseButton::Left, Modifiers::none());
    assert_eq!(view.read_with(cx, |v, _| v.wheel_values()), [10., 80., 90., 50.]);
    // Half opacity reaches the formats, and the drag goes on outside the bar.
    let formats = |v: &RuntimeView| v.color_formats();
    assert!(view.read_with(cx, |v, _| formats(v).iter().any(|r| r.value.contains("0.5"))));
    let below = point(bar.left() - px(40.), bar.bottom() + px(30.));
    cx.simulate_mouse_move(below, MouseButton::Left, Modifiers::none());
    assert_eq!(view.read_with(cx, |v, _| v.wheel_values())[3], 0.);
    cx.simulate_mouse_up(below, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(bar.center(), None, Modifiers::none());
    assert_eq!(view.read_with(cx, |v, _| v.wheel_values())[3], 0., "released");

    let typed = |text: &str, cx: &mut VisualTestContext| {
        let event = UiEvent::ChangeField { id: "hue".into(), value: json!(text) };
        cx.update(|w, cx| view.update(cx, |v, cx| v.event(event, w, cx)));
        view.read_with(cx, |v, _| v.wheel_values()[0])
    };
    assert_eq!(typed("200", cx), 200.);
    // Not a hue, or not finished: the wheel stays and the text is left alone.
    for text in ["", "5.", "999", "red"] {
        assert_eq!(typed(text, cx), 200., "{text:?}");
    }
    cx.update(|_, _| tezbar_ui::tokens::set_glass_window(None));
}
/// Answers every action with the same screen, as Color Picker's Color Wheel does for Back.
struct RedrawsOnBack {
    calls: Mutex<Vec<(&'static str, Vec<Value>)>>,
    screen: Value,
}
impl ExtensionTransport for RedrawsOnBack {
    fn send(&self, r: ExtensionRequest) -> ExtensionFuture {
        let (channel, args) = r.wire();
        self.calls.lock().unwrap().push((channel, args));
        let reply = if channel == "extension:invoke-action" {
            self.screen.clone()
        } else {
            json!({"ok":true,"mode":"unchanged"})
        };
        Box::pin(async move { Ok(reply) })
    }
    fn drain(&self) -> ExtensionFuture {
        Box::pin(async { Ok(json!(true)) })
    }
}
#[gpui::test]
fn escape_leaves_a_wheel_whose_back_action_redraws_the_same_screen(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let screen = reply(json!({"type":"Form","props":{
        "backActionId":"color-picker:back",
        "nativeColorWheel":{"hue":26,"saturation":31,"value":100,"alpha":100,"preview":"#FFCDB0",
            "changeActionId":"color-picker:wheel-change","saveActionId":"color-picker:wheel-submit","formats":[]}},
        "children":[]}));
    let fake = Arc::new(RedrawsOnBack {
        calls: Mutex::default(),
        screen: screen.clone(),
    });
    let (view, cx) =
        cx.add_window_view(|w, cx| RuntimeView::new(fake.clone(), Arc::new(NoAssets), w, cx));
    let backs = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = backs.clone();
    let _subscription = cx.update(|_, cx| {
        cx.subscribe(&view, move |_, e: &ExtensionEffectEmission, _| {
            if matches!(e.effect, ExtensionEffect::Back) {
                seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
        })
    });
    cx.update(|w, cx| view.update(cx, |v, cx| v.activate(screen, 1, w, cx).unwrap()));
    settle(&rt, cx);
    cx.update(|w, cx| view.update(cx, |v, cx| v.event(UiEvent::Back, w, cx)));
    settle(&rt, cx);
    assert!(
        fake.calls.lock().unwrap().iter().any(|(c, a)| *c == "extension:invoke-action"
            && a[0]["actionId"] == "color-picker:back"),
        "the extension's own Back runs first"
    );
    assert_eq!(
        backs.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "Back must leave when the extension answers with the same screen"
    );
}
#[test]
fn wheel_texture_is_a_continuous_borderless_disc_in_bgra() {
    use super::color_wheel::wheel_pixels;
    let d = 200;
    let img = wheel_pixels(d, 1.);
    let px = |x: u32, y: u32| img.get_pixel(x, y).0; // [b, g, r, a]
    // Corners are fully transparent: no square backdrop or border.
    assert_eq!(px(0, 0)[3], 0);
    assert_eq!(px(d - 1, d - 1)[3], 0);
    // Centre is white; just inside the top rim is pure red (hue 0°, 100 % saturation).
    let c = px(d / 2, d / 2);
    assert!(c[0] > 240 && c[1] > 240 && c[2] > 240 && c[3] == 255, "{c:?}");
    let top = px(d / 2, 2);
    assert!(top[2] == 255 && top[0] < 20 && top[1] < 20, "BGRA red at the top: {top:?}");
    // Right edge is hue 90° (yellow-green): green full, red half, blue none.
    let right = px(d - 3, d / 2);
    assert!(right[1] == 255 && right[0] < 10 && (110..150).contains(&right[2]), "{right:?}");
    // The rim fades over about a pixel (anti-aliased) instead of a hard stair-step.
    let soft = img.pixels().filter(|p| (1..255).contains(&p.0[3])).count();
    assert!(soft > 300, "the rim should be anti-aliased all round, got {soft} soft pixels");
    // Neighbouring pixels change smoothly: no wedge seams.
    let row: Vec<_> = (60..140).map(|x| px(x, 40)).collect();
    assert!(row.windows(2).all(|p| (0..3).all(|i| p[0][i].abs_diff(p[1][i]) <= 12)));
}
#[test]
fn wheel_coordinates_round_and_pin_to_the_rim_only_while_dragging() {
    use super::color_wheel::wheel_coordinates;
    assert_eq!(wheel_coordinates(0., -50., 100., false), Some((0., 50.)));
    assert_eq!(wheel_coordinates(100., 0., 100., false), Some((90., 100.)));
    // Outside the disc: a press is ignored, a drag pins to the rim at the same angle.
    assert_eq!(wheel_coordinates(0., 150., 100., false), None);
    assert_eq!(wheel_coordinates(0., 150., 100., true), Some((180., 100.)));
    assert_eq!(wheel_coordinates(-300., 0., 100., true), Some((270., 100.)));
    // Whole numbers only, so fields never show long fractions.
    let (h, s) = wheel_coordinates(13.7, -41.2, 100., false).unwrap();
    assert_eq!((h.fract(), s.fract()), (0., 0.));
}
#[gpui::test]
fn native_wheel_and_file_results_use_actual_form_callback_and_visibility_tickets(
    cx: &mut TestAppContext,
) {
    let rt = runtime(cx);
    let fake = Arc::new(Fake::default());
    let (view, cx) =
        cx.add_window_view(|w, cx| RuntimeView::new(fake.clone(), Arc::new(NoAssets), w, cx));
    cx.update(|w,cx|view.update(cx,|v,cx|{
        let mut wire=reply(json!({"type":"Form","props":{"nativeColorWheel":{"hue":0,"saturation":100,"value":100,"alpha":1,"changeActionId":"wheel"}},"children":[{"type":"Form.FilePicker","props":{"id":"files","allowMultipleSelection":true}}]}));
        wire["actions"]=json!([{"id":"wheel","title":"Update wheel"}]);v.activate(wire,1,w,cx).unwrap();
        v.wheel_update([120.,30.,40.,1.],w,cx);
    }));
    settle(&rt, cx);
    assert!(
        fake.calls
            .lock()
            .unwrap()
            .iter()
            .any(|(c, a)| *c == "extension:invoke-action"
                && a[0]["formValues"]["hue"] == 120.
                && a[0]["formValues"]["saturation"] == 30.)
    );
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.event(UiEvent::PickFiles("files".into()), w, cx);
            let ticket = v.next_ticket;
            v.set_visible(false, w, cx);
            v.set_visible(true, w, cx);
            v.files_chosen(ticket, Ok(vec!["/fixture/late".into()]), w, cx);
            assert_eq!(
                v.session.as_ref().unwrap().form.values()["files"],
                json!([])
            );
            v.event(UiEvent::PickFiles("files".into()), w, cx);
            let ticket = v.next_ticket;
            v.files_chosen(
                ticket,
                Ok(vec!["/fixture/a".into(), "/fixture/b".into()]),
                w,
                cx,
            );
            assert_eq!(
                v.session.as_ref().unwrap().form.values()["files"],
                json!(["/fixture/a", "/fixture/b"])
            );
        })
    });
}

#[gpui::test]
fn color_detail_formats_use_canonical_rust_rows_and_full_owned_copy(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let fake = Arc::new(Fake::default());
    let (view, cx) =
        cx.add_window_view(|w, cx| RuntimeView::new(fake.clone(), Arc::new(NoAssets), w, cx));
    cx.update(|w,cx|view.update(cx,|v,cx|{
        v.activate(reply(json!({"type":"Detail","props":{"markdown":"![Color wheel](pixel.png)","initialColor":{"red":0,"green":1,"blue":0,"alpha":0.5}}})),1,w,cx).unwrap();
        assert_eq!(v.color_formats().len(),9);
        assert_eq!(v.color_formats()[0].value,"#00FF00");
        assert_eq!(v.color_formats()[5].value,"rgba(0, 255, 0, 0.5)");
        v.copy_color_format("rgba",cx);
        v.wheel_update([240.,100.,100.,0.5],w,cx);
        assert_eq!(v.color_formats()[0].value,"#0000FF");
    }));
    settle(&rt, cx);
    assert!(
        fake.calls
            .lock()
            .unwrap()
            .iter()
            .any(|(channel, args)| *channel == "clipboard:write"
                && args[0] == "rgba(0, 255, 0, 0.5)")
    );
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.set_visible(false, w, cx);
            v.copy_color_format("hex", cx);
        })
    });
    assert_eq!(
        fake.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|(c, _)| *c == "clipboard:write")
            .count(),
        1
    );
}

#[gpui::test]
fn review_m9_action_panel_scrolls_across_sections_and_resets_on_reopen(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let fake = Arc::new(Fake::default());
    let (view, cx) =
        cx.add_window_view(|w, cx| RuntimeView::new(fake.clone(), Arc::new(NoAssets), w, cx));
    let mut wire = reply(json!({"type":"Detail","props":{"markdown":"Actions"}}));
    wire["actions"]=json!((0..24).map(|i|json!({"id":format!("a{i}"),"title":format!("Action {i}"),"section":if i<12 {"First"} else {"Second"}})).collect::<Vec<_>>());
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.activate(wire, 1, w, cx).unwrap();
            v.event(UiEvent::OpenActions, w, cx);
        })
    });
    settle(&rt, cx);
    for _ in 0..18 {
        cx.simulate_keystrokes("down");
    }
    settle(&rt, cx);
    view.read_with(cx, |v, cx| {
        assert_eq!(v.action_index, 18);
        let scroll = v.action_scroll.0.borrow();
        let offset = f32::from(scroll.base_handle.offset().y);
        let height = f32::from(scroll.base_handle.bounds().size.height);
        let selected_row = v.action_rows_for_test_index(cx);
        assert!(offset < 0., "selected action must scroll its real viewport");
        let top = selected_row as f32 * tezbar_ui::tokens::ROW + offset;
        assert!(
            top >= 0. && top + tezbar_ui::tokens::ROW <= height + 1.,
            "selected action outside viewport: {top}/{height}"
        );
    });
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.event(UiEvent::CloseActions, w, cx);
            v.event(UiEvent::OpenActions, w, cx);
        })
    });
    settle(&rt, cx);
    view.read_with(cx, |v, _| {
        assert_eq!(v.action_index, 0);
        assert_eq!(
            f32::from(v.action_scroll.0.borrow().base_handle.offset().y),
            0.
        );
    });
}
#[gpui::test]
fn review_m9_dropdown_keeps_groups_current_choice_keyboard_and_escape(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let fake = Arc::new(Fake::default());
    let (view, cx) =
        cx.add_window_view(|w, cx| RuntimeView::new(fake.clone(), Arc::new(NoAssets), w, cx));
    let wire = reply(
        json!({"type":"List","props":{"searchBarAccessory":{"type":"List.Dropdown","props":{"actionId":"filter","value":"jp"},"children":[{"type":"List.Dropdown.Section","props":{"title":"Countries"},"children":[{"type":"List.Dropdown.Item","props":{"title":"Kazakhstan","value":"kz"}},{"type":"List.Dropdown.Item","props":{"title":"Japan","value":"jp"}}]}]}},"children":[{"type":"List.Item","props":{"id":"a","title":"A"}}]}),
    );
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.activate(wire, 1, w, cx).unwrap();
            let (_, selected, items) = v.dropdown_choices().unwrap();
            assert_eq!(selected, "jp");
            assert_eq!(items[0].0.as_deref(), Some("Countries"));
            v.dropdown_focus.focus(w, cx);
            cx.notify();
        })
    });
    settle(&rt, cx);
    let enter = Keystroke::parse("enter").unwrap();
    cx.simulate_event(KeyDownEvent {
        keystroke: enter.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(KeyUpEvent {
        keystroke: enter.clone(),
    });
    assert!(
        view.read_with(cx, |v, _| v.dropdown_open),
        "native keyboard click opens the current-choice dropdown exactly once"
    );
    settle(&rt, cx);
    cx.simulate_keystrokes("up");
    cx.simulate_event(KeyDownEvent {
        keystroke: enter.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(KeyUpEvent { keystroke: enter });
    settle(&rt, cx);
    assert!(!view.read_with(cx, |v, _| v.dropdown_open));
    assert!(
        fake.calls
            .lock()
            .unwrap()
            .iter()
            .any(|(channel, args)| *channel == "extension:invoke-action"
                && args[0]["actionId"] == "filter"
                && args[0]["formValues"]["value"] == "kz")
    );
    cx.update(|_, cx| {
        view.update(cx, |v, cx| {
            v.dropdown_open = true;
            cx.notify();
        })
    });
    cx.simulate_keystrokes("escape");
    assert!(!view.read_with(cx, |v, _| v.dropdown_open));
}
#[gpui::test]
fn review_m9_grid_sections_use_same_ranges_for_render_selection_and_leases(
    cx: &mut TestAppContext,
) {
    let rt = runtime(cx);
    let fake = Arc::new(Fake::default());
    let (view, cx) = cx.add_window_view(|w, cx| RuntimeView::new(fake, Arc::new(NoAssets), w, cx));
    let section = |title: &str, start: usize, n: usize| json!({"type":"Grid.Section","props":{"title":title},"children":(start..start+n).map(|i|json!({"type":"Grid.Item","props":{"id":format!("g{i}"),"title":format!("Item {i}")}})).collect::<Vec<_>>()});
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.activate(
                reply(
                    json!({"type":"Grid","children":[section("First",0,2),section("Second",2,6)]}),
                ),
                1,
                w,
                cx,
            )
            .unwrap()
        })
    });
    settle(&rt, cx);
    assert_eq!(
        view.read_with(cx, |v, _| v.grid_ranges()),
        vec![0..2, 2..6, 6..8]
    );
    cx.simulate_keystrokes("down");
    assert_eq!(
        view.read_with(cx, |v, _| v.session.as_ref().unwrap().selection.clone()),
        Some("g2".into())
    );
}

#[gpui::test]
fn chosen_menubar_lifetime_survives_hide_switch_and_temporary_empty_root(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let fake = Arc::new(Fake::default());
    let (view, cx) =
        cx.add_window_view(|w, cx| RuntimeView::new(fake.clone(), Arc::new(NoAssets), w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.activate(
                reply(json!({"type":"MenuBarExtra","props":{"title":"Background"}})),
                1,
                w,
                cx,
            )
            .unwrap();
            v.set_visible(false, w, cx);
            v.set_visible(true, w, cx);
            let event = v
                .session
                .as_mut()
                .unwrap()
                .invalidate("session", Some("generation"), 100)
                .unwrap();
            let Effect::Refresh(token) = event else {
                panic!("expected owned refresh")
            };
            v.complete(
                token,
                Ok(reply(
                    json!({"type":"Detail","props":{"markdown":"Temporarily no menu"}}),
                )),
                false,
                w,
                cx,
            );
            assert!(v.retained_background);
            let mut ordinary = reply(json!({"type":"List"}));
            ordinary["sessionId"] = json!("ordinary");
            v.activate(ordinary, 2, w, cx).unwrap();
        })
    });
    settle(&rt, cx);
    assert!(
        !fake
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|(c, _)| *c == "extension:dispose-session")
    );
    cx.update(|_, cx| view.update(cx, |v, cx| v.dispose(cx)));
    settle(&rt, cx);
    let calls = fake.calls.lock().unwrap();
    let disposed = calls
        .iter()
        .filter(|(c, _)| *c == "extension:dispose-session")
        .collect::<Vec<_>>();
    assert_eq!(disposed.len(), 1);
    assert_eq!(disposed[0].1[0]["sessionId"], "ordinary");
}

#[test]
fn dropdown_caption_resolves_option_not_container_or_section() {
    let root: Node = serde_json::from_value(json!({"type":"Form.Dropdown",
        "props":{"id":"source","title":"","value":"new"},"children":[
        {"type":"Form.Dropdown.Section","props":{"title":"History","value":"new"},"children":[
        {"type":"Form.Dropdown.Item","props":{"value":"new","title":"New Test String"}}]}]})).unwrap();
    let mut nodes = vec![];
    root.visit(&mut nodes);
    assert_eq!(view::selected_option_title(&nodes, &json!("new")), Some("New Test String"));
    assert_eq!(view::selected_option_title(&nodes, &json!("missing")), None);
    assert_eq!(root.string("title"), Some(""));
}

#[test]
fn static_form_content_preserves_real_labels_without_exposing_generated_ids() {
    for (kind, title, expected) in [
        ("Form.Description", None, ""),
        ("Form.Description", Some("Statistics"), "Statistics"),
        ("Form.TextField", Some("Password"), "Password"),
        ("Form.TextField", Some(""), ""),
        ("Form.TextField", None, "input"),
    ] {
        let mut props = json!({});
        if let Some(title) = title { props["title"] = json!(title); }
        let node: Node = serde_json::from_value(json!({"type":kind,"props":props})).unwrap();
        assert_eq!(view::form_label(&node, "input"), expected);
    }
}
#[gpui::test]
fn native_navigation_is_session_generation_and_boolean_scoped(cx: &mut TestAppContext) {
    let rt=runtime(cx);let fake=Arc::new(Fake::default());
    let (view,cx)=cx.add_window_view(|w,cx|RuntimeView::new(fake,Arc::new(NoAssets),w,cx));
    let seen=Arc::new(Mutex::new(Vec::new()));let record=seen.clone();
    let _sub=cx.update(|_,cx|cx.subscribe(&view,move|_,e:&ExtensionEffectEmission,_|{
        if let ExtensionEffect::PopToRoot{clear_search}=e.effect {record.lock().unwrap().push(clear_search);}
    }));
    cx.update(|w,cx|view.update(cx,|v,cx|{
        let mut wire=reply(json!({"type":"Detail","props":{"markdown":"fixture"}}));wire["generation"]=json!("current");v.activate(wire,1,w,cx).unwrap();
        for payload in [json!({"sessionId":"other","generation":"current","clearSearch":true}),json!({"sessionId":"session","generation":"stale","clearSearch":true}),json!({"sessionId":"session","generation":"current","clearSearch":"true"}),json!({"sessionId":"session","generation":"current","clearSearch":false})] {
            v.core_event(&CoreEvent::Other{channel:"extension:native-navigation".into(),payload},w,cx);
        }
    }));settle(&rt,cx);assert_eq!(*seen.lock().unwrap(),vec![false]);
}
#[gpui::test]
fn form_submission_reports_focused_field_after_action_panel(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let fake = Arc::new(Fake::default());
    let (view, cx) = cx.add_window_view(|w, cx| RuntimeView::new(fake.clone(), Arc::new(NoAssets), w, cx));
    cx.update(|w, cx| view.update(cx, |v, cx| {
        let mut wire = reply(json!({
            "type":"Form", "props":{"focusedFieldId":"first"},
            "children":[
                {"type":"Form.TextField","props":{"id":"first","value":"1"}},
                {"type":"Form.TextField","props":{"id":"second","value":"2"}}
            ]
        }));
        wire["actions"] = json!([{"id":"copy","title":"Copy Focused","kind":"submit-form"}]);
        v.activate(wire, 1, w, cx).unwrap();
        assert!(v.fields["first"].input.focus_handle(cx).is_focused(w));
        v.fields["second"].input.focus_handle(cx).focus(w, cx);
        for (key, modifiers) in [
            ("escape", gpui::Modifiers::default()),
            (
                "k",
                gpui::Modifiers {
                    platform: cfg!(target_os = "macos"),
                    control: cfg!(not(target_os = "macos")),
                    ..Default::default()
                },
            ),
        ] {
            v.event(UiEvent::OpenActions, w, cx);
            v.key(
                &KeyDownEvent {
                    keystroke: gpui::Keystroke {
                        key: key.into(),
                        key_char: None,
                        modifiers,
                    },
                    is_held: false,
                    prefer_character_input: false,
                },
                w,
                cx,
            );
            assert!(!v.session.as_ref().unwrap().action_panel);
            assert!(v.fields["second"].input.focus_handle(cx).is_focused(w));
        }
        v.event(UiEvent::OpenActions, w, cx);
        v.event(UiEvent::Action("copy".into()), w, cx);
    }));
    settle(&rt, cx);
    let calls = fake.calls.lock().unwrap();
    assert!(calls.iter().any(|(channel, args)| *channel == "extension:invoke-action"
        && args[0]["formValues"]["_focusedField"] == "second"
        && args[0]["formValues"]["second"] == "2"));
}
#[gpui::test]
fn section_titles_have_lines_of_their_own_and_rows_stay_evenly_spaced(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let fake = Arc::new(Fake::default());
    let (view, cx) = cx.add_window_view(|w, cx| RuntimeView::new(fake, Arc::new(NoAssets), w, cx));
    let section = |title: &str, rows: std::ops::Range<usize>| json!({"type":"List.Section","props":{"title":title},"children":rows.map(|i|json!({"type":"List.Item","props":{"id":format!("r{i}"),"title":format!("Item {i}")}})).collect::<Vec<_>>()});
    let root = json!({"type":"List","children":[section("First",0..2),section("",2..3),section("Third",3..5)]});
    cx.update(|w, cx| view.update(cx, |v, cx| v.activate(reply(root), 1, w, cx).unwrap()));
    settle(&rt, cx);
    let lines = view.read_with(cx, |v, _| v.lines());
    let expected = [Err("First".to_owned()), Ok(0), Ok(1), Ok(2), Err("Third".into()), Ok(3), Ok(4)];
    assert_eq!(lines, expected);
    let mut top = |i: usize| {
        let id: &'static str = Box::leak(format!("extension-row-r{i}").into_boxed_str());
        f32::from(cx.debug_bounds(id).expect(id).origin.y)
    };
    let step = top(1) - top(0);
    assert!(step > 0.);
    assert_eq!(top(2) - top(1), step);
    assert_eq!(top(3) - top(2), 2. * step);
    assert_eq!(top(4) - top(3), step);
    view.read_with(cx, |v, _| {
        assert_eq!(v.rows_among(0, 20), 0..5);
        assert_eq!(v.rows_among(0, 3), 0..2);
        assert_eq!(v.rows_among(4, 2), 3..4);
        assert_eq!(v.rows_among(9, 2), 5..5);
    });
}
#[test]
fn shortcuts_of_actions_read_like_the_ones_of_the_system() {
    let glyphs = |modifiers: &[&str], key| {
        let modifiers: Vec<String> = modifiers.iter().map(|m| (*m).to_owned()).collect();
        super::view::shortcut_glyphs(&modifiers, key)
    };
    assert_eq!(glyphs(&["cmd"], Some("r")), "\u{2318}R");
    assert_eq!(glyphs(&["cmd", "shift"], Some("return")), "\u{21e7}\u{2318}\u{21b5}");
    assert_eq!(glyphs(&[], None), "");
}
