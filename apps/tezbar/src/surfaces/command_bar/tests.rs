use super::*;
use ::core::prelude::v1::test;
#[::core::prelude::v1::test]
fn wire_activation_keeps_identity_and_one_based_rank() {
    let (channel, args) = Request::Activate {
        action: json!({"type":"copy-text","text":"fixture"}),
        query: "q".into(),
        rank: 3,
        result_id: "snippet:fixture".into(),
    }
    .wire();
    assert_eq!(channel, "search:execute");
    assert_eq!(args.len(), 1);
    assert_eq!(args[0]["context"]["rank"], 3);
    assert_eq!(args[0]["context"]["resultId"], "snippet:fixture");
    assert_eq!(args[0]["action"]["text"], "fixture");
}

#[derive(Default)]
struct Fixture {
    calls: std::sync::Mutex<Vec<(String, Vec<Value>)>>,
    fail: bool,
}
impl RequestAdapter for Fixture {
    fn send(
        &self,
        request: Request,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Value, String>> + Send>> {
        let (channel, args) = request.wire();
        self.calls.lock().unwrap().push((channel.into(), args));
        let fail = self.fail;
        Box::pin(async move {
            if fail {
                Err("Synthetic failure".into())
            } else if channel == "timers:list" { Ok(json!([]))
            } else {
                Ok(json!({"ok":true}))
            }
        })
    }
}
fn runtime(cx: &mut TestAppContext) -> tokio::runtime::Runtime {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    cx.update(|cx| gpui_tokio::init_from_handle(cx, runtime.handle().clone()));
    runtime
}
fn seed(v: &mut Launcher, rows: Vec<Row>) {
    v.ready = true;
    v.visible = true;
    v.model.visible = true;
    v.model.input = "fixture".into();
    v.model.session.commit("fixture".into(), 0);
    v.model.session.take_request(8);
    let generation = v.model.session.generation;
    v.model.update(
        Input::SearchComplete {
            generation,
            result: Ok(rows),
        },
        9,
    );
    v.rows = v.model.display_rows();
    v.path_list_len = v.rows.len();
    v.path_list.reset(v.path_list_len);
}
#[gpui::test]
fn launcher_rows_fill_the_viewport_without_descriptions_pushing_out_accessories(
    cx: &mut TestAppContext,
) {
    let _runtime = runtime(cx);
    let (relay, _rx) = Relay::new();
    let (view, cx) = cx.add_window_view(|w, cx| {
        Launcher::with_adapter(Arc::new(Fixture::default()), relay, None, w, cx)
    });
    cx.update(|_, cx| {
        view.update(cx, |v, cx| {
            let mut short = Row::command("open-notes", "Notes");
            short.category = "native-command".into();
            short.subtitle = "Write a note".into();
            let mut long = Row::command("open-snippets", "A long title ".repeat(30).as_str());
            long.subtitle = "A long description ".repeat(100);
            seed(v, vec![short, long]);
            cx.notify();
        });
    });
    cx.run_until_parked();
    let viewport = cx.update(|w, _| w.viewport_size());
    let first = cx.debug_bounds("result-0").unwrap();
    let second = cx.debug_bounds("result-1").unwrap();
    assert_eq!(first.size.height, px(36.));
    assert_eq!(second.size.height, px(36.));
    // React `.glass-card px-1.5`: 6px list inset on each side, plus the 1px sheet border.
    assert_eq!(first.size.width, viewport.width - px(14.));
    assert_eq!(second.size.width, first.size.width);
    for (text, kind) in [
        ("result-text-0", "result-kind-0"),
        ("result-text-1", "result-kind-1"),
    ] {
        let text = cx.debug_bounds(text).unwrap();
        let tag = cx.debug_bounds(kind).unwrap();
        assert!(text.right() <= tag.origin.x);
        assert!(tag.right() <= first.right());
    }
    assert_eq!(presentation::kind_label("native-command"), "Command");
}
#[gpui::test]
fn native_enter_executes_once_and_failure_keeps_input(cx: &mut TestAppContext) {
    let _runtime = runtime(cx);
    let adapter = Arc::new(Fixture {
        fail: true,
        ..Default::default()
    });
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            let mut row = Row::command("synthetic", "Synthetic");
            row.action = Action::CopyText {
                text: "synthetic".into(),
            };
            seed(v, vec![row]);
            v.input.update(cx, |i, cx| i.set_text("fixture", w, cx));
            v.input.focus_handle(cx).focus(w, cx);
        });
    });
    cx.simulate_keystrokes("enter");
    _runtime.block_on(async {
        for _ in 0..100 {
            cx.run_until_parked();
            tokio::task::yield_now().await;
        }
    });
    assert_eq!(
        view.read_with(cx, |v, _| v.error.clone()).as_deref(),
        Some("Synthetic failure")
    );
    assert!(view.read_with(cx, |v, _| v.visible));
    assert_eq!(view.read_with(cx, |v, _| v.model.input.clone()), "fixture");
    assert_eq!(
        adapter
            .calls
            .lock()
            .unwrap()
            .iter()
            .filter(|c| c.0 == "search:execute")
            .count(),
        1
    );
}
#[gpui::test]
fn real_input_composition_hide_reopen_and_stale_click(cx: &mut TestAppContext) {
    let _runtime = runtime(cx);
    let adapter = Arc::new(Fixture::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            seed(v, vec![Row::command("old", "Old")]);
            let old = v.model.session.generation;
            v.input.update(cx, |i, cx| {
                i.replace_and_mark_text_in_range(None, "に", None, w, cx)
            });
            assert!(adapter.calls.lock().unwrap().is_empty());
            v.hide(w, cx);
            assert!(v.input.read(cx).marked_range.is_none());
            assert!(!v.model.composing);
            v.show(w, cx);
            v.click(old, "command:old".into(), cx);
            assert!(!v.model.session.activating);
        });
    });
    assert!(
        !adapter
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|c| c.0 == "search:execute")
    );
}
#[gpui::test]
fn native_argument_fields_validate_and_tab_without_executing(cx: &mut TestAppContext) {
    let _runtime = runtime(cx);
    cx.update(|cx| tezbar_ui::text_input::bind_keys(cx));
    let adapter = Arc::new(Fixture::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    cx.update(|w,cx|{view.update(cx,|v,cx|{let mut r=Row::command("args","Arguments");r.action=Action::RunExtensionCommand{extension_id:"fixture".into(),command_name:"form".into(),extra:serde_json::from_value(json!({"commandArgumentDefinitions":[{"name":"secret","type":"password","required":true},{"name":"choice","type":"dropdown","required":true,"data":[{"value":"a","title":"A"}]}]})).unwrap()};seed(v,vec![r]);v.input.focus_handle(cx).focus(w,cx);});});
    cx.simulate_keystrokes("enter");
    assert_eq!(
        view.read_with(cx, |v, _| v.form.as_ref().unwrap().inputs.len()),
        2
    );
    cx.simulate_keystrokes("enter");
    assert!(view.read_with(cx, |v, _| v.error.is_some()));
    settle(&_runtime, cx);
    let calls = adapter.calls.lock().unwrap();
    assert!(!calls.iter().any(|(channel, _)| matches!(
        channel.as_str(),
        "extension:run-command" | "search:execute"
    )));
    assert_eq!(
        calls
            .iter()
            .filter(|(channel, _)| channel == "search:record-usage")
            .count(),
        1
    );
    drop(calls);
    cx.simulate_keystrokes("tab");
    assert_eq!(
        view.read_with(cx, |v, _| v.form.as_ref().unwrap().args.selected),
        1
    );
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.key(
                &KeyDownEvent {
                    keystroke: Keystroke::parse("escape").unwrap(),
                    is_held: false,
                    prefer_character_input: false,
                },
                w,
                cx,
            );
        })
    });
    assert!(view.read_with(cx, |v, _| v.form.is_none()));
}
#[gpui::test]
fn native_grid_arrows_and_cmd_p_pin_have_authoritative_identity(cx: &mut TestAppContext) {
    let _runtime = runtime(cx);
    let adapter = Arc::new(Fixture::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter, relay, None, w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            seed(
                v,
                (0..30)
                    .map(|i| Row::command(&format!("app-{i}"), &format!("App {i}")))
                    .collect(),
            );
            v.model.input = "`".into();
            v.input.focus_handle(cx).focus(w, cx);
        })
    });
    cx.simulate_keystrokes("down right");
    assert_eq!(view.read_with(cx, |v, _| v.model.session.selected), 8);
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.key(
                &KeyDownEvent {
                    keystroke: Keystroke::parse(if cfg!(target_os = "macos") {
                        "cmd-p"
                    } else {
                        "ctrl-p"
                    })
                    .unwrap(),
                    is_held: false,
                    prefer_character_input: false,
                },
                w,
                cx,
            )
        })
    });
    assert_eq!(
        view.read_with(cx, |v, _| v.state.pins[0].id.clone()),
        "command:app-8"
    );
}
#[::core::prelude::v1::test]
fn update_actions_are_status_driven_and_downloading_is_inert() {
    use tezbar_update::AppUpdateStatus as S;
    for (s, a) in [
        (S::Idle, Some(UpdateAction::Check)),
        (
            S::Ready {
                version: "1".into(),
            },
            Some(UpdateAction::Restart),
        ),
        (
            S::Available {
                version: "1".into(),
                notes: "".into(),
                release_url: "".into(),
            },
            Some(UpdateAction::Download),
        ),
        (
            S::ManualAvailable {
                version: "1".into(),
                notes: "".into(),
                release_url: "".into(),
                installer_url: "https://example.test/fixture".into(),
            },
            Some(UpdateAction::Installer(
                "https://example.test/fixture".into(),
            )),
        ),
        (
            S::Downloading {
                version: "1".into(),
                downloaded: 1,
                total: Some(2),
            },
            None,
        ),
    ] {
        assert_eq!(presentation::update_action(&s), a);
    }
}

#[gpui::test]
fn render_is_pure_and_result_element_exposes_native_accessibility(cx: &mut TestAppContext) {
    let _runtime = runtime(cx);
    let adapter = Arc::new(Fixture::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    view.update(cx, |v, cx| {
        seed(v, vec![Row::command("synthetic", "Synthetic result")]);
        cx.notify();
    });
    cx.run_until_parked();
    for _ in 0..5 {
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
    }
    assert!(adapter.calls.lock().unwrap().is_empty());
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            let element = v.row_element(0, false, tezbar_ui::tokens::tokens(w), cx);
            assert_eq!(element.a11y_role(), Some(Role::ListBoxOption));
            let mut node = gpui::accesskit::Node::new(Role::ListBoxOption);
            element.write_a11y_info(&mut node);
            assert_eq!(node.label(), Some("Synthetic result"));
            assert_eq!(node.is_selected(), Some(true));
            assert_eq!(node.position_in_set(), Some(1));
            assert_eq!(node.size_of_set(), Some(1));
        })
    });
}
#[gpui::test]
fn ai_submit_preserves_prompt_and_directory_through_typed_navigation(cx: &mut TestAppContext) {
    let _runtime = runtime(cx);
    let adapter = Arc::new(Fixture::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            seed(v, vec![Row::command("__chat-session", "Old chat")]);
            v.model.input = " summarize fixture".into();
            v.input.focus_handle(cx).focus(w, cx);
        })
    });
    cx.simulate_keystrokes("enter");
    view.read_with(cx,|v,_|{assert!(matches!(&v.navigation,Some(Navigation{surface:Surface::AiChat,payload:Payload::Ai{prompt:Some(p),resume:None,..},..})if p=="summarize fixture"));});
    assert!(adapter.calls.lock().unwrap().is_empty());
}
#[gpui::test]
fn sentinels_have_hidden_prefix_and_two_step_escape(cx: &mut TestAppContext) {
    let _runtime = runtime(cx);
    let adapter = Arc::new(Fixture::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter, relay, None, w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.ready = true;
            v.visible = true;
            v.model.visible = true;
            v.edit("!fixture", w, cx);
            v.input.focus_handle(cx).focus(w, cx);
        })
    });
    cx.run_until_parked();
    view.read_with(cx, |v, cx| {
        assert_eq!(v.model.input, "!fixture");
        assert_eq!(v.input.read(cx).content.as_ref(), "fixture");
    });
    cx.simulate_keystrokes("escape");
    view.read_with(cx, |v, cx| {
        assert_eq!(v.model.input, "!");
        assert!(v.input.read(cx).content.is_empty());
    });
    cx.simulate_keystrokes("escape");
    view.read_with(cx, |v, _| assert!(v.model.input.is_empty()));
}
#[gpui::test]
fn space_enters_ai_mode_without_leaving_a_space_in_the_field(cx: &mut TestAppContext) {
    let _runtime = runtime(cx);
    cx.update(tezbar_ui::text_input::bind_keys);
    let adapter = Arc::new(Fixture::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter, relay, None, w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.ready = true;
            v.visible = true;
            v.model.visible = true;
            v.input.focus_handle(cx).focus(w, cx);
        })
    });
    let shows = |cx: &mut gpui::VisualTestContext, query: &str, field: &str| {
        cx.run_until_parked();
        view.read_with(cx, |v, cx| {
            assert_eq!(v.model.input, query);
            assert_eq!(v.input.read(cx).content.as_ref(), field);
        });
    };
    cx.simulate_input(" ");
    shows(cx, " ", "");
    cx.simulate_input("why");
    shows(cx, " why", "why");
    for _ in 0..3 {
        cx.simulate_keystrokes("backspace");
    }
    shows(cx, " ", "");
    // Like the other modes: one more backspace leaves it.
    cx.simulate_keystrokes("backspace");
    shows(cx, "", "");
    // A space inside a query is just a space.
    cx.simulate_input("a b");
    shows(cx, "a b", "a b");
}
#[::core::prelude::v1::test]
fn canonical_surface_shortcuts_have_typed_destinations() {
    for name in [
        "command",
        "ai-chat",
        "terminal",
        "extension-runtime",
        "settings",
        "settings-ai",
        "settings-extensions",
        "permissions",
        "extensions",
        "system-monitor",
        "indexing",
        "clipboard",
        "snippets",
        "notes",
        "vault",
        "emoji-picker",
        "release-notes",
        "onboarding",
    ] {
        assert!(Navigation::from_core(&json!(name), 1).is_some(), "{name}");
    }
    assert!(Navigation::from_core(&json!("nonexistent"), 1).is_none());
}
#[cfg(any(target_os = "macos", target_os = "windows"))]
#[::core::prelude::v1::test]
fn presentation_uses_current_os_locale_for_currency_date_relative_and_count() {
    use tezbar_core::instant::{
        currency::AmountFormatter,
        transform::{PresentationFormatter, RelativeTime},
    };
    let formatter = locale::NativeLocale;
    assert!(!formatter.currency(1234.5, "EUR", 2).is_empty());
    assert!(!formatter.local_timestamp(0).is_empty());
    assert!(
        !formatter
            .relative(&RelativeTime {
                unit: "week",
                value: -1
            })
            .is_empty()
    );
    assert!(!formatter.count(12345).is_empty());
}

