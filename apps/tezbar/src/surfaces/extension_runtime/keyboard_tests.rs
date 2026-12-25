//! Keyboard path through a locked archive: open it, Enter on a file, type the password,
//! Enter again. Only real key events and clicks reach the view.
use super::*;
use ::core::prelude::v1::test;
use std::sync::Mutex;

/// Answers each action with the next scripted reply.
struct Script {
    replies: Mutex<VecDeque<Value>>,
    invoked: Mutex<Vec<Value>>,
}
impl ExtensionTransport for Script {
    fn send(&self, r: ExtensionRequest) -> ExtensionFuture {
        let (channel, args) = r.wire();
        let reply = if channel == "extension:invoke-action" {
            self.invoked.lock().unwrap().push(args[0].clone());
            self.replies.lock().unwrap().pop_front()
        } else {
            None
        }
        .unwrap_or(json!({"ok":true,"mode":"unchanged"}));
        Box::pin(async move { Ok(reply) })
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
fn view(root: Value, actions: Value) -> Value {
    json!({"ok":true,"mode":"view","extensionId":"archives","commandName":"browse","sessionId":"session","generation":"generation","refreshMs":null,"root":root,"actions":actions})
}
fn archive() -> Value {
    view(
        json!({"type":"List","props":{"__hasServerSearch":true,"filtering":false,"searchText":""},"children":[
            {"type":"List.Item","props":{"id":"am.txt","title":"am.txt","actionIds":["open-am"]}},
            {"type":"List.Item","props":{"id":"b.txt","title":"b.txt","actionIds":["open-b"]}}
        ]}),
        json!([{"id":"open-am","title":"Open"},{"id":"open-b","title":"Open"}]),
    )
}
fn password(field: &str, error: Option<&str>) -> Value {
    view(
        json!({"type":"Form","children":[
            {"type":"Form.Description","props":{"text":"am.rar is locked."}},
            {"type":"Form.PasswordField","props":{"id":field,"title":"Password","autoFocus":true,"error":error}}
        ]}),
        json!([{"id":"unlock","title":"Unlock","kind":"submit-form"}]),
    )
}
fn settle(rt: &tokio::runtime::Runtime, cx: &mut VisualTestContext) {
    rt.block_on(async {
        for _ in 0..128 {
            cx.run_until_parked();
            tokio::task::yield_now().await;
        }
    });
}
fn open<'a>(
    cx: &'a mut TestAppContext,
    replies: Vec<Value>,
) -> (tokio::runtime::Runtime, Arc<Script>, Entity<RuntimeView>, &'a mut VisualTestContext) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    cx.update(|cx| {
        gpui_tokio::init_from_handle(cx, rt.handle().clone());
        tezbar_ui::text_input::bind_keys(cx);
    });
    let script = Arc::new(Script {
        replies: Mutex::new(replies.into()),
        invoked: Default::default(),
    });
    let transport = script.clone();
    let (view, cx) =
        cx.add_window_view(|w, cx| RuntimeView::new(transport, Arc::new(NoAssets), w, cx));
    cx.update(|w, cx| view.update(cx, |v, cx| v.activate(archive(), 1, w, cx).unwrap()));
    settle(&rt, cx);
    (rt, script, view, cx)
}
fn actions(script: &Script) -> Vec<String> {
    script
        .invoked
        .lock()
        .unwrap()
        .iter()
        .map(|a| a["actionId"].as_str().unwrap().to_owned())
        .collect()
}

#[gpui::test]
fn enter_opens_the_first_row_as_soon_as_the_list_appears(cx: &mut TestAppContext) {
    let (rt, script, _view, cx) = open(cx, vec![]);
    cx.simulate_keystrokes("enter");
    settle(&rt, cx);
    assert_eq!(actions(&script), ["open-am"]);
}

#[gpui::test]
fn enter_opens_a_row_that_was_clicked_and_a_double_click_opens_it(cx: &mut TestAppContext) {
    let (rt, script, view, cx) = open(cx, vec![]);
    let row = cx.debug_bounds("extension-row-b.txt").expect("row").center();
    cx.simulate_click(row, Modifiers::default());
    settle(&rt, cx);
    assert!(actions(&script).is_empty(), "one click only selects");
    assert_eq!(
        view.read_with(cx, |v, _| v.session.as_ref().unwrap().selection.clone()).as_deref(),
        Some("b.txt")
    );
    cx.simulate_keystrokes("enter");
    settle(&rt, cx);
    assert_eq!(actions(&script), ["open-b"]);

    let row = cx.debug_bounds("extension-row-am.txt").expect("row").center();
    for click_count in [1, 2] {
        cx.simulate_event(MouseDownEvent {
            position: row,
            button: MouseButton::Left,
            click_count,
            ..Default::default()
        });
        cx.simulate_event(MouseUpEvent {
            position: row,
            button: MouseButton::Left,
            click_count,
            ..Default::default()
        });
    }
    settle(&rt, cx);
    assert_eq!(actions(&script), ["open-b", "open-am"]);
}

