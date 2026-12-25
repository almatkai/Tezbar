//! Synthetic production-state/GPUI transport fixtures. Actual PTY cases live in core.
use super::request::Reply;
use super::state::Purpose;
use super::*;
use ::core::prelude::v1::test;
use alacritty_terminal::{selection::SelectionType, term::TermMode};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::sync::Mutex;
fn summary(id: &str, running: bool) -> Value {
    json!({"sessionId":id,"cwd":"/fixture/Downloads","name":"Downloads · git status","shell":"/synthetic/shell","status":if running{"running"}else{"exited"},"lastCommand":"git status","saveFor":"forever","keepAliveFor":"until-stop","createdAt":1,"updatedAt":2})
}
fn attached(id: &str, output: &str) -> Value {
    json!({"sessionId":id,"summary":summary(id,true),"generation":"gen-a","replay":"token-a","watermark":output.len(),"cwd":"/fixture/Downloads","shell":"/synthetic/shell"})
}
fn replay_value(start: u64, bytes: &[u8], watermark: u64) -> Value {
    json!({"generation":"gen-a","start":start,"end":start+bytes.len() as u64,"watermark":watermark,"bytes":STANDARD.encode(bytes)})
}
fn complete_attach(s: &mut State, w: state::Work, id: &str, output: &str) {
    s.complete(w, Ok(attached(id, output)));
    let w = loop {
        let w = s.next_work().unwrap();
        if matches!(w.purpose, Purpose::Replay) {
            break w;
        }
        s.complete(w, Ok(json!([summary(id, true)])));
    };
    s.complete(
        w,
        Ok(replay_value(0, output.as_bytes(), output.len() as u64)),
    );
}
fn boot() -> Boot {
    Boot {
        command: None,
        cwd: None,
        session: None,
        defaults: Defaults::default(),
    }
}
fn state() -> State {
    {
        let mut s = State::new(Defaults::default(), vec![]);
        s.set_visible(true);
        s
    }
}
fn live() -> State {
    let mut s = state();
    s.listeners_ready(true, true);
    s.activate(boot(), 1);
    let w = s.next_work().unwrap();
    s.complete(w, Ok(json!([summary("a", true), summary("b", true)])));
    let w = s.next_work().unwrap();
    assert!(matches!(&w.purpose,Purpose::Attach(id) if id=="a"));
    complete_attach(&mut s, w, "a", "old\r\n");
    s.work.clear();
    s.visible = true;
    s
}
#[test]
fn replay_startup_deduplicates() {
    replay(
        "old history\nnew prompt\n",
        "new prompt\n",
        "old history\nnew prompt",
    );
}
#[test]
fn replay_preserves_after_snapshot() {
    replay(
        "old history\nnew prompt",
        "new prompt\nnext line",
        "old history\nnew prompt\nnext line",
    );
}
#[test]
fn replay_preserves_unrelated() {
    replay(
        "old history\n",
        "brand new output\n",
        "old history\nbrand new output",
    );
}
fn replay(snapshot: &str, data: &str, expected: &str) {
    let expected = if expected.ends_with(data) {
        expected.to_owned()
    } else {
        format!("{expected}\n")
    };
    assert!(expected.starts_with(snapshot));
    assert!(expected.ends_with(data));
    let mut s = state();
    s.listeners_ready(true, true);
    s.activate(boot(), 1);
    let list = s.next_work().unwrap();
    s.complete(list, Ok(json!([summary("a", true)])));
    let attach = s.next_work().unwrap();
    s.complete(attach, Ok(attached("a", snapshot)));
    // This event is admitted after attach, while the durable snapshot is replaying.
    let start = (expected.len() - data.len()) as u64;
    s.stream_data("a", "gen-a", start, data.as_bytes(), true);
    let replay = s.next_work().unwrap();
    s.complete(
        replay,
        Ok(replay_value(0, snapshot.as_bytes(), expected.len() as u64)),
    );
    if snapshot.len() < expected.len() {
        let replay = s.next_work().unwrap();
        s.complete(
            replay,
            Ok(replay_value(
                snapshot.len() as u64,
                &expected.as_bytes()[snapshot.len()..],
                expected.len() as u64,
            )),
        );
    }
    assert!(s.grid.frame().text.starts_with(&expected));
    let before = s.grid.frame().text;
    s.stream_data("a", "gen-a", start, data.as_bytes(), true);
    assert_eq!(
        s.grid.frame().text,
        before,
        "same positioned bytes must not replay twice"
    );
}
#[test]
fn explicit_selection_no_implicit_first() {
    let mut s = state();
    s.sessions
        .replace(serde_json::from_value(json!([summary("a", true)])).unwrap());
    assert_eq!(s.sessions.selected, None);
    assert!(s.work.is_empty());
}
#[test]
fn arrow_down_is_explicit_and_clamps() {
    let mut s = live();
    s.sessions.selected = None;
    s.sessions.down();
    assert_eq!(s.sessions.selected, Some(0));
    s.sessions.down();
    s.sessions.down();
    assert_eq!(s.sessions.selected, Some(1));
}
#[test]
fn disappearance_clears_selection() {
    let mut s = live();
    s.sessions.selected = Some(1);
    s.sessions.replace(vec![]);
    s.sessions.down();
    assert_eq!(s.sessions.selected, None);
    s.sessions
        .replace(serde_json::from_value(json!([summary("a", true)])).unwrap());
    s.sessions.selected = Some(5);
    s.sessions.down();
    assert_eq!(s.sessions.selected, Some(0));
}
#[test]
fn command_control_numbers_select_through_controller() {
    for (code, key, m, index) in [
        (
            "Digit1",
            "1",
            input::Modifiers {
                command: true,
                ..Default::default()
            },
            0,
        ),
        (
            "Numpad9",
            "9",
            input::Modifiers {
                command: cfg!(target_os = "macos"),
                control: cfg!(not(target_os = "macos")),
                ..Default::default()
            },
            8,
        ),
    ] {
        let k = input::key(key, code, m, TermMode::empty(), false);
        assert_eq!(k, input::KeyResult::Session(index));
        let mut s = live();
        s.handle_key(k);
        if index == 0 {
            assert!(
                s.work
                    .iter()
                    .any(|w| matches!(w.purpose, Purpose::Attach(_)))
            );
        } else {
            assert!(s.work.is_empty());
        }
    }
}
#[test]
fn option_symbols_and_bare_numbers_are_text() {
    for (key, m) in [
        (
            "¡",
            input::Modifiers {
                alt: true,
                ..Default::default()
            },
        ),
        ("1", Default::default()),
    ] {
        assert!(!matches!(
            input::key(key, "Digit1", m, TermMode::empty(), false),
            input::KeyResult::Session(_)
        ));
    }
}
#[test]
fn restore_same_identity_no_legacy_command_execution() {
    let mut s = live();
    s.sessions
        .replace(serde_json::from_value(json!([summary("saved", false)])).unwrap());
    s.select("saved");
    let create = s
        .work
        .iter()
        .find(|w| matches!(w.purpose, Purpose::Create))
        .unwrap();
    let (channel, args) = create.request.clone().wire();
    assert_eq!(channel, "terminal:create");
    assert_eq!(args[0]["restoreSessionId"], "saved");
    assert_eq!(args[0]["restoreCommand"], "git status");
    assert!(args[0].get("initialCommand").is_none());
    assert_eq!(args[0]["saveFor"], "forever");
    assert_eq!(args[0]["keepAliveFor"], "until-stop");
}
#[test]
fn labels_directory_and_separator() {
    let mut s = live();
    s.write("cd Downloads\r".into(), true);
    let (id, cmd, rev) = s.cwd_retries.take().unwrap();
    s.refresh_cwd(id, cmd, rev);
    let w = s.work.pop_back().unwrap();
    s.complete(w, Ok(json!("/Users/test/Downloads")));
    let r = s.work.back().unwrap().request.clone().wire();
    assert_eq!(r.1[0]["name"], "~/Downloads · cd Downloads");
}
#[test]
fn labels_use_directory_tail() {
    assert_eq!(
        tezbar_ui_model::terminal::directory_label("/Users/test/Desktop/code/aml/aml-space"),
        "aml/aml-space"
    );
    assert_eq!(
        tezbar_ui_model::terminal::directory_label("/Users/test"),
        "~"
    );
    assert_eq!(tezbar_ui_model::terminal::directory_label("/"), "/");
}
#[test]
fn labels_use_shell_autocomplete_not_typed_prefix() {
    let mut s = live();
    s.grid.feed(b"\x1b[H\x1b[2Jtest@host ~ % cd Downloads");
    s.write("cd D\r".into(), true);
    let (_, command, _) = s.cwd_retries.take().unwrap();
    assert_eq!(command, "cd Downloads");
}
#[test]
fn both_listeners_before_create_with_metadata_once() {
    let mut s = state();
    let mut b = boot();
    b.command = Some("echo synthetic".into());
    b.cwd = Some("/fixture".into());
    s.activate(b, 1);
    assert!(s.next_work().is_none());
    s.listeners_ready(true, false);
    assert!(s.next_work().is_none());
    s.listeners_ready(false, true);
    let list = s.next_work().unwrap();
    s.complete(list, Ok(json!([])));
    let w = s.next_work().unwrap();
    let (channel, args) = w.request.clone().wire();
    assert_eq!(channel, "terminal:create");
    assert_eq!(args[0]["initialCommand"], "echo synthetic");
    assert_eq!(args[0]["cwd"], "/fixture");
    s.listeners_ready(true, true);
    assert!(s.next_work().is_none());
}
#[test]
fn null_attach_has_no_summary_write() {
    let mut s = state();
    s.listeners_ready(true, true);
    s.activate(boot(), 1);
    let w = s.next_work().unwrap();
    s.complete(w, Ok(json!([summary("gone", true)])));
    let w = s.next_work().unwrap();
    s.complete(w, Ok(Value::Null));
    assert!(
        !s.work
            .iter()
            .any(|w| matches!(w.request, TerminalRequest::Update(_)))
    );
    assert!(s.active.is_none());
}
#[test]
fn data_exit_before_attach_is_not_lost_or_reordered() {
    let mut s = state();
    s.listeners_ready(true, true);
    s.activate(boot(), 1);
    let w = s.next_work().unwrap();
    s.complete(w, Ok(json!([summary("a", true)])));
    let w = s.next_work().unwrap();
    s.stream_data("a", "gen-a", 0, b"first\n", true);
    s.stream_exit("a", "gen-a", 6, 7);
    complete_attach(&mut s, w, "a", "first\n");
    let f = s.grid.frame();
    assert!(f.text.find("first").unwrap() < f.text.find("process exited with code 7").unwrap());
    assert!(!s.running);
    let before = f.text;
    s.stream_data("a", "old-gen", 6, b"late", true);
    assert_eq!(s.grid.frame().text, before);
}
#[test]
fn stale_create_and_dispose_detach_without_delete() {
    let mut s = state();
    s.listeners_ready(true, true);
    s.activate(boot(), 1);
    let w = s.next_work().unwrap();
    s.complete(w, Ok(json!([])));
    let create = s.next_work().unwrap();
    s.dispose();
    s.complete(create, Ok(attached("abandoned", "")));
    let release = s.next_work().unwrap();
    assert!(matches!(release.request, TerminalRequest::Release(_)));
    let cleanup = s.next_work().unwrap();
    assert!(
        matches!(cleanup.request,TerminalRequest::DetachGeneration{ref id,ref generation} if id=="abandoned" && generation=="gen-a")
    );
    assert!(s.next_work().is_none());
}
#[test]
fn stale_attach_cwd_and_config_cannot_transfer_selection() {
    let mut s = live();
    s.configure();
    s.write("pwd\r".into(), true);
    let (id, cmd, revision) = s.cwd_retries.take().unwrap();
    s.refresh_cwd(id, cmd, revision);
    let cwd = s.work.pop_back().unwrap();
    s.select("b");
    s.save_configure();
    s.complete(cwd, Ok(json!("/late")));
    assert!(
        !s.work
            .iter()
            .any(|w| matches!(w.request, TerminalRequest::Update(_)))
    );
    assert!(s.configure.is_none());
}
#[test]
fn detach_is_not_delete_and_pin_persistence_is_typed() {
    let mut s = live();
    s.pin();
    assert!(matches!(s.effects.pop_front(),Some((_,TerminalEffect::TogglePin(id))) if id=="a"));
    s.select("b");
    assert!(matches!(
        s.next_work().unwrap().request,
        TerminalRequest::DetachGeneration { .. }
    ));
    assert!(!s.work.iter().any(|w| matches!(
        w.request,
        TerminalRequest::Delete(_) | TerminalRequest::Kill(_)
    )));
}
#[test]
fn bounded_pre_attach_overflow_recovers_from_durable_snapshot() {
    let mut s = state();
    s.listeners_ready(true, true);
    s.activate(boot(), 1);
    let w = s.next_work().unwrap();
    s.complete(w, Ok(json!([summary("a", true)])));
    let w = s.next_work().unwrap();
    // Pre-attach output consumes no UI backlog; the cursor starts at known byte zero.
    for at in 0..128 {
        s.stream_data("a", "gen-a", at * 65536, &vec![b'x'; 65536], true);
    }
    complete_attach(&mut s, w, "a", "durable");
    assert!(s.grid.frame().text.starts_with("durable"));
    assert!(s.work.len() <= 2);
    assert!(s.error.is_none());
}
#[test]
fn key_sequences_app_interception_and_bracketed_paste() {
    let m = input::Modifiers::default();
    for (key, mode, expected) in [
        ("up", TermMode::empty(), "\x1b[A"),
        ("up", TermMode::APP_CURSOR, "\x1bOA"),
        ("enter", TermMode::empty(), "\r"),
        ("backspace", TermMode::empty(), "\x7f"),
        ("f5", TermMode::empty(), "\x1b[15~"),
    ] {
        assert_eq!(
            input::key(key, "", m, mode, false),
            input::KeyResult::Bytes(expected.into())
        );
    }
    for command in if cfg!(target_os = "macos") {
        vec![true]
    } else {
        vec![true, false]
    } {
        let m = input::Modifiers {
            command,
            control: !command,
            shift: !command,
            ..Default::default()
        };
        for (k, want) in [
            ("k", input::KeyResult::Configure),
            ("x", input::KeyResult::Stop),
            ("p", input::KeyResult::Pin),
            ("d", input::KeyResult::Delete),
        ] {
            assert_eq!(input::key(k, "", m, TermMode::empty(), false), want);
        }
    }
    assert_eq!(
        input::key(
            "c",
            "",
            input::Modifiers { control: true, ..m },
            TermMode::empty(),
            false
        ),
        input::KeyResult::Bytes("\x03".into())
    );
    assert_eq!(
        input::paste("a\n\x1bb", TermMode::BRACKETED_PASTE),
        "\x1b[200~a\rb\x1b[201~"
    );
    assert_eq!(
        input::key("escape", "", m, TermMode::empty(), true),
        input::KeyResult::PlatformText
    );
}
#[test]
fn zoom_domains_and_escape_sentinel() {
    let mut s = live();
    for _ in 0..40 {
        s.handle_key(input::KeyResult::TextZoom(input::Zoom::In));
    }
    assert_eq!(s.font_size, 24);
    s.handle_key(input::key(
        "-",
        "",
        input::Modifiers {
            command: true,
            alt: true,
            ..Default::default()
        },
        s.grid.mode(),
        false,
    ));
    assert!(matches!(
        s.effects.pop_front(),
        Some((_, TerminalEffect::Zoom(input::Zoom::Out)))
    ));
    s.configure();
    s.handle_key(input::KeyResult::Back);
    assert!(s.effects.is_empty());
    s.handle_key(input::KeyResult::Back);
    assert_eq!(
        s.effects.pop_front(),
        Some((s.generation, TerminalEffect::Back { sentinel: ">" }))
    );
}
#[test]
fn sgr_mouse_motion_release_and_modifier_table() {
    let mode = TermMode::MOUSE_DRAG | TermMode::SGR_MOUSE;
    let m = input::Modifiers::default();
    assert_eq!(
        input::mouse(input::MouseKind::Press(0), 9, 4, m, mode).as_deref(),
        Some(b"\x1b[<0;10;5M".as_slice())
    );
    assert_eq!(
        input::mouse(input::MouseKind::Release(0), 9, 4, m, mode).as_deref(),
        Some(b"\x1b[<0;10;5m".as_slice())
    );
    assert!(input::mouse(input::MouseKind::Motion(None), 0, 0, m, mode).is_none());
    assert_eq!(
        input::mouse(input::MouseKind::Motion(Some(0)), 0, 0, m, mode).as_deref(),
        Some(b"\x1b[<32;1;1M".as_slice())
    );
    assert!(
        input::mouse(
            input::MouseKind::Press(0),
            0,
            0,
            input::Modifiers { shift: true, ..m },
            mode
        )
        .is_none()
    );
}
#[test]
fn stale_paste_fence_does_not_write_to_new_session() {
    let mut s = live();
    let generation = s.generation;
    s.select("b");
    s.paste(generation, "private fixture");
    assert!(
        !s.work
            .iter()
            .any(|w| matches!(w.request, TerminalRequest::Input { .. }))
    );
}
#[test]
fn large_unicode_paste_is_atomically_admitted_in_core_sized_chunks() {
    let mut s = live();
    let text = "界".repeat(30_000);
    s.write(text.clone(), false);
    let chunks = s
        .work
        .iter()
        .filter_map(|w| match &w.request {
            TerminalRequest::Input { bytes, .. } => Some(bytes.as_slice()),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(chunks.len(), 1);
    assert!(chunks.iter().all(|s| s.len() <= 1024 * 1024));
    assert_eq!(chunks.concat(), text.as_bytes());
    let first = s.next_work().unwrap();
    s.complete(first, Ok(json!(false)));
    assert!(s.error.is_some());
    assert!(
        !s.work
            .iter()
            .any(|w| matches!(w.request, TerminalRequest::Input { .. }))
    );
}
#[test]
fn defaults_validate_without_creating_another_settings_owner() {
    for (save, keep) in [
        ("day", "3h"),
        ("week", "8h"),
        ("month", "day"),
        ("forever", "until-stop"),
    ] {
        let defaults = Defaults::from_legacy(&json!({"saveFor":save,"keepAliveFor":keep}));
        let s = State::new(defaults.clone(), vec![]);
        assert_eq!(s.sessions.defaults, defaults);
        assert!(s.work.is_empty());
    }
    assert_eq!(
        Defaults::from_legacy(&json!({"saveFor":"bad","keepAliveFor":null})),
        Defaults::default()
    );
}

#[test]
fn compact_macos_home_preserves_path_tail() {
    assert_eq!(
        tezbar_ui_model::terminal::compact_path("/Users/test/Desktop/code/Raymes"),
        ".../Desktop/code/Raymes"
    );
}
#[test]
fn compact_non_user_paths_unchanged() {
    for path in ["/tmp/project", "~"] {
        assert_eq!(tezbar_ui_model::terminal::compact_path(path), path);
    }
}
#[test]
fn compact_windows_home_matches_display_format() {
    assert_eq!(
        tezbar_ui_model::terminal::compact_path("C:\\Users\\User\\Desktop\\Tezbar"),
        ".../Desktop/Tezbar"
    );
}
#[test]
fn windows_directory_label_relative_to_home() {
    assert_eq!(
        tezbar_ui_model::terminal::directory_label("C:\\Users\\User\\Desktop"),
        "~/Desktop"
    );
}
#[test]
fn explicit_cwd_accepts_posix_drive_and_unc() {
    for path in [
        "/Users/test/Desktop",
        "C:\\Users\\User\\Desktop",
        "C:/Users/User/Desktop",
        "\\\\server\\share",
    ] {
        assert!(tezbar_ui_model::terminal::is_absolute_path(path), "{path}");
    }
}
#[test]
fn explicit_cwd_rejects_relative_paths() {
    for path in ["Desktop/project", "Users/User/Desktop"] {
        assert!(!tezbar_ui_model::terminal::is_absolute_path(path));
    }
}

#[derive(Default)]
struct Fixture {
    reject_update: std::sync::atomic::AtomicBool,
    calls: Mutex<Vec<(&'static str, Vec<Value>)>>,
}
impl TerminalTransport for Fixture {
    fn send(
        &self,
        r: TerminalRequest,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Reply> + Send>> {
        let (channel, args) = r.wire();
        self.calls.lock().unwrap().push((channel, args.clone()));
        if channel == "terminal:update" && self.reject_update.load(std::sync::atomic::Ordering::SeqCst) {
            return Box::pin(async { Err("Synthetic update failure".into()) });
        }
        let value = match channel {
            "terminal:list" => json!([summary("a", true)]),
            "terminal:update" => summary("a", true),
            "terminal:create" => attached("b", "fixture\r\n"),
            "core:terminal:stream-attach" => attached(args[0]["sessionId"].as_str().unwrap(), "fixture\r\n"),
            "core:terminal:replay-read" => {
                let at = args[0]["position"].as_u64().unwrap();
                replay_value(at, &b"fixture\r\n"[at as usize..], 9)
            }
            _ => json!(true),
        };
        Box::pin(async move { Ok(value) })
    }
}
fn runtime(cx: &mut TestAppContext) -> tokio::runtime::Runtime {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    cx.update(|cx| gpui_tokio::init_from_handle(cx, rt.handle().clone()));
    rt
}
fn settle(rt: &tokio::runtime::Runtime, cx: &mut VisualTestContext) {
    rt.block_on(async {
        for _ in 0..64 {
            cx.run_until_parked();
            cx.executor().advance_clock(Duration::from_millis(2));
            tokio::task::yield_now().await;
        }
    });
}
fn payload() -> Payload {
    Payload::Terminal {
        command: None,
        cwd: None,
        session: None,
        defaults: Default::default(),
    }
}
#[gpui::test]
fn gpui_readonly_render_never_starts_transport(cx: &mut TestAppContext) {
    let _rt = runtime(cx);
    let fixture = Arc::new(Fixture::default());
    let (view, cx) =
        cx.add_window_view(|w, cx| TerminalView::new(fixture.clone(), &UiState::default(), w, cx));
    cx.run_until_parked();
    assert!(fixture.calls.lock().unwrap().is_empty());
    assert!(view.read_with(cx, |v, _| v.is_quiescent()));
}
#[gpui::test]
fn gpui_hide_settings_retains_grid_selection_and_stops_blink(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let fixture = Arc::new(Fixture::default());
    let (view, cx) =
        cx.add_window_view(|w, cx| TerminalView::new(fixture.clone(), &UiState::default(), w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.listeners_ready(true, true, cx);
            v.activate(payload(), 1, w, cx);
        })
    });
    settle(&rt, cx);
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.state.grid.start_selection(0, 0, SelectionType::Simple);
            v.state.grid.extend_selection(3, 0);
            let selected = v.state.grid.selected_text();
            let text = v.state.grid.frame().text;
            v.set_visible(false, w, cx);
            assert!(v.blink.is_none());
            assert!(v.cwd_timer.is_none());
            v.set_visible(true, w, cx);
            assert_eq!(v.state.grid.selected_text(), selected);
            assert_eq!(v.state.grid.frame().text, text);
        })
    });
    settle(&rt, cx);
    assert!(
        view.read_with(cx, |v, _| v.error().is_none()),
        "resume must settle without replay error"
    );
    assert_eq!(
        fixture
            .calls
            .lock()
            .unwrap()
            .iter()
            .filter(|(c, _)| *c == "core:terminal:stream-detach")
            .count(),
        1
    );
}
#[gpui::test]
fn gpui_native_ime_commit_copy_url_and_dispose_use_fake_host(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let fixture = Arc::new(Fixture::default());
    let (view, cx) =
        cx.add_window_view(|w, cx| TerminalView::new(fixture.clone(), &UiState::default(), w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.listeners_ready(true, true, cx);
            v.activate(payload(), 1, w, cx);
        })
    });
    settle(&rt, cx);
    let before = fixture.calls.lock().unwrap().len();
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.geometry = Some((
                Bounds::new(point(px(10.), px(20.)), size(px(560.), px(300.))),
                CellMetrics {
                    width: 7.,
                    height: 14.64,
                },
            ));
            v.replace_and_mark_text_in_range(None, "に😀", Some(1..3), w, cx);
            assert!(v.blink.is_none());
            assert_eq!(v.marked_text_range(w, cx), Some(0..3));
            assert!(v.bounds_for_range(1..3, Bounds::default(), w, cx).is_some());
            assert!(v.state.work.is_empty());
        })
    });
    assert_eq!(fixture.calls.lock().unwrap().len(), before);
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.replace_text_in_range(None, "日本😀", w, cx);
            assert!(v.preedit.text.is_empty());
            v.state.grid.start_selection(0, 0, SelectionType::Simple);
            v.state.grid.extend_selection(3, 0);
            v.act(input::KeyResult::Copy, w, cx);
            let effects = v.drain();
            assert!(matches!(&effects[0].1,TerminalEffect::Copy(text) if text=="fixt"));
            v.state
                .emit(TerminalEffect::OpenUrl("https://example.org/".into()));
            assert!(matches!(&v.drain()[0].1, TerminalEffect::OpenUrl(_)));
        })
    });
    settle(&rt, cx);
    let writes = fixture
        .calls
        .lock()
        .unwrap()
        .iter()
        .filter(|(c, _)| *c == "core:terminal:input")
        .map(|(_, args)| {
            json!(
                String::from_utf8(STANDARD.decode(args[0]["bytes"].as_str().unwrap()).unwrap())
                    .unwrap()
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(writes, vec![json!("日本😀")]);
    cx.update(|_, cx| view.update(cx, |v, cx| v.dispose(cx)));
    settle(&rt, cx);
    assert!(view.read_with(cx, |v, _| v.is_quiescent()));
    assert_eq!(
        fixture
            .calls
            .lock()
            .unwrap()
            .iter()
            .filter(|(c, _)| *c == "core:terminal:stream-detach")
            .count(),
        1
    );
}
#[gpui::test]
fn gpui_key_interception_uses_terminal_owner(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let fixture = Arc::new(Fixture::default());
    let (view, cx) =
        cx.add_window_view(|w, cx| TerminalView::new(fixture.clone(), &UiState::default(), w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.listeners_ready(true, true, cx);
            v.activate(payload(), 1, w, cx);
        })
    });
    settle(&rt, cx);
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            let event = KeyDownEvent {
                keystroke: Keystroke::parse("cmd-k").unwrap(),
                is_held: false,
                prefer_character_input: false,
            };
            v.key(&event, w, cx);
            assert!(v.state.configure.is_some());
            v.key(
                &KeyDownEvent {
                    keystroke: Keystroke::parse("escape").unwrap(),
                    ..event
                },
                w,
                cx,
            );
            assert!(v.state.configure.is_none());
            assert!(v.drain().is_empty());
        })
    });
}