#[derive(Default)]
struct Loopback {
    calls: std::sync::Mutex<Vec<(String, Vec<Value>)>>,
}
impl RequestAdapter for Loopback {
    fn send(
        &self,
        request: Request,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Value, String>> + Send>> {
        let (channel, args) = request.wire();
        self.calls
            .lock()
            .unwrap()
            .push((channel.into(), args.clone()));
        let value = match channel {
            "search:all" => json!([Row::command("synthetic", "Synthetic result")]),
            "query" => json!({"type":"answer"}),
            "path:complete" => {
                let query = args.get(0).and_then(|v| v.as_str()).unwrap_or("");
                if query.ends_with(' ') {
                    json!([
                        {"id":"path-default","title":"Open in Finder","subtitle":"/fixture/","kind":"application","path":"/fixture","applicationAction":"open-with","score":1},
                        {"id":"path:cursor","title":"Cursor","subtitle":"Open /fixture/ in Cursor","kind":"application","path":"/fixture","appPath":"/Applications/Cursor.app","appName":"Cursor","applicationAction":"open-with","score":2}
                    ])
                } else {
                    json!([{"id":"path:fixture","title":"Folder","subtitle":"/fixture/","kind":"directory","path":"/fixture","value":"/fixture/","score":1}])
                }
            }
            "chat:list" => json!([{"id":"chat-fixture","title":"Saved chat"}]),
            "terminal:get-prompt-info" => json!({"user":"fixture","host":"synthetic","dir":"~"}),
            "terminal:list" => {
                json!([{"sessionId":"terminal-fixture","title":"Saved terminal","cwd":"/fixture","status":"running"}])
            }
            "path:resolve-directory" => json!("/fixture/resolved"),
            "extension:launcher-search" => json!([]),
            "llm-config-get" => {
                json!({"provider":"fixture","model":"model-a","customProviders":[{"id":"fixture"}],"providerModels":{"fixture":[{"id":"model-a"},{"id":"model-b"}]},"providerConfigs":{"fixture":{"apiKey":"synthetic-fixture-key"}}})
            }
            "vault:status" => json!({"supported":true,"unlocked":false}),
            "currency:frankfurter-latest" => json!({"base":"USD","rates":{"EUR":0.9}}),
            _ => json!({"ok":true}),
        };
        Box::pin(async move { Ok(value) })
    }
}
fn settle(runtime: &tokio::runtime::Runtime, cx: &mut VisualTestContext) {
    runtime.block_on(async {
        for _ in 0..32 {
            cx.run_until_parked();
            tokio::task::yield_now().await;
        }
    });
}
#[gpui::test]
fn committed_input_coalesces_to_one_latest_search(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let adapter = Arc::new(Loopback::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.ready = true;
            v.visible = true;
            v.model.visible = true;
            v.input.focus_handle(cx).focus(w, cx);
        })
    });
    cx.simulate_input("al");
    cx.simulate_input("pha");
    assert!(adapter.calls.lock().unwrap().is_empty());
    cx.executor().advance_clock(Duration::from_millis(8));
    settle(&rt, cx);
    let calls = adapter.calls.lock().unwrap();
    let searches = calls
        .iter()
        .filter(|c| c.0 == "search:all")
        .collect::<Vec<_>>();
    assert_eq!(searches.len(), 1);
    assert_eq!(searches[0].1[0], "alpha");
    assert!(!view.read_with(cx, |v, _| v.model.session.pending()));
}
#[gpui::test]
fn path_tab_records_visit_and_fences_completion(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let adapter = Arc::new(Loopback::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.ready = true;
            v.visible = true;
            v.model.visible = true;
            v.edit("/fi", w, cx);
            v.input.focus_handle(cx).focus(w, cx);
        })
    });
    cx.executor().advance_clock(Duration::from_millis(8));
    settle(&rt, cx);
    cx.simulate_keystrokes("tab");
    settle(&rt, cx);
    assert_eq!(
        view.read_with(cx, |v, _| v.model.input.clone()),
        "/fixture/"
    );
    assert!(
        adapter
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|(c, a)| c == "directory-visit:record" && a[0] == "/fixture")
    );
}
#[gpui::test]
fn directory_submit_resolves_before_navigation_and_records_visit(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let adapter = Arc::new(Loopback::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            seed(v, vec![]);
            v.model.input = "/fixture  explain".into();
            v.input.focus_handle(cx).focus(w, cx);
        })
    });
    cx.simulate_keystrokes("enter");
    settle(&rt, cx);
    assert!(view.read_with(cx,|v,_|matches!(&v.navigation,Some(Navigation{payload:Payload::Ai{prompt:Some(p),cwd:Some(c),..},..})if p=="explain"&&c=="/fixture/resolved")));
    assert!(
        adapter
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|(c, _)| c == "directory-visit:record")
    );
}
#[gpui::test]
fn terminal_session_controls_use_core_channels_and_persist_defaults(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let adapter = Arc::new(Loopback::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            seed(v, vec![]);
            v.model.terminal_mode = true;
            v.model.input = ">".into();
            v.load_terminal(cx);
            v.input.focus_handle(cx).focus(w, cx);
        })
    });
    settle(&rt, cx);
    cx.update(|_, cx| {
        view.update(cx, |v, cx| {
            v.terminal_pin(cx);
            v.terminal_action(false, cx);
        })
    });
    settle(&rt, cx);
    assert_eq!(
        view.read_with(cx, |v, _| v.state.terminal_pinned_sessions.clone()),
        ["terminal-fixture"]
    );
    assert!(
        adapter
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|(c, _)| c == "terminal:kill")
    );
}
#[gpui::test]
fn vault_copy_checks_unlock_then_copies_without_replaying_effects(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    cx.update(|cx| tezbar_ui::text_input::bind_keys(cx));
    let adapter = Arc::new(Loopback::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            let mut row = Row::command("vault-row", "FinIQ server");
            row.action = Action::OpenVaultItem {
                item_id: "fixture-id".into(),
            };
            seed(v, vec![row]);
            v.input.focus_handle(cx).focus(w, cx);
        })
    });
    // The real keystroke: the focused text input's own Copy binding must not swallow it.
    cx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-c"
    } else {
        "ctrl-c"
    });
    settle(&rt, cx);
    let channels = adapter
        .calls
        .lock()
        .unwrap()
        .iter()
        .map(|(c, _)| c.clone())
        .filter(|c| c.starts_with("vault:"))
        .collect::<Vec<_>>();
    assert_eq!(channels, ["vault:status", "vault:unlock", "vault:copy"]);
    assert_eq!(
        adapter.calls.lock().unwrap().iter().find(|(c, _)| c == "vault:copy").unwrap().1,
        [json!("fixture-id")]
    );
    // The confirmation is drawn on the copied row, not in the footer.
    let status = view.read_with(cx, |v, _| v.row_status_for("command:vault-row").cloned());
    let status = status.expect("row status on the copied row");
    assert_eq!(status.text.as_ref(), "Copied · clears in 30 s");
    assert_eq!(status.tone, RowStatusTone::Done);
    assert!(view.read_with(cx, |v, _| v.notice.is_none()));
    assert!(cx.debug_bounds("result-status-0").is_some());
}

