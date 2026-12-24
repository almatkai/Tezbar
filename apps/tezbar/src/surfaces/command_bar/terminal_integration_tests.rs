use super::*;
use ::core::prelude::v1::test;
use base64::{Engine, engine::general_purpose::STANDARD};
use std::sync::Mutex;
#[derive(Default)]
struct Fixture {
    calls: Mutex<Vec<(&'static str, Vec<Value>)>>,
    bytes: Mutex<Vec<u8>>,
    sessions: Mutex<Option<Value>>,
    home_search_hangs: bool,
}
fn row(id: &str) -> Value {
    json!({"sessionId":id,"name":id,"status":"running","cwd":"/fixture"})
}
impl RequestAdapter for Fixture {
    fn send(
        &self,
        r: Request,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Value, String>> + Send>> {
        let (c, args) = r.wire();
        self.calls.lock().unwrap().push((c, args.clone()));
        let mut bytes = self.bytes.lock().unwrap();
        if bytes.is_empty() {
            bytes.extend(b"test");
        }
        let v = match c {
            "terminal:list" => self
                .sessions
                .lock()
                .unwrap()
                .clone()
                .unwrap_or_else(|| json!([row("a"), row("b")])),
            "search:all" if self.home_search_hangs => {
                return Box::pin(std::future::pending());
            }
            "core:terminal:stream-attach" => {
                json!({"sessionId":args[0]["sessionId"],"summary":row(args[0]["sessionId"].as_str().unwrap()),"generation":"g","replay":"t","watermark":bytes.len()})
            }
            "core:terminal:replay-read" => {
                let at = args[0]["position"].as_u64().unwrap() as usize;
                json!({"generation":"g","start":at,"end":bytes.len(),"watermark":bytes.len(),"bytes":STANDARD.encode(&bytes[at..])})
            }
            "terminal:create" => json!({"sessionId":"new","summary":row("new"),"generation":"g"}),
            _ => json!([]),
        };
        Box::pin(async move { Ok(v) })
    }
}
fn settle(rt: &tokio::runtime::Runtime, cx: &mut VisualTestContext) {
    rt.block_on(async {
        for _ in 0..128 {
            cx.run_until_parked();
            cx.executor().advance_clock(Duration::from_millis(2));
            tokio::task::yield_now().await;
        }
    });
}
fn intent(nonce: u64) -> Navigation {
    Navigation {
        nonce,
        surface: Surface::Terminal,
        payload: Payload::Terminal {
            command: None,
            cwd: None,
            session: Some("a".into()),
            defaults: Default::default(),
        },
    }
}
#[gpui::test]
fn retained_launcher_actual_navigation_events_panel_and_back(cx: &mut TestAppContext) {
    let rt = crate::surfaces::settings::tests::runtime(cx);
    let f = Arc::new(Fixture::default());
    let (relay, _rx) = Relay::new();
    cx.update(|cx| cx.set_global(CoreEvents::new(relay.clone())));
    let (launcher, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(f.clone(), relay, None, w, cx));
    launcher.update(cx, |v, cx| {
        v.visible = true;
        v.ready = true;
        v.receive_navigation(intent(1), cx);
    });
    settle(&rt, cx);
    let view = launcher.read_with(cx, |v, _| v.terminal.view.clone().unwrap());
    let source = view.read_with(cx, |v, _| TerminalSource {
        entity: view.entity_id(),
        mount: v.host_generation(),
    });
    assert!(launcher.read_with(cx, |v, cx| v.accepts_terminal_source(source, cx)));
    f.bytes.lock().unwrap().extend(b"test");
    cx.cx.update(|cx|cx.global::<CoreEvents>().clone().publish(CoreEvent::Other{channel:"core:terminal:data".into(),payload:json!({"sessionId":"a","generation":"g","start":4,"end":8,"bytes":STANDARD.encode(b"test"),"durable":true})},cx));
    cx.update(|w, cx| {
        launcher.update(cx, |v, cx| v.hide(w, cx));
    });
    settle(&rt, cx);
    assert!(!launcher.read_with(cx, |v, cx| v.accepts_terminal_source(source, cx)));
    cx.update(|w, cx| {
        launcher.update(cx, |v, cx| v.show(w, cx));
    });
    settle(&rt, cx);
    assert_eq!(
        launcher.read_with(cx, |v, _| v.terminal.view.as_ref().unwrap().entity_id()),
        view.entity_id()
    );
    assert_eq!(
        launcher.read_with(cx, |v, cx| v.terminal_panel_rows(cx).len()),
        2
    );
    cx.update(|w, cx| {
        launcher.update(cx, |v, cx| v.terminal_panel_action(Some("b".into()), w, cx))
    });
    settle(&rt, cx);
    assert!(!launcher.read_with(cx, |v, cx| v.accepts_terminal_source(source, cx)));
    cx.update(|w, cx| launcher.update(cx, |v, cx| v.terminal_panel_action(None, w, cx)));
    settle(&rt, cx);
    assert!(
        f.calls
            .lock()
            .unwrap()
            .iter()
            .any(|(c, _)| *c == "terminal:create")
    );
    let source = view.read_with(cx, |v, _| TerminalSource {
        entity: view.entity_id(),
        mount: v.host_generation(),
    });
    cx.update(|w, cx| launcher.update(cx, |v, cx| v.terminal_back(source, w, cx)));
    settle(&rt, cx);
    assert!(launcher.read_with(cx, |v, _| v.navigation.is_none()));
    assert_eq!(launcher.read_with(cx, |v, _| v.model.input.clone()), ">");
    assert!(
        !f.calls
            .lock()
            .unwrap()
            .iter()
            .any(|(c, _)| matches!(*c, "terminal:kill" | "terminal:delete"))
    );
}
#[gpui::test]
fn quit_refusal_retains_exact_entity_and_cleanup_can_retry(cx: &mut TestAppContext) {
    struct Refusing {
        base: Fixture,
        fail: std::sync::atomic::AtomicBool,
    }
    impl RequestAdapter for Refusing {
        fn send(
            &self,
            r: Request,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Value, String>> + Send>>
        {
            if matches!(
                &r,
                Request::Terminal(TerminalRequest::DetachGeneration { .. })
            ) && self.fail.load(std::sync::atomic::Ordering::SeqCst)
            {
                return Box::pin(async { Err("fixture detach failure".into()) });
            }
            self.base.send(r)
        }
    }
    let rt = crate::surfaces::settings::tests::runtime(cx);
    let f = Arc::new(Refusing {
        base: Default::default(),
        fail: true.into(),
    });
    let (relay, _rx) = Relay::new();
    cx.update(|cx| cx.set_global(CoreEvents::new(relay.clone())));
    let (launcher, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(f.clone(), relay, None, w, cx));
    launcher.update(cx, |v, cx| {
        v.visible = true;
        v.ready = true;
        v.receive_navigation(intent(1), cx);
    });
    settle(&rt, cx);
    let id = launcher.read_with(cx, |v, _| v.terminal.view.as_ref().unwrap().entity_id());
    let drain = cx.update(|w, cx| launcher.update(cx, |v, cx| v.drain_terminal(w, cx)));
    settle(&rt, cx);
    let result = rt.block_on(drain);
    assert!(result.is_err());
    assert_eq!(
        launcher.read_with(cx, |v, _| v.terminal.view.as_ref().unwrap().entity_id()),
        id
    );
    f.fail.store(false, std::sync::atomic::Ordering::SeqCst);
    let drain = cx.update(|w, cx| launcher.update(cx, |v, cx| v.drain_terminal(w, cx)));
    settle(&rt, cx);
    assert!(rt.block_on(drain).is_ok());
}

#[gpui::test]
fn review_m10_f4_pins_merge_from_live_ui_owner_without_loss_or_resurrection(
    cx: &mut TestAppContext,
) {
    let rt = crate::surfaces::settings::tests::runtime(cx);
    let f = Arc::new(Fixture::default());
    let (relay, _rx) = Relay::new();
    cx.update(|cx| cx.set_global(CoreEvents::new(relay.clone())));
    let (launcher, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(f.clone(), relay, None, w, cx));
    launcher.update(cx, |v, cx| {
        v.visible = true;
        v.ready = true;
        v.receive_navigation(intent(1), cx);
    });
    settle(&rt, cx);
    launcher.update(cx, |v, cx| {
        v.state.terminal_pinned_sessions = vec!["b".into(), "saved".into()];
        v.persist(cx);
        v.apply_terminal_pin_change("a".into(), true, cx);
        assert_eq!(v.state.terminal_pinned_sessions, vec!["a", "b", "saved"]);
        // A second surface removes b; a later terminal toggle must preserve it.
        v.state.terminal_pinned_sessions.retain(|p| p != "b");
        v.persist(cx);
        v.apply_terminal_pin_change("a".into(), true, cx);
        assert_eq!(v.state.terminal_pinned_sessions, vec!["saved"]);
        v.apply_terminal_pin_change("new".into(), true, cx);
        v.apply_terminal_pin_change("a".into(), false, cx);
        assert_eq!(v.state.terminal_pinned_sessions, vec!["new", "saved"]);
    });
}

#[gpui::test]
fn review_m10_panel_projects_active_session_and_cwd(cx: &mut TestAppContext) {
    let rt = crate::surfaces::settings::tests::runtime(cx);
    let f = Arc::new(Fixture::default());
    let (relay, _rx) = Relay::new();
    cx.update(|cx| cx.set_global(CoreEvents::new(relay.clone())));
    let (launcher, cx) = cx.add_window_view(|w, cx| Launcher::with_adapter(f, relay, None, w, cx));
    launcher.update(cx, |v, cx| {
        v.visible = true;
        v.ready = true;
        v.receive_navigation(intent(1), cx);
    });
    settle(&rt, cx);
    let rows = launcher.read_with(cx, |v, cx| v.terminal_panel_rows(cx));
    assert_eq!(rows.len(), 2);
    assert!(rows[0].active);
    assert_eq!(rows[0].cwd, "/fixture");
    assert!(rows[0].running);
    assert!(!rows[1].active);
    cx.update(|w, cx| {
        launcher.update(cx, |v, cx| v.terminal_panel_action(Some("b".into()), w, cx))
    });
    settle(&rt, cx);
    let rows = launcher.read_with(cx, |v, cx| v.terminal_panel_rows(cx));
    assert!(!rows[0].active);
    assert!(rows[1].active);
}

#[path = "m810_review_pin.rs"]
mod m810_review_pin;
fn saved_sessions() -> Value {
    json!([
        {"sessionId":"native-terminal-1","name":"~/Desktop · ls","cwd":"/fixture/Desktop","lastCommand":"ls","status":"exited"},
        {"sessionId":"native-terminal-2","name":"~ · git status","cwd":"/fixture","lastCommand":"git status","status":"exited"},
    ])
}
fn open_launcher(
    fixture: Fixture,
    cx: &mut TestAppContext,
) -> (
    tokio::runtime::Runtime,
    Entity<Launcher>,
    &mut VisualTestContext,
) {
    let rt = crate::surfaces::settings::tests::runtime(cx);
    let (relay, _rx) = Relay::new();
    cx.update(|cx| cx.set_global(CoreEvents::new(relay.clone())));
    let (launcher, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(Arc::new(fixture), relay, None, w, cx));
    cx.update(|w, cx| {
        launcher.update(cx, |v, cx| {
            v.ready = true;
            v.show(w, cx);
        })
    });
    settle(&rt, cx);
    (rt, launcher, cx)
}
fn titles(launcher: &Entity<Launcher>, cx: &mut VisualTestContext) -> Vec<String> {
    launcher.read_with(cx, |v, _| {
        assert!(!v.model.session.pending());
        v.rows.iter().map(|r| r.title.clone()).collect()
    })
}
#[gpui::test]
fn typing_the_terminal_prefix_lists_saved_sessions_by_name(cx: &mut TestAppContext) {
    let fixture = Fixture {
        sessions: Mutex::new(Some(saved_sessions())),
        ..Default::default()
    };
    let (rt, launcher, cx) = open_launcher(fixture, cx);
    cx.simulate_input(">");
    settle(&rt, cx);
    assert_eq!(titles(&launcher, cx), ["~/Desktop · ls", "~ · git status"]);
}
#[gpui::test]
fn typing_after_the_terminal_prefix_filters_saved_sessions(cx: &mut TestAppContext) {
    let fixture = Fixture {
        sessions: Mutex::new(Some(saved_sessions())),
        ..Default::default()
    };
    let (rt, launcher, cx) = open_launcher(fixture, cx);
    cx.simulate_input(">");
    settle(&rt, cx);
    cx.simulate_input("GIT");
    settle(&rt, cx);
    assert_eq!(titles(&launcher, cx), ["~ · git status"]);
    cx.simulate_input("zzz");
    settle(&rt, cx);
    assert!(titles(&launcher, cx).is_empty());
    cx.simulate_keystrokes("backspace backspace backspace backspace backspace backspace");
    settle(&rt, cx);
    assert_eq!(titles(&launcher, cx).len(), 2);
}
#[gpui::test]
fn an_index_refresh_keeps_the_terminal_list_and_its_selection(cx: &mut TestAppContext) {
    let (rt, launcher, cx) = open_launcher(Fixture::default(), cx);
    cx.simulate_input(">");
    settle(&rt, cx);
    launcher.update(cx, |v, cx| {
        v.dispatch(Input::Move(1), cx);
        v.dispatch(Input::Invalidate { text: None }, cx);
    });
    settle(&rt, cx);
    assert_eq!(titles(&launcher, cx), ["a", "b"]);
    launcher.read_with(cx, |v, _| {
        assert_eq!(v.model.session.selected, 1);
        assert!(v.model.list_selection_active);
    });
}
#[gpui::test]
fn a_hanging_home_search_does_not_hold_back_the_terminal_list(cx: &mut TestAppContext) {
    let fixture = Fixture {
        home_search_hangs: true,
        ..Default::default()
    };
    let (rt, launcher, cx) = open_launcher(fixture, cx);
    cx.simulate_input(">");
    settle(&rt, cx);
    cx.simulate_input("b");
    settle(&rt, cx);
    assert_eq!(titles(&launcher, cx), ["b"]);
}
#[gpui::test]
fn backspace_on_empty_terminal_query_returns_home(cx: &mut TestAppContext) {
    let rt = crate::surfaces::settings::tests::runtime(cx);
    let f = Arc::new(Fixture::default());
    let (relay, _rx) = Relay::new();
    cx.update(|cx| cx.set_global(CoreEvents::new(relay.clone())));
    let (launcher, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(f.clone(), relay, None, w, cx));
    cx.update(|w, cx| {
        launcher.update(cx, |v, cx| {
            v.ready = true;
            v.show(w, cx);
        })
    });
    cx.simulate_input(">");
    settle(&rt, cx);
    assert!(launcher.read_with(cx, |v, _| v.model.terminal_mode));
    cx.simulate_input("ls");
    settle(&rt, cx);
    cx.simulate_keystrokes("backspace backspace");
    settle(&rt, cx);
    assert!(launcher.read_with(cx, |v, _| v.model.terminal_mode));
    cx.simulate_keystrokes("backspace");
    settle(&rt, cx);
    launcher.read_with(cx, |v, _| {
        assert!(!v.model.terminal_mode, "input {:?}", v.model.input);
        assert!(v.model.input.is_empty());
    });
}
#[gpui::test]
fn reopening_after_terminal_idle_timeout_returns_to_the_main_search(cx: &mut TestAppContext) {
    let rt = crate::surfaces::settings::tests::runtime(cx);
    let f = Arc::new(Fixture::default());
    let (relay, _rx) = Relay::new();
    cx.update(|cx| cx.set_global(CoreEvents::new(relay.clone())));
    let (launcher, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(f.clone(), relay, None, w, cx));
    launcher.update(cx, |v, cx| {
        v.visible = true;
        v.ready = true;
        v.receive_navigation(intent(1), cx);
    });
    settle(&rt, cx);
    let on_terminal = |cx: &mut VisualTestContext| {
        launcher.read_with(cx, |v, _| {
            v.navigation.as_ref().map(|n| n.surface.clone()) == Some(Surface::Terminal)
        })
    };
    assert!(on_terminal(cx));
    // Closed for less than the default two minutes: Terminal resumes.
    cx.update(|w, cx| launcher.update(cx, |v, cx| v.hide(w, cx)));
    cx.executor().advance_clock(Duration::from_secs(90));
    cx.update(|w, cx| launcher.update(cx, |v, cx| v.show(w, cx)));
    settle(&rt, cx);
    assert!(on_terminal(cx));
    // Closed past the timeout: the launcher reopens on the main search.
    cx.update(|w, cx| launcher.update(cx, |v, cx| v.hide(w, cx)));
    cx.executor().advance_clock(Duration::from_secs(120));
    cx.update(|w, cx| launcher.update(cx, |v, cx| v.show(w, cx)));
    settle(&rt, cx);
    launcher.read_with(cx, |v, _| {
        assert!(v.navigation.is_none());
        assert!(!v.model.terminal_mode);
    });
}
#[gpui::test]
fn escape_inside_a_focused_terminal_stays_in_the_terminal(cx: &mut TestAppContext) {
    let rt = crate::surfaces::settings::tests::runtime(cx);
    let f = Arc::new(Fixture::default());
    let (relay, _rx) = Relay::new();
    cx.update(|cx| cx.set_global(CoreEvents::new(relay.clone())));
    let (launcher, cx) =
        cx.add_window_view(|w, cx| Launcher::with_adapter(f.clone(), relay, None, w, cx));
    launcher.update(cx, |v, cx| {
        v.visible = true;
        v.ready = true;
        v.receive_navigation(intent(1), cx);
    });
    settle(&rt, cx);
    let view = launcher.read_with(cx, |v, _| v.terminal.view.clone().unwrap());
    cx.update(|w, cx| view.read(cx).focus_handle(cx).focus(w, cx));
    settle(&rt, cx);
    cx.simulate_keystrokes("escape");
    settle(&rt, cx);
    // Terminal screens are mounted outside the launcher root; the orphaned-focus
    // fallback must not mistake their keys for lost focus (vim needs Esc).
    assert_eq!(
        launcher.read_with(cx, |v, _| v.navigation.as_ref().map(|n| n.surface.clone())),
        Some(Surface::Terminal)
    );
}