#[gpui::test]
fn on_glass_a_locked_archive_asks_only_for_the_password(cx: &mut TestAppContext) {
    let wrong = password("password-1", Some("That password did not work. Try again."));
    let (rt, script, view, cx) = open(cx, vec![password("password-0", None), wrong]);
    cx.update(|w, _| tezbar_ui::tokens::set_glass_window(Some(w)));
    cx.simulate_keystrokes("enter");
    settle(&rt, cx);
    assert!(cx.debug_bounds("extension-lock").is_some());
    cx.simulate_input("wrong");
    let masked = |cx: &mut VisualTestContext, field: &str| {
        view.read_with(cx, |v, cx| v.fields[field].input.read(cx).options.password)
    };
    assert!(masked(cx, "password-0"));
    let eye = cx.debug_bounds("show-password").unwrap().center();
    cx.simulate_click(eye, Modifiers::default());
    settle(&rt, cx);
    assert!(!masked(cx, "password-0"), "the eye shows what is typed");
    assert_eq!(
        view.read_with(cx, |v, cx| v.fields["password-0"].input.read(cx).content.to_string()),
        "wrong"
    );
    cx.update(|w, cx| view.update(cx, |v, cx| v.event(UiEvent::Primary, w, cx)));
    settle(&rt, cx);
    assert_eq!(actions(&script), ["open-am", "unlock"]);
    // The next question starts hidden again.
    assert!(cx.debug_bounds("extension-lock").is_some());
    assert!(masked(cx, "password-1"));
}

#[gpui::test]
fn password_can_be_typed_and_retried_without_the_mouse(cx: &mut TestAppContext) {
    let (rt, script, view, cx) = open(
        cx,
        vec![
            password("password", None),
            password("password-1", Some("That password did not work. Try again.")),
            archive(),
        ],
    );
    cx.simulate_keystrokes("enter");
    settle(&rt, cx);
    cx.simulate_input("nope");
    cx.simulate_keystrokes("enter");
    settle(&rt, cx);
    // The retry is a new, empty field, and it has the keyboard.
    cx.simulate_input("secret");
    cx.simulate_keystrokes("enter");
    settle(&rt, cx);
    {
        let invoked = script.invoked.lock().unwrap();
        assert_eq!(invoked[1]["formValues"]["password"], "nope");
        assert_eq!(invoked[2]["formValues"]["password-1"], "secret");
    }
    // Back on the list, the keyboard works there again.
    cx.simulate_keystrokes("down enter");
    settle(&rt, cx);
    assert_eq!(actions(&script), ["open-am", "unlock", "unlock", "open-b"]);
    assert!(view.read_with(cx, |v, _| v.failure().is_none()));
}

#[gpui::test]
fn action_panel_closes_when_its_action_opens_another_screen(cx: &mut TestAppContext) {
    let (rt, script, view, cx) = open(cx, vec![password("password", None)]);
    cx.update(|w, cx| view.update(cx, |v, cx| v.event(UiEvent::OpenActions, w, cx)));
    cx.simulate_keystrokes("enter");
    settle(&rt, cx);
    assert!(!view.read_with(cx, |v, _| v.session.as_ref().unwrap().action_panel));
    cx.simulate_input("secret");
    cx.simulate_keystrokes("enter");
    settle(&rt, cx);
    assert_eq!(script.invoked.lock().unwrap()[1]["formValues"]["password"], "secret");
}

#[gpui::test]
fn failure_is_a_closable_banner_above_the_rows(cx: &mut TestAppContext) {
    let (rt, script, view, cx) = open(
        cx,
        vec![
            json!({"ok":true,"mode":"unchanged"}),
            json!({"ok":false,"message":"The archive is damaged"}),
        ],
    );
    cx.simulate_keystrokes("enter");
    settle(&rt, cx);
    assert!(cx.debug_bounds("extension-error").is_none());
    cx.simulate_keystrokes("enter");
    settle(&rt, cx);
    assert_eq!(
        view.read_with(cx, |v, _| v.failure()).as_deref(),
        Some("The archive is damaged")
    );
    let banner = cx.debug_bounds("extension-error").expect("banner");
    let row = cx.debug_bounds("extension-row-am.txt").expect("row");
    assert!(banner.bottom() <= row.top());
    let close = cx.debug_bounds("extension-error-dismiss").unwrap().center();
    cx.simulate_click(close, Modifiers::default());
    settle(&rt, cx);
    assert!(cx.debug_bounds("extension-error").is_none());
    // Closing it gives the keyboard back to the list.
    cx.simulate_keystrokes("down enter");
    settle(&rt, cx);
    assert_eq!(actions(&script), ["open-am", "open-am", "open-b"]);
}

#[gpui::test]
fn finished_command_asks_to_leave_with_its_message(cx: &mut TestAppContext) {
    let (rt, _script, view, cx) = open(
        cx,
        vec![json!({"ok":true,"mode":"no-view","message":"Extracted to am","finish":true})],
    );
    let seen = Arc::new(Mutex::new(vec![]));
    let log = seen.clone();
    let _subscription = cx.update(|_, cx| {
        cx.subscribe(&view, move |_, e: &ExtensionEffectEmission, _| {
            if let ExtensionEffect::Finished { message, failed } = &e.effect {
                log.lock().unwrap().push((message.clone(), *failed));
            }
        })
    });
    cx.simulate_keystrokes("enter");
    settle(&rt, cx);
    assert_eq!(*seen.lock().unwrap(), [("Extracted to am".to_owned(), false)]);
}