#[derive(Default)]
struct Pending {
    calls: std::sync::Mutex<Vec<String>>,
    searches: std::sync::Mutex<std::collections::VecDeque<tokio::sync::oneshot::Sender<Value>>>,
}
impl RequestAdapter for Pending {
    fn send(
        &self,
        r: Request,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Value, String>> + Send>> {
        let (channel, _) = r.wire();
        self.calls.lock().unwrap().push(channel.into());
        if channel == "search:all" {
            let (tx, rx) = tokio::sync::oneshot::channel();
            self.searches.lock().unwrap().push_back(tx);
            Box::pin(async move { rx.await.map_err(|e| e.to_string()) })
        } else {
            Box::pin(async { Ok(json!({"ok":true})) })
        }
    }
}
#[gpui::test]
fn pending_enter_expires_at_one_second_before_async_result(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let adapter = Arc::new(Pending::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            seed(v, vec![]);
            v.edit("new query", w, cx);
            v.input.focus_handle(cx).focus(w, cx);
        })
    });
    cx.executor().advance_clock(Duration::from_millis(8));
    settle(&rt, cx);
    cx.simulate_keystrokes("enter");
    cx.executor().advance_clock(Duration::from_millis(1000));
    settle(&rt, cx);
    adapter
        .searches
        .lock()
        .unwrap()
        .pop_front()
        .unwrap()
        .send(json!([Row::command("open-notes", "Notes")]))
        .unwrap();
    settle(&rt, cx);
    assert!(
        !adapter
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|c| c == "search:execute" || c == "search:record-usage")
    );
    assert!(!view.read_with(cx, |v, _| v.model.session.activating));
}
#[gpui::test]
fn composition_start_cancels_pending_enter_before_result_arrives(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let adapter = Arc::new(Pending::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            seed(v, vec![]);
            v.edit("new query", w, cx);
            v.input.focus_handle(cx).focus(w, cx);
        })
    });
    cx.executor().advance_clock(Duration::from_millis(8));
    settle(&rt, cx);
    cx.simulate_keystrokes("enter");
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.input.update(cx, |i, cx| {
                i.replace_and_mark_text_in_range(None, "に", None, w, cx)
            })
        })
    });
    cx.run_until_parked();
    assert!(view.read_with(cx, |v, _| v.model.composing));
    adapter
        .searches
        .lock()
        .unwrap()
        .pop_front()
        .unwrap()
        .send(json!([Row::command("open-notes", "Notes")]))
        .unwrap();
    settle(&rt, cx);
    assert!(
        !adapter
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|c| c == "search:execute" || c == "search:record-usage")
    );
}
#[gpui::test]
fn pin_drag_requires_six_pixels_reorders_and_unpins_only_on_trash(cx: &mut TestAppContext) {
    let _rt = runtime(cx);
    let adapter = Arc::new(Fixture::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    view.update(cx, |v, cx| {
        let a = Row::command("a", "First");
        let b = Row::command("b", "Second");
        seed(v, vec![a.clone(), b.clone()]);
        v.model.input.clear();
        ui_state::insert_pin(&mut v.state.pins, &a, None);
        ui_state::insert_pin(&mut v.state.pins, &b, None);
        cx.notify();
    });
    cx.run_until_parked();
    let a = cx.debug_bounds("pin-0").expect("first pin");
    let b = cx.debug_bounds("pin-1").expect("second pin");
    let start = a.center();
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(
        start + point(px(5.), px(0.)),
        Some(MouseButton::Left),
        Modifiers::default(),
    );
    assert!(!view.read_with(cx, |v, _| v.drag.as_ref().unwrap().active));
    cx.simulate_mouse_move(b.center(), Some(MouseButton::Left), Modifiers::default());
    cx.simulate_mouse_up(b.center(), MouseButton::Left, Modifiers::default());
    assert_eq!(
        view.read_with(cx, |v, _| v
            .state
            .pins
            .iter()
            .map(|p| p.id.clone())
            .collect::<Vec<_>>()),
        ["command:b", "command:a"]
    );
    let ids = |view: &Entity<Launcher>, cx: &mut VisualTestContext| {
        view.read_with(cx, |v, _| v.state.pins.iter().map(|p| p.id.clone()).collect::<Vec<_>>())
    };
    // Dropping outside the rail cancels (React parity): nothing is unpinned.
    let first = cx.debug_bounds("pin-0").unwrap().center();
    let outside = first + point(px(120.), px(0.));
    cx.simulate_mouse_down(first, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(outside, Some(MouseButton::Left), Modifiers::default());
    cx.simulate_mouse_up(outside, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(ids(&view, cx), ["command:b", "command:a"]);
    // The trash target only appears while a pin is dragged; dropping on it unpins.
    assert!(cx.debug_bounds("pin-unpin-target").is_none());
    let first = cx.debug_bounds("pin-0").unwrap().center();
    cx.simulate_mouse_down(first, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(first + point(px(0.), px(8.)), Some(MouseButton::Left), Modifiers::default());
    cx.run_until_parked();
    let trash = cx.debug_bounds("pin-unpin-target").expect("trash target while dragging").center();
    cx.simulate_mouse_move(trash, Some(MouseButton::Left), Modifiers::default());
    assert!(view.read_with(cx, |v, _| v.drag.as_ref().unwrap().unpin));
    cx.simulate_mouse_up(trash, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(ids(&view, cx), ["command:a"]);
    assert!(cx.debug_bounds("pin-unpin-target").is_none());
    assert!(adapter.calls.lock().unwrap().is_empty());
}
#[gpui::test]
fn dragging_a_result_onto_the_rail_pins_it_at_the_drop_line(cx: &mut TestAppContext) {
    let _rt = runtime(cx);
    let adapter = Arc::new(Fixture::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    view.update(cx, |v, cx| {
        let a = Row::command("a", "First");
        let b = Row::command("b", "Second");
        seed(v, vec![a.clone(), b.clone()]);
        v.model.input.clear();
        ui_state::insert_pin(&mut v.state.pins, &a, None);
        cx.notify();
    });
    cx.run_until_parked();
    let row = cx.debug_bounds("result-1").unwrap().center();
    let pin = cx.debug_bounds("pin-0").unwrap();
    cx.simulate_mouse_down(row, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(row + point(px(-20.), px(0.)), Some(MouseButton::Left), Modifiers::default());
    // Above the first pin's midpoint: insert before it.
    let above = point(pin.center().x, pin.top() + px(4.));
    cx.simulate_mouse_move(above, Some(MouseButton::Left), Modifiers::default());
    assert_eq!(view.read_with(cx, |v, _| v.drag.as_ref().unwrap().target), Some(0));
    cx.simulate_mouse_up(above, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(
        view.read_with(cx, |v, _| v.state.pins.iter().map(|p| p.id.clone()).collect::<Vec<_>>()),
        ["command:b", "command:a"]
    );
    // The drop must not also activate the row it started on.
    assert!(!adapter.calls.lock().unwrap().iter().any(|(c, _)| c == "search:execute"));
}

#[gpui::test]
fn on_glass_a_held_pin_follows_the_pointer_into_the_trash(cx: &mut TestAppContext) {
    let _rt = runtime(cx);
    let adapter = Arc::new(Fixture::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    cx.update(|w, _| tokens::set_glass_window(Some(w)));
    view.update(cx, |v, cx| {
        let a = Row::command("a", "First");
        let b = Row::command("b", "Second");
        seed(v, vec![a.clone(), b.clone()]);
        v.model.input.clear();
        ui_state::insert_pin(&mut v.state.pins, &a, None);
        ui_state::insert_pin(&mut v.state.pins, &b, None);
        cx.notify();
    });
    cx.run_until_parked();
    let left = Some(MouseButton::Left);
    let start = cx.debug_bounds("pin-0").unwrap().center();
    assert!(cx.debug_bounds("pin-held").is_none());
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    let aside = start + point(px(90.), px(60.));
    cx.simulate_mouse_move(aside, left, Modifiers::default());
    cx.run_until_parked();
    let held = cx.debug_bounds("pin-held").expect("the pin is in the hand");
    assert!((held.center().x - aside.x).abs() < px(1.) && (held.center().y - aside.y).abs() < px(1.));
    let trash = cx.debug_bounds("pin-unpin-target").expect("trash while dragging");
    let middle = cx.update(|w, _| Bounds::new(Point::default(), w.viewport_size()).center());
    assert!((trash.center() - middle).magnitude() < 1., "{trash:?} in the middle, {middle:?}");
    cx.simulate_mouse_move(trash.center(), left, Modifiers::default());
    cx.run_until_parked();
    let falling = cx.debug_bounds("pin-held").unwrap();
    assert!(falling.size.width < held.size.width, "about to fall in");
    // The drop swells, the target does not move away from the pointer.
    assert_eq!(cx.debug_bounds("pin-unpin-target").unwrap(), trash);
    cx.simulate_mouse_up(trash.center(), MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(
        view.read_with(cx, |v, _| v.state.pins.iter().map(|p| p.id.clone()).collect::<Vec<_>>()),
        ["command:b"]
    );
    assert!(cx.debug_bounds("pin-held").is_none());
    cx.update(|_, _| tokens::set_glass_window(None));
}

/// The launcher as glass, without motion, with "First" and "Second" pinned and in the list.
fn glass_home(
    cx: &mut TestAppContext,
) -> (Entity<Launcher>, Arc<Fixture>, &mut VisualTestContext) {
    let adapter = Arc::new(Fixture::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    cx.simulate_resize(size(px(760.), px(640.)));
    cx.update(|w, cx| {
        cx.set_reduce_motion(true);
        tokens::set_glass_window(Some(w));
        view.update(cx, |v, cx| {
            let rows = ["First", "Second", "Third"].map(|name| Row::command(name, name));
            seed(v, rows.to_vec());
            v.model.input.clear();
            for row in &rows[..2] {
                ui_state::insert_pin(&mut v.state.pins, row, None);
            }
            v.input.focus_handle(cx).focus(w, cx);
            cx.notify();
        });
    });
    cx.run_until_parked();
    (view, adapter, cx)
}
fn click(cx: &mut VisualTestContext, id: &'static str) {
    let at = cx.debug_bounds(id).unwrap_or_else(|| panic!("no {id}")).center();
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
}
#[gpui::test]
fn on_glass_the_modes_turn_into_a_cross_while_there_is_text(cx: &mut TestAppContext) {
    let _rt = runtime(cx);
    let (view, _, cx) = glass_home(cx);
    let input = |cx: &mut VisualTestContext| view.read_with(cx, |v, _| v.model.input.clone());
    let wide = cx.debug_bounds("surface-header").unwrap().size.width;
    assert!(cx.debug_bounds("pin-1").is_some() && cx.debug_bounds("clear-query").is_none());
    cx.simulate_input("cli");
    cx.run_until_parked();
    assert_eq!(input(cx), "cli");
    assert!(cx.debug_bounds("pin-0").is_none(), "the pinned ones are out of the way");
    assert!(cx.debug_bounds("launcher-mode-chips").is_none());
    assert!(cx.debug_bounds("surface-header").unwrap().size.width > wide + px(100.));
    click(cx, "clear-query");
    assert_eq!(input(cx), "");
    assert!(cx.debug_bounds("pin-0").is_some());
    // The cross empties the field but does not leave the mode.
    click(cx, "mode-deep");
    assert_eq!(input(cx), "!");
    cx.simulate_input("plan");
    cx.run_until_parked();
    click(cx, "clear-query");
    assert_eq!(input(cx), "!");
    for mode in [Mode::Terminal, Mode::Ai, Mode::Basic, Mode::Deep] {
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        assert_eq!(view.read_with(cx, |v, _| v.mode()), mode);
    }
    cx.simulate_keystrokes("shift-tab");
    cx.run_until_parked();
    assert_eq!(view.read_with(cx, |v, _| v.mode()), Mode::Basic);
    cx.update(|_, _| tokens::set_glass_window(None));
}
#[gpui::test]
fn on_glass_the_menu_holds_what_the_footer_used_to_tell(cx: &mut TestAppContext) {
    let _rt = runtime(cx);
    let (view, _, cx) = glass_home(cx);
    let labels = |cx: &mut VisualTestContext| {
        view.read_with(cx, |v, _| {
            let row = v.menu.as_ref().expect("the menu is open").0.clone();
            let lines = v.actions(&row).into_iter();
            lines.map(|line| line.label.to_string()).collect::<Vec<_>>()
        })
    };
    click(cx, "more-actions");
    assert_eq!(labels(cx), ["Open", "Unpin"]);
    let menu = cx.debug_bounds("result-actions").unwrap();
    let line = cx.debug_bounds("row-action-1").unwrap();
    assert!(menu.contains(&line.origin) && menu.contains(&line.bottom_right()), "{menu:?} {line:?}");
    cx.simulate_keystrokes("down enter");
    cx.run_until_parked();
    assert_eq!(view.read_with(cx, |v, _| v.state.pins.len()), 1, "unpinned");
    assert!(cx.debug_bounds("result-actions").is_none());
    cx.simulate_input("note");
    cx.run_until_parked();
    cx.simulate_keystrokes("secondary-k");
    cx.run_until_parked();
    let all = labels(cx);
    assert!(all.ends_with(&["Save as a note".into(), "Deep Search".into()]), "{all:?}");
    view.update(cx, |v, _| v.menu.as_mut().unwrap().1 = all.len() - 1);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(view.read_with(cx, |v, _| v.model.input.clone()), "!note");
    // Without any row it still says what can be done here.
    view.update(cx, |v, _| {
        v.model.session.rows.clear();
        v.rows.clear();
    });
    cx.simulate_keystrokes("secondary-k");
    cx.run_until_parked();
    assert_eq!(labels(cx), ["Save as a note"]);
    cx.update(|_, _| tokens::set_glass_window(None));
}
#[gpui::test]
fn on_glass_pins_are_moved_along_their_line_and_results_dropped_into_it(cx: &mut TestAppContext) {
    let _rt = runtime(cx);
    let (view, _, cx) = glass_home(cx);
    let left = Some(MouseButton::Left);
    let order = |cx: &mut VisualTestContext| {
        view.read_with(cx, |v, _| {
            v.state.pins.iter().map(|p| p.title.clone()).collect::<Vec<_>>()
        })
    };
    let pins = ["pin-0", "pin-1"].map(|id| cx.debug_bounds(id).unwrap());
    assert!(pins[0].top() == pins[1].top() && pins[0].right() <= pins[1].left() + px(0.1));
    let carry = |cx: &mut VisualTestContext, from: Point<Pixels>, to: Point<Pixels>| {
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(from + point(px(9.), px(0.)), left, Modifiers::default());
        cx.run_until_parked();
        cx.simulate_mouse_move(to, left, Modifiers::default());
        cx.run_until_parked();
        cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
    };
    carry(cx, pins[0].center(), pins[1].center());
    assert_eq!(order(cx), ["Second", "First"]);
    let row = cx.debug_bounds("result-2").unwrap().center();
    carry(cx, row, pins[0].center());
    assert_eq!(order(cx), ["Third", "Second", "First"]);
    // Let go anywhere else, beside the trash in the middle, nothing happens.
    carry(cx, pins[0].center(), row + point(px(200.), px(0.)));
    assert_eq!(order(cx), ["Third", "Second", "First"]);
    cx.update(|_, _| tokens::set_glass_window(None));
}
#[gpui::test]
fn nine_can_be_pinned_and_older_ones_beyond_that_stay(cx: &mut TestAppContext) {
    let _rt = runtime(cx);
    let (view, _, cx) = glass_home(cx);
    let mut pin = |name: String| {
        cx.update(|w, cx| {
            view.update(cx, |v, cx| {
                let row = Row::command(&name, &name);
                v.row_action(row, presentation::RowAction::Pin, w, cx);
                v.state.pins.len()
            })
        })
    };
    let counts: Vec<_> = (3..=10).map(|n| pin(format!("more-{n}"))).collect();
    assert_eq!(counts, [3, 4, 5, 6, 7, 8, 9, 9]);
    view.update(cx, |v, _| {
        let rows = (0..11).map(|n| Row::command(&n.to_string(), "Old"));
        v.state.pins = rows.map(|row| ui_state::Pin::from(&row)).collect();
    });
    let mut pin = |name: &str| {
        cx.update(|w, cx| {
            view.update(cx, |v, cx| {
                v.row_action(Row::command(name, name), presentation::RowAction::Pin, w, cx);
                v.state.pins.len()
            })
        })
    };
    assert_eq!(pin("new"), 11, "no more of them");
    assert_eq!(pin("4"), 10, "one is taken away, the others stay");
    cx.update(|_, _| tokens::set_glass_window(None));
}
#[gpui::test]
fn on_glass_chats_and_sessions_have_no_icon_and_tell_what_runs(cx: &mut TestAppContext) {
    let _rt = runtime(cx);
    let (view, _, cx) = glass_home(cx);
    let icon_row = cx.debug_bounds("result-text-0").unwrap().left();
    view.update(cx, |v, cx| {
        let rows = json!([{"sessionId":"a","name":"npm run dev","cwd":"/fixture","status":"running"},
            {"sessionId":"b","name":"git status","cwd":"/fixture","status":"exited"}]);
        let rows = presentation::history_rows(rows, true).unwrap();
        assert_eq!(v.row_note(&rows[0]), Some((true, "Running".into())));
        assert_eq!(v.row_note(&rows[1]), None);
        seed(v, rows);
        cx.notify();
    });
    cx.run_until_parked();
    let (row, text) = (
        cx.debug_bounds("result-0").unwrap(),
        cx.debug_bounds("result-text-0").unwrap(),
    );
    assert!(text.left() < icon_row - px(30.), "in line with the heading");
    assert_eq!(row.size.height, px(tokens::GLASS_ROW));
    assert!(cx.debug_bounds("result-kind-0").is_some());
    assert!(cx.debug_bounds("result-kind-1").is_none());
    cx.update(|_, _| tokens::set_glass_window(None));
}

#[gpui::test]
fn on_glass_the_list_touches_its_neighbours_and_the_chosen_row_lies_flat(cx: &mut TestAppContext) {
    let _rt = runtime(cx);
    let (view, _, cx) = glass_home(cx);
    view.update(cx, |v, cx| {
        v.state.pins.clear();
        let rows = (0..40).map(|i| Row::command(&format!("row-{i}"), &format!("Row {i}")));
        seed(v, rows.collect());
        cx.notify();
    });
    cx.run_until_parked();
    let listed = |cx: &mut VisualTestContext| {
        let hidden = px(cx.update(|w, _| tezbar_ui::roll::hidden(tokens::tokens(w))));
        let whole = view.read_with(cx, |v, _| v.path_list.viewport_bounds());
        (whole.top() + hidden, whole.bottom() - hidden)
    };
    let (top, bottom) = listed(cx);
    let high = cx.update(|w, _| w.viewport_size().height);
    // The sheet has a line around it.
    let edge = tokens::GLASS_EDGE + 1.;
    assert_eq!(top, px(edge + tokens::GLASS_HEADER));
    assert_eq!(high - bottom, px(edge + tokens::GLASS_FOOTER));
    let mut presses = |key: &str, count: usize| {
        for _ in 0..count {
            cx.simulate_keystrokes(key);
        }
        let chosen = view.read_with(cx, |v, _| v.model.session.selected);
        view.read_with(cx, |v, _| v.path_list.bounds_for_item(chosen)).unwrap()
    };
    let far = presses("down", 30);
    assert!(far.bottom() < bottom - px(40.) && far.top() > top, "{far:?}");
    let back = presses("up", 20);
    assert!(back.top() > top + px(40.) && back.bottom() < bottom, "{back:?}");
    cx.update(|_, _| tokens::set_glass_window(None));
}
#[gpui::test]
fn pin_tooltip_stays_beside_the_rail_with_a_small_key(cx: &mut TestAppContext) {
    let _rt = runtime(cx);
    let adapter = Arc::new(Fixture::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    view.update(cx, |v, cx| {
        let mut a = Row::command("a", "Clipboard History");
        a.subtitle = "Browse everything you have copied".into();
        let b = Row::command("b", "Second");
        seed(v, vec![a.clone(), b.clone()]);
        v.model.input.clear();
        ui_state::insert_pin(&mut v.state.pins, &a, None);
        ui_state::insert_pin(&mut v.state.pins, &b, None);
        cx.notify();
    });
    cx.run_until_parked();
    let pin = cx.debug_bounds("pin-0").unwrap();
    // Wherever the pointer is on the pin, the tooltip is at the same place next to it.
    for pointer in [pin.center(), pin.origin + point(px(3.), px(30.))] {
        cx.simulate_mouse_move(point(px(300.), px(5.)), None, Modifiers::default());
        cx.run_until_parked();
        cx.simulate_mouse_move(pointer, None, Modifiers::default());
        cx.executor().advance_clock(Duration::from_millis(600));
        cx.run_until_parked();
        let tooltip = cx.debug_bounds("pin-tooltip").expect("tooltip");
        let key = cx.debug_bounds("pin-tooltip-key").unwrap();
        assert!(tooltip.left() > pin.right(), "{tooltip:?} covers {pin:?}");
        assert!((tooltip.top() - pin.top()).abs() < px(2.), "{tooltip:?} beside {pin:?}");
        assert!(key.size.width < px(50.), "stretched: {key:?}");
        assert!(key.left() - tooltip.left() < px(12.));
    }
}

#[gpui::test]
fn on_glass_the_name_of_a_pin_is_in_the_middle_under_it(cx: &mut TestAppContext) {
    let _rt = runtime(cx);
    let (view, _, cx) = glass_home(cx);
    view.update(cx, |v, cx| {
        v.state.pins.clear();
        for i in 0..7 {
            let mut row = Row::command(&format!("pin-{i}"), &format!("Extract the Selected Files {i}"));
            row.subtitle = "Securely store and manage server logins, API keys and passwords".into();
            ui_state::insert_pin(&mut v.state.pins, &row, None);
        }
        cx.notify();
    });
    cx.run_until_parked();
    let (first, last) = (cx.debug_bounds("pin-0").unwrap(), cx.debug_bounds("pin-6").unwrap());
    let near = |a: Pixels, b: Pixels| (a - b).abs() < px(1.5);
    for (i, id) in ["pin-0", "pin-3", "pin-6"].into_iter().enumerate() {
        let pin = cx.debug_bounds(id).unwrap();
        // Wherever on the pin the pointer is.
        for x in [0.1, 0.9] {
            cx.simulate_mouse_move(point(px(300.), px(400.)), None, Modifiers::default());
            cx.run_until_parked();
            assert!(cx.debug_bounds("pin-tooltip").is_none(), "gone with the pointer");
            let at = point(pin.left() + pin.size.width * x, pin.center().y);
            cx.simulate_mouse_move(at, None, Modifiers::default());
            cx.executor().advance_clock(Duration::from_millis(600));
            cx.run_until_parked();
            let tip = cx.debug_bounds("pin-tooltip").expect("tooltip");
            assert!(tip.top() > pin.bottom() && tip.top() < pin.bottom() + px(10.));
            match i {
                0 => assert!(near(tip.left(), first.left()), "{tip:?} {first:?}"),
                1 => assert!(near(tip.center().x, pin.center().x), "{tip:?} {pin:?}"),
                _ => assert!(near(tip.right(), last.right()), "{tip:?} {last:?}"),
            }
        }
    }
    // Nothing is in the way of a pin that is taken along.
    cx.simulate_mouse_down(last.center(), MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert!(cx.debug_bounds("pin-tooltip").is_none());
    cx.simulate_mouse_up(last.center(), MouseButton::Left, Modifiers::default());
    cx.update(|_, _| tokens::set_glass_window(None));
}

#[gpui::test]
fn starting_core_preserves_latest_text_and_searches_once_when_ready(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let adapter = Arc::new(Loopback::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.show(w, cx);
        })
    });
    cx.simulate_input("latest before ready");
    assert!(adapter.calls.lock().unwrap().is_empty());
    view.update(cx, |v, cx| {
        v.ready = true;
        v.core_ready(cx);
    });
    cx.executor().advance_clock(Duration::from_millis(8));
    settle(&rt, cx);
    let searches = adapter
        .calls
        .lock()
        .unwrap()
        .iter()
        .filter(|(c, _)| c == "search:all")
        .map(|(_, a)| a[0].clone())
        .collect::<Vec<_>>();
    assert_eq!(searches, [json!("latest before ready")]);
}
#[gpui::test]
fn model_selection_uses_fresh_model_write_owner_and_blocks_submit_until_saved(
    cx: &mut TestAppContext,
) {
    let rt = runtime(cx);
    let adapter = Arc::new(Loopback::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            seed(v, vec![]);
            v.model.input = " explain".into();
            v.open_models(cx);
            v.input.focus_handle(cx).focus(w, cx);
        })
    });
    settle(&rt, cx);
    view.update(cx, |v, cx| {
        let index = v
            .model_choices
            .iter()
            .position(|(p, m)| p == "fixture" && m == "model-b")
            .unwrap();
        v.select_model(index, cx);
    });
    cx.simulate_keystrokes("enter");
    assert!(view.read_with(cx, |v, _| v.navigation.is_none()));
    settle(&rt, cx);
    assert!(
        adapter
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|(c, a)| c == "llm-config-set"
                && a[0]["provider"] == "fixture"
                && a[0]["taskModelOverrides"]["chat"] == "model-b")
    );
    assert!(!view.read_with(cx, |v, _| v.model_saving));
}

#[gpui::test]
fn answer_stream_uses_preinstalled_subscription_and_hide_discards_updates(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let adapter = Arc::new(Loopback::default());
    let (relay, _rx) = Relay::new();
    cx.update(|cx| cx.set_global(CoreEvents::new(relay.clone())));
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter, relay, None, w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            seed(v, vec![]);
            v.input.focus_handle(cx).focus(w, cx);
        })
    });
    cx.simulate_keystrokes("enter");
    settle(&rt, cx);
    let owner = view.read_with(cx, |v, _| v.answer_owner.clone().unwrap());
    cx.update(|_, cx| {
        let hub = cx.global::<CoreEvents>().clone();
        hub.publish(
            CoreEvent::Other {
                channel: "stream-token".into(),
                payload: json!({"owner":owner,"value":"Synthetic answer"}),
            },
            cx,
        );
        hub.publish(
            CoreEvent::Other {
                channel: "stream-done".into(),
                payload: json!({"owner":owner,"value":null}),
            },
            cx,
        );
    });
    assert_eq!(
        view.read_with(cx, |v, _| v.answer_text.clone()),
        "Synthetic answer"
    );
    assert!(!view.read_with(cx, |v, _| v.answer_busy));
    cx.update(|w, cx| view.update(cx, |v, cx| v.hide(w, cx)));
    cx.update(|_, cx| {
        let hub = cx.global::<CoreEvents>().clone();
        hub.publish(
            CoreEvent::Other {
                channel: "stream-token".into(),
                payload: json!({"owner":owner,"value":"late"}),
            },
            cx,
        )
    });
    assert!(!view.read_with(cx, |v, _| v.answer_text.ends_with("late")));
}
#[gpui::test]
fn save_shortcut_files_generated_password_in_vault(cx: &mut TestAppContext) {
    let _rt = runtime(cx);
    cx.update(|cx| tezbar_ui::text_input::bind_keys(cx));
    let adapter = Arc::new(Fixture::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter, relay, None, w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            seed(v, vec![]);
            v.input.focus_handle(cx).focus(w, cx);
            v.card_message("e34}yvivHhjPD{NJ!EMR".into(), Some("password".into()), 9000, cx);
        })
    });
    cx.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-s" } else { "ctrl-s" });
    cx.run_until_parked();
    view.read_with(cx, |v, _| {
        let nav = v.navigation.as_ref().expect("navigated");
        assert_eq!(nav.surface, Surface::Vault);
        assert_eq!(
            nav.payload,
            Payload::VaultSeed(super::navigation::SecretText("e34}yvivHhjPD{NJ!EMR".into()))
        );
        assert!(!format!("{:?}", nav.payload).contains("e34}"));
        assert!(v.notice.is_none());
    });
}
#[gpui::test]
fn password_result_expires_and_releases_document_text(cx: &mut TestAppContext) {
    let _rt = runtime(cx);
    let adapter = Arc::new(Fixture::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter, relay, None, w, cx));
    view.update(cx, |v, cx| {
        seed(v, vec![]);
        v.card_message(
            "synthetic-password".into(),
            Some("password".into()),
            9000,
            cx,
        );
    });
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(8999));
    cx.run_until_parked();
    assert!(view.read_with(cx, |v, _| v.notice.is_some()));
    cx.executor().advance_clock(Duration::from_millis(1));
    cx.run_until_parked();
    view.read_with(cx, |v, cx| {
        assert!(v.notice.is_none());
        assert!(v.message_kind.is_none());
        assert!(
            v.message_document
                .read(cx)
                .document
                .selected_text(0..1000)
                .is_empty()
        );
    });
}
#[gpui::test]
fn currency_uses_mocked_core_rates_and_current_owner(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let adapter = Arc::new(Loopback::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    view.update(cx, |v, cx| {
        seed(v, vec![]);
        v.currency("100 usd to eur".into(), v.model.session.generation, cx);
    });
    settle(&rt, cx);
    assert!(view.read_with(cx, |v, _| {
        v.rows.iter().any(|r| {
            r.id == "currency:conversion"
                && matches!(&r.action,Action::CopyText{text}if !text.is_empty())
        })
    }));
    assert_eq!(
        adapter
            .calls
            .lock()
            .unwrap()
            .iter()
            .filter(|(c, _)| c == "currency:frankfurter-latest")
            .count(),
        1
    );
}

#[gpui::test]
fn picker_search_provider_preview_ime_hidden_selection_and_setup_guard(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let adapter = Arc::new(Loopback::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            seed(v, vec![]);
            v.open_models(cx);
            v.model_search.focus_handle(cx).focus(w, cx);
        })
    });
    settle(&rt, cx);
    view.update(cx,|v,cx|{v.model_config["providerModels"]["fixture"]=json!([{"id":"model-a","capabilities":["vision"],"hiddenFromPicker":true},{"id":"model-b","capabilities":["tools"]},{"id":"hidden-model","hiddenFromPicker":true}]);v.rebuild_models(cx);});
    assert_eq!(view.read_with(cx, |v, _| v.model_choices.len()), 2);
    cx.simulate_input("vision");
    assert_eq!(
        view.read_with(cx, |v, _| v.model_choices.clone()),
        [("fixture".into(), "model-a".into())]
    );
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.model_search.update(cx, |field, cx| {
                field.replace_and_mark_text_in_range(Some(0..6), "に", None, w, cx)
            });
        })
    });
    assert_eq!(view.read_with(cx, |v, _| v.model_query.clone()), "vision");
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.model_search.update(cx, |field, cx| {
                field.replace_text_in_range(None, "tools", w, cx)
            });
        })
    });
    assert_eq!(
        view.read_with(cx, |v, _| v.model_choices.clone()),
        [("fixture".into(), "model-b".into())]
    );
    cx.update(|w, cx| view.update(cx, |v, cx| v.preview_model_provider("openai".into(), w, cx)));
    view.read_with(cx, |v, cx| {
        assert!(v.model_query.is_empty());
        assert!(v.model_search.read(cx).content.is_empty());
        assert_eq!(v.model_provider, "openai");
    });
    view.update(cx, |v, cx| v.select_model(0, cx));
    settle(&rt, cx);
    assert!(
        !adapter
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|(c, _)| c == "llm-config-set")
    );
    cx.simulate_keystrokes("escape");
    cx.update(|w, cx| {
        view.read_with(cx, |v, cx| {
            assert!(!v.model_menu);
            assert!(v.input.focus_handle(cx).is_focused(w));
        })
    });
}
#[gpui::test]
fn alt_slot_runs_persisted_pin_absent_from_current_results_once(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let adapter = Arc::new(Fixture::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            seed(v, vec![Row::command("unrelated", "Unrelated")]);
            let mut pin = Row::command("saved", "Saved action");
            pin.action = Action::CopyText {
                text: "synthetic pin".into(),
            };
            ui_state::insert_pin(&mut v.state.pins, &pin, None);
            v.input.focus_handle(cx).focus(w, cx);
        })
    });
    cx.simulate_keystrokes("alt-1 alt-1");
    settle(&rt, cx);
    let calls = adapter.calls.lock().unwrap();
    let executed = calls
        .iter()
        .filter(|(c, _)| c == "search:execute")
        .collect::<Vec<_>>();
    assert_eq!(executed.len(), 1);
    assert_eq!(executed[0].1[0]["context"]["resultId"], "command:saved");
    assert_eq!(executed[0].1[0]["action"]["text"], "synthetic pin");
}
#[gpui::test]
fn queued_old_owner_and_legacy_events_cannot_change_replacement_answer(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let adapter = Arc::new(Loopback::default());
    let (relay, _rx) = Relay::new();
    cx.update(|cx| cx.set_global(CoreEvents::new(relay.clone())));
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            seed(v, vec![]);
            v.input.focus_handle(cx).focus(w, cx);
        })
    });
    cx.simulate_keystrokes("enter");
    settle(&rt, cx);
    let first = view.read_with(cx, |v, _| v.answer_owner.clone().unwrap());
    cx.simulate_keystrokes("enter");
    settle(&rt, cx);
    let second = view.read_with(cx, |v, _| v.answer_owner.clone().unwrap());
    assert_ne!(first, second);
    cx.update(|_, cx| {
        let hub = cx.global::<CoreEvents>().clone();
        for (channel, payload) in [
            ("stream-token", json!({"owner":first,"value":"wrong"})),
            ("stream-error", json!({"owner":first,"value":"old error"})),
            ("stream-done", json!({"owner":first,"value":null})),
            ("stream-token", json!("legacy")),
            ("stream-token", json!({"owner":second,"value":"current"})),
        ] {
            hub.publish(
                CoreEvent::Other {
                    channel: channel.into(),
                    payload,
                },
                cx,
            );
        }
    });
    view.read_with(cx, |v, _| {
        assert_eq!(v.answer_text, "current");
        assert!(v.answer_busy);
        assert!(v.error.is_none());
    });
    let calls = adapter.calls.lock().unwrap();
    let queries = calls
        .iter()
        .filter(|(c, _)| c == "query")
        .collect::<Vec<_>>();
    assert_eq!(queries.len(), 2);
    assert_eq!(queries[0].1[1], first);
    assert_eq!(queries[1].1[1], second);
}