#[test]
fn ordered_stream_repeated_bytes_slow_replay_utf8_vt_and_generation_fences() {
    let mut s = live();
    s.stream_data("a", "gen-a", 6, b"same\r\n", true); // gap: no text dedupe and no byte backlog
    assert!(s.work.iter().any(|w| matches!(w.purpose, Purpose::Replay)));
    s.work.clear();
    // Resume starts at the known parser position, preserving its selection and VT state.
    let data = b"old\r\nsame\r\nsame\r\n\x1b[31m\xe7\x95\x8c\x1b[0m";
    let w = state::Work {
        generation: s.generation,
        request: TerminalRequest::Replay {
            token: "token-a".into(),
            position: 5,
        },
        purpose: Purpose::Replay,
    };
    s.complete(
        w,
        Ok(replay_value(5, &data[5..data.len() - 4], data.len() as u64)),
    );
    s.stream_data("a", "gen-a", data.len() as u64, b"same", true);
    let w = s.next_work().unwrap();
    let mut end = data[data.len() - 4..].to_vec();
    end.extend(b"same");
    s.complete(
        w,
        Ok(replay_value(
            (data.len() - 4) as u64,
            &end,
            (data.len() + 4) as u64,
        )),
    );
    assert!(s.grid.frame().text.starts_with("old\nsame\nsame\n界same"));
    let before = s.grid.frame().text;
    s.stream_data("a", "old-generation", 0, b"WRONG", true);
    s.stream_exit("a", "old-generation", 0, 9);
    assert_eq!(s.grid.frame().text, before);
    s.stream_data("a", "gen-a", 5, b"same\r\n", true); // exact positional duplicate
    assert_eq!(s.grid.frame().text, before);
}
#[test]
fn replay_historical_queries_suppressed_live_queries_answered_and_expiry_recovers() {
    let mut s = live();
    s.work.clear();
    s.set_visible(false);
    s.set_visible(true);
    let detach = s.next_work().unwrap();
    s.complete(detach, Ok(json!(true)));
    let attach = s.next_work().unwrap();
    s.complete(attach, Ok(attached("a", "old\r\n\x1b[6n")));
    let w = loop {
        let w = s.next_work().unwrap();
        if matches!(w.purpose, Purpose::Replay) {
            break w;
        }
        assert!(w.cleanup());
        s.complete(w, Ok(json!(true)));
    };
    s.complete(w, Ok(replay_value(5, b"\x1b[6n\x1b[6n", 13)));
    let inputs = s
        .work
        .iter()
        .filter(|w| matches!(w.request, TerminalRequest::Input { .. }))
        .count();
    assert_eq!(inputs, 1, "only query beyond snapshot watermark replies");
    s.work.clear();
    s.stream_data("a", "gen-a", 20, b"gap", true);
    let w = s.next_work().unwrap();
    s.complete(w, Err("Terminal replay expired or released".into()));
    assert!(
        s.work
            .iter()
            .any(|w| matches!(w.purpose, Purpose::Resume(_)))
    );
}
#[test]
fn raw_mouse_bytes_and_atomic_whole_paste_no_prefix() {
    let bytes = input::mouse(
        input::MouseKind::Press(0),
        200,
        200,
        Default::default(),
        TermMode::MOUSE_REPORT_CLICK,
    )
    .unwrap();
    assert_eq!(bytes, [27, b'[', b'M', 32, 233, 233]);
    let mut s = live();
    s.write_bytes(bytes.clone());
    assert!(
        matches!(&s.work.front().unwrap().request,TerminalRequest::Input{bytes:b,..} if *b==bytes)
    );
    s.work.clear();
    s.grid.feed(b"\x1b[?2004h");
    s.paste(s.generation, &"x".repeat(1024 * 1024));
    assert!(s.work.is_empty());
    assert!(s.error.is_some());
}
#[gpui::test]
fn actual_gpui_focus_key_dispatch_resize_and_key_up_do_not_duplicate(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let f = Arc::new(Fixture::default());
    let (view, cx) =
        cx.add_window_view(|w, cx| TerminalView::new(f.clone(), &UiState::default(), w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.listeners_ready(true, true, cx);
            v.activate(payload(), 1, w, cx);
        })
    });
    settle(&rt, cx);
    cx.simulate_keystrokes("cmd-k");
    assert!(view.read_with(cx, |v, _| v.state.configure.is_some()));
    cx.simulate_keystrokes("escape up");
    settle(&rt, cx);
    assert!(view.read_with(cx, |v, _| v.state.configure.is_none()));
    let writes = f
        .calls
        .lock()
        .unwrap()
        .iter()
        .filter(|(c, _)| *c == "core:terminal:input")
        .map(|(_, a)| STANDARD.decode(a[0]["bytes"].as_str().unwrap()).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(writes, vec![b"\x1b[A".to_vec()]);
    // The session configuration is an overlay and must not resize the PTY.
    // Exercise an actual window resize instead of relying on the former drawer.
    let window = cx.update(|w, _| w.window_handle());
    cx.simulate_window_resize(window, size(px(1200.), px(800.)));
    settle(&rt, cx);
    assert!(
        f.calls
            .lock()
            .unwrap()
            .iter()
            .any(|(c, _)| *c == "terminal:resize")
    );
}

