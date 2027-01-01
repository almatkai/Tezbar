//! One footer owner shared by launcher and chat. Rendering never starts work.
use super::*;
use tezbar_ui::liquid::{self, Skin, liquid};
use crate::surfaces::utilities::{
    background_tasks::{Background, TaskStatus},
    UtilityRequest,
};

#[derive(Clone)]
pub(super) struct OpenTask(pub TaskStatus);
pub(super) struct TaskIndicator {
    adapter: Arc<dyn RequestAdapter>,
    state: Background,
    chat: Vec<TaskStatus>,
    /// The conversation on the screen. Its composer, which shows that it runs, has this in it.
    within: Option<String>,
    visible: bool,
    open: bool,
    generation: u64,
    pending: bool,
    dirty: bool,
    request: Option<Task<()>>,
    timer: Option<Task<()>>,
    mutation: Option<Task<()>>,
    error: Option<String>,
    _events: Option<EventSubscription>,
}
impl EventEmitter<OpenTask> for TaskIndicator {}
impl TaskIndicator {
    fn all(&self) -> Vec<TaskStatus> {
        let mut all = self.chat.clone();
        all.extend(self.state.all());
        all
    }
    pub(super) fn set_within(&mut self, chat: Option<String>, cx: &mut Context<Self>) {
        if self.within != chat {
            self.within = chat;
            cx.notify();
        }
    }
    pub(super) fn chat_status(
        &mut self,
        status: &[tezbar_ui_model::chat::BackgroundStatus],
        cx: &mut Context<Self>,
    ) {
        self.chat = status
            .iter()
            .map(|s| TaskStatus {
                id: format!("chat:{}", s.session_id),
                kind: "chat".into(),
                title: "AI Chat".into(),
                detail: s.activity.label().into(),
                progress: None,
                remaining_seconds: None,
                extension_id: None,
                command_name: None,
                pausable: false,
                paused: false,
                due_ms: None,
            })
            .collect();
        if self.all().is_empty() {
            self.open = false;
        }
        cx.notify();
    }