#[gpui::test]
fn pin_activation_uses_saved_action_when_live_row_has_same_id(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let adapter = Arc::new(Fixture::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            let mut live = Row::command("shared", "Live");
            live.action = Action::CopyText {
                text: "live replacement".into(),
            };
            seed(v, vec![live.clone()]);
            live.action = Action::CopyText {
                text: "persisted pin".into(),
            };
            ui_state::insert_pin(&mut v.state.pins, &live, None);
            v.input.focus_handle(cx).focus(w, cx);
        })
    });
    cx.simulate_keystrokes("alt-1");
    settle(&rt, cx);
    let calls = adapter.calls.lock().unwrap();
    assert_eq!(
        calls.iter().find(|(c, _)| c == "search:execute").unwrap().1[0]["action"]["text"],
        "persisted pin"
    );
}

#[gpui::test]
fn ai_history_does_not_replace_home_while_reopen_refresh_is_pending(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let adapter = Arc::new(Loopback::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter, relay, None, w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.ready = true;
            v.show(w, cx);
        })
    });
    cx.executor().advance_clock(Duration::from_millis(8));
    settle(&rt, cx);
    cx.update(|w, cx| view.update(cx, |v, cx| v.edit(" ", w, cx)));
    cx.executor().advance_clock(Duration::from_millis(8));
    settle(&rt, cx);
    assert!(view.read_with(cx, |v, _| v.rows.iter().any(|row| row.category == "chat")));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.hide(w, cx);
            v.show(w, cx);
        })
    });
    cx.executor().advance_clock(Duration::from_millis(8));
    cx.run_until_parked();
    assert!(
        !view.read_with(cx, |v, _| v.rows.iter().any(|row| row.category == "chat")),
        "AI history cannot become optimistic home rows while the home transport is pending"
    );
    settle(&rt, cx);
}