#[test]
fn repair_quit_preparation_preserves_terminal_and_resumes_binary_input() {
    let mut s = live();
    let grid = s.grid.frame().text;
    s.quit_preparing = true;
    s.write_bytes(b"blocked".to_vec());
    s.new_session();
    s.select("b");
    assert!(s.work.is_empty());
    assert_eq!(s.active.as_deref(), Some("a"));
    s.set_visible(false);
    assert!(!s.disposed);
    while let Some(work) = s.next_work() {
        s.complete(work, Ok(json!(true)));
    }
    s.quit_preparing = false;
    s.set_visible(true);
    let w = s.next_work().unwrap();
    s.complete(w, Ok(attached("a", "old\r\n")));
    while let Some(w) = s.next_work() {
        match w.purpose {
            Purpose::Replay => s.complete(w, Ok(replay_value(5, b"", 5))),
            _ => s.complete(w, Ok(json!(true))),
        }
    }
    assert_eq!(s.grid.frame().text, grid);
    s.write_bytes(vec![0x1b, 0x5b, 0x4d, 0xff]);
    assert!(
        matches!(s.next_work().unwrap().request,TerminalRequest::Input{bytes,..} if bytes==[0x1b,0x5b,0x4d,0xff])
    );
}

#[test]
fn review_m10_f1_control_letters_reach_shell_and_app_modifier_is_explicit() {
    let mut s = live();
    for (key, byte) in [("k", 11u8), ("x", 24), ("p", 16), ("d", 4)] {
        let result = input::key(
            key,
            "",
            input::Modifiers {
                control: true,
                ..Default::default()
            },
            TermMode::empty(),
            false,
        );
        assert_eq!(result, input::KeyResult::Bytes((byte as char).to_string()));
        s.handle_key(result);
    }
    assert!(s.effects.is_empty());
    assert!(s.configure.is_none());
    assert_eq!(s.active.as_deref(), Some("a"));
    assert!(
        s.work
            .iter()
            .all(|w| matches!(w.request, TerminalRequest::Input { .. }))
    );
    for (key, action) in [
        ("k", input::KeyResult::Configure),
        ("x", input::KeyResult::Stop),
        ("p", input::KeyResult::Pin),
        ("d", input::KeyResult::Delete),
    ] {
        let modifier = input::Modifiers {
            command: cfg!(target_os = "macos"),
            control: cfg!(not(target_os = "macos")),
            shift: cfg!(not(target_os = "macos")),
            ..Default::default()
        };
        assert_eq!(
            input::key(key, "", modifier, TermMode::empty(), false),
            action
        );
    }
}
#[cfg(target_os = "macos")]
#[gpui::test]
fn review_m10_f2_real_option_base_key_and_native_commit(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let fixture = Arc::new(Fixture::default());
    let (view, cx) =
        cx.add_window_view(|w, cx| TerminalView::new(fixture.clone(), &UiState::default(), w, cx));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.listeners_ready(true, true, cx);
            v.activate(payload(), 1, w, cx);
        })
    });
    settle(&rt, cx);
    fixture.calls.lock().unwrap().clear();
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            // Exact GPUI event shape: ignoring-modifier key l, produced character @.
            v.key(
                &KeyDownEvent {
                    keystroke: Keystroke {
                        key: "l".into(),
                        key_char: Some("@".into()),
                        modifiers: gpui::Modifiers {
                            alt: true,
                            ..Default::default()
                        },
                    },
                    is_held: false,
                    prefer_character_input: false,
                },
                w,
                cx,
            );
            v.replace_and_mark_text_in_range(None, "´", Some(1..1), w, cx);
            assert!(!v.preedit.text.is_empty());
            v.replace_text_in_range(None, "@é", w, cx);
        })
    });
    settle(&rt, cx);
    let input: Vec<Vec<u8>> = fixture
        .calls
        .lock()
        .unwrap()
        .iter()
        .filter(|(c, _)| *c == "core:terminal:input")
        .map(|(_, a)| STANDARD.decode(a[0]["bytes"].as_str().unwrap()).unwrap())
        .collect();
    assert_eq!(input, vec!["@é".as_bytes().to_vec()]);
}
#[test]
fn review_m10_f3_wheel_pixels_modes_and_horizontal_swipes() {
    let mut wheel = input::WheelAccumulator::default();
    for d in [3., 4., 6.] {
        assert_eq!(wheel.lines(d, 14.), 0);
    }
    assert_eq!(wheel.lines(1., 14.), 1);
    assert_eq!(wheel.lines(-42., 14.), -3);
    let m = Default::default();
    let alternate = TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL;
    assert_eq!(
        input::scroll(2, 0, 0, m, alternate),
        input::ScrollResult::Bytes(b"\x1b[A\x1b[A".to_vec())
    );
    assert_eq!(
        input::scroll(-2, 0, 0, m, alternate | TermMode::APP_CURSOR),
        input::ScrollResult::Bytes(b"\x1bOB\x1bOB".to_vec())
    );
    let mouse = TermMode::MOUSE_REPORT_CLICK | TermMode::SGR_MOUSE;
    assert_eq!(input::scroll(0, 0, 0, m, mouse), input::ScrollResult::None);
    assert_eq!(
        input::scroll(3, 0, 0, m, mouse),
        input::ScrollResult::Bytes(b"\x1b[<64;1;1M".repeat(3))
    );
    assert_eq!(
        input::scroll(-2, 0, 0, m, TermMode::empty()),
        input::ScrollResult::Rows(-2)
    );
}
#[test]
fn review_m10_f5_hide_during_attach_detaches_exactly_once() {
    for create_first in [false, true] {
        let mut s = state();
        s.listeners_ready(true, true);
        s.activate(boot(), 1);
        let list = s.next_work().unwrap();
        s.complete(
            list,
            Ok(if create_first {
                json!([])
            } else {
                json!([summary("a", true)])
            }),
        );
        let mut attach = s.next_work().unwrap();
        s.set_visible(false);
        if create_first {
            s.complete(
                attach,
                Ok(json!({"sessionId":"a","summary":summary("a",true),"generation":"gen-a"})),
            );
            attach = s.next_work().unwrap();
        }
        s.complete(attach, Ok(attached("a", "")));
        assert_eq!(s.work.iter().filter(|w|matches!(&w.request,TerminalRequest::DetachGeneration{id,generation} if id=="a" && generation=="gen-a")).count(),1);
        s.dispose();
        assert_eq!(
            s.work
                .iter()
                .filter(|w| matches!(w.request, TerminalRequest::DetachGeneration { .. }))
                .count(),
            1
        );
    }
}
#[test]
fn review_m10_f6_own_create_replies_from_process_origin_only() {
    let old = b"old\x1b[6n";
    let current = b"\x1b[6n";
    let mut s = state();
    s.listeners_ready(true, true);
    s.activate(boot(), 1);
    let list = s.next_work().unwrap();
    s.complete(list, Ok(json!([])));
    let create = s.next_work().unwrap();
    s.complete(
        create,
        Ok(json!({"sessionId":"fresh","summary":summary("fresh",true),"generation":"gen-a"})),
    );
    let attach = s.next_work().unwrap();
    let data = [old.as_slice(), current.as_slice()].concat();
    let mut reply = attached("fresh", std::str::from_utf8(&data).unwrap());
    reply["origin"] = json!(old.len());
    s.complete(attach, Ok(reply));
    let replay = s.next_work().unwrap();
    s.complete(replay, Ok(replay_value(0, &data, data.len() as u64)));
    assert_eq!(
        s.work
            .iter()
            .filter(|w| matches!(w.request, TerminalRequest::Input { .. }))
            .count(),
        1
    );
    let mut restored = state();
    restored.listeners_ready(true, true);
    restored.activate(boot(), 1);
    let list = restored.next_work().unwrap();
    restored.complete(list, Ok(json!([summary("fresh", true)])));
    let attach = restored.next_work().unwrap();
    let mut reply = attached("fresh", std::str::from_utf8(&data).unwrap());
    reply["origin"] = json!(old.len());
    restored.complete(attach, Ok(reply));
    let replay = restored.next_work().unwrap();
    restored.complete(replay, Ok(replay_value(0, &data, data.len() as u64)));
    assert!(
        !restored
            .work
            .iter()
            .any(|w| matches!(w.request, TerminalRequest::Input { .. }))
    );
}
#[test]
fn review_m10_f7_motion_reports_only_on_cell_or_button_change() {
    let mut motion = input::MotionReporter::default();
    let m = Default::default();
    let mode = TermMode::MOUSE_MOTION | TermMode::SGR_MOUSE;
    assert!(motion.report(1, 2, 3, None, m, mode).is_some());
    for _ in 0..1000 {
        assert!(motion.report(1, 2, 3, None, m, mode).is_none());
    }
    assert!(motion.report(1, 3, 3, None, m, mode).is_some());
    assert!(motion.report(1, 3, 3, Some(0), m, mode).is_some());
    assert!(motion.report(2, 3, 3, Some(0), m, mode).is_some());
}
#[test]
fn review_m10_f8_replay_preserves_ordered_input_and_retires_old_generation() {
    let mut s = state();
    s.listeners_ready(true, true);
    s.activate(boot(), 1);
    let list = s.next_work().unwrap();
    s.complete(list, Ok(json!([summary("a", true), summary("b", true)])));
    let attach = s.next_work().unwrap();
    s.write("echo ".into(), true);
    s.complete(attach, Ok(attached("a", "abcdef")));
    let replay = s.next_work().unwrap();
    s.write("é".into(), true);
    s.paste(s.generation, "z");
    s.complete(replay, Ok(replay_value(0, b"abc", 6)));
    let replay = s.next_work().unwrap();
    s.complete(replay, Ok(replay_value(3, b"def", 6)));
    let mut input = vec![];
    while let Some(w) = s.next_work() {
        if let TerminalRequest::Input { bytes, .. } = w.request {
            input.push(bytes);
        }
    }
    assert_eq!(
        input,
        vec![b"echo ".to_vec(), "é".as_bytes().to_vec(), b"z".to_vec()]
    );
    s.stream_data("a", "gen-a", 10, b"gap", true);
    s.write("old".into(), true);
    s.select("b");
    let next = loop {
        let w = s.next_work().unwrap();
        if matches!(w.purpose, Purpose::Attach(_)) {
            break w;
        }
        s.complete(w, Ok(json!(true)));
    };
    complete_attach(&mut s, next, "b", "");
    assert!(
        !s.work
            .iter()
            .any(|w| matches!(&w.request,TerminalRequest::Input{bytes,..} if bytes==b"old"))
    );
}
#[test]
fn review_m10_f8_loading_input_is_bounded_and_overload_visible() {
    let mut s = state();
    s.listeners_ready(true, true);
    s.activate(boot(), 1);
    let list = s.next_work().unwrap();
    s.complete(list, Ok(json!([summary("a", true)])));
    s.write_bytes(vec![b'x'; 1024 * 1024]);
    s.write_bytes(b"overload".to_vec());
    assert!(s.error.as_deref().unwrap().contains("buffer is full"));
}