    pub(super) fn new(adapter: Arc<dyn RequestAdapter>, cx: &mut Context<Self>) -> Self {
        let events = cx.try_global::<CoreEvents>().cloned().map(|hub| {
            hub.subscribe(
                &cx.entity(),
                vec!["knowledge:status".into(), "background-tasks:changed".into()],
                |view, _, cx| view.update(cx, |view, cx| view.refresh(cx)),
                cx,
            )
        });
        Self {
            adapter,
            state: Background::default(),
            chat: vec![],
            within: None,
            visible: false,
            open: false,
            generation: 0,
            pending: false,
            dirty: false,
            request: None,
            timer: None,
            mutation: None,
            error: None,
            _events: events,
        }
    }
    pub(super) fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.visible == visible {
            return;
        }
        self.visible = visible;
        self.generation += 1;
        self.timer = None;
        self.request = None;
        self.pending = false;
        self.dirty = false;
        self.open = false;
        if visible {
            self.refresh(cx);
        }
        cx.notify();
    }
    pub(super) fn set_update(
        &mut self,
        status: &tezbar_update::AppUpdateStatus,
        cx: &mut Context<Self>,
    ) {
        self.state.update = serde_json::to_value(status).ok();
        if self.all().is_empty() {
            self.open = false;
        }
        cx.notify();
    }
    pub(super) fn dismiss(&mut self, cx: &mut Context<Self>) -> bool {
        let was_open = self.open;
        self.open = false;
        if was_open {
            cx.notify();
        }
        was_open
    }
    fn refresh(&mut self, cx: &mut Context<Self>) {
        if !self.visible {
            return;
        }
        if self.pending {
            self.dirty = true;
            return;
        }
        self.timer = None;
        self.pending = true;
        self.dirty = false;
        let generation = self.generation;
        let adapter = self.adapter.clone();
        self.request = Some(cx.spawn(async move |this, cx| {
            let result = gpui_tokio::Tokio::spawn(cx, async move {
                adapter
                    .send(Request::Utility(UtilityRequest::BackgroundTasks))
                    .await
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()));
            let _ = this.update(cx, |this, cx| {
                if !this.visible || this.generation != generation {
                    return;
                }
                this.pending = false;
                if let Ok(mut tasks) = result.and_then(|v| {
                    serde_json::from_value::<Vec<TaskStatus>>(v).map_err(|e| e.to_string())
                }) {
                    tasks.truncate(128);
                    this.state.tasks = tasks;
                }
                if this.dirty {
                    this.refresh(cx);
                } else {
                    this.schedule(cx);
                }
                cx.notify();
            });
        }));
    }
    fn schedule(&mut self, cx: &mut Context<Self>) {
        let delay = if self.state.tasks.is_empty() { 10 } else { 1 };
        self.timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_secs(delay))
                .await;
            let _ = this.update(cx, |this, cx| this.refresh(cx));
        }));
    }
    fn mutate(&mut self, request: UtilityRequest, cx: &mut Context<Self>) {
        if !self.visible || self.mutation.is_some() {
            return;
        }
        let adapter = self.adapter.clone();
        self.error = None;
        self.mutation = Some(cx.spawn(async move |this, cx| {
            let result = gpui_tokio::Tokio::spawn(cx, async move {
                adapter.send(Request::Utility(request)).await
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()));
            let _ = this.update(cx, |this, cx| {
                this.mutation = None;
                this.error = match result {
                    Err(error) => Some(error),
                    Ok(v) if v["ok"] == false => {
                        Some(v["error"].as_str().unwrap_or("Timer action failed").into())
                    }
                    Ok(v) => v["message"].as_str().map(str::to_owned),
                };
                this.refresh(cx);
                cx.notify();
            });
        }));
    }
    fn open_task(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.visible {
            return;
        }
        if let Some(task) = self.all().into_iter().find(|t| t.id == id) {
            self.open = false;
            cx.emit(OpenTask(task));
            cx.notify();
        }
    }
}
fn value(task: &TaskStatus) -> String {
    if matches!(task.kind.as_str(), "indexing" | "update") {
        task.progress
            .filter(|p| p.is_finite())
            .map(|p| format!("{:.0}%", p.clamp(0., 1.) * 100.))
            .unwrap_or_default()
    } else {
        let seconds = task
            .remaining_seconds
            .filter(|s| s.is_finite())
            .unwrap_or(0.)
            .max(0.) as u64;
        if seconds >= 3600 {
            format!(
                "{}:{:02}:{:02}",
                seconds / 3600,
                seconds / 60 % 60,
                seconds % 60
            )
        } else {
            format!("{}:{:02}", seconds / 60, seconds % 60)
        }
    }
}
impl Render for TaskIndicator {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens::tokens(window);
        let mut tasks = self.all();
        let slim = t.glass && self.within.is_some();
        if let Some(chat) = self.within.as_ref().filter(|_| slim) {
            tasks.retain(|task| task.id.strip_prefix("chat:") != Some(chat));
        }
        let (high, side, text, glyph_size) =
            if slim { (28., 10., 12., 13.) } else { (tokens::GLASS_FOOTER, 15., 14., 16.) };
        let primary = tasks
            .iter()
            .find(|t| t.kind == "update")
            .or_else(|| tasks.iter().find(|t| t.kind == "indexing"))
            .or_else(|| tasks.first());
        if !self.visible || (primary.is_none() && !self.open) {
            return div().into_any_element();
        }
        let label = primary
            .map(|primary| format!("{} {}", primary.title, value(primary)))
            .unwrap_or_else(|| "Background tasks".into());
        let toggle = if t.glass {
            // A drop of its own: a picture of what runs, and how far it is.
            let (glyph, told) = primary.map_or(("timers", String::new()), |task| {
                let glyph = match task.kind.as_str() {
                    "chat" => "ai",
                    "indexing" => "search",
                    "update" => "store",
                    _ => "timers",
                };
                (glyph, if task.kind == "chat" { task.detail.clone() } else { value(task) })
            });
            div()
                .id("background-task-toggle")
                .role(Role::Button)
                .flex()
                .items_center()
                .gap(px(side * 0.55 * t.zoom))
                .h(px(high * t.zoom))
                .px(px(side * t.zoom))
                .whitespace_nowrap()
                .text_size(px(text * t.zoom))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.text1)
                .cursor_pointer()
                .child(
                    svg()
                        .data(icons::glyph(glyph).as_bytes())
                        .size(px(glyph_size * t.zoom))
                        .flex_shrink_0()
                        .text_color(t.link),
                )
                .when(!told.is_empty(), |d| d.child(told))
        } else {
            controls::button(
                "background-task-toggle",
                label.clone(),
                controls::ButtonTone::Quiet,
                false,
                t,
            )
        }
        .aria_label(format!("{label}. Show all background tasks"))
        .aria_expanded(self.open)
        .debug_selector(|| "background-task-toggle".into())
        .on_click(cx.listener(|this, _, _, cx| {
            this.open = !this.open;
            cx.notify();
        }));
        let mut root = div().id("task-indicator").relative().flex_shrink_0().child(if t.glass {
            liquid("task-liquid", Skin::glass(t), 999., 0., t.zoom, vec![liquid::drop(true, toggle)])
                .into_any_element()
        } else {
            toggle.into_any_element()
        });
        if self.open {
            let mut menu = controls::popover("background-task-menu", "Background tasks", t)
                .when(!t.glass, |d| d.absolute().bottom(px(32. * t.zoom)).right_0())
                .w(px(300. * t.zoom))
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.dismiss(cx);
                }));
            if tasks.is_empty() {
                menu = menu.child(div().text_color(t.text3).child("No active tasks"));
            }
            for task in tasks {
                let id = task.id.clone();
                let mut row = div().flex().items_center().gap(px(4. * t.zoom)).child(
                    controls::menu_item(
                        SharedString::from(format!("background-task-{}", task.id)),
                        format!(
                            "{} {} · {}",
                            task.title,
                            value(&task),
                            task.display_detail()
                        ),
                        false,
                        false,
                        t,
                    )
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .debug_selector({
                        let id = id.clone();
                        move || format!("background-task-{id}")
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.open_task(&id, cx))),
                );
                if let Some(id) = task.id.strip_prefix("native-timer:") {
                    let mut buttons = Vec::new();
                    if task.pausable {
                        let (label, glyph, request) = if task.paused {
                            ("Resume timer", "▷", UtilityRequest::ResumeTimer(id.into()))
                        } else {
                            ("Pause timer", "Ⅱ", UtilityRequest::PauseTimer(id.into()))
                        };
                        buttons.push(
                            controls::button(
                                SharedString::from(format!("task-toggle-{id}")),
                                glyph,
                                controls::ButtonTone::Ghost,
                                self.mutation.is_some(),
                                t,
                            )
                            .size(px(24. * t.zoom))
                            .p_0()
                            .flex_shrink_0()
                            .bg(transparent_black())
                            .text_color(t.text3)
                            .when(!t.glass, |d| d.hover(move |d| d.bg(t.hover)))
                            .aria_label(label)
                            .debug_selector(move || label.into())
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.mutate(request.clone(), cx);
                                },
                            )),
                        );
                    }
                    let request = UtilityRequest::DeleteTimer {
                        id: id.into(),
                        fired: false,
                    };
                    buttons.push(
                        controls::button(
                            SharedString::from(format!("task-delete-{id}")),
                            "×",
                            controls::ButtonTone::Ghost,
                            self.mutation.is_some(),
                            t,
                        )
                        .size(px(24. * t.zoom))
                        .p_0()
                        .flex_shrink_0()
                        .bg(transparent_black())
                        .text_color(t.text3)
                        .when(!t.glass, |d| d.hover(move |d| d.bg(t.hover)))
                        .aria_label("Delete timer")
                        .debug_selector(|| "Delete timer".into())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.mutate(request.clone(), cx);
                        })),
                    );
                    row = row.child(controls::group(
                        SharedString::from(format!("task-buttons-{id}")),
                        controls::ButtonTone::Ghost,
                        4.,
                        t,
                        buttons,
                    ));
                }
                menu = menu.child(row);
            }
            if let Some(error) = &self.error {
                menu = menu.child(div().text_color(t.text3).child(error.clone()));
            }
            root = root.child(if t.glass {
                // Wherever the drop is in its footer, the menu stays on the sheet.
                div()
                    .absolute()
                    .top(px(-tokens::GLASS_GAP * t.zoom))
                    .left_0()
                    .child(
                        deferred(
                            anchored()
                                .anchor(Anchor::BottomLeft)
                                .snap_to_window_with_margin(px(tokens::GLASS_EDGE * t.zoom))
                                .child(menu),
                        )
                        .with_priority(1),
                    )
                    .into_any_element()
            } else {
                menu.into_any_element()
            });
        }
        root.into_any_element()
    }
}
impl Launcher {
    pub(super) fn sync_task_indicator(&mut self, cx: &mut Context<Self>) {
        let visible = self.ready
            && self.visible
            && !self.onboarding_active
            && self
                .navigation
                .as_ref()
                .is_none_or(|_| self.chat_mounted() || self.terminal_mounted());
        let within = self.chat_on_screen(cx);
        self.task_indicator.update(cx, |indicator, cx| {
            indicator.set_within(within, cx);
            indicator.set_visible(visible, cx);
        });
    }
    pub(super) fn open_timers(&mut self, message: Option<String>, cx: &mut Context<Self>) {
        let entity = cx.entity();
        let window = self.window;
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, w, cx| {
                entity.update(cx, |this, cx| {
                    if this.navigation.is_some() {
                        this.return_home(w, cx);
                    }
                    this.edit("timers", w, cx);
                    this.dispatch(Input::Invalidate { text: None }, cx);
                    this.error = None;
                    this.notice = message;
                    this.input.focus_handle(cx).focus(w, cx);
                    cx.notify();
                })
            });
        });
    }
    pub(super) fn open_background_task(&mut self, task: &TaskStatus, cx: &mut Context<Self>) {
        use crate::surfaces::utilities::UtilityEffect;
        if task.id.starts_with("native-timer:") {
            self.navigate(Surface::Timers, Payload::None, cx);
            return;
        }
        if task.kind == "chat" {
            if let Some(id) = task.id.strip_prefix("chat:") {
                self.navigate(
                    Surface::AiChat,
                    Payload::Ai {
                        prompt: None,
                        cwd: None,
                        resume: Some(id.into()),
                        capture: false,
                    },
                    cx,
                );
            }
            return;
        }
        let effect = match task.kind.as_str() {
            "update"
                if matches!(
                    self.update_status,
                    tezbar_update::AppUpdateStatus::Ready { .. }
                ) =>
            {
                UtilityEffect::UpdateAction(UpdateAction::Restart)
            }
            "update" => UtilityEffect::OpenSettings("general".into()),
            "indexing" if task.id.starts_with("semantic-") => {
                UtilityEffect::OpenSettings("knowledge".into())
            }
            "indexing" => UtilityEffect::Navigate(Surface::Indexing, Payload::None),
            _ => {
                let (Some(extension_id), Some(command_name)) =
                    (&task.extension_id, &task.command_name)
                else {
                    return;
                };
                UtilityEffect::OpenExtension {
                    extension_id: extension_id.clone(),
                    command_name: command_name.clone(),
                }
            }
        };
        self.utility_effect(&effect, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::core::prelude::v1::test;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    #[derive(Default)]
    struct Fixture {
        calls: AtomicUsize,
        active: AtomicBool,
    }
    impl RequestAdapter for Fixture {
        fn send(
            &self,
            request: Request,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Value, String>> + Send>>
        {
            if request.wire().0 != "background-tasks:list" {
                return Box::pin(async { Ok(json!([])) });
            }
            self.calls.fetch_add(1, Ordering::SeqCst);
            let active = self.active.load(Ordering::SeqCst);
            Box::pin(async move {
                Ok(if active {
                    json!([{"id":"index","kind":"indexing","title":"Indexing","detail":"Files","progress":0.5}])
                } else {
                    json!([])
                })
            })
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
            for _ in 0..32 {
                cx.run_until_parked();
                tokio::task::yield_now().await;
            }
        });
    }
    #[gpui::test]
    fn task_footer_polls_only_while_mounted_with_active_and_idle_cadence(cx: &mut TestAppContext) {
        let rt = runtime(cx);
        let fixture = Arc::new(Fixture::default());
        let (view, cx) = cx.add_window_view(|_, cx| TaskIndicator::new(fixture.clone(), cx));
        settle(&rt, cx);
        assert_eq!(fixture.calls.load(Ordering::SeqCst), 0);
        view.update(cx, |v, cx| v.set_visible(true, cx));
        settle(&rt, cx);
        assert_eq!(fixture.calls.load(Ordering::SeqCst), 1);
        cx.executor().advance_clock(Duration::from_secs(9));
        settle(&rt, cx);
        assert_eq!(fixture.calls.load(Ordering::SeqCst), 1);
        fixture.active.store(true, Ordering::SeqCst);
        cx.executor().advance_clock(Duration::from_secs(1));
        settle(&rt, cx);
        assert_eq!(fixture.calls.load(Ordering::SeqCst), 2);
        assert!(cx.debug_bounds("background-task-toggle").is_some());
        cx.executor().advance_clock(Duration::from_secs(1));
        settle(&rt, cx);
        assert_eq!(fixture.calls.load(Ordering::SeqCst), 3);
        view.update(cx, |v, cx| v.set_visible(false, cx));
        cx.executor().advance_clock(Duration::from_secs(60));
        settle(&rt, cx);
        assert_eq!(fixture.calls.load(Ordering::SeqCst), 3);
        assert!(cx.debug_bounds("background-task-toggle").is_none());
    }
    #[gpui::test]
    fn in_a_composer_on_glass_its_own_chat_is_no_background_task(cx: &mut TestAppContext) {
        use tezbar_ui_model::chat::{BackgroundStatus, RunActivity};
        let rt = runtime(cx);
        let fixture = Arc::new(Fixture::default());
        let (view, cx) = cx.add_window_view(|_, cx| TaskIndicator::new(fixture, cx));
        cx.update(|w, _| tokens::set_glass_window(Some(w)));
        let chat = |id: &str| BackgroundStatus {
            session_id: id.into(),
            activity: RunActivity::WaitingForApproval,
            title: id.into(),
        };
        let mut high = |cx: &mut VisualTestContext, chats: &[BackgroundStatus], within: Option<&str>| {
            view.update(cx, |v, cx| {
                v.set_visible(true, cx);
                v.chat_status(chats, cx);
                v.set_within(within.map(str::to_owned), cx);
            });
            settle(&rt, cx);
            cx.debug_bounds("background-task-toggle").map(|at| at.size.height)
        };
        let footer = high(cx, &[chat("A")], None).unwrap();
        assert_eq!(high(cx, &[chat("A")], Some("A")), None);
        let slim = high(cx, &[chat("A"), chat("B")], Some("A")).unwrap();
        assert!(slim < footer, "{slim:?} {footer:?}");
        cx.update(|_, _| tokens::set_glass_window(None));
    }
    #[gpui::test]
    fn ready_update_and_identity_actions_are_available_in_command_footer(cx: &mut TestAppContext) {
        let rt = runtime(cx);
        let adapter = Arc::new(Fixture::default());
        let (relay, mut events) = Relay::new();
        let (view, cx) =
            cx.add_window_view(|w, cx| Launcher::with_adapter(adapter, relay, None, w, cx));
        view.update(cx, |v, cx| {
            v.ready = true;
            v.visible = true;
            v.sync_task_indicator(cx);
            v.core_event(
                &CoreEvent::decode(
                    "update-status",
                    json!({"kind":"ready","version":"0.3.0-beta.8"}),
                ),
                cx,
            );
        });
        settle(&rt, cx);
        assert!(cx.debug_bounds("background-task-toggle").is_some());
        view.update(cx, |v, cx| {
            v.task_indicator
                .update(cx, |i, cx| i.open_task("app-update:ready", cx))
        });
        settle(&rt, cx);
        assert!(matches!(
            rt.block_on(events.recv()),
            Some(Event::Update(UpdateAction::Restart))
        ));
        cx.update(|w, cx| {
            view.update(cx, |v, cx| {
                v.return_home(w, cx);
                v.navigate(Surface::Notes, Payload::None, cx);
            })
        });
        settle(&rt, cx);
        assert!(!view.read_with(cx, |v, cx| v.task_indicator.read(cx).visible));
        assert!(cx.debug_bounds("background-task-toggle").is_none());
    }
    #[derive(Default)]
    struct NativeTimers {
        calls: std::sync::Mutex<Vec<String>>,
        paused: AtomicBool,
        deleted: AtomicBool,
    }
    impl RequestAdapter for NativeTimers {
        fn send(
            &self,
            request: Request,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Value, String>> + Send>>
        {
            let (channel, _) = request.wire();
            self.calls.lock().unwrap().push(channel.into());
            let value = match channel {
                "timers:pause" => {
                    self.paused.store(true, Ordering::SeqCst);
                    json!({"ok":true})
                }
                "timers:resume" => {
                    self.paused.store(false, Ordering::SeqCst);
                    json!({"ok":true})
                }
                "timers:cancel" => {
                    self.deleted.store(true, Ordering::SeqCst);
                    json!({"ok":true})
                }
                "background-tasks:list" if !self.deleted.load(Ordering::SeqCst) => {
                    json!([{"id":"native-timer:synthetic","kind":"timer","title":"Timer","detail":if self.paused.load(Ordering::SeqCst) {"Paused"} else {"Running"},"remainingSeconds":90,"pausable":true,"paused":self.paused.load(Ordering::SeqCst)}])
                }
                _ => json!([]),
            };
            Box::pin(async move { Ok(value) })
        }
    }
    #[gpui::test]
    fn native_timer_popover_buttons_act_in_place_and_keep_menu_open(cx: &mut TestAppContext) {
        let rt = runtime(cx);
        let fixture = Arc::new(NativeTimers::default());
        let (view, cx) = cx.add_window_view(|_, cx| TaskIndicator::new(fixture.clone(), cx));
        view.update(cx, |v, cx| v.set_visible(true, cx));
        settle(&rt, cx);
        let bounds = cx.debug_bounds("background-task-toggle").unwrap();
        cx.simulate_click(bounds.center(), Modifiers::default());
        settle(&rt, cx);
        assert!(cx.debug_bounds("Pause timer").is_some());
        assert!(cx.debug_bounds("Delete timer").is_some());
        let bounds = cx.debug_bounds("Pause timer").unwrap();
        cx.simulate_click(bounds.center(), Modifiers::default());
        settle(&rt, cx);
        assert!(view.read_with(cx, |v, _| v.open && v.state.tasks[0].paused));
        assert!(cx.debug_bounds("Resume timer").is_some());
        let bounds = cx.debug_bounds("Resume timer").unwrap();
        cx.simulate_click(bounds.center(), Modifiers::default());
        settle(&rt, cx);
        assert!(view.read_with(cx, |v, _| v.open && !v.state.tasks[0].paused));
        let bounds = cx.debug_bounds("Delete timer").unwrap();
        cx.simulate_click(bounds.center(), Modifiers::default());
        settle(&rt, cx);
        assert!(view.read_with(cx, |v, _| v.open && v.state.tasks.is_empty()));
        for channel in ["timers:pause", "timers:resume", "timers:cancel"] {
            assert!(fixture.calls.lock().unwrap().iter().any(|c| c == channel));
        }
    }
    #[gpui::test]
    fn native_timer_footer_row_navigates_to_builtin_timers(cx: &mut TestAppContext) {
        let rt = runtime(cx);
        let fixture = Arc::new(NativeTimers::default());
        let (relay, _rx) = Relay::new();
        let (view, cx) =
            cx.add_window_view(|w, cx| Launcher::with_adapter(fixture, relay, None, w, cx));
        view.update(cx, |v, cx| {
            v.ready = true;
            v.visible = true;
            v.sync_task_indicator(cx);
        });
        settle(&rt, cx);
        let bounds = cx.debug_bounds("background-task-toggle").unwrap();
        cx.simulate_click(bounds.center(), Modifiers::default());
        settle(&rt, cx);
        let bounds = cx
            .debug_bounds("background-task-native-timer:synthetic")
            .unwrap();
        cx.simulate_click(bounds.center(), Modifiers::default());
        settle(&rt, cx);
        assert_eq!(
            view.read_with(cx, |v, _| v.navigation.as_ref().map(|n| n.surface.clone())),
            Some(Surface::Timers)
        );
    }
}