#[gpui::test]
fn off_query_saved_pin_preserves_title_category_and_declared_argument_form(
    cx: &mut TestAppContext,
) {
    let rt = runtime(cx);
    let adapter = Arc::new(Loopback::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    cx.update(|w,cx|view.update(cx,|v,cx|{seed(v,vec![Row::command("other","Other")]);let mut pin=Row::command("rich","Saved title");pin.category="extensions".into();pin.subtitle="Saved description".into();pin.action=Action::RunExtensionCommand{extension_id:"synthetic.extension".into(),command_name:"fixture".into(),extra:serde_json::from_value(json!({"commandArgumentDefinitions":[{"name":"token","title":"Fixture token","type":"password","required":true}]})).unwrap()};ui_state::insert_pin(&mut v.state.pins,&pin,None);v.input.focus_handle(cx).focus(w,cx);}));
    cx.simulate_keystrokes("alt-1");
    view.read_with(cx, |v, _| {
        let form = v.form.as_ref().unwrap();
        assert_eq!(form.row.title, "Saved title");
        assert_eq!(form.row.category, "extensions");
        assert_eq!(form.row.subtitle, "Saved description");
        assert_eq!(form.args.fields[0].name, "token");
        assert!(form.labels[0].password);
    });
    assert!(
        !adapter
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|(c, _)| c == "extension:run-command")
    );
    cx.simulate_input("synthetic-value");
    cx.simulate_keystrokes("enter");
    settle(&rt, cx);
    let calls = adapter.calls.lock().unwrap();
    let executed = calls
        .iter()
        .filter(|(c, _)| c == "extension:run-command")
        .collect::<Vec<_>>();
    assert_eq!(executed.len(), 1);
    assert_eq!(
        executed[0].1[0]["argumentValues"]["token"],
        "synthetic-value"
    );
}
#[gpui::test]
fn pinned_argument_form_supersedes_earlier_pending_enter(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let adapter = Arc::new(Pending::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            seed(v, vec![]);
            let mut pin = Row::command("form", "Explicit pin");
            pin.category = "extensions".into();
            pin.action = Action::RunExtensionCommand {
                extension_id: "fixture".into(),
                command_name: "form".into(),
                extra: serde_json::from_value(
                    json!({"commandArgumentDefinitions":[{"name":"argument","required":true}]}),
                )
                .unwrap(),
            };
            ui_state::insert_pin(&mut v.state.pins, &pin, None);
            v.edit("pending query", w, cx);
            v.input.focus_handle(cx).focus(w, cx);
        })
    });
    cx.executor().advance_clock(Duration::from_millis(8));
    settle(&rt, cx);
    cx.simulate_keystrokes("enter alt-1");
    assert!(view.read_with(cx, |v, _| v.form.is_some()));
    let mut late = Row::command("late", "pending query");
    late.action = Action::CopyText {
        text: "must not auto execute".into(),
    };
    adapter
        .searches
        .lock()
        .unwrap()
        .pop_front()
        .unwrap()
        .send(json!([late]))
        .unwrap();
    settle(&rt, cx);
    view.read_with(cx, |v, _| {
        let form = v
            .form
            .as_ref()
            .expect("the explicitly activated pin form must remain open");
        assert_eq!(v.model.input, "pending query");
        assert_eq!(form.generation, v.model.session.generation);
    });
    assert!(
        !adapter
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|c| c == "search:execute"),
        "the earlier pending Enter must be retired when the user explicitly activates a pin"
    );
}

#[gpui::test]
fn native_answer_tokens_coalesce_to_one_frame_revision(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let adapter = Arc::new(Loopback::default());
    let (relay, _rx) = Relay::new();
    cx.update(|cx| cx.set_global(CoreEvents::new(relay.clone())));
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter, relay, None, w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            seed(v, vec![]);
            v.input.focus_handle(cx).focus(w, cx);
        })
    });
    cx.simulate_keystrokes("enter");
    settle(&rt, cx);
    let (owner, before) = view.read_with(cx, |v, _| {
        (v.answer_owner.clone().unwrap(), v.answer_revision)
    });
    cx.update(|_, cx| {
        let hub = cx.global::<CoreEvents>().clone();
        for _ in 0..100 {
            hub.publish(
                CoreEvent::Other {
                    channel: "stream-token".into(),
                    payload: json!({"owner":owner,"value":"x"}),
                },
                cx,
            );
        }
        view.read_with(cx, |v, _| {
            assert_eq!(v.answer_revision, before);
            assert_eq!(v.answer_text.len(), 100);
        });
    });
    cx.run_until_parked();
    cx.update(|w, cx| {
        assert_eq!(w.simulate_next_frame(cx), 1);
    });
    assert_eq!(view.read_with(cx, |v, _| v.answer_revision), before + 1);
}

#[derive(Default)]
struct DeferredConfig {
    replies: std::sync::Mutex<std::collections::VecDeque<tokio::sync::oneshot::Sender<Value>>>,
}
impl RequestAdapter for DeferredConfig {
    fn send(
        &self,
        request: Request,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Value, String>> + Send>> {
        assert!(matches!(request, Request::LlmConfig));
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.replies.lock().unwrap().push_back(tx);
        Box::pin(async move { rx.await.map_err(|e| e.to_string()) })
    }
}
#[gpui::test]
fn provider_preview_survives_earlier_config_reply(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let adapter = Arc::new(DeferredConfig::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            seed(v, vec![]);
            v.open_models(cx);
            v.preview_model_provider("openai".into(), w, cx);
        })
    });
    settle(&rt, cx);
    adapter.replies.lock().unwrap().pop_front().unwrap().send(json!({"provider":"ollama","model":"synthetic","providerModels":{"openai":[{"id":"synthetic-openai-model"}]}})).unwrap();
    settle(&rt, cx);
    assert_eq!(
        view.read_with(cx, |v, _| v.model_provider.clone()),
        "openai"
    );
    assert_eq!(
        view.read_with(cx, |v, _| v.model_choices.clone()),
        [("openai".into(), "synthetic-openai-model".into())]
    );
}
#[gpui::test]
fn inline_argument_ime_escape_and_terminal_defaults_enter_keep_their_owners(
    cx: &mut TestAppContext,
) {
    let rt = runtime(cx);
    let adapter = Arc::new(Loopback::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    cx.update(|w, cx| view.update(cx, |v, cx| {
        let mut row = Row::command("form", "Synthetic argument");
        row.action = Action::RunExtensionCommand {extension_id:"fixture".into(),command_name:"form".into(),extra:serde_json::from_value(json!({"commandArgumentDefinitions":[{"name":"text","title":"Input","required":true}]})).unwrap()};
        seed(v, vec![row]);
        v.input.focus_handle(cx).focus(w, cx);
    }));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            let form = v.form.as_ref().unwrap();
            assert!(form.inline());
            assert!(form.inputs[0].focus_handle(cx).is_focused(w));
            form.inputs[0].update(cx, |field, cx| {
                field.replace_and_mark_text_in_range(None, "に", None, w, cx)
            });
        })
    });
    cx.simulate_keystrokes("escape");
    view.read_with(cx, |v, cx| {
        assert!(
            v.form.as_ref().unwrap().inputs[0]
                .read(cx)
                .marked_range
                .is_none()
        )
    });
    assert!(
        !adapter
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|(c, _)| c == "extension:run-command")
    );
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.return_home(w, cx);
            v.model.terminal_mode = true;
            v.model.input = ">".into();
            v.terminal_settings = true;
            v.terminal_draft.save_for = "forever".into();
            v.terminal_draft.keep_alive_for = "until-stop".into();
            v.input.focus_handle(cx).focus(w, cx);
        })
    });
    cx.simulate_keystrokes("enter");
    settle(&rt, cx);
    view.read_with(cx, |v, _| {
        assert!(!v.terminal_settings);
        assert!(v.navigation.is_none());
        assert_eq!(v.state.terminal_defaults.save_for, "forever");
        assert_eq!(v.state.terminal_defaults.keep_alive_for, "until-stop");
    });
}

#[gpui::test]
fn directory_terminal_sentinel_prompt_and_ai_escape_preserve_native_payload(
    cx: &mut TestAppContext,
) {
    let rt = runtime(cx);
    let adapter = Arc::new(Loopback::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            seed(v, vec![]);
            v.edit("/synthetic/project > echo fixture", w, cx);
            v.input.focus_handle(cx).focus(w, cx);
        })
    });
    settle(&rt, cx);
    view.read_with(cx, |v, cx| {
        assert_eq!(v.input.read(cx).content.as_ref(), " echo fixture");
        assert_eq!(v.terminal_prompt, "fixture@synthetic /synthetic/project %");
    });
    cx.simulate_keystrokes("enter");
    view.read_with(cx, |v, _| assert!(matches!(&v.navigation,Some(Navigation{surface:Surface::Terminal,payload:Payload::Terminal{command:Some(command),cwd:Some(cwd),session:None,..},..}) if command=="echo fixture"&&cwd=="/synthetic/project")));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.return_home(w, cx);
            v.edit("/synthetic/project  summarize fixture", w, cx);
        })
    });
    cx.simulate_keystrokes("escape");
    assert_eq!(
        view.read_with(cx, |v, _| v.model.input.clone()),
        "/synthetic/project  "
    );
    cx.simulate_keystrokes("escape");
    assert_eq!(
        view.read_with(cx, |v, _| v.model.input.clone()),
        "/synthetic/project"
    );
}
#[gpui::test]
fn query_recall_respects_top_boundary_and_ai_pin_shortcut_is_inert(cx: &mut TestAppContext) {
    let _rt = runtime(cx);
    let adapter = Arc::new(Fixture::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            let row = Row::command("pin", "Saved");
            seed(v, vec![row.clone(), Row::command("next", "Next")]);
            ui_state::insert_pin(&mut v.state.pins, &row, None);
            v.model.input.clear();
            v.state.record_launcher_query("last query");
            v.model.session.selected = 1;
            v.input.focus_handle(cx).focus(w, cx);
        })
    });
    cx.simulate_keystrokes("up");
    assert_eq!(view.read_with(cx, |v, _| v.model.session.selected), 0);
    assert!(view.read_with(cx, |v, _| v.model.input.is_empty()));
    cx.simulate_keystrokes("up");
    assert_eq!(
        view.read_with(cx, |v, _| v.model.input.clone()),
        "last query"
    );
    cx.update(|w, cx| view.update(cx, |v, cx| v.edit(" prompt", w, cx)));
    cx.simulate_keystrokes("alt-1");
    assert!(
        !adapter
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|(c, _)| c == "search:execute")
    );
    assert!(view.read_with(cx, |v, _| v.navigation.is_none()));
}

#[gpui::test]
fn native_result_menu_quicklook_uses_clicked_row_and_list_scroll_keeps_selection(
    cx: &mut TestAppContext,
) {
    let rt = runtime(cx);
    let adapter = Arc::new(Loopback::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            seed(
                v,
                (0..500)
                    .map(|index| {
                        let mut row =
                            Row::command(&format!("file-{index}"), &format!("Fixture {index}"));
                        row.category = "files".into();
                        row.action = Action::OpenFile {
                            path: format!("/synthetic/{index}.txt"),
                        };
                        row
                    })
                    .collect(),
            );
            v.input.focus_handle(cx).focus(w, cx);
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("result-499").is_none(),
        "the entire list must not be painted"
    );
    let second = cx.debug_bounds("result-1").unwrap().center();
    cx.simulate_mouse_down(second, MouseButton::Right, Modifiers::default());
    cx.simulate_keystrokes("down down down enter");
    settle(&rt, cx);
    let calls = adapter.calls.lock().unwrap();
    let quicklook = calls.iter().find(|(c, _)| c == "file:quick-look").unwrap();
    assert_eq!(quicklook.1[0][0], "/synthetic/1.txt");
    drop(calls);
    let third = cx.debug_bounds("result-2").unwrap().center();
    cx.simulate_mouse_move(third, None, Modifiers::default());
    assert_eq!(view.read_with(cx, |v, _| v.model.session.selected), 2);
    view.update(cx, |v, cx| {
        v.path_list.scroll_to(gpui::ListOffset {
            item_ix: 200,
            offset_in_item: px(0.),
        });
        cx.notify();
    });
    cx.run_until_parked();
    cx.simulate_mouse_move(third, None, Modifiers::default());
    assert_eq!(
        view.read_with(cx, |v, _| v.model.session.selected),
        2,
        "stationary pointer/scroll cannot select the row newly under it"
    );
}
#[gpui::test]
fn native_path_sections_keep_row_height_and_keyboard_identity(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let adapter = Arc::new(Loopback::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter, relay, None, w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.ready = true;
            v.visible = true;
            v.model.visible = true;
            v.edit("/fi", w, cx);
            v.input.focus_handle(cx).focus(w, cx);
        })
    });
    cx.executor().advance_clock(Duration::from_millis(8));
    settle(&rt, cx);
    view.update(cx, |v, cx| {
        let path = v.paths.get_mut("path:fixture").unwrap();
        path["section"] = json!("recommended");
        v.path_list.reset(v.rows.len());
        cx.notify();
    });
    cx.run_until_parked();
    let heading = cx
        .debug_bounds("path-section-0")
        .expect("completion section heading");
    let row = cx.debug_bounds("result-0").unwrap();
    // React completion row: py-1.5 around a 12.5px mono title and a 10.5px path line.
    assert_eq!(row.size.height, px(48.));
    assert!(row.origin.y >= heading.bottom());
    cx.simulate_keystrokes("tab");
    assert_eq!(
        view.read_with(cx, |v, _| v.model.input.clone()),
        "/fixture/"
    );
}