#[test]
fn review_m10_f8_replay_failure_refuses_queued_input_visibly() {
    let mut s = state();
    s.listeners_ready(true, true);
    s.activate(boot(), 1);
    let list = s.next_work().unwrap();
    s.complete(list, Ok(json!([summary("a", true)])));
    let attach = s.next_work().unwrap();
    s.complete(attach, Ok(attached("a", "abcdef")));
    let replay = s.next_work().unwrap();
    s.write("never send".into(), true);
    s.complete(replay, Err("history unavailable".into()));
    assert!(
        s.error
            .as_deref()
            .unwrap()
            .contains("Pending input was not sent")
    );
    while let Some(work) = s.next_work() {
        assert!(!matches!(work.request, TerminalRequest::Input { .. }));
    }
}

#[path = "m810_review_regressions.rs"]
mod m810_review_regressions;

include!("native_input_tests.rs");
#[gpui::test]
fn on_glass_the_sessions_open_inside_the_window_and_go_away(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let fixture = Arc::new(Fixture::default());
    let (view, cx) =
        cx.add_window_view(|w, cx| TerminalView::new(fixture.clone(), &UiState::default(), w, cx));
    cx.update(|w, cx| {
        tezbar_ui::tokens::set_glass_window(Some(w));
        view.update(cx, |v, cx| {
            v.listeners_ready(true, true, cx);
            v.activate(payload(), 1, w, cx);
        })
    });
    settle(&rt, cx);
    // Two more next to the one that is open.
    view.update(cx, |v, cx| {
        let first = v.state.sessions.rows[0].clone();
        for id in ["b", "c"] {
            let mut next = first.clone();
            next.session_id = id.into();
            next.name = id.into();
            v.state.sessions.rows.push(next);
        }
        cx.notify();
    });
    let press = |cx: &mut VisualTestContext| {
        let button = cx.debug_bounds("terminal-sessions-button").unwrap();
        cx.simulate_click(button.center(), Modifiers::default());
        cx.executor().advance_clock(Duration::from_millis(400));
        cx.run_until_parked();
        if !cx.update(|_, cx| cx.reduce_motion()) {
            // The card grows by the real clock; until then it lies over its button.
            std::thread::sleep(Duration::from_millis(400));
            cx.update(|w, _| w.refresh());
            cx.run_until_parked();
        }
    };
    let open = |cx: &mut VisualTestContext| view.read_with(cx, |v, _| v.sessions_menu.is_some());
    for still in [false, true] {
        cx.update(|_, cx| cx.set_reduce_motion(still));
        press(cx);
        assert!(open(cx), "still: {still}");
        press(cx);
        assert!(!open(cx), "the second press closes, still: {still}");
    }
    press(cx);
    let card = cx.debug_bounds("sessions-menu").unwrap();
    let window = cx.update(|w, _| w.viewport_size());
    assert!(card.left() > px(0.) && card.right() < window.width);
    assert!(card.top() > px(0.) && card.bottom() < window.height);
    assert!(
        view.read_with(cx, |v, _| v.state.effects.iter().all(|e| e.1 != TerminalEffect::SessionsToggle)),
        "no second window"
    );
    // A press in the card stays in it, one outside closes it.
    cx.simulate_click(card.origin + point(px(3.), px(20.)), Modifiers::default());
    cx.executor().advance_clock(Duration::from_millis(400));
    cx.run_until_parked();
    assert!(open(cx));
    cx.simulate_click(point(px(40.), window.height / 2.), Modifiers::default());
    cx.executor().advance_clock(Duration::from_millis(400));
    cx.run_until_parked();
    assert!(!open(cx));
    press(cx);
    cx.simulate_keystrokes("escape");
    cx.executor().advance_clock(Duration::from_millis(400));
    cx.run_until_parked();
    assert!(!open(cx));
    assert!(view.read_with(cx, |v, _| v.state.visible), "only the card goes");
    press(cx);
    assert!(cx.update(|w, cx| view.read(cx).focus.is_focused(w)));
    cx.simulate_keystrokes("down down up enter");
    // Before the host answers with its own list, which knows only the first one.
    assert_eq!(
        view.read_with(cx, |v, _| v.state.active.clone()).as_deref(),
        Some("b")
    );
    cx.update(|_, _| tezbar_ui::tokens::set_glass_window(None));
}