#[gpui::test]
fn native_command_ids_route_and_record_usage_once(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let adapter = Arc::new(Loopback::default());
    let (relay, mut rx) = Relay::new();
    cx.update(|cx| cx.set_global(navigation::NavigationInbox::default()));
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    for (command, surface) in [
        ("open-settings", Surface::Settings("general".into())),
        ("open-providers", Surface::Settings("ai".into())),
        ("open-settings-updates", Surface::Settings("general".into())),
        (
            "open-extensions-settings",
            Surface::Settings("extensions".into()),
        ),
        ("open-extensions", Surface::Extensions),
        ("open-snippets", Surface::Snippets),
        ("open-vault", Surface::Vault),
        ("open-notes", Surface::Notes),
        ("open-quick-notes", Surface::Notes),
        ("open-emoji-picker", Surface::Emoji),
        ("open-indexing", Surface::Indexing),
        ("start-onboarding", Surface::Onboarding),
        ("show-updated-version", Surface::ReleaseNotes),
        ("show-system-monitor", Surface::SystemMonitor),
        ("show-cpu-info", Surface::SystemMonitor),
        ("show-macos-version", Surface::SystemMonitor),
        ("show-memory-info", Surface::SystemMonitor),
        ("show-disk-usage", Surface::SystemMonitor),
        ("show-battery-status", Surface::SystemMonitor),
        ("open-clipboard-history", Surface::Clipboard),
        ("open-timers", Surface::Timers),
    ] {
        cx.update(|w, cx| {
            view.update(cx, |v, cx| {
                v.navigation = None;
                seed(v, vec![Row::command(command, command)]);
                v.input.focus_handle(cx).focus(w, cx);
            })
        });
        cx.simulate_keystrokes("enter");
        settle(&rt, cx);
        let delivered = rt.block_on(async {
            let mut routes = Vec::new();
            while let Ok(Some(event)) =
                tokio::time::timeout(Duration::from_millis(1), rx.recv()).await
            {
                if let Event::Navigate(intent) = event {
                    routes.push(intent);
                }
            }
            routes
        });
        assert_eq!(delivered.len(), 1, "{command}: exactly one relay delivery");
        assert_eq!(delivered[0].surface, surface, "{command}");
        view.read_with(cx, |v, cx| {
            if matches!(surface, Surface::Settings(_)) {
                assert!(
                    v.navigation.is_none(),
                    "Settings preserves the command origin"
                );
            } else {
                assert_eq!(
                    v.navigation.as_ref().map(|n| &n.surface),
                    Some(&surface),
                    "{command}"
                );
            }
            assert!(
                cx.global::<navigation::NavigationInbox>()
                    .pending()
                    .is_none()
            );
        });
        let calls = adapter.calls.lock().unwrap();
        assert_eq!(
            calls
                .iter()
                .filter(|(channel, args)| channel == "search:record-usage"
                    && args[0]["action"]["commandId"] == command)
                .count(),
            1,
            "{command}"
        );
        assert!(
            !calls.iter().any(|(channel, _)| channel == "search:execute"),
            "locally routed commands must not execute twice"
        );
    }
}
#[gpui::test]
fn update_command_activation_uses_current_status_not_saved_row_id(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let adapter = Arc::new(Loopback::default());
    let (relay, mut rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter, relay, None, w, cx));
    for command in [
        "download-app-update",
        "restart-app-update",
        "check-for-updates",
    ] {
        cx.update(|w, cx| {
            view.update(cx, |v, cx| {
                seed(v, vec![Row::command(command, "Saved update command")]);
                v.update_status = tezbar_update::AppUpdateStatus::Ready {
                    version: "synthetic".into(),
                };
                v.input.focus_handle(cx).focus(w, cx);
            })
        });
        cx.simulate_keystrokes("enter");
        let action = rt.block_on(async {
            tokio::time::timeout(Duration::from_millis(100), async {
                loop {
                    if let Some(Event::Update(action)) = rx.recv().await {
                        return action;
                    }
                }
            })
            .await
            .unwrap()
        });
        assert_eq!(action, UpdateAction::Restart);
    }
}

#[gpui::test]
fn backend_epoch_retires_native_form_and_answer_owners(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let adapter = Arc::new(Loopback::default());
    let (relay, _rx) = Relay::new();
    cx.update(|cx| cx.set_global(CoreEvents::new(relay.clone())));
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter, relay, None, w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            let mut row = Row::command("argument", "Synthetic argument");
            row.action = Action::RunExtensionCommand {
                extension_id: "fixture".into(),
                command_name: "argument".into(),
                extra: serde_json::from_value(
                    json!({"commandArgumentDefinitions":[{"name":"value","required":true}]}),
                )
                .unwrap(),
            };
            seed(v, vec![row]);
            v.input.focus_handle(cx).focus(w, cx);
        })
    });
    cx.simulate_keystrokes("enter");
    assert!(view.read_with(cx, |v, _| v.form.is_some()));
    cx.update(|_, cx| {
        let hub = cx.global::<CoreEvents>().clone();
        hub.publish(CoreEvent::Backend(json!({"status":"ready"})), cx);
    });
    view.read_with(cx, |v, _| {
        assert!(v.form.is_none());
        assert!(v.form_activation.is_none());
        assert!(!v.model.session.activating);
    });
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            seed(v, vec![]);
            v.input.focus_handle(cx).focus(w, cx);
        })
    });
    cx.simulate_keystrokes("enter");
    settle(&rt, cx);
    let owner = view.read_with(cx, |v, _| v.answer_owner.clone().unwrap());
    cx.update(|_, cx| {
        let hub = cx.global::<CoreEvents>().clone();
        hub.publish(CoreEvent::Backend(json!({"status":"ready"})), cx);
        hub.publish(
            CoreEvent::Other {
                channel: "stream-token".into(),
                payload: json!({"owner":owner,"value":"retired answer"}),
            },
            cx,
        );
    });
    view.read_with(cx, |v, _| {
        assert!(!v.answer_active);
        assert!(!v.answer_busy);
        assert!(v.answer_owner.is_none());
        assert!(v.answer_text.is_empty());
    });
}

#[gpui::test]
fn argument_escape_retires_declared_filter_and_late_contribution_owner(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let adapter = Arc::new(Loopback::default());
    let (relay, _rx) = Relay::new();
    cx.update(|cx| cx.set_global(CoreEvents::new(relay.clone())));
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter, relay, None, w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            let mut row = Row::command("argument", "Synthetic argument");
            row.action = Action::RunExtensionCommand {
                extension_id: "fixture".into(),
                command_name: "argument".into(),
                extra: serde_json::from_value(
                    json!({"commandArgumentDefinitions":[{"name":"value","required":true}]}),
                )
                .unwrap(),
            };
            seed(v, vec![row]);
            v.input.focus_handle(cx).focus(w, cx);
        })
    });
    cx.simulate_keystrokes("enter");
    cx.simulate_input("old argument");
    settle(&rt, cx);
    cx.simulate_keystrokes("escape");
    view.read_with(cx, |v, _| {
        assert_eq!(v.form.as_ref().unwrap().args.values[0], "")
    });
    cx.simulate_keystrokes("escape");
    let generation = view.read_with(cx, |v, _| {
        assert!(v.form.is_none());
        assert!(v.argument_task.is_none());
        assert!(v.argument_rows.is_empty());
        v.model.session.generation
    });
    cx.update(|_, cx| {
        cx.global::<CoreEvents>().clone().publish(
            CoreEvent::Invalidated {
                text: Some("old argument".into()),
            },
            cx,
        )
    });
    assert_eq!(
        view.read_with(cx, |v, _| v.model.session.generation),
        generation
    );
}

#[gpui::test]
fn saved_note_pin_preserves_note_id_and_quit_command_only_emits_explicit_intent(
    cx: &mut TestAppContext,
) {
    let rt = runtime(cx);
    let adapter = Arc::new(Loopback::default());
    let (relay, mut rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            let mut note = Row::command("saved-note", "Saved note");
            note.id = "note:12345".into();
            note.category = "quick-notes".into();
            seed(v, vec![]);
            ui_state::insert_pin(&mut v.state.pins, &note, None);
            v.input.focus_handle(cx).focus(w, cx);
        })
    });
    cx.simulate_keystrokes("alt-1");
    settle(&rt, cx);
    assert!(view.read_with(cx, |v, _| matches!(
        &v.navigation,
        Some(Navigation {
            surface: Surface::Notes,
            payload: Payload::Note { created_at: 12345 },
            ..
        })
    )));
    let calls = adapter.calls.lock().unwrap();
    assert_eq!(
        calls
            .iter()
            .filter(|(c, args)| c == "search:record-usage"
                && args[0]["context"]["resultId"] == "note:12345")
            .count(),
        1
    );
    assert!(!calls.iter().any(|(c, _)| c == "search:execute"));
    drop(calls);
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.navigation = None;
            seed(v, vec![Row::command("quit-tezbar", "Quit Tezbar")]);
            v.input.focus_handle(cx).focus(w, cx);
        })
    });
    cx.simulate_keystrokes("enter");
    settle(&rt, cx);
    assert_eq!(
        adapter
            .calls
            .lock()
            .unwrap()
            .iter()
            .filter(|(channel, _)| channel == "app:confirm-quit")
            .count(),
        1
    );
    let direct_quit = rt.block_on(async {
        tokio::time::timeout(Duration::from_millis(5), async {
            while let Some(event) = rx.recv().await {
                if matches!(event, Event::Quit) {
                    return true;
                }
            }
            false
        })
        .await
        .unwrap_or(false)
    });
    assert!(
        !direct_quit,
        "The core confirmation must own the quit decision"
    );
}

#[gpui::test]
fn native_action_variants_keep_the_canonical_execute_envelope(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let adapter = Arc::new(Loopback::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    for (index, action) in [
        Action::OpenApp {
            app_name: "Synthetic App".into(),
            app_path: Some("/synthetic/App.app".into()),
        },
        Action::OpenFile {
            path: "/synthetic/file.txt".into(),
        },
        Action::OpenUrl {
            url: "https://fixture.invalid/legacy-quicklink".into(),
        },
        Action::OpenWithApp {
            path: "/synthetic/file.txt".into(),
            app_name: Some("Synthetic App".into()),
            app_path: None,
        },
        Action::CopyText {
            text: "Synthetic snippet".into(),
        },
        Action::CopyAndPasteText {
            text: "Synthetic paste".into(),
        },
        Action::AddNote {
            text: "Synthetic note".into(),
        },
        Action::RunNativeCommand {
            command_id: "fixture-native-command".into(),
        },
        Action::RunShell {
            command: "synthetic shell command".into(),
        },
        Action::InstallExtension {
            extra: serde_json::from_value(json!({"extensionId":"fixture.extension"})).unwrap(),
        },
    ]
    .into_iter()
    .enumerate()
    {
        cx.update(|w, cx| {
            view.update(cx, |v, cx| {
                let mut row = Row::command(&format!("action-{index}"), "Synthetic activation");
                row.action = action.clone();
                seed(v, vec![row]);
                v.input.focus_handle(cx).focus(w, cx);
            })
        });
        cx.simulate_keystrokes("enter");
        settle(&rt, cx);
        let calls = adapter.calls.lock().unwrap();
        let executions = calls
            .iter()
            .filter(|(channel, _)| channel == "search:execute")
            .collect::<Vec<_>>();
        assert_eq!(executions.len(), index + 1);
        let envelope = &executions[index].1;
        assert_eq!(envelope.len(), 1);
        assert_eq!(envelope[0]["action"], json!(action));
        assert_eq!(
            envelope[0]["context"]["resultId"],
            format!("command:action-{index}")
        );
        assert_eq!(envelope[0]["context"]["rank"], 1);
    }
}
#[gpui::test]
fn failed_start_retry_keeps_editable_input_and_emits_only_retry_intent(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let adapter = Arc::new(Loopback::default());
    let (relay, mut rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.visible = true;
            v.ready = false;
            v.error = Some("Synthetic startup failure".into());
            v.input.focus_handle(cx).focus(w, cx);
            cx.notify();
        })
    });
    cx.simulate_input("preserved query");
    cx.run_until_parked();
    let button = cx.debug_bounds("retry-core").unwrap().center();
    cx.simulate_mouse_down(button, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(button, MouseButton::Left, Modifiers::default());
    rt.block_on(async {
        tokio::time::timeout(Duration::from_millis(100), async {
            loop {
                if matches!(rx.recv().await, Some(Event::RetryCore)) {
                    break;
                }
            }
        })
        .await
        .unwrap()
    });
    view.read_with(cx, |v, cx| {
        assert_eq!(v.input.read(cx).content.as_ref(), "preserved query")
    });
    assert!(adapter.calls.lock().unwrap().is_empty());
}

#[gpui::test]
fn deep_recommendation_is_model_backed_and_enters_hidden_prefix_mode(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let adapter = Arc::new(Loopback::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.ready = true;
            v.visible = true;
            v.model.visible = true;
            v.edit("unmatched fixture phrase", w, cx);
            v.input.focus_handle(cx).focus(w, cx);
        })
    });
    cx.executor().advance_clock(Duration::from_millis(8));
    settle(&rt, cx);
    view.read_with(cx, |v, _| {
        assert!(v.rows[0].id.starts_with("deep-search:"));
        assert!(!v.rows[0].pinnable());
    });
    cx.simulate_keystrokes("enter");
    settle(&rt, cx);
    view.read_with(cx, |v, cx| {
        assert_eq!(v.model.input, "!unmatched fixture phrase");
        assert_eq!(
            v.input.read(cx).content.as_ref(),
            "unmatched fixture phrase"
        );
    });
    let calls = adapter.calls.lock().unwrap();
    assert_eq!(
        calls
            .iter()
            .filter(|(c, _)| c == "search:record-usage")
            .count(),
        1
    );
    assert!(!calls.iter().any(|(c, _)| c == "search:execute"));
}

#[gpui::test]
fn native_argument_dropdown_keeps_default_and_submits_wire_value_not_title(
    cx: &mut TestAppContext,
) {
    let rt = runtime(cx);
    let adapter = Arc::new(Loopback::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    cx.update(|w,cx|view.update(cx,|v,cx|{
        let mut row=Row::command("dropdown","Synthetic dropdown");
        row.action=Action::RunExtensionCommand{extension_id:"fixture".into(),command_name:"dropdown".into(),extra:serde_json::from_value(json!({"commandArgumentDefinitions":[{"name":"choice","title":"Choose option","type":"dropdown","required":true,"default":"wire-a","data":[{"value":"wire-a","title":"First display title"},{"value":"wire-b","title":"Second display title"}]},{"name":"text","title":"Text","required":true,"defaultValue":"synthetic default"}]})).unwrap()};
        seed(v,vec![row]);v.input.focus_handle(cx).focus(w,cx);
    }));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    view.read_with(cx, |v, _| {
        assert_eq!(
            v.form.as_ref().unwrap().args.values,
            ["wire-a", "synthetic default"]
        )
    });
    cx.simulate_keystrokes("space down enter");
    view.read_with(cx, |v, _| {
        let form = v.form.as_ref().unwrap();
        assert_eq!(form.args.values[0], "wire-b");
        assert!(form.dropdown.is_none());
    });
    cx.simulate_keystrokes("tab enter");
    settle(&rt, cx);
    let calls = adapter.calls.lock().unwrap();
    let runs = calls
        .iter()
        .filter(|(c, _)| c == "extension:run-command")
        .collect::<Vec<_>>();
    assert_eq!(runs.len(), 1);
    assert_eq!(
        runs[0].1[0]["argumentValues"],
        json!({"choice":"wire-b","text":"synthetic default"})
    );
    assert_eq!(
        calls
            .iter()
            .filter(|(c, _)| c == "search:record-usage")
            .count(),
        1
    );
}

#[gpui::test]
fn cached_ai_history_paints_on_reentry_before_its_new_request_completes(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let adapter = Arc::new(Loopback::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter, relay, None, w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.ready = true;
            v.show(w, cx);
        })
    });
    cx.executor().advance_clock(Duration::from_millis(8));
    settle(&rt, cx);
    cx.update(|w, cx| view.update(cx, |v, cx| v.edit(" ", w, cx)));
    cx.executor().advance_clock(Duration::from_millis(8));
    settle(&rt, cx);
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.edit("", w, cx);
            v.edit(" ", w, cx);
        })
    });
    view.read_with(cx, |v, _| {
        assert!(v.model.session.pending());
        assert_eq!(v.rows[0].id, "chat:chat-fixture");
    });
}

#[derive(Default)]
struct DeferredDirectory {
    fixture: Loopback,
    reply: std::sync::Mutex<Option<tokio::sync::oneshot::Sender<Value>>>,
}
impl RequestAdapter for DeferredDirectory {
    fn send(
        &self,
        request: Request,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Value, String>> + Send>> {
        if matches!(request, Request::ResolveDirectory(_)) {
            let (tx, rx) = tokio::sync::oneshot::channel();
            *self.reply.lock().unwrap() = Some(tx);
            Box::pin(async move { rx.await.map_err(|error| error.to_string()) })
        } else {
            self.fixture.send(request)
        }
    }
}
#[gpui::test]
fn typed_command_return_retires_directory_ticket_and_clears_answer_resources(
    cx: &mut TestAppContext,
) {
    let rt = runtime(cx);
    let adapter = Arc::new(DeferredDirectory::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            seed(v, vec![]);
            v.edit("/synthetic  pending task", w, cx);
            v.input.focus_handle(cx).focus(w, cx);
        })
    });
    cx.simulate_keystrokes("enter");
    settle(&rt, cx);
    assert!(view.read_with(cx, |v, _| v.model.session.activating));
    view.update(cx, |v, cx| {
        v.answer_text = "synthetic retired answer".into();
        v.update_answer(true, cx);
        v.receive_navigation(
            Navigation {
                nonce: 123,
                surface: Surface::Command,
                payload: Payload::None,
            },
            cx,
        );
    });
    cx.run_until_parked();
    view.read_with(cx, |v, cx| {
        assert!(!v.model.session.activating);
        assert!(v.model.input.is_empty());
        assert!(v.answer_text.is_empty());
        assert!(v.answer.read(cx).document.blocks.is_empty());
    });
    adapter
        .reply
        .lock()
        .unwrap()
        .take()
        .unwrap()
        .send(json!("/synthetic"))
        .unwrap();
    settle(&rt, cx);
    assert!(view.read_with(cx, |v, _| v.navigation.is_none()));
}

#[gpui::test]
fn icon_requests_follow_virtual_viewport_past_initial_cap_and_stop_while_idle(
    cx: &mut TestAppContext,
) {
    let rt = runtime(cx);
    let adapter = Arc::new(Loopback::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    view.update(cx, |v, cx| {
        seed(
            v,
            (0..500)
                .map(|index| {
                    let mut row = Row::command(&format!("file-{index}"), "Fixture file");
                    row.action = Action::OpenFile {
                        path: format!("/synthetic/{index}.txt"),
                    };
                    row
                })
                .collect(),
        );
        v.defer_icon_viewport(cx);
        cx.notify();
    });
    cx.run_until_parked();
    cx.update(|w, cx| {
        w.simulate_next_frame(cx);
    });
    settle(&rt, cx);
    view.update(cx, |v, cx| {
        v.path_list.scroll_to(gpui::ListOffset {
            item_ix: 200,
            offset_in_item: px(0.),
        });
        v.defer_icon_viewport(cx);
        cx.notify();
    });
    cx.run_until_parked();
    cx.update(|w, cx| {
        w.simulate_next_frame(cx);
    });
    settle(&rt, cx);
    let count = {
        let calls = adapter.calls.lock().unwrap();
        let assets = calls
            .iter()
            .filter(|(c, _)| c == "asset-icon:data-url")
            .collect::<Vec<_>>();
        assert!(
            assets
                .iter()
                .any(|(_, args)| args[0]["path"] == "/synthetic/200.txt")
        );
        assert!(
            assets.len() < 120,
            "admission follows the viewport, not all search rows"
        );
        assets.len()
    };
    assert!(view.read_with(cx, |v, _| v.icon_admitted.len() <= 120));
    for _ in 0..5 {
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
    }
    settle(&rt, cx);
    assert_eq!(
        adapter
            .calls
            .lock()
            .unwrap()
            .iter()
            .filter(|(c, _)| c == "asset-icon:data-url")
            .count(),
        count
    );
    cx.update(|w, cx| view.update(cx, |v, cx| v.hide(w, cx)));
    view.read_with(cx, |v, _| {
        assert!(v.icons.is_empty());
        assert!(v.icon_admitted.is_empty());
        assert!(v.icon_queue.is_empty());
    });
}

include!("review_regressions.rs");
#[gpui::test]
fn pinned_result_shows_its_option_slot(cx: &mut TestAppContext) {
    let _rt = runtime(cx);
    let adapter = Arc::new(Fixture::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    cx.update(|_, cx| {
        view.update(cx, |v, cx| {
            seed(v, vec![Row::command("plain", "Plain"), Row::command("saved", "Saved")]);
            ui_state::insert_pin(&mut v.state.pins, &Row::command("saved", "Saved"), None);
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("result-pin-slot-0").is_none());
    let slot = cx.debug_bounds("result-pin-slot-1").expect("pinned slot keycaps");
    let row = cx.debug_bounds("result-1").unwrap();
    assert!(slot.right() <= row.right());
}
#[gpui::test]
fn slash_input_shows_two_line_directory_completions_and_terminal_hint(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let adapter = Arc::new(Loopback::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.ready = true;
            v.visible = true;
            v.model.visible = true;
            v.input.focus_handle(cx).focus(w, cx);
        })
    });
    cx.simulate_input("/");
    cx.executor().advance_clock(Duration::from_millis(8));
    settle(&rt, cx);
    assert!(adapter.calls.lock().unwrap().iter().any(|c| c.0 == "path:complete"));
    assert!(cx.debug_bounds("path-command-hint").is_some());
    assert!(cx.debug_bounds("launcher-mode-chips").is_none());
    let row = cx.debug_bounds("result-0").expect("directory completion row");
    // Mono title over the path: taller than a single-line result.
    assert!(row.size.height > px(36.), "{:?}", row.size);
    assert!(cx.debug_bounds("result-kind-0").is_some());
}
#[gpui::test]
fn backtick_launchpad_renders_completion_grid(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let adapter = Arc::new(Loopback::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.ready = true;
            v.visible = true;
            v.model.visible = true;
            v.input.focus_handle(cx).focus(w, cx);
        })
    });
    cx.simulate_input("`");
    cx.executor().advance_clock(Duration::from_millis(8));
    settle(&rt, cx);
    let calls = adapter.calls.lock().unwrap().clone();
    assert!(calls.iter().any(|c| c.0 == "path:complete" && c.1[0] == "`"), "{calls:?}");
    assert_eq!(view.read_with(cx, |v, _| v.rows.len()), 1);
    let cell = cx.debug_bounds("result-0").expect("launchpad cell");
    assert!(cell.size.height > px(80.), "{:?}", cell.size);
}

#[gpui::test]
fn slash_directory_enter_completes_path_and_space_shows_open_with(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let adapter = Arc::new(Loopback::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.ready = true;
            v.visible = true;
            v.model.visible = true;
            v.input.focus_handle(cx).focus(w, cx);
        })
    });
    // 1. Type "/fix"
    cx.simulate_input("/fix");
    cx.executor().advance_clock(Duration::from_millis(8));
    settle(&rt, cx);
    assert_eq!(view.read_with(cx, |v, _| v.rows.len()), 1);
    assert_eq!(view.read_with(cx, |v, _| v.rows[0].title.clone()), "Folder");

    // 2. Press Enter on the directory row:
    // It MUST complete the path into the text input, NOT execute OpenFile / Finder immediately!
    cx.simulate_keystrokes("enter");
    cx.executor().advance_clock(Duration::from_millis(8));
    settle(&rt, cx);
    assert_eq!(
        view.read_with(cx, |v, _| v.model.input.clone()),
        "/fixture/"
    );
    // Verify search:execute was NOT called
    assert!(!adapter.calls.lock().unwrap().iter().any(|c| c.0 == "search:execute"));

    // 3. Press Space after the completed directory path: "/fixture/ "
    cx.simulate_input(" ");
    cx.executor().advance_clock(Duration::from_millis(8));
    settle(&rt, cx);
    assert_eq!(
        view.read_with(cx, |v, _| v.model.input.clone()),
        "/fixture/ "
    );

    // 4. Verify open-with options are shown: "Open in Finder" and "Cursor"
    view.read_with(cx, |v, _| {
        assert_eq!(v.rows.len(), 2);
        assert_eq!(v.rows[0].title, "Open in Finder");
        assert_eq!(v.rows[1].title, "Cursor");
        assert!(matches!(&v.rows[1].action, Action::OpenWithApp { path, app_name, .. } if path == "/fixture" && app_name.as_deref() == Some("Cursor")));
    });

    // 5. Select "Cursor" and press Enter to launch Cursor opening that folder
    cx.simulate_keystrokes("down enter");
    settle(&rt, cx);
    let calls = adapter.calls.lock().unwrap();
    let executed = calls.iter().find(|(c, _)| c == "search:execute").expect("open-with action executed");
    assert_eq!(executed.1[0]["action"]["type"], "open-with-app");
    assert_eq!(executed.1[0]["action"]["appName"], "Cursor");
    assert_eq!(executed.1[0]["action"]["appPath"], "/Applications/Cursor.app");
}


#[test]
fn optional_argument_policy_preserves_quick_run_and_defaults() {
    let mut row = Row::command("optional", "Optional");
    let make = |defs: Value| Action::RunExtensionCommand {
        extension_id: "fixture".into(), command_name: "run".into(),
        extra: serde_json::from_value(json!({"commandArgumentDefinitions": defs})).unwrap(),
    };
    row.action = make(json!([]));
    assert!(presentation::arguments_for(&row, true).is_none());
    row.action = make(json!([{"name":"count","required":false,"default":"1"}]));
    assert!(presentation::arguments(&row).is_none());
    let (mut args, _) = presentation::arguments_for(&row, true).unwrap();
    assert_eq!(args.values, vec!["1"]);
    assert_eq!(args.submit().unwrap().get("count").unwrap(), "1");
    args.values[0].clear();
    assert_eq!(args.submit().unwrap().get("count").unwrap(), "");
    row.action = make(json!([{"name":"count","required":true}]));
    assert!(presentation::arguments(&row).unwrap().0.submit().is_err());
}
#[gpui::test]
fn optional_arguments_shift_enter_focus_escape_and_submit(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    cx.update(|cx| tezbar_ui::text_input::bind_keys(cx));
    let adapter = Arc::new(Fixture::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) = cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    cx.update(|w,cx| view.update(cx,|v,cx| {
        let mut row = Row::command("optional", "Optional");
        row.action = Action::RunExtensionCommand { extension_id:"fixture".into(), command_name:"run".into(), extra:serde_json::from_value(json!({"commandArgumentDefinitions":[{"name":"count","required":false,"default":"1"}]})).unwrap() };
        seed(v,vec![row]); v.input.focus_handle(cx).focus(w,cx);
    }));
    cx.simulate_keystrokes("shift-enter");
    assert!(view.read_with(cx,|v,_| v.form.is_some()));
    cx.update(|w,cx| view.update(cx,|v,cx| assert!(v.form.as_ref().unwrap().inputs[0].focus_handle(cx).is_focused(w))));
    cx.simulate_keystrokes("escape");
    assert!(view.read_with(cx,|v,_| v.form.as_ref().unwrap().args.values[0].is_empty()));
    cx.simulate_keystrokes("escape");
    assert!(view.read_with(cx,|v,_| v.form.is_none()));
    cx.simulate_keystrokes("shift-enter");
    cx.simulate_keystrokes("enter");
    settle(&rt,cx);
    assert!(view.read_with(cx,|v,_| v.form.is_none()));
    assert!(adapter.calls.lock().unwrap().iter().any(|(channel,_)| channel == "extension:run-command"));
}

#[gpui::test]
fn typing_update_starts_a_check_once_per_cooldown(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let adapter = Arc::new(Loopback::default());
    let (relay, mut rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter, relay, None, w, cx));
    let checks = |rx: &mut crate::events::Receiver| {
        rt.block_on(async {
            let mut n = 0;
            while let Ok(Some(event)) =
                tokio::time::timeout(Duration::from_millis(20), rx.recv()).await
            {
                if matches!(event, Event::Update(UpdateAction::Check)) {
                    n += 1;
                }
            }
            n
        })
    };
    view.update(cx, |v, cx| {
        v.update_status = tezbar_update::AppUpdateStatus::UpToDate {
            version: "0.3.0-beta.22".into(),
        };
        // Unrelated queries never check.
        v.auto_check_updates("notes", cx);
    });
    assert_eq!(checks(&mut rx), 0);
    view.update(cx, |v, cx| {
        v.auto_check_updates("upda", cx);
        v.auto_check_updates("updat", cx);
        v.auto_check_updates("обнова", cx);
    });
    assert_eq!(checks(&mut rx), 1, "one check per keystroke burst");
    // A check already in progress, or an update found, is never restarted.
    view.update(cx, |v, cx| {
        v.auto_update_check_at = None;
        v.update_status = tezbar_update::AppUpdateStatus::Checking;
        v.auto_check_updates("update", cx);
    });
    assert_eq!(checks(&mut rx), 0);
    // After the cooldown, typing it again checks again.
    view.update(cx, |v, cx| {
        v.update_status = tezbar_update::AppUpdateStatus::UpToDate {
            version: "0.3.0-beta.22".into(),
        };
        v.auto_update_check_at = Some(epoch_ms() - AUTO_UPDATE_CHECK_COOLDOWN_MS - 1);
        v.auto_check_updates("update", cx);
    });
    assert_eq!(checks(&mut rx), 1);
}

#[test]
fn the_update_row_leads_when_named_and_otherwise_stays_where_the_search_put_it() {
    let status = tezbar_update::AppUpdateStatus::UpToDate { version: "0.3.1-beta.6".into() };
    let found = || {
        let mut found = Row::command("check-for-updates", "Check for Updates");
        found.score = 700.;
        vec![Arc::new(Row::command("first", "First")), Arc::new(found), Arc::new(Row::command("last", "Last"))]
    };
    let place = |query: &str| {
        let mut rows = found();
        let named = presentation::place_update(&mut rows, &status, false, query);
        (named, rows.iter().map(|r| r.title.clone()).collect::<Vec<_>>())
    };
    let own = "Tezbar is up to date";
    for query in ["апдейт", "обновить", "update"] {
        assert_eq!(place(query), (true, [own, "First", "Last"].map(String::from).to_vec()), "{query}");
    }
    assert_eq!(place("version check"), (false, ["First", own, "Last"].map(String::from).to_vec()));
    // Not on the home list, and never made up.
    assert_eq!(place(""), (false, ["First", "Last"].map(String::from).to_vec()));
    let mut rows = vec![Arc::new(Row::command("first", "First"))];
    assert!(!presentation::place_update(&mut rows, &status, false, "safari"));
    assert_eq!(rows.len(), 1);
}

#[test]
fn timer_rows_are_typed_ephemeral_and_never_pinnable() {
    let rows=presentation::instant_rows("timer 10 minutes");
    let row=rows.first().unwrap();
    assert_eq!(row.category,"timer-preview");assert_eq!(row.subtitle,"Timer · 10 min");
    assert!(row.ephemeral);assert!(!row.pinnable());
    assert!(matches!(&row.action,Action::CreateTimer{query,..} if query=="timer 10 minutes"));
    assert!(presentation::instant_rows("timer").is_empty());
    assert!(!presentation::menu(row).iter().any(|(_,action)|matches!(action,presentation::RowAction::Pin)));
    let e=tezbar_core::timers::Entry{id:uuid::Uuid::new_v4().to_string(),kind:tezbar_core::instant::reminder::Kind::Reminder,label:"Stretch".into(),created_ms:1,due_ms:2,duration_ms:None,state:tezbar_core::timers::State::Fired,fired_ms:Some(2),scheduled:false,cancel_requested:false,paused_remaining_ms:None,pause_cleanup:false,sound:None,ringing:false};
    let list=presentation::timer_rows(json!([e])).unwrap();assert!(!list[0].pinnable());
    assert!(matches!(list[0].action,Action::DismissTimer{..}));
}
#[gpui::test]
fn timer_enter_is_guarded_and_persistence_error_keeps_bar_open(cx:&mut TestAppContext){
    let rt=runtime(cx);let adapter=Arc::new(Fixture{fail:true,..Default::default()});
    let (relay,_rx)=Relay::new();let (view,cx)=cx.add_window_view(|w,cx|Launcher::with_adapter(adapter.clone(),relay,None,w,cx));
    view.update(cx,|v,cx|{
        seed(v,presentation::instant_rows("timer 10 minutes"));
        v.dispatch(Input::Enter { repeat: false },cx);v.dispatch(Input::Enter { repeat: false },cx);
    });
    rt.block_on(async{for _ in 0..100{cx.run_until_parked();tokio::task::yield_now().await;}});
    assert!(view.read_with(cx,|v,_|v.visible));assert!(view.read_with(cx,|v,_|v.error.is_some()));
    let calls=adapter.calls.lock().unwrap();let actions:Vec<_>=calls.iter().filter(|c|c.0=="search:execute").collect();assert_eq!(actions.len(),1);
    assert_eq!(actions[0].1[0]["action"]["type"],"create-timer");
}
#[gpui::test]
fn timer_cancel_keeps_management_open_and_refreshes(cx:&mut TestAppContext){
    let rt=runtime(cx);let adapter=Arc::new(TimerReviewFixture { entries:json!([]), release:None, calls:Default::default() });let (relay,_rx)=Relay::new();
    let (view,cx)=cx.add_window_view(|w,cx|Launcher::with_adapter(adapter.clone(),relay,None,w,cx));
    view.update(cx,|v,cx|{
        let mut row=Row::command("timer:test","Timer");row.category="timers".into();row.ephemeral=true;row.action=Action::CancelTimer{id:"test".into()};
        seed(v,vec![row]);v.model.input="timers".into();v.dispatch(Input::Enter{repeat:false},cx);
    });
    rt.block_on(async{for _ in 0..150{cx.run_until_parked();tokio::task::yield_now().await;}});
    cx.executor().advance_clock(Duration::from_millis(200));
    rt.block_on(async{for _ in 0..150{cx.run_until_parked();tokio::task::yield_now().await;}});
    assert!(view.read_with(cx,|v,_|v.visible));assert_eq!(view.read_with(cx,|v,_|v.model.input.clone()),"timers");
    assert!(adapter.calls.lock().unwrap().iter().any(|c|c=="timers:list"));
}

#[test]
fn timer_presentation_mixed_units_remaining_message_and_date() {
    assert_eq!(presentation::remaining_label(545000), "9:05");
    assert_eq!(presentation::remaining_label(5405000), "1:30:05");
    assert_eq!(presentation::duration_label(5400000), "1 h 30 min");
    assert_eq!(presentation::duration_label(90500), "1 min 30.5 s");
    let rows = presentation::instant_rows("remind me in 20 minutes to stretch");
    assert_eq!(rows[0].category, "reminder-preview");
    assert!(rows[0].subtitle.contains("stretch"));
    assert!(rows[0].subtitle.contains("20 min"));
    let rows = presentation::instant_rows("alarm at 7:30 tomorrow");
    assert_eq!(rows[0].category, "alarm-preview");
    assert!(rows[0].title.starts_with("Tomorrow "));
}

struct TimerReviewFixture {
    entries: Value,
    release: Option<Arc<tokio::sync::Notify>>,
    calls: std::sync::Mutex<Vec<String>>,
}
impl RequestAdapter for TimerReviewFixture {
    fn send(&self, request: Request) -> std::pin::Pin<Box<dyn std::future::Future<Output=Result<Value,String>>+Send>> {
        let (channel, _) = request.wire();
        self.calls.lock().unwrap().push(channel.into());
        let entries = self.entries.clone();
        let release = self.release.clone();
        Box::pin(async move {
            Ok(match channel {
                "search:all" => {
                    let mut legacy = Row::command("legacy:manageTimers", "Legacy timers");
                    legacy.action = Action::RunExtensionCommand { extension_id: "timers".into(), command_name: "manageTimers".into(), extra: Default::default() };
                    json!([legacy, Row::command("ordinary:timer", "Timer application")])
                }
                "timers:list" => entries,
                "search:execute" => {
                    if let Some(release) = release { release.notified().await; }
                    json!({"ok":true,"keepOpen":true,"message":"Set. Only while Tezbar is open."})
                }
                _ => json!({"ok":true}),
            })
        })
    }
}
#[gpui::test]
fn timer_search_merges_management_before_ordinary_and_legacy_rows(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    for native in [false, true] {
        let entries = if native {
            json!([{"id":"native-test","kind":"alarm","label":"Alarm","created_ms":1,"due_ms":4102444800000i64,"duration_ms":null,"state":"pending","fired_ms":null,"scheduled":false}])
        } else { json!([]) };
        let adapter = Arc::new(TimerReviewFixture { entries, release:None, calls:Default::default() });
        let (relay, _rx) = Relay::new();
        let (view, cx) = cx.add_window_view(|w,cx| Launcher::with_adapter(adapter.clone(),relay,None,w,cx));
        cx.update(|w,cx| view.update(cx,|v,cx| {
            v.ready=true; v.visible=true; v.model.visible=true;
            v.input.focus_handle(cx).focus(w,cx);
        }));
        cx.simulate_input(if native {"timers"} else {"timer"});
        cx.executor().advance_clock(Duration::from_millis(20));
        settle(&rt,cx);
        let ids = view.read_with(cx,|v,_| v.rows.iter().map(|r|r.id.clone()).collect::<Vec<_>>());
        assert!(ids.contains(&"command:legacy:manageTimers".into()), "{ids:?}");
        assert!(ids.contains(&"command:ordinary:timer".into()));
        if native { assert_eq!(ids[0], "timer:native-test"); }
        else { assert_eq!(ids[0], "command:legacy:manageTimers"); }
        let calls=adapter.calls.lock().unwrap();
        assert!(calls.iter().any(|c|c=="search:all"));
        assert!(calls.iter().any(|c|c=="timers:list"));
    }
}
#[gpui::test]
fn timer_fallback_notice_survives_permission_focus_hide_and_is_neutral(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let release = Arc::new(tokio::sync::Notify::new());
    let adapter = Arc::new(TimerReviewFixture { entries:json!([]), release:Some(release.clone()), calls:Default::default() });
    let (relay, _rx) = Relay::new();
    let (view,cx) = cx.add_window_view(|w,cx| Launcher::with_adapter(adapter.clone(),relay,None,w,cx));
    view.update(cx,|v,cx| {
        seed(v,presentation::instant_rows("timer 10m"));
        v.dispatch(Input::Enter{repeat:false},cx);
    });
    settle(&rt,cx);
    assert!(adapter.calls.lock().unwrap().iter().any(|c|c=="search:execute"));
    cx.update(|w,cx|view.update(cx,|v,cx|v.hide(w,cx)));
    release.notify_one();
    settle(&rt,cx);
    assert!(view.read_with(cx,|v,_| v.pending_timer_notice.as_ref().is_some_and(|n|n.contains("Only while"))));
    cx.update(|w,cx|view.update(cx,|v,cx|v.show(w,cx)));
    settle(&rt,cx);
    assert!(view.read_with(cx,|v,_|v.notice.as_ref().is_some_and(|n|n.contains("Only while"))));
    assert!(view.read_with(cx,|v,_|v.error.is_none()));
    assert_eq!(view.read_with(cx,|v,_|v.model.input.clone()),"timers");
}

#[gpui::test]
fn failed_command_message_stays_until_closed_and_does_not_survive_hide(cx: &mut TestAppContext) {
    let _runtime = runtime(cx);
    let adapter = Arc::new(Fixture::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            seed(v, vec![Row::command("git-root", "Git: Copy Repo Root")]);
            v.model.error = Some("not a git repository".into());
            v.dispatch(Input::Tick, cx);
            assert_eq!(v.error.as_deref(), Some("not a git repository"));
            // Esc on an empty query hides; the failure must not come back on the next open.
            v.hide(w, cx);
            assert!(v.error.is_none() && v.model.error.is_none());
            v.show(w, cx);
            assert!(v.error.is_none());
            v.model.error = Some("still failing".into());
            v.dispatch(Input::Tick, cx);
            assert!(v.error.is_some());
            v.ready = true;
            cx.notify();
        })
    });
    cx.executor().advance_clock(Duration::from_secs(60));
    cx.run_until_parked();
    assert!(view.read_with(cx, |v, _| v.error.is_some()), "it must not leave on its own");
    // Above the results, and not one of them: arrows and Enter keep working on the rows.
    let banner = cx.debug_bounds("launcher-error").expect("banner");
    let list = cx.debug_bounds("launcher-listbox").expect("results");
    assert!(banner.bottom() <= list.top(), "{banner:?} above {list:?}");
    let close = cx.debug_bounds("launcher-error-dismiss").unwrap().center();
    cx.simulate_click(close, Modifiers::default());
    cx.run_until_parked();
    assert!(view.read_with(cx, |v, _| v.error.is_none() && v.model.error.is_none()));
    assert!(cx.debug_bounds("launcher-error").is_none());
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            assert!(v.input.focus_handle(cx).is_focused(w), "typing continues in the search field");
        })
    });
}
#[gpui::test]
fn pin_shortcut_works_right_after_the_focused_pin_is_removed(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let adapter = Arc::new(Fixture::default());
    let (relay, _rx) = Relay::new();
    let (view, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(adapter.clone(), relay, None, w, cx));
    view.update(cx, |v, _| {
        seed(v, vec![Row::command("home", "Home")]);
        ui_state::insert_pin(&mut v.state.pins, &Row::command("first", "First"), None);
        ui_state::insert_pin(&mut v.state.pins, &Row::command("second", "Second"), None);
        // Unpin the first: "Second" now sits in slot ⌥1.
        v.state.pins.remove(0);
        ui_state::normalize_pins(&mut v.state.pins);
    });
    // The pressed pin owned focus and is gone, as after dragging it to the trash.
    let orphan = cx.update(|_, cx| cx.focus_handle());
    cx.update(|w, cx| orphan.focus(w, cx));
    drop(orphan);
    cx.run_until_parked();
    adapter.calls.lock().unwrap().clear();
    cx.simulate_keystrokes("alt-1");
    settle(&rt, cx);
    let calls = adapter.calls.lock().unwrap().clone();
    assert!(
        calls.iter().any(|(channel, args)| channel == "search:execute"
            && serde_json::to_string(args).unwrap().contains("second")),
        "⌥1 must run the pin now in slot 1 without reopening: {calls:?}"
    );
    assert!(cx.update(|w, cx| view.read(cx).input.focus_handle(cx).is_focused(w)));
}