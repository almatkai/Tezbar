//! Native command bar. All I/O starts in event/effect methods; Render only constructs elements.
mod arguments;
pub(crate) mod chat_integration;
mod extension_integration;
#[cfg(test)]
mod extension_integration_tests;
mod file_context;
mod glass_integration;
mod home;
pub(crate) mod icons;
#[cfg(test)]
mod m9_followup_tests;
mod terminal_integration;
pub use chat_integration::ChatSource;
pub use terminal_integration::TerminalSource;
mod interactions;
pub(crate) mod locale;
mod mode_shift;
mod model_icons;
mod model_picker;
pub mod navigation;
pub(crate) mod presentation;
#[cfg(test)]
mod review_tests;
mod settings_integration;
#[cfg(test)]
pub(crate) mod settings_integration_tests;
mod task_indicator;
#[cfg(test)]
mod tests;
mod utilities_integration;
#[cfg(test)]
mod utilities_integration_tests;
mod view;
use crate::{
    core_client::{CoreClient, Request, RequestAdapter},
    events::{CoreEvent, CoreEvents, Event, EventSubscription, Relay},
    windows::resize,
};
use gpui::{prelude::*, *};
use navigation::{Navigation, Payload, UpdateAction};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use tezbar_ui::{
    controls,
    image_cache::ImageCache,
    markdown::{DocumentEffect, MarkdownView},
    text_input::{Backspace, ClipboardEffect, Committed, FieldOptions, TextInput},
    tokens,
};
use tezbar_ui_model::{
    launcher::{
        self, Action, Arguments, Mode, Row,
        controller::{Effect, Input, Launcher as Model},
    },
    router::{Effect as RouteEffect, Router, Surface},
    ui_state::{self, Look, UiState},
};
static VIEW_SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
/// Key context on the launcher root; a keystroke without it lost its focused element.
pub(super) const LAUNCHER_KEY_CONTEXT: &str = "TezbarLauncher";
/// Minimum gap between update checks started by typing "update" in the launcher.
const AUTO_UPDATE_CHECK_COOLDOWN_MS: u64 = 60_000;
struct Form {
    row: Row,
    args: Arguments,
    labels: Vec<presentation::Field>,
    inputs: Vec<Entity<TextInput>>,
    dropdown: Option<(usize, usize)>,
    ticket: u64,
    generation: u64,
    _subscriptions: Vec<Subscription>,
}
impl Form {
    fn inline(&self) -> bool {
        self.inputs.len() == 1 && !self.labels[0].dropdown
    }
}
#[derive(Clone)]
struct Activation {
    ticket: u64,
    generation: u64,
    row: Row,
    query: String,
    rank: usize,
    usage_recorded: bool,
}
#[derive(Clone, Hash)]
enum IconSource {
    Data(String),
    Asset { kind: String, path: String },
}
/// What is being dragged toward the pin rail.
enum DragSource {
    /// A pin: reorder it, or drop it on the trash in the middle of the window to unpin.
    Pin,
    /// A search result: drop it on the rail to pin it at that position.
    Result(Row),
}
struct PinDrag {
    id: String,
    start: Point<Pixels>,
    active: bool,
    /// Insert index in the rail (`0..=pins.len()`), when the pointer is over it.
    target: Option<usize>,
    /// Pointer is on the trash.
    unpin: bool,
    source: DragSource,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RowStatusTone {
    Busy,
    Done,
    Failed,
}
#[derive(Clone, Debug)]
pub(super) struct RowStatus {
    pub(super) row_id: String,
    pub(super) text: SharedString,
    pub(super) tone: RowStatusTone,
}
pub struct Launcher {
    extensions: extension_integration::Extensions,
    terminal: terminal_integration::TerminalIntegration,
    chat: chat_integration::ChatIntegration,
    pub(crate) settings_store: Option<super::settings::SettingsStore>,
    settings_owner: u64,
    pub(crate) onboarding: Option<Entity<super::onboarding::Onboarding>>,
    pub(crate) onboarding_active: bool,
    onboarding_subscription: Option<Subscription>,
    m7_persist_done: u64,
    m7_state_notify: Arc<tokio::sync::Notify>,
    m7_state_unavailable: bool,
    resize: Option<resize::Gesture>,
    window: AnyWindowHandle,
    writes: Vec<Task<()>>,
    pub input: Entity<TextInput>,
    pub rows: Vec<Arc<Row>>,
    pub ready: bool,
    pub error: Option<String>,
    pub visible: bool,
    pub zoom: f32,
    pub model: Model,
    clock: Instant,
    executor: BackgroundExecutor,
    scroll: UniformListScrollHandle,
    path_list: ListState,
    path_list_len: usize,
    timer: Option<Task<()>>,
    timer_at: Option<u64>,
    tasks: Vec<Task<()>>,
    extension_runs: Vec<Task<()>>,
    adapter: Arc<dyn RequestAdapter>,
    relay: Relay,
    images: ImageCache,
    icons: HashMap<String, Arc<RenderImage>>,
    icon_queue: std::collections::VecDeque<(String, IconSource)>,
    icon_admitted: std::collections::HashSet<String>,
    icon_viewport: std::ops::Range<usize>,
    icon_frame_pending: bool,
    icon_generation: u64,
    home: Vec<Arc<Row>>,
    paths: HashMap<String, Value>,
    pub state: UiState,
    pub update_status: tezbar_update::AppUpdateStatus,
    checked_update: bool,
    /// When typing "update" last started a check by itself (ms since epoch).
    auto_update_check_at: Option<u64>,
    /// Bumped each time the launcher is shown so the fade-in restarts.
    show_seq: u64,
    state_path: Option<PathBuf>,
    migration: Option<(PathBuf, crate::legacy_state::Source)>,
    recovery_confirm: bool,
    state_writer: Arc<tokio::sync::Mutex<()>>,
    persist_revision: Arc<std::sync::atomic::AtomicU64>,
    state_save_error: Option<String>,
    prefix: Option<char>,
    argument_revision: u64,
    edit_arguments_for: Option<String>,
    argument_rows: Vec<Row>,
    argument_task: Option<Task<()>>,
    form: Option<Form>,
    form_activation: Option<Activation>,
    menu: Option<(Row, usize)>,
    popover_focus: FocusHandle,
    drag: Option<PinDrag>,
    /// Header/footer press that becomes a window move once the pointer travels.
    move_arm: Option<Point<Pixels>>,
    pin_bounds: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
    /// Liquid Glass behind and above this window, where the system has it.
    glass: Option<glass_integration::Integration>,
    mode_shift: mode_shift::ModeShift,
    home_view: home::Home,
    /// The window was last drawn as glass.
    on_glass: bool,
    pointer: Option<Point<Pixels>>,
    suppress_pin_click: bool,
    suppress_row_click: bool,
    pin_item_bounds: std::rc::Rc<std::cell::RefCell<Vec<Option<Bounds<Pixels>>>>>,
    trash_bounds: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
    pin_tip: Option<view::PinTip>,
    /// When the last name of a pin went away.
    pin_tip_left: Option<Instant>,
    navigation: Option<Navigation>,
    utilities: Option<Entity<super::utilities::Utilities>>,
    utility_transport: Option<Arc<dyn super::utilities::UtilityTransport>>,
    utility_subscription: Option<Subscription>,
    task_indicator: Entity<task_indicator::TaskIndicator>,
    utility_save_directory: PathBuf,
    utility_save_error: Option<String>,
    utility_drain_serial: u64,
    nonce: u64,
    deep_navigation: bool,
    terminal_prompt: String,
    terminal_cwd: Option<String>,
    terminal_settings: bool,
    terminal_draft: ui_state::TerminalDefaults,
    model_config: Value,
    /// When the launcher was last hidden (`now()` ms); drives idle return to the main search.
    hidden_at: Option<u64>,
    /// Last fetched config for idle-return timeouts, used until the settings store has one.
    idle_config: Value,
    idle_config_task: Option<Task<()>>,
    model_search: Entity<TextInput>,
    model_query: String,
    model_provider: String,
    model_providers: Vec<(String, String)>,
    model_details: Vec<String>,
    model_hidden: usize,
    model_config_epoch: u64,
    model_preview_epoch: u64,
    model_config_task: Option<Task<()>>,
    model_scroll: UniformListScrollHandle,
    model_menu: bool,
    model_choices: Vec<(String, String)>,
    model_choice: usize,
    model_saving: bool,

    history: bool,
    history_index: usize,
    notice: Option<String>,
    pending_timer_notice: Option<String>,
    message_kind: Option<String>,
    message_document: Entity<MarkdownView>,
    notice_timer: Option<Task<()>>,
    /// Expires a search/activation failure shown in the footer (see `adopt_model_error`).
    /// Inline feedback for one result row (Vault Cmd+C), drawn in place of its kind badge.
    row_status: Option<RowStatus>,
    row_status_timer: Option<Task<()>>,
    answer: Entity<MarkdownView>,
    answer_text: String,
    answer_revision: u64,
    view_owner: u64,
    answer_serial: u64,
    answer_owner: Option<String>,
    answer_flush_pending: bool,
    answer_active: bool,
    answer_busy: bool,
    /// Finder / File Explorer was frontmost when the launcher was summoned.
    pub(crate) file_manager_context: bool,
    _events: Option<EventSubscription>,
    _subscriptions: Vec<Subscription>,
}
impl Launcher {
    pub fn new(core: CoreClient, relay: Relay, w: &mut Window, cx: &mut Context<Self>) -> Self {
        let store = super::settings::SettingsStore::new(Arc::new(core.clone()));
        Self::new_with_settings(core, relay, store, w, cx)
    }
    pub fn new_with_settings(
        core: CoreClient,
        relay: Relay,
        store: super::settings::SettingsStore,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new_with_migration(core, relay, store, None, w, cx)
    }
    pub(crate) fn new_with_migration(
        core: CoreClient,
        relay: Relay,
        store: super::settings::SettingsStore,
        migration: Option<crate::legacy_state::Source>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let path = core.0.ctx.paths.config_dir.join("ui-state-v1.json");
        let recovery = migration
            .as_ref()
            .and_then(|source| crate::legacy_state::bootstrap(&path, 0, source).err());
        let admitted_path = recovery.is_none().then(|| path.clone());
        let directory = core.0.ctx.paths.home_dir.clone();
        let core = Arc::new(core);
        let mut launcher =
            Self::with_adapter_and_settings(core.clone(), relay, admitted_path, Some(store), w, cx);
        if let Some(error) = recovery {
            launcher.m7_state_unavailable = true;

            launcher.error = Some(error);
        }
        launcher.migration = migration.map(|source| (path, source));
        launcher.configure_chat((*core).clone());
        core.bind_extension_runtime(gpui_tokio::Tokio::handle(cx));
        launcher.configure_extensions((*core).clone());
        launcher.utility_transport = Some(core);
        launcher.utility_save_directory = directory;
        launcher
    }
    pub fn with_adapter(
        adapter: Arc<dyn RequestAdapter>,
        relay: Relay,
        path: Option<PathBuf>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::with_adapter_and_settings(adapter, relay, path, None, w, cx)
    }
    pub fn with_adapter_and_settings(
        adapter: Arc<dyn RequestAdapter>,
        relay: Relay,
        path: Option<PathBuf>,
        store: Option<super::settings::SettingsStore>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        #[cfg(test)]
        let store = store.or_else(|| {
            Some(super::settings::SettingsStore::new(Arc::new(
                settings_integration::FixtureTransport(adapter.clone()),
            )))
        });
        let settings_owner = store.as_ref().map(|store| store.owner()).unwrap_or(0);
        let input = cx.new(|cx| {
            let mut i = TextInput::new(cx);
            i.configure(FieldOptions {
                name: "Search apps, files and commands".into(),
                placeholder: "Search apps, files and commands".into(),
                border: false,
                ..Default::default()
            });
            i
        });
        let model_search = cx.new(|cx| {
            let mut field = TextInput::new(cx);
            field.configure(FieldOptions {
                name: "Search models".into(),
                placeholder: "Search models".into(),
                border: false,
                ..Default::default()
            });
            field
        });
        let model_search_committed =
            cx.subscribe_in(&model_search, w, |this, _, e: &Committed, _, cx| {
                this.model_query = e.0.clone();
                this.rebuild_models(cx);
            });
        let model_clipboard = cx.subscribe_in(
            &model_search,
            w,
            |_, field, e: &ClipboardEffect, w, cx| match e {
                ClipboardEffect::Read => {
                    if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
                        field.update(cx, |i, cx| i.paste_text(&text, w, cx));
                    }
                }
                ClipboardEffect::Write(text) => {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()))
                }
            },
        );
        let answer = cx.new(|_| MarkdownView::default());
        let message_document = cx.new(|_| MarkdownView::default());
        let committed = cx.subscribe_in(&input, w, |this, _, e: &Committed, _, cx| {
            this.query(e.0.clone(), cx)
        });
        let composition = cx.observe_in(&input, w, |this, input, _, cx| {
            let active = input.read(cx).marked_range.is_some();
            if active != this.model.composing {
                this.dispatch(Input::Composition(active), cx);
            }
        });
        let clipboard =
            cx.subscribe_in(&input, w, |_, field, e: &ClipboardEffect, w, cx| match e {
                ClipboardEffect::Read => {
                    if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
                        field.update(cx, |i, cx| i.paste_text(&text, w, cx));
                    }
                }
                ClipboardEffect::Write(text) => {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()))
                }
            });
        let doc = cx.subscribe_in(&answer, w, |this, _, e: &DocumentEffect, _, cx| match e {
            DocumentEffect::Copy(text) => this.request_notice(
                Request::Activate {
                    action: json!(Action::CopyText { text: text.clone() }),
                    query: String::new(),
                    rank: 1,
                    result_id: "answer:copy".into(),
                },
                cx,
            ),
            DocumentEffect::OpenLink(url) => this.request_notice(Request::Open(url.clone()), cx),
            DocumentEffect::Image(_) => {}
        });
        let message_copy = cx.subscribe_in(
            &message_document,
            w,
            |this, _, e: &DocumentEffect, _, cx| {
                if let DocumentEffect::Copy(text) = e {
                    this.request_notice(
                        Request::Activate {
                            action: json!(Action::CopyText { text: text.clone() }),
                            query: String::new(),
                            rank: 1,
                            result_id: "command-result:copy".into(),
                        },
                        cx,
                    );
                }
            },
        );
        let queue = relay.clone();
        let activation = cx.observe_window_activation(w, move |this, w, _| {
            if this.visible && !w.is_window_active() {
                let _ = queue.send(Event::Blur(0));
            }
        });
        let appearance = cx.observe_window_appearance(w, |_, _, cx| cx.notify());
        let queue = relay.clone();
        let bounds = cx.observe_window_bounds(w, move |_, _, _| {
            let _ = queue.send(Event::Bounds);
        });
        // Keys normally reach `key` through the root's capture listener, but only when
        // the focused element was painted in the last frame. A clicked button that
        // re-renders away (Store "Update extension"), or a screen opened while the
        // window was hidden, leaves focus on a handle that no longer exists; GPUI then
        // dispatches to the window root alone and Esc never reached any screen.
        // Handle the keystroke here instead, and only in this launcher's window.
        let orphan_keys = {
            let window = w.window_handle();
            let this = cx.weak_entity();
            cx.intercept_keystrokes(move |event, w, cx| {
                if w.window_handle() != window
                    || event
                        .context_stack
                        .iter()
                        .any(|context| context.contains(LAUNCHER_KEY_CONTEXT))
                {
                    return;
                }
                let Some(this) = this.upgrade() else { return };
                let down = KeyDownEvent {
                    keystroke: event.keystroke.clone(),
                    is_held: false,
                    prefer_character_input: false,
                };
                this.update(cx, |this, cx| this.orphan_key(&down, w, cx));
            })
        };
        let release = cx.on_release(|this, cx| {
            if let Some(store) = &this.settings_store {
                store.retire(this.settings_owner);
            }
            this.images.release_all_windows(cx);
        });
        let (state, error) = match path
            .as_ref()
            .filter(|p| p.exists())
            .map(std::fs::read_to_string)
        {
            Some(Ok(raw)) => match UiState::decode(&raw) {
                Ok(s) => (s, None),
                Err(e) => (UiState::default(), Some(e)),
            },
            Some(Err(e)) => (UiState::default(), Some(e.to_string())),
            None => (UiState::default(), None),
        };
        // Corrupt state is never overwritten. M11 alone owns legacy discovery/import.
        let m7_state_unavailable = path.is_some() && error.is_some();
        let state_path = if error.is_none() { path } else { None };
        let events = cx.try_global::<CoreEvents>().cloned().map(|hub| {
            hub.subscribe(
                &cx.entity(),
                vec![
                    "launcher:invalidated",
                    "background-tasks:changed",
                    "backend-status",
                    "stream-token",
                    "stream-done",
                    "stream-error",
                    "update-status",
                    "terminal:sessions-changed",
                    "terminal:exit",
                    "app:open-surface",
                    "run-extension-command-from-hotkey",
                ]
                .into_iter()
                .map(str::to_owned)
                .collect(),
                |entity, event, cx| {
                    entity.update(cx, |this, cx| this.core_event(event, cx));
                },
                cx,
            )
        });
        let task_indicator = cx.new(|cx| task_indicator::TaskIndicator::new(adapter.clone(), cx));
        let task_subscription = cx.subscribe(
            &task_indicator,
            |this, _, event: &task_indicator::OpenTask, cx| {
                this.open_background_task(&event.0, cx);
            },
        );
        let path_list = ListState::new(0, ListAlignment::Top, px(160.));
        path_list
            .set_scroll_handler(cx.listener(|this, _, w, cx| this.schedule_icon_viewport(w, cx)));
        Self {
            settings_store: store,
            terminal: Default::default(),
            extensions: Default::default(),
            chat: chat_integration::ChatIntegration::default(),
            settings_owner,
            onboarding: None,
            onboarding_active: false,
            onboarding_subscription: None,
            m7_persist_done: 0,
            m7_state_notify: Arc::default(),
            m7_state_unavailable,
            resize: None,
            window: w.window_handle(),
            writes: vec![],
            input,
            rows: vec![],
            ready: false,
            error,
            visible: false,
            zoom: 1.,
            model: Model::default(),
            clock: cx.background_executor().now(),
            executor: cx.background_executor().clone(),
            scroll: UniformListScrollHandle::new(),
            path_list,
            path_list_len: 0,
            timer: None,
            timer_at: None,
            tasks: vec![],
            extension_runs: vec![],
            adapter,
            relay,
            images: ImageCache::default(),
            icons: HashMap::new(),
            icon_queue: Default::default(),
            icon_admitted: Default::default(),
            icon_viewport: 0..48,
            icon_frame_pending: false,
            icon_generation: u64::MAX,
            home: vec![],
            paths: HashMap::new(),
            state: state.clone(),
            update_status: tezbar_update::AppUpdateStatus::Idle,
            checked_update: false,
            auto_update_check_at: None,
            show_seq: 0,
            state_path,
            migration: None,
            recovery_confirm: false,
            state_writer: Arc::default(),
            persist_revision: Arc::default(),
            state_save_error: None,
            prefix: None,
            argument_revision: 0,
            edit_arguments_for: None,
            argument_rows: vec![],
            argument_task: None,
            form: None,
            form_activation: None,
            menu: None,
            popover_focus: cx.focus_handle(),
            drag: None,
            move_arm: None,
            pin_bounds: Default::default(),
            glass: (state.look != Look::Classic)
                .then(|| glass_integration::Integration::install(w))
                .flatten(),
            mode_shift: Default::default(),
            home_view: Default::default(),
            on_glass: false,
            pointer: None,
            suppress_pin_click: false,
            suppress_row_click: false,
            pin_item_bounds: Default::default(),
            trash_bounds: Default::default(),
            pin_tip: None,
            pin_tip_left: None,
            navigation: None,
            utilities: None,
            utility_transport: None,
            utility_subscription: None,
            task_indicator,
            utility_save_directory: std::env::temp_dir(),
            utility_save_error: None,
            utility_drain_serial: 0,
            nonce: 0,
            deep_navigation: false,
            terminal_prompt: String::new(),
            terminal_cwd: None,
            terminal_settings: false,
            terminal_draft: state.terminal_defaults.clone(),
            model_config: json!({}),
            hidden_at: None,
            idle_config: json!({}),
            idle_config_task: None,
            model_search,
            model_query: String::new(),
            model_provider: "ollama".into(),
            model_providers: vec![],
            model_details: vec![],
            model_hidden: 0,
            model_config_epoch: 0,
            model_preview_epoch: 0,
            model_config_task: None,
            model_scroll: UniformListScrollHandle::new(),
            model_menu: false,
            model_choices: vec![],
            model_choice: 0,
            model_saving: false,
            history: false,
            history_index: 0,
            notice: None,
            pending_timer_notice: None,
            message_kind: None,
            message_document,
            notice_timer: None,
            row_status: None,
            row_status_timer: None,
            answer,
            answer_text: String::new(),
            answer_revision: 0,
            view_owner: VIEW_SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            answer_serial: 0,
            answer_owner: None,
            answer_flush_pending: false,
            answer_active: false,
            answer_busy: false,
            file_manager_context: false,
            _events: events,
            _subscriptions: vec![
                task_subscription,
                model_search_committed,
                model_clipboard,
                committed,
                composition,
                clipboard,
                doc,
                message_copy,
                activation,
                appearance,
                bounds,
                release,
                orphan_keys,
            ],
        }
    }
    /// Reopening after the configured idle time on a surface starts at the main search.
    fn expire_idle_surface(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(hidden_at) = self.hidden_at.take() else {
            return;
        };
        let Some(surface) = self.navigation.as_ref().map(|n| n.surface.clone()) else {
            return;
        };
        let config = self
            .settings_store
            .as_ref()
            .and_then(|store| store.canonical())
            .unwrap_or_else(|| self.idle_config.clone());
        let Some(limit) = navigation::idle_return_ms(&surface, &config) else {
            return;
        };
        if self.now().saturating_sub(hidden_at) < limit {
            return;
        }
        self.acknowledge_navigation(cx);
        self.hide_chat(cx);
        self.hide_terminal(w, cx);
        self.hide_extensions(w, cx);
        self.hide_utilities(w, cx);
        self.navigation = None;
        self.prefix = None;
        self.history = false;
        self.model.terminal_mode = false;
        self.terminal_cwd = None;
    }
    fn refresh_idle_config(&mut self, cx: &mut Context<Self>) {
        let adapter = self.adapter.clone();
        self.idle_config_task = Some(cx.spawn(async move |this, cx| {
            let result =
                gpui_tokio::Tokio::spawn(cx, async move { adapter.send(Request::LlmConfig).await })
                    .await
                    .unwrap_or_else(|e| Err(e.to_string()));
            if let Ok(config) = result {
                let _ = this.update(cx, |this, _| this.idle_config = config);
            }
        }));
    }
    fn now(&self) -> u64 {
        self.executor.now().duration_since(self.clock).as_millis() as u64
    }
    fn dispatch(&mut self, input: Input, cx: &mut Context<Self>) {
        self.tasks.retain(|t| !t.is_ready());
        self.extension_runs.retain(|t| !t.is_ready());
        let effects = self.model.update(input, self.now());
        for effect in effects {
            self.effect(effect, cx);
        }
        let rows = self.model.display_rows();
        let measurements_changed = rows.len() != self.rows.len()
            || rows
                .iter()
                .zip(&self.rows)
                .any(|(next, old)| next.id != old.id || next.category != old.category);
        self.rows = rows;
        if self.path_list_len != self.rows.len() || measurements_changed {
            let top = self.path_list.logical_scroll_top();
            self.path_list_len = self.rows.len();
            self.path_list.reset(self.path_list_len);
            self.path_list.scroll_to(top);
        }
        self.sync_input(cx);
        if self.error.is_none() {
            self.adopt_model_error();
        }
        cx.notify();
    }
    /// Shows a search/activation failure in the banner above the results. It stays until it
    /// is closed, the user types, another command runs or Tezbar hides: an error that leaves
    /// on its own is easily missed.
    fn adopt_model_error(&mut self) {
        if let Some(message) = &self.model.error {
            self.error = Some(message.clone());
        }
    }
    /// Closes the banner, from its button or because another command starts.
    pub(super) fn dismiss_error(&mut self, cx: &mut Context<Self>) {
        // A failed start keeps its message and Retry until the core is up.
        if let Some(message) = self.error.clone().filter(|_| self.ready) {
            self.dismiss_model_error(&message, cx);
        }
    }
    /// Clears a failure that came from the launcher model, leaving app errors
    /// (core start, preferences recovery) alone.
    pub(super) fn dismiss_model_error(&mut self, message: &str, cx: &mut Context<Self>) {
        if self.error.as_deref() == Some(message) {
            self.error = None;
        }
        if self.model.error.as_deref() == Some(message) {
            self.model.error = None;
        }
        cx.notify();
    }
    pub fn query(&mut self, text: String, cx: &mut Context<Self>) {
        if self.navigation.is_some() || self.form.is_some() || self.form_activation.is_some() {
            return;
        }
        if !self.ready || !self.visible {
            return;
        }
        let previous_mode = launcher::input_mode(&self.model.input, self.model.terminal_mode).mode;
        if self.answer_active || self.answer_owner.is_some() {
            self.retire_answer(cx);
        }
        self.answer_active = false;
        self.answer_owner = None;
        self.answer_flush_pending = false;
        self.deep_navigation = false;
        self.menu = None;
        self.error = None;
        let mut text = if let Some(prefix) = self.prefix {
            if text.starts_with(prefix) {
                text
            } else {
                format!("{prefix}{text}")
            }
        } else {
            text
        };
        if !self.model.terminal_mode && self.form.is_none() && self.form_activation.is_none() {
            if let Some((path, command)) = text.split_once('>') {
                if path.is_empty()
                    || (launcher::input_mode(path, false).mode == Mode::Path
                        && !path.contains("  ")
                        && tezbar_ui_model::terminal::is_absolute_path(path.trim()))
                {
                    self.terminal_cwd = (!path.trim().is_empty()).then(|| path.trim().to_owned());
                    text = format!(">{command}");
                }
            }
        }
        if let Some(prefix) = mode_prefix(&text, self.model.terminal_mode) {
            self.prefix = Some(prefix);
            self.model.terminal_mode = prefix == '>';
        }

        self.dispatch(Input::Edit(text), cx);
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.icon_viewport = 0..48;
        self.icon_frame_pending = false;
        let mode = launcher::input_mode(&self.model.input, self.model.terminal_mode).mode;
        if mode == Mode::Terminal && previous_mode != Mode::Terminal {
            // Show the prompt and sessions now; the coalesced request then owns filtering.
            self.load_terminal(cx);
        }
        if mode == Mode::Ai && previous_mode != Mode::Ai {
            self.open_models(cx);
            self.model_menu = false;
        }
    }
    pub(crate) fn migration_pending(&self) -> bool {
        self.migration.is_some() && self.m7_state_unavailable
    }
    pub(crate) fn confirm_fresh_state(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.migration_pending() || !self.recovery_confirm {
            return false;
        }
        let Some((path, _)) = &self.migration else {
            return false;
        };
        if path
            .parent()
            .is_none_or(|parent| std::fs::create_dir_all(parent).is_err())
        {
            self.error = Some(
                "Could not create the native preferences directory. Originals preserved.".into(),
            );
            cx.notify();
            return false;
        }
        match UiState::default().write_atomic_if_absent(path) {
            Ok(()) => self.retry_migration(cx),
            Err(_) => {
                self.error=Some("Could not initialize preferences. Existing native data was preserved; retry recovery.".into());
                cx.notify();
                false
            }
        }
    }
    pub(crate) fn retry_migration(&mut self, cx: &mut Context<Self>) -> bool {
        let Some((path, source)) = &self.migration else {
            return false;
        };
        match crate::legacy_state::bootstrap(
            path,
            self.persist_revision
                .load(std::sync::atomic::Ordering::SeqCst),
            source,
        ) {
            Ok(state) => {
                self.state = state;
                self.state_path = Some(path.clone());
                self.m7_state_unavailable = false;
                self.error = None;
                self.state_save_error = None;
                cx.notify();
                true
            }
            Err(e) => {
                self.error = Some(e);
                cx.notify();
                false
            }
        }
    }
    pub fn show(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.visible {
            self.open_glass(w, cx);
        }
        if self.migration_pending() {
            self.visible = true;
            cx.activate(true);
            w.activate_window();
            cx.notify();
            return;
        }
        if self.onboarding_active {
            self.show_onboarding(w, cx);
            return;
        }
        self.expire_idle_surface(w, cx);
        let was_visible = self.visible;
        self.visible = true;
        let chat_active =
            self.show_extensions(w, cx) || self.show_chat(cx) || self.show_terminal(w, cx);
        self.visible = was_visible;
        let utility_active = chat_active || self.show_utilities(w, cx);
        if !self.visible {
            self.visible = true;
            self.checked_update = false;
            self.show_seq = self.show_seq.wrapping_add(1);
            self.model.session.reset_transport();
            if self.ready && !utility_active {
                self.dispatch(Input::Show, cx);
            }
            if !utility_active {
                self.rows = self.home.clone();
            }
        }
        if let Some(message) = self.pending_timer_notice.take() {
            self.open_timers(Some(message), cx);
        }
        self.sync_task_indicator(cx);
        cx.activate(true);
        w.activate_window();
        if !utility_active {
            self.input.focus_handle(cx).focus(w, cx);
        }
        cx.notify();
    }
    pub fn hide(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.visible {
            self.hidden_at = Some(self.now());
            if self.navigation.is_some() {
                self.refresh_idle_config(cx);
            }
        }
        self.hide_onboarding(cx);
        self.hide_chat(cx);
        self.hide_terminal(w, cx);
        self.hide_extensions(w, cx);
        self.acknowledge_navigation(cx);
        self.hide_utilities(w, cx);
        self.visible = false;
        self.sync_task_indicator(cx);
        self.dispatch(Input::Hide, cx);
        self.model.session.reset_transport();
        self.timer = None;
        self.timer_at = None;
        self.tasks.clear();
        self.form = None;
        self.form_activation = None;
        self.menu = None;
        self.drag = None;
        self.pin_tip = None;
        self.answer_active = false;
        self.answer_owner = None;
        self.answer_flush_pending = false;
        self.answer_busy = false;
        self.retire_answer(cx);
        self.model.terminal_mode = false;
        self.terminal_cwd = None;
        self.prefix = None;
        self.argument_task = None;
        self.argument_rows.clear();
        self.model_menu = false;
        self.model_config_epoch += 1;
        self.model_config_task = None;
        self.terminal_settings = false;
        // A normal hide does not reset the current surface (legacy resetUi:false). Settings
        // has its own window, so its launch intent is not a resumable launcher surface.
        if self
            .navigation
            .as_ref()
            .is_some_and(|intent| matches!(intent.surface, Surface::Settings(_)))
        {
            self.navigation = None;
        }
        self.notice_timer = None;
        self.notice = None;
        self.message_kind = None;
        // A failed command's message belongs to that open; don't bring it back on the next one.
        if let Some(message) = self.model.error.clone() {
            self.dismiss_model_error(&message, cx);
        }
        self.row_status_timer = None;
        self.row_status = None;
        self.answer_revision += 1;
        let revision = self.answer_revision;
        self.message_document
            .update(cx, |v, cx| v.set_content(revision, "", true, cx));
        self.input.update(cx, |i, cx| {
            i.cancel_composition(w, cx);
            i.clear_silently(w, cx);
        });
        self.images.release(w, cx);
        self.icons.clear();
        self.icon_queue.clear();
        self.icon_admitted.clear();
        self.icon_frame_pending = false;
        cx.notify();
    }
    fn edit(&mut self, text: &str, w: &mut Window, cx: &mut Context<Self>) {
        self.prefix = mode_prefix(text, self.model.terminal_mode);
        let display = if self.prefix.is_some() {
            &text[1..]
        } else {
            text
        };
        self.input.update(cx, |i, cx| {
            i.clear_silently(w, cx);
            i.content = display.to_owned().into();
            let end = display.encode_utf16().count();
            i.set_selected_text_range(end..end, w, cx);
        });
        self.query(text.into(), cx);
    }
    fn sync_input(&mut self, cx: &mut Context<Self>) {
        let raw = self.model.input.clone();
        let prefix = mode_prefix(&raw, self.model.terminal_mode);
        let display = if prefix.is_some() {
            raw[1..].to_owned()
        } else {
            raw
        };
        if self.input.read(cx).marked_range.is_some() || self.form.is_some() {
            return;
        }
        self.prefix = prefix;
        if self.input.read(cx).content.as_ref() == display {
            return;
        }
        let entity = cx.entity();
        let window = self.window;
        let generation = self.model.session.generation;
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, w, cx| {
                entity.update(cx, |this, cx| {
                    if generation == this.model.session.generation
                        && this.input.read(cx).marked_range.is_none()
                    {
                        this.input.update(cx, |i, cx| {
                            i.clear_silently(w, cx);
                            i.content = display.clone().into();
                            let end = display.encode_utf16().count();
                            i.set_selected_text_range(end..end, w, cx);
                        });
                    }
                })
            });
        });
    }
    fn effect(&mut self, e: Effect, cx: &mut Context<Self>) {
        match e {
            Effect::Schedule { at_ms } => {
                if self.timer_at.is_some_and(|at| at <= at_ms) {
                    return;
                }
                self.timer_at = Some(at_ms);
                let delay = at_ms.saturating_sub(self.now());
                self.timer = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(delay))
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        this.timer_at = None;
                        this.dispatch(Input::Tick, cx);
                    });
                }));
            }
            Effect::Search { generation, query } => {
                self.auto_check_updates(&query, cx);
                self.search(generation, query, 0, cx)
            }
            Effect::CompletePath { generation, query } => self.search(generation, query, 1, cx),
            Effect::CompleteApplications { generation, query } => {
                self.search(generation, query, 2, cx)
            }
            Effect::SearchChats { generation, query } => self.search(generation, query, 3, cx),
            Effect::SearchTerminals { generation, query } => {
                self.search_terminals(generation, query, cx)
            }
            Effect::Execute {
                ticket,
                generation,
                row_id,
                action,
                query,
                rank,
            } => {
                let row = self
                    .state
                    .pins
                    .iter()
                    .find(|pin| pin.id == row_id && pin.action == action)
                    .map(presentation::pinned_row)
                    .or_else(|| {
                        self.model
                            .session
                            .rows
                            .iter()
                            .find(|row| row.id == row_id && row.action == action)
                            .map(|row| row.as_ref().clone())
                    })
                    .unwrap_or_else(|| {
                        let mut r = Row::command(&row_id, &row_id);
                        r.action = action;
                        r
                    });
                self.activate(
                    Activation {
                        ticket,
                        generation,
                        row,
                        query,
                        rank: rank + 1,
                        usage_recorded: false,
                    },
                    cx,
                );
            }
            Effect::RecordQuery(q) => {
                launcher::record_recent(&mut self.state.launcher_query_history, &q, 1);
                self.persist(cx);
            }
            Effect::ResolveDirectory { ticket, path } => {
                let adapter = self.adapter.clone();
                self.tasks.push(cx.spawn(async move |this, cx| {
                    let result = gpui_tokio::Tokio::spawn(cx, async move {
                        let path = adapter
                            .send(Request::ResolveDirectory(path.clone()))
                            .await?
                            .as_str()
                            .filter(|s| !s.is_empty())
                            .map(str::to_owned)
                            .ok_or_else(|| format!("Directory does not exist: {path}"))?;
                        adapter.send(Request::DirectoryVisit(path.clone())).await?;
                        Ok::<_, String>(path)
                    })
                    .await
                    .unwrap_or_else(|e| Err(e.to_string()));
                    let _ = this.update(cx, |this, cx| {
                        this.dispatch(Input::DirectoryResolved { ticket, result }, cx)
                    });
                }));
            }
            Effect::OpenAiChat { ticket, boot } => {
                let (prompt, cwd) = match boot {
                    Some(launcher::AiBoot::Submit {
                        prompt,
                        working_directory,
                    }) => (Some(prompt), working_directory),
                    Some(launcher::AiBoot::NewChat { working_directory }) => {
                        (None, Some(working_directory))
                    }
                    None => (None, None),
                };
                self.navigation_complete(ticket);
                self.navigate(
                    Surface::AiChat,
                    Payload::Ai {
                        prompt,
                        cwd,
                        resume: None,
                        capture: false,
                    },
                    cx,
                );
            }
            Effect::OpenTerminal {
                ticket,
                command,
                session_id,
            } => {
                let cwd = self.terminal_cwd.clone();
                self.navigation_complete(ticket);
                self.navigate(
                    Surface::Terminal,
                    Payload::Terminal {
                        command,
                        cwd,
                        session: session_id,
                        defaults: self.state.terminal_defaults.clone(),
                    },
                    cx,
                );
            }
            Effect::OpenNote { ticket, note_id } => {
                let wanted = format!("note:{note_id}");
                if let Some(row) = self
                    .model
                    .session
                    .rows
                    .iter()
                    .find(|row| row.id == wanted)
                    .map(|row| row.as_ref().clone())
                    .or_else(|| {
                        self.state
                            .pins
                            .iter()
                            .find(|pin| pin.id == wanted)
                            .map(presentation::pinned_row)
                    })
                {
                    self.record(
                        &Activation {
                            ticket,
                            generation: self.model.session.generation,
                            row,
                            query: self.model.input.clone(),
                            rank: self.model.session.selected + 1,
                            usage_recorded: false,
                        },
                        cx,
                    );
                }
                self.navigation_complete(ticket);
                self.navigate(
                    Surface::Notes,
                    Payload::Note {
                        created_at: note_id,
                    },
                    cx,
                );
            }
            Effect::Hide => {
                let _ = self.relay.send(Event::Hide);
            }
        }
    }
    fn search(&mut self, generation: u64, query: String, kind: u8, cx: &mut Context<Self>) {
        let adapter = self.adapter.clone();
        let prefs = self.state.clone();
        let status = self.update_status.clone();
        let checked = self.checked_update;
        // Read the file-manager selection only on the home list of a launcher
        // summoned over Finder / File Explorer: no Automation request otherwise.
        let file_context = self.file_manager_context && kind == 0 && query.is_empty();
        self.tasks.push(cx.spawn(async move|this,cx| {
            let q=query.clone();
            let result=gpui_tokio::Tokio::spawn(cx,async move {
                if kind==1 || kind==2 {return presentation::path_rows(adapter.send(Request::CompletePath(q)).await?);}
                if kind==3 {return Ok((presentation::history_rows(adapter.send(Request::Chats).await?,false)?,HashMap::new()));}
                let request=if kind==2 {format!("`{}",q.trim_start_matches('`'))}else{q.clone()};
                let value=adapter.send(Request::Search(request)).await?;
                let mut rows:Vec<Row>=serde_json::from_value(value).map_err(|e|e.to_string())?;
                if kind==2 {rows.retain(|r|r.category=="applications");}
                else if !q.starts_with('!') {
                    let mut instant=if kind==0 {presentation::instant_rows(&q)}else{vec![]};
                    instant.append(&mut rows);rows=instant;
                    if q.is_empty(){
                        rows.sort_by_key(|r|prefs.recent_extension_commands.iter().position(|id|id==&r.id).map(|i|i+1).unwrap_or(100));
                        // Pins are displayed separately, but remain in the authoritative activation set.
                        for pin in prefs.pins.iter().rev(){if !rows.iter().any(|r|r.id==pin.id){rows.insert(0,Row{id:pin.id.clone(),title:pin.title.clone(),subtitle:pin.subtitle.clone(),category:pin.category.clone(),score:0.,action:pin.action.clone(),icon_data_url:pin.icon_data_url.clone(),ephemeral:false});}}
                    }
                }
                if kind==0 && !q.starts_with('!') {
                    let mut refs=rows.into_iter().map(Arc::new).collect::<Vec<_>>();
                    let update=presentation::place_update(&mut refs,&status,checked,&q);
                    if !refs.iter().any(|row| row.ephemeral) {
                        refs.retain(|row| !row.id.starts_with("deep-search:"));
                        // Its title need not hold the word that was typed: "апдейт".
                        if let Some(recommendation)=launcher::deep_recommendation(&q,&refs).filter(|_|!update) {
                            refs.insert(0,Arc::new(recommendation));
                        }
                    }
                    launcher::release_notes_row(&mut refs,&q,prefs.release_notes_version.as_deref()!=Some(env!("CARGO_PKG_VERSION")),env!("CARGO_PKG_VERSION"));
                    rows=refs.into_iter().map(|r|r.as_ref().clone()).collect();
                }
                if kind==0 && matches!(q.trim().to_ascii_lowercase().as_str(),"timer"|"timers") {
                    match adapter.send(Request::Timers).await.and_then(presentation::timer_rows) {
                        Ok(mut native) => { native.append(&mut rows); rows=native; }
                        Err(error) => log::warn!("Timer search rows unavailable: {error}"),
                    }
                }
                if file_context {
                    // Installed extension first: without it the selection (and its
                    // macOS Automation prompt) is never touched.
                    let commands:Vec<Row>=adapter.send(Request::Search(file_context::COMMAND_QUERY.into())).await.ok().and_then(|v|serde_json::from_value(v).ok()).unwrap_or_default();
                    if file_context::installed(&commands) {
                        let archives=tokio::time::timeout(Duration::from_millis(1500),tezbar_core::extensions::selected_archives()).await.unwrap_or_default();
                        for (i,row) in file_context::archive_rows(&commands,&archives).into_iter().enumerate(){rows.insert(i,row);}
                    }
                }
                Ok::<_,String>((rows,HashMap::new()))
            }).await.unwrap_or_else(|e|Err(e.to_string()));
            let _=this.update(cx,|this,cx| {
                if this.visible && generation==this.model.session.generation {
                    if let Ok((_,paths))=&result {this.paths=paths.clone();}
                }
                let result = result.map(|(rows, _)| {
                    if kind == 3 { this.chat_search_rows(rows, &query) } else { rows }
                });
                this.dispatch(Input::SearchComplete{generation,result},cx);
                if kind==1 {this.path_list.reset(this.rows.len());}
                if kind==0&&query.is_empty()&&generation==this.model.session.generation {this.remember_home();}
                this.icons.clear();
                this.icon_admitted.clear();
                this.defer_icon_viewport(cx);
                if kind==0 && this.visible && generation==this.model.session.generation {this.currency(query,generation,cx);}

            });
        }));
    }
    /// Suggestions for a file selected right now must not reappear on the next open.
    fn remember_home(&mut self) {
        self.home = self
            .model
            .session
            .rows
            .iter()
            .filter(|row| !row.id.starts_with(file_context::ROW_PREFIX))
            .cloned()
            .collect();
    }
    fn currency(&mut self, query: String, generation: u64, cx: &mut Context<Self>) {
        let mut conversion = tezbar_core::instant::currency::Conversion::default();
        let Some(tezbar_core::instant::currency::ConversionEffect::FetchRates {
            generation: currency_generation,
            from,
        }) = conversion
            .input(&query, &self.state.currency)
            .into_iter()
            .next()
        else {
            return;
        };
        let adapter = self.adapter.clone();
        self.tasks.push(cx.spawn(async move |this, cx| {
            let result = gpui_tokio::Tokio::spawn(cx, async move {
                let value = adapter.send(Request::Currency(from)).await?;
                let rates =
                    serde_json::from_value(value["rates"].clone()).map_err(|e| e.to_string());
                let effects =
                    conversion.complete(currency_generation, rates.as_ref().map_err(Clone::clone));
                Ok::<_, String>((conversion.formatted(&locale::NativeLocale), effects))
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()));
            let _ = this.update(cx, |this, cx| {
                if !this.visible
                    || generation != this.model.session.generation
                    || this.model.session.pending()
                {
                    return;
                }
                if let Ok((Some(result), effects)) = result {
                    let mut row = Row::command("currency:conversion", &result.formatted);
                    row.id = "currency:conversion".into();
                    row.category = "calculator".into();
                    row.subtitle = result.amount_formatted;
                    row.ephemeral = true;
                    row.action = Action::CopyText {
                        text: result.clipboard,
                    };
                    this.model
                        .session
                        .rows
                        .retain(|r| r.id != "currency:conversion");
                    this.model.session.rows.insert(0, Arc::new(row));
                    for e in effects {
                        if let tezbar_core::instant::currency::ConversionEffect::RecordTarget(
                            code,
                        ) = e
                        {
                            this.state.currency.record(&code, epoch_ms());
                            this.persist(cx);
                        }
                    }
                    this.rows = this.model.display_rows();
                    cx.notify();
                }
            });
        }));
    }
    fn persist(&mut self, cx: &mut Context<Self>) {
        self.sync_terminal_pins(cx);
        let Some(path) = self.state_path.clone() else {
            return;
        };
        let state = self.state.clone();
        let lock = self.state_writer.clone();
        let revision = self.persist_revision.clone();
        let serial = revision.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        self.writes.retain(|t| !t.is_ready());
        self.writes.push(cx.spawn(async move |this, cx| {
            let result = gpui_tokio::Tokio::spawn(cx, async move {
                let _guard = lock.lock().await;
                if revision.load(std::sync::atomic::Ordering::SeqCst) != serial {
                    return Ok(());
                }
                tokio::task::spawn_blocking(move || state.write_atomic(&path))
                    .await
                    .map_err(|e| e.to_string())?
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()));
            let _ = this.update(cx, |this, cx| {
                this.m7_persist_done = this.m7_persist_done.max(serial);
                this.m7_state_notify.notify_waiters();
                if this
                    .persist_revision
                    .load(std::sync::atomic::Ordering::SeqCst)
                    == serial
                {
                    this.state_save_error = result.as_ref().err().cloned();
                    if let Err(e) = result {
                        this.error = Some(format!("Could not save launcher state: {e}"));
                        cx.notify();
                    }
                }
            });
        }));
    }
    fn navigation_complete(&mut self, ticket: u64) {
        // Destination navigation owns the window; preserve the existing successful-reset contract.
        let _ = self.model.update(
            Input::ActivationComplete {
                ticket,
                result: Ok(()),
            },
            self.now(),
        );
    }
    fn finish_local(&mut self, a: &Activation) {
        self.navigation_complete(a.ticket);
    }
    fn finish_open(&mut self, a: &Activation) {
        // Updates and a cancelled quit leave the current query and rows available.
        let _ = self
            .model
            .update(Input::ActivationHandled { ticket: a.ticket }, self.now());
    }
    fn activate(&mut self, mut a: Activation, cx: &mut Context<Self>) {
        if a.generation != self.model.session.generation || !self.visible {
            self.finish_local(&a);
            return;
        }
        self.dismiss_error(cx);
        let edit_optional = self.edit_arguments_for.take().as_deref() == Some(a.row.id.as_str());
        if let Some((args, labels)) = presentation::arguments_for(&a.row, edit_optional) {
            self.record(&a, cx);
            a.usage_recorded = true;
            self.argument_revision += 1;
            self.argument_task = None;
            self.argument_rows.clear();
            self.form_activation = Some(a.clone());
            // Entity fields need a Window for focus only. Construction and subscriptions are GPUI-owned.
            let mut subscriptions = Vec::new();
            let mut inputs = Vec::new();
            for (index, label) in labels.iter().enumerate() {
                let value = args.values[index].clone();
                let label = label.clone();
                let field = cx.new(|cx| {
                    let mut i = TextInput::new(cx);
                    i.configure(FieldOptions {
                        name: label.title.clone().into(),
                        placeholder: label.placeholder.into(),
                        password: label.password,
                        ..Default::default()
                    });
                    i.content = value.clone().into();
                    i
                });
                subscriptions.push(cx.subscribe(&field, move |this, _, e: &Committed, cx| {
                    this.argument_changed(index, &e.0, cx)
                }));
                let window = self.window;
                subscriptions.push(cx.subscribe(
                    &field,
                    move |_, field, e: &ClipboardEffect, cx| {
                        let field = field.clone();
                        let _ = window.update(cx, move |_, w, cx| match e {
                            ClipboardEffect::Read => {
                                if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text())
                                {
                                    field.update(cx, |i, cx| i.paste_text(&text, w, cx));
                                }
                            }
                            ClipboardEffect::Write(text) => {
                                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()))
                            }
                        });
                    },
                ));
                inputs.push(field);
            }
            self.form = Some(Form {
                row: a.row,
                args,
                labels,
                inputs,
                dropdown: None,
                ticket: a.ticket,
                generation: a.generation,
                _subscriptions: subscriptions,
            });
            let entity = cx.entity();
            let window = self.window;
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, w, cx| {
                    entity.update(cx, |this, cx| {
                        if let Some(form) = &this.form {
                            if let Some(field) = form.inputs.first() {
                                let value = form.args.values[0].clone();
                                field.update(cx, |i, cx| i.set_text(&value, w, cx));
                                field.focus_handle(cx).focus(w, cx);
                            }
                        }
                    })
                });
            });
            cx.notify();
            return;
        }
        self.execute_activation(a, cx);
    }
    fn execute_activation(&mut self, a: Activation, cx: &mut Context<Self>) {
        if let Action::InvokeCommand {
            command_id,
            payload,
        } = &a.row.action
        {
            if command_id == "activate-deep-search" {
                self.record(&a, cx);
                self.finish_open(&a);
                self.dispatch(
                    Input::Edit(format!(
                        "!{}",
                        payload["query"]
                            .as_str()
                            .unwrap_or(a.query.trim_start_matches('!'))
                    )),
                    cx,
                );
                return;
            }
            if command_id == "__chat-session" || command_id == "__terminal-session" {
                let terminal = command_id == "__terminal-session";
                let p = if terminal {
                    Payload::Terminal {
                        command: None,
                        cwd: payload["cwd"].as_str().map(str::to_owned),
                        session: payload["sessionId"].as_str().map(str::to_owned),
                        defaults: self.state.terminal_defaults.clone(),
                    }
                } else {
                    Payload::Ai {
                        prompt: None,
                        cwd: None,
                        resume: payload["id"].as_str().map(str::to_owned),
                        capture: false,
                    }
                };
                self.finish_local(&a);
                self.navigate(
                    if terminal {
                        Surface::Terminal
                    } else {
                        Surface::AiChat
                    },
                    p,
                    cx,
                );
                return;
            }
        }
        let command = match &a.row.action {
            Action::InvokeCommand { command_id, .. } | Action::RunNativeCommand { command_id } => {
                Some(command_id.clone())
            }
            _ => None,
        };
        if let Some(command) = command {
            let mut router = Router::default();
            if let Some(effects) = router.invoke(&command, &a.query, self.now()) {
                self.record(&a, cx);
                if !effects
                    .iter()
                    .any(|effect| matches!(effect, RouteEffect::QuitConfirm))
                {
                    self.finish_open(&a);
                }
                for e in effects {
                    match e {
                        RouteEffect::Navigate(surface) => {
                            let p = if let Surface::Settings(tab) = &surface {
                                Payload::Settings { tab: tab.clone() }
                            } else {
                                Payload::None
                            };
                            self.navigate(surface, p, cx);
                        }
                        RouteEffect::QuitConfirm => {
                            self.confirm_quit(a.clone(), cx);
                        }
                        RouteEffect::UpdateAction => self.update_action(cx),
                        RouteEffect::ActivateDeepSearch(q) => {
                            self.dispatch(Input::Edit(format!("!{q}")), cx);
                        }
                        RouteEffect::NewItem(item) => {
                            use tezbar_ui_model::router::NewItem;
                            let surface = match item {
                                NewItem::Chat => Surface::AiChat,
                                NewItem::Snippet => Surface::Snippets,
                                NewItem::Vault => Surface::Vault,
                                NewItem::Note => Surface::Notes,
                            };
                            self.navigate(surface, Payload::New(item), cx);
                        }
                        RouteEffect::Hide => {
                            let _ = self.relay.send(Event::Hide);
                        }
                        // This activation was recorded once before executing the route effects.
                        RouteEffect::RecordUsage(_) => {}
                    }
                }
                return;
            }
        }
        if let Action::OpenVaultItem { item_id } = &a.row.action {
            self.record(&a, cx);
            self.finish_local(&a);
            self.navigate(
                Surface::Vault,
                Payload::Vault {
                    item_id: item_id.clone(),
                },
                cx,
            );
            return;
        }
        if a.row.category == "quick-notes" {
            if let Some(created_at) = a.row.id.strip_prefix("note:").and_then(|v| v.parse().ok()) {
                self.record(&a, cx);
                self.finish_local(&a);
                self.navigate(Surface::Notes, Payload::Note { created_at }, cx);
                return;
            }
        }
        let is_extension = matches!(&a.row.action, Action::RunExtensionCommand { .. });
        self.extension_runs.retain(|task| !task.is_ready());
        if is_extension && self.extension_runs.len() >= 16 {
            self.finish_open(&a);
            self.error = Some("Extension commands are still running. Try again shortly.".into());
            cx.notify();
            return;
        }
        let adapter = self.adapter.clone();
        let request = if let Action::RunExtensionCommand {
            extension_id,
            command_name,
            extra,
        } = &a.row.action
        {
            if !a.usage_recorded {
                self.record(&a, cx);
            }
            Request::ExtensionRun(
                json!({"extensionId":extension_id,"commandName":command_name,"argumentValues":extra.get("argumentValues").cloned().unwrap_or(json!({}))}),
            )
        } else {
            Request::Activate {
                action: json!(a.row.action),
                query: a.query.clone(),
                rank: a.rank,
                result_id: a.row.id.clone(),
            }
        };
        let is_timer_create = matches!(&a.row.action, Action::CreateTimer { .. });
        let task = cx.spawn(async move |this, cx| {
            let result = gpui_tokio::Tokio::spawn(cx, async move { adapter.send(request).await })
                .await
                .unwrap_or_else(|e| Err(e.to_string()));
            let _ = this.update(cx, |this, cx| {
                if a.generation != this.model.session.generation || !this.visible {
                    if let Ok(value) = &result {
                        this.dispose_dropped_extension(value, cx);
                        if is_timer_create {
                            if let Some(message) = value["message"].as_str() {
                                if this.visible { this.notice = Some(message.into()); }
                                else { this.pending_timer_notice = Some(message.into()); }
                                cx.notify();
                            }
                        }
                    }
                    this.finish_local(&a);
                    return;
                }
                match result {
                    Ok(value) if value["ok"] != false => {
                        if matches!(
                            &a.row.action,
                            Action::CancelTimer { .. } | Action::DismissTimer { .. }
                                | Action::PauseTimer { .. } | Action::ResumeTimer { .. }
                        ) || matches!(&a.row.action, Action::CreateTimer { .. })
                            && value["keepOpen"] == true
                        {
                            this.finish_open(&a);
                            if is_timer_create {
                                this.open_timers(value["message"].as_str().map(str::to_owned),cx);
                            } else {
                                this.dispatch(Input::Invalidate { text: None }, cx);
                                this.notice = value["message"].as_str().map(str::to_owned);
                            }
                            cx.notify();
                            return;
                        }
                        if let Action::RunExtensionCommand { extension_id, .. } = &a.row.action {
                            launcher::record_recent(
                                &mut this.state.recent_extension_commands,
                                &file_context::usage_id(&a.row),
                                20,
                            );
                            this.persist(cx);
                            if value["preferencesRequested"] == true {
                                this.dispose_dropped_extension(&value, cx);
                                this.finish_local(&a);
                                this.navigate(
                                    Surface::Settings("extensions".into()),
                                    Payload::ExtensionPreferences {
                                        extension: extension_id.clone(),
                                        command: None,
                                    },
                                    cx,
                                );
                                return;
                            }
                            if presentation::extension_has_view(&value) {
                                this.finish_local(&a);
                                this.navigate(
                                    Surface::ExtensionRuntime,
                                    Payload::Extension { result: value },
                                    cx,
                                );
                                return;
                            }
                        }
                        if let Some(message) = presentation::extension_failure(&value) {
                            this.dispatch(
                                Input::ActivationComplete {
                                    ticket: a.ticket,
                                    result: Err(message),
                                },
                                cx,
                            );
                            cx.notify();
                            return;
                        }
                        let effects: Vec<tezbar_ui_model::extensions::WireEffect> =
                            serde_json::from_value(value["effects"].clone()).unwrap_or_default();
                        let mut records = tezbar_ui_model::extensions::WorkerRecords::default();
                        let worker_notice =
                            records.notice(&effects, value["effectSequence"].as_u64());
                        let is_launch_action = matches!(
                            &a.row.action,
                            Action::OpenFile { .. }
                                | Action::OpenApp { .. }
                                | Action::OpenWithApp { .. }
                        );
                        // Worker/core effects have already run. Only toast/HUD text is presented here.
                        if !is_launch_action
                            && value["nativeFeedback"] != true
                            && (worker_notice.is_some()
                                || value["message"]
                                    .as_str()
                                    .is_some_and(|m| !m.is_empty()))
                        {
                            let message = worker_notice
                                .as_deref()
                                .or_else(|| value["message"].as_str())
                                .unwrap_or_default();
                            this.finish_local(&a);
                            this.model.input.clear();
                            this.model.session.hide();
                            this.model.session.reset_transport();
                            let ms = match value["kind"].as_str() {
                                Some("password") => 9000,
                                Some("copied" | "toggle" | "info") => 7000,
                                _ => 4000,
                            };
                            this.sync_input(cx);
                            this.dispatch(Input::Show, cx);
                            this.card_message(
                                message.to_owned(),
                                value["kind"].as_str().map(str::to_owned),
                                ms,
                                cx,
                            );
                        } else {
                            this.dispatch(
                                Input::ActivationComplete {
                                    ticket: a.ticket,
                                    result: Ok(()),
                                },
                                cx,
                            );
                        }
                    }
                    Ok(value) => this.dispatch(
                        Input::ActivationComplete {
                            ticket: a.ticket,
                            result: Err(value["message"]
                                .as_str()
                                .unwrap_or("Action failed")
                                .into()),
                        },
                        cx,
                    ),
                    Err(e) => this.dispatch(
                        Input::ActivationComplete {
                            ticket: a.ticket,
                            result: Err(e),
                        },
                        cx,
                    ),
                }
                cx.notify();
            });
        });
        // The core run is detached. Keep its reply owner through hide so a late
        // foreground view is disposed, while MenuBarExtra remains in the background.
        if is_extension {
            self.extension_runs.push(task);
        } else if is_timer_create {
            // Permission UI can hide the launcher. Keep the reply owner so the
            // while-open warning survives and is shown on the next open.
            self.writes.push(task);
        } else {
            self.tasks.push(task);
        }
    }
    fn record(&mut self, a: &Activation, cx: &mut Context<Self>) {
        let adapter = self.adapter.clone();
        let req = Request::Record {
            action: json!(a.row.action),
            query: a.query.clone(),
            rank: a.rank,
            result_id: file_context::usage_id(&a.row),
        };
        self.writes.push(cx.spawn(async move |_, cx| {
            let _ = gpui_tokio::Tokio::spawn(cx, async move { adapter.send(req).await }).await;
        }));
    }
    pub(super) fn footer_notice(&self) -> Option<&str> {
        self.notice
            .as_deref()
            .filter(|_| self.message_kind.is_none())
    }
    pub(crate) fn message(&mut self, text: String, ms: u64, cx: &mut Context<Self>) {
        self.card_message(text, None, ms, cx);
    }
    /// Shows feedback on the row itself instead of the footer. `ms: None` keeps it until replaced.
    pub(super) fn set_row_status(
        &mut self,
        row_id: String,
        text: impl Into<SharedString>,
        tone: RowStatusTone,
        ms: Option<u64>,
        cx: &mut Context<Self>,
    ) {
        self.row_status = Some(RowStatus {
            row_id,
            text: text.into(),
            tone,
        });
        self.row_status_timer = ms.map(|ms| {
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(ms))
                    .await;
                let _ = this.update(cx, |this, cx| {
                    this.row_status = None;
                    cx.notify();
                });
            })
        });
        cx.notify();
    }
    pub(super) fn row_status_for(&self, row_id: &str) -> Option<&RowStatus> {
        self.row_status.as_ref().filter(|s| s.row_id == row_id)
    }
    fn card_message(
        &mut self,
        text: String,
        kind: Option<String>,
        ms: u64,
        cx: &mut Context<Self>,
    ) {
        self.notice = Some(text.clone());
        self.message_kind = kind.or_else(|| text.contains(['\n', '\r']).then(|| "info".into()));
        self.answer_revision += 1;
        let revision = self.answer_revision;
        self.message_document
            .update(cx, |view, cx| view.set_content(revision, &text, true, cx));
        self.notice_timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(ms))
                .await;
            let _ = this.update(cx, |this, cx| {
                this.notice = None;
                this.message_kind = None;
                this.answer_revision += 1;
                let revision = this.answer_revision;
                this.message_document
                    .update(cx, |view, cx| view.set_content(revision, "", true, cx));
                cx.notify();
            });
        }));
        cx.notify();
    }
    fn navigate(&mut self, surface: Surface, payload: Payload, cx: &mut Context<Self>) {
        self.nonce += 1;
        let intent = Navigation {
            nonce: self.nonce,
            surface,
            payload,
        };
        if matches!(intent.surface, Surface::Settings(_)) {
            let _ = self.relay.send(Event::Navigate(intent));
            return;
        }
        self.hide_chat(cx);
        self.defer_hide_terminal(cx);
        self.navigation = Some(intent.clone());
        self.sync_task_indicator(cx);
        self.form = None;
        self.form_activation = None;
        self.clear_argument_results(cx);
        self.retire_answer(cx);
        self.dispatch(Input::Hide, cx);
        self.timer = None;
        self.timer_at = None;
        self.sync_input(cx);
        let _ = self.relay.send(Event::Navigate(intent));
        cx.notify();
    }
    /// Foundation drag trackers can call these without knowing command-bar state.
    pub fn update_pointer_gesture(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if let Some(gesture) = self.resize {
            gesture.update(w, self.zoom, cx)
        } else {
            Ok(())
        }
    }
    pub fn end_pointer_gesture(&mut self, cx: &mut Context<Self>) {
        self.resize = None;
        let _ = self.relay.send(Event::SnapEnd);
        cx.notify();
    }
    pub fn receive_navigation(&mut self, intent: Navigation, cx: &mut Context<Self>) {
        self.nonce = self.nonce.max(intent.nonce);
        if matches!(intent.surface, Surface::Settings(_)) {
            if cx.has_global::<navigation::NavigationInbox>() {
                cx.global_mut::<navigation::NavigationInbox>()
                    .acknowledge(&intent);
            }
            return;
        }
        if matches!(
            intent.surface,
            Surface::Extensions | Surface::ExtensionRuntime
        ) {
            let valid = self.extensions.core.is_some()
                && (intent.surface == Surface::Extensions
                    || matches!(&intent.payload, Payload::Extension{result} if tezbar_ui_model::extensions::runtime::TreeReply::from_wire(result.clone()).is_ok()));
            if !valid {
                if let Payload::Extension { result } = &intent.payload {
                    self.dispose_dropped_extension(result, cx);
                }
                if cx.has_global::<navigation::NavigationInbox>() {
                    cx.global_mut::<navigation::NavigationInbox>()
                        .acknowledge(&intent);
                }
                self.error = Some("Extension view is unavailable. Run the command again.".into());
                cx.notify();
                return;
            }
        }
        self.route_utility_navigation(intent.clone(), cx);
        // This retained owner now has the intent. Deferred child delivery keeps its own clone;
        // the admission inbox must not retain a second copy for the whole app session.
        if !matches!(
            intent.surface,
            Surface::Extensions | Surface::ExtensionRuntime
        ) && cx.has_global::<navigation::NavigationInbox>()
        {
            cx.global_mut::<navigation::NavigationInbox>()
                .acknowledge(&intent);
        }
        if intent.surface == Surface::Command {
            let entity = cx.entity();
            let window = self.window;
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, w, cx| {
                    entity.update(cx, |this, cx| this.return_home(w, cx))
                });
            });
            return;
        }
        self.navigation = Some(intent.clone());
        self.route_terminal_navigation(intent.clone(), cx);
        self.route_chat_navigation(intent.clone(), cx);
        self.route_extension(intent, cx);
        self.sync_task_indicator(cx);
        cx.notify();
    }
    fn acknowledge_navigation(&self, cx: &mut Context<Self>) {
        if let Some(intent) = &self.navigation {
            if matches!(
                intent.surface,
                Surface::Extensions | Surface::ExtensionRuntime
            ) {
                return;
            }
            if cx.has_global::<navigation::NavigationInbox>() {
                cx.global_mut::<navigation::NavigationInbox>()
                    .acknowledge(intent);
            }
        }
    }
    fn confirm_quit(&mut self, activation: Activation, cx: &mut Context<Self>) {
        let adapter = self.adapter.clone();
        self.tasks.push(cx.spawn(async move |this, cx| {
            let result =
                gpui_tokio::Tokio::spawn(
                    cx,
                    async move { adapter.send(Request::ConfirmQuit).await },
                )
                .await
                .unwrap_or_else(|error| Err(error.to_string()));
            let _ = this.update(cx, |this, cx| {
                this.finish_open(&activation);
                if activation.generation == this.model.session.generation {
                    if let Err(error) = result {
                        this.error = Some(error);
                    }
                }
                cx.notify();
            });
        }));
    }
    fn request_notice(&mut self, request: Request, cx: &mut Context<Self>) {
        let adapter = self.adapter.clone();
        let generation = self.model.session.generation;
        self.tasks.push(cx.spawn(async move |this, cx| {
            let result = gpui_tokio::Tokio::spawn(cx, async move { adapter.send(request).await })
                .await
                .unwrap_or_else(|e| Err(e.to_string()));
            let _ = this.update(cx, |this, cx| {
                if this.visible && generation == this.model.session.generation {
                    match result {
                        Ok(v) => {
                            this.message(v["message"].as_str().unwrap_or("Done").into(), 2500, cx)
                        }
                        Err(e) => {
                            this.error = Some(e);
                            cx.notify();
                        }
                    }
                }
            });
        }));
    }
    fn refresh_update_rows(&mut self, cx: &mut Context<Self>) {
        if launcher::input_mode(&self.model.input, self.model.terminal_mode).mode != Mode::Basic
            || self.model.session.pending()
        {
            cx.notify();
            return;
        }
        let selected = self
            .model
            .session
            .rows
            .get(self.model.session.selected)
            .map(|r| r.id.clone());
        let status = tezbar_ui_model::update_policy::effective(
            self.update_status.clone(),
            self.state.last_update_check,
            epoch_ms() as f64,
        );
        presentation::place_update(
            &mut self.model.session.rows,
            &status,
            self.checked_update,
            &self.model.input,
        );
        if let Some(id) = selected {
            if let Some(index) = self.model.session.rows.iter().position(|r| r.id == id) {
                self.model.session.selected = index;
            }
        }
        self.rows = self.model.display_rows();
        if self.model.input.is_empty() {
            self.remember_home();
        }
        cx.notify();
    }
    /// Typing a query that shows the update row ("update", "обнова", …) starts a check
    /// right away instead of showing a stale "up to date". Keystrokes and repeated
    /// searches reuse a check started within the last minute.
    fn auto_check_updates(&mut self, query: &str, cx: &mut Context<Self>) {
        if query.trim().is_empty()
            || !tezbar_ui_model::update_policy::matches(query, &self.update_status, self.checked_update)
            || !matches!(
                presentation::update_action(&self.update_status),
                Some(UpdateAction::Check)
            )
        {
            return;
        }
        let now = epoch_ms();
        if self
            .auto_update_check_at
            .is_some_and(|at| now.saturating_sub(at) < AUTO_UPDATE_CHECK_COOLDOWN_MS)
        {
            return;
        }
        self.auto_update_check_at = Some(now);
        self.update_action(cx);
    }
    fn update_action(&mut self, cx: &mut Context<Self>) {
        if let Some(action) = presentation::update_action(&self.update_status) {
            if matches!(action, UpdateAction::Check) {
                self.checked_update = true;
            }
            let _ = self.relay.send(Event::Update(action));
        }
        cx.notify();
    }
    pub fn core_ready(&mut self, cx: &mut Context<Self>) {
        self.sync_task_indicator(cx);
        if self.ready && self.visible && !self.onboarding_active && self.navigation.is_none() {
            self.form = None;
            self.form_activation = None;
            self.argument_revision += 1;
            self.argument_task = None;
            self.argument_rows.clear();
            self.answer_active = false;
            self.answer_busy = false;
            self.answer_owner = None;
            self.answer_flush_pending = false;
            self.dispatch(Input::BackendChanged, cx);
            self.dispatch(Input::Show, cx);
            let query = self.input.read(cx).content.to_string();
            self.query(query, cx);
        }
    }
    pub(crate) fn ui_durability_pending(&self) -> bool {
        self.persist_revision
            .load(std::sync::atomic::Ordering::SeqCst)
            > self.m7_persist_done
            || self.state_save_error.is_some()
    }
    pub fn state_write_error(&self) -> Option<String> {
        self.state_save_error.clone()
    }
    pub fn drain_state(&mut self, cx: &mut Context<Self>) -> Vec<Task<()>> {
        // Retry the current durable state on every quit. An earlier failed write must neither
        // permanently block quit nor be cleared by an unrelated successful model/config read.
        self.persist(cx);
        self.drain_utilities(cx);
        std::mem::take(&mut self.writes)
    }
    fn core_event(&mut self, event: &CoreEvent, cx: &mut Context<Self>) {
        if matches!(event, CoreEvent::Other { channel, .. } if channel=="background-tasks:changed") {
            if self.visible && !self.model.session.pending() && matches!(self.model.input.trim().to_ascii_lowercase().as_str(),"timer"|"timers") {
                self.dispatch(Input::Invalidate{text:None},cx);
            }
            return;
        }
        match event {
            CoreEvent::Invalidated { text } => {
                if let Some(form) = &self.form {
                    let index = form.args.selected;
                    let value = form.args.values[index].clone();
                    if text.as_ref().is_none_or(|t| t == &value) {
                        self.argument_changed(index, &value, cx);
                    }
                } else {
                    self.dispatch(Input::Invalidate { text: text.clone() }, cx);
                }
            }
            CoreEvent::OpenSurface(payload) => {
                self.nonce += 1;
                if let Some(intent) = Navigation::from_core(payload, self.nonce) {
                    self.navigate(intent.surface, intent.payload, cx);
                }
            }
            CoreEvent::Backend(value) => {
                let ready = value["status"] == "ready" || value.as_str() == Some("ready");
                if ready && self.visible {
                    self.ready = true;
                    self.core_ready(cx);
                }
            }
            CoreEvent::Other { channel, .. }
                if channel == "terminal:sessions-changed" || channel == "terminal:exit" =>
            {
                if self.visible && self.model.terminal_mode {
                    self.load_terminal(cx);
                }
            }
            CoreEvent::Other { channel, payload } if channel == "update-status" => {
                if let Ok(status) = serde_json::from_value(payload.clone()) {
                    self.update_status = status;
                    self.task_indicator
                        .update(cx, |view, cx| view.set_update(&self.update_status, cx));
                    self.refresh_update_rows(cx);
                }
            }
            CoreEvent::Other { channel, payload }
                if channel == "run-extension-command-from-hotkey" =>
            {
                let adapter = self.adapter.clone();
                let request = Request::ExtensionRun(payload.clone());
                let preference_extension = payload["extensionId"].as_str().map(str::to_owned);
                self.extension_runs.retain(|task| !task.is_ready());
                if self.extension_runs.len() >= 16 {
                    self.error =
                        Some("Extension commands are still running. Try again shortly.".into());
                    cx.notify();
                    return;
                }
                let generation = self.model.session.generation;
                self.extension_runs.push(cx.spawn(async move |this, cx| {
                    let result =
                        gpui_tokio::Tokio::spawn(cx, async move { adapter.send(request).await })
                            .await
                            .unwrap_or_else(|e| Err(e.to_string()));
                    let _ = this.update(cx, |this, cx| {
                        if generation != this.model.session.generation {
                            if let Ok(result) = &result {
                                this.dispose_dropped_extension(result, cx);
                            }
                            return;
                        }
                        match result {
                            Ok(result)
                                if result["ok"] != false
                                    && result["preferencesRequested"] == true =>
                            {
                                this.dispose_dropped_extension(&result, cx);
                                if let Some(extension) = preference_extension {
                                    this.navigate(
                                        Surface::Settings("extensions".into()),
                                        Payload::ExtensionPreferences {
                                            extension,
                                            command: None,
                                        },
                                        cx,
                                    );
                                }
                            }
                            Ok(result) if presentation::extension_has_view(&result) => this
                                .navigate(
                                    Surface::ExtensionRuntime,
                                    Payload::Extension { result },
                                    cx,
                                ),
                            Ok(result) if result["ok"] == false => {
                                this.error =
                                    Some(presentation::extension_notice(&result).unwrap_or_else(
                                        || "Extension command failed. Try again.".into(),
                                    ));
                                cx.notify();
                            }
                            Ok(result) => {
                                if let Some(message) = presentation::extension_failure(&result) {
                                    this.error = Some(message);
                                    cx.notify();
                                } else if let Some(message) = presentation::extension_notice(&result) {
                                    this.message(message, 4000, cx);
                                }
                            }
                            Err(e) => {
                                this.error = Some(e);
                                cx.notify();
                            }
                        }
                    });
                }));
            }
            CoreEvent::Other { channel, payload } if self.answer_active => {
                self.answer_event(channel, payload, cx)
            }
            _ => {}
        }
    }
    fn answer_event(&mut self, channel: &str, payload: &Value, cx: &mut Context<Self>) {
        if self.answer_owner.as_deref() != payload["owner"].as_str()
            || payload["owner"].as_str().is_none()
        {
            return;
        }
        let value = &payload["value"];
        match channel {
            "stream-token" if self.answer_busy => {
                if let Some(token) = value.as_str() {
                    if self.answer_text.len() + token.len() <= 1024 * 1024 {
                        self.answer_text.push_str(token);
                        self.schedule_answer_frame(cx);
                    }
                }
            }
            "stream-done" => {
                self.answer_busy = false;
                self.schedule_answer_frame(cx);
            }
            "stream-error" => {
                self.answer_busy = false;
                self.error = Some(value.as_str().unwrap_or("Answer failed").into());
                self.schedule_answer_frame(cx);
            }
            _ => {}
        }
    }
    fn schedule_answer_frame(&mut self, cx: &mut Context<Self>) {
        if self.answer_flush_pending {
            return;
        }
        self.answer_flush_pending = true;
        let owner = self.answer_owner.clone();
        let entity = cx.entity();
        let window = self.window;
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, w, _| {
                w.on_next_frame(move |_, cx| {
                    entity.update(cx, |this, cx| {
                        if this.answer_active && this.answer_owner == owner {
                            this.answer_flush_pending = false;
                            this.update_answer(!this.answer_busy, cx);
                        }
                    })
                })
            });
        });
        cx.notify();
    }
    fn update_answer(&mut self, settled: bool, cx: &mut Context<Self>) {
        self.answer_revision += 1;
        let rev = self.answer_revision;
        let text = self.answer_text.clone();
        self.answer
            .update(cx, |v, cx| v.set_content(rev, &text, settled, cx));
        cx.notify();
    }
    fn terminal_sessions(
        &self,
        cx: &mut Context<Self>,
    ) -> impl std::future::Future<Output = Result<(Vec<Row>, Value), String>> + use<> {
        let adapter = self.adapter.clone();
        let task = gpui_tokio::Tokio::spawn(cx, async move {
            let prompt = adapter.send(Request::TerminalPrompt).await?;
            let rows =
                presentation::history_rows(adapter.send(Request::TerminalSessions).await?, true)?;
            Ok::<_, String>((rows, prompt))
        });
        async move { task.await.unwrap_or_else(|e| Err(e.to_string())) }
    }
    /// Pinned sessions first, narrowed to the ones matching every typed word.
    fn terminal_rows(&mut self, mut rows: Vec<Row>, prompt: &Value, query: &str) -> Vec<Row> {
        self.terminal_prompt = presentation::terminal_prompt(prompt, self.terminal_cwd.as_deref());
        let query = query.to_lowercase();
        rows.retain(|row| {
            let text = presentation::terminal_search_text(row);
            query.split_whitespace().all(|term| text.contains(term))
        });
        rows.sort_by_key(|r| {
            self.state
                .terminal_pinned_sessions
                .iter()
                .position(|id| r.id == format!("terminal:{id}"))
                .unwrap_or(1000)
        });
        rows
    }
    fn search_terminals(&mut self, generation: u64, query: String, cx: &mut Context<Self>) {
        let sessions = self.terminal_sessions(cx);
        self.tasks.push(cx.spawn(async move |this, cx| {
            let result = sessions.await;
            let _ = this.update(cx, |this, cx| {
                // A stale reply is still delivered: the session drops it and frees its slot.
                let current = generation == this.model.session.generation;
                let result = result.map(|(rows, prompt)| {
                    if current {
                        this.terminal_rows(rows, &prompt, &query)
                    } else {
                        vec![]
                    }
                });
                this.dispatch(Input::SearchComplete { generation, result }, cx);
                this.icons.clear();
                this.icon_admitted.clear();
                this.defer_icon_viewport(cx);
            });
        }));
    }
    /// Refreshes the shown sessions in place, keeping the selection.
    fn load_terminal(&mut self, cx: &mut Context<Self>) {
        let sessions = self.terminal_sessions(cx);
        let generation = self.model.session.generation;
        self.tasks.push(cx.spawn(async move |this, cx| {
            let result = sessions.await;
            let _ = this.update(cx, |this, cx| {
                if this.visible
                    && generation == this.model.session.generation
                    && this.model.terminal_mode
                {
                    match result {
                        Ok((rows, prompt)) => {
                            let query = this.model.input.trim_start_matches('>').to_owned();
                            let rows = this.terminal_rows(rows, &prompt, &query);
                            this.model.session.rows = rows.into_iter().map(Arc::new).collect();
                            this.model.session.displayed = Some(generation);
                            this.rows = this.model.session.rows.clone();
                        }
                        Err(e) => this.error = Some(e),
                    }
                    cx.notify();
                }
            });
        }));
    }
    fn prepare_icons(&mut self, cx: &mut Context<Self>) {
        self.icons.clear();
        let pins_visible = matches!(
            launcher::input_mode(&self.model.input, self.model.terminal_mode).mode,
            Mode::Basic | Mode::Deep
        ) && self.navigation.is_none()
            && self.form.is_none();
        let pins = self
            .state
            .pins
            .iter()
            .filter(|_| pins_visible)
            .map(presentation::pinned_row)
            .map(Arc::new);
        let mut seen = std::collections::HashSet::new();
        self.icon_queue = pins
            .chain(
                self.rows
                    .iter()
                    .skip(self.icon_viewport.start)
                    .take(self.icon_viewport.len())
                    .cloned(),
            )
            .filter(|r| seen.insert(r.id.clone()))
            .take(120)
            .filter_map(|r| {
                let source = if let Some(url) = &r.icon_data_url {
                    Some(IconSource::Data(url.clone()))
                } else {
                    match &r.action {
                        Action::OpenApp {
                            app_path: Some(path),
                            ..
                        } => Some(IconSource::Asset {
                            kind: "application".into(),
                            path: path.clone(),
                        }),
                        Action::OpenFile { path } => Some(IconSource::Asset {
                            kind: "file".into(),
                            path: path.clone(),
                        }),
                        Action::OpenWithApp { path, .. } => {
                            if let Some(app_path) =
                                self.paths.get(&r.id).and_then(|v| v["appPath"].as_str())
                            {
                                Some(IconSource::Asset {
                                    kind: "application".into(),
                                    path: app_path.to_owned(),
                                })
                            } else {
                                Some(IconSource::Asset {
                                    kind: "file".into(),
                                    path: path.clone(),
                                })
                            }
                        }
                        Action::RunExtensionCommand { extra, .. } => extra
                            .get("iconPath")
                            .and_then(Value::as_str)
                            .map(|path| IconSource::Asset {
                                kind: "extension".into(),
                                path: path.into(),
                            }),
                        _ => None,
                    }
                };
                source.map(|source| (r.id.clone(), source))
            })
            .collect();
        self.icon_admitted = self.icon_queue.iter().map(|(id, _)| id.clone()).collect();
        self.pump_icons(cx);
    }
    fn pump_icons(&mut self, cx: &mut Context<Self>) {
        let generation = self.model.session.generation;
        while let Some((id, url)) = self.icon_queue.pop_front() {
            let key = {
                use std::hash::{Hash, Hasher};
                let mut hash = std::collections::hash_map::DefaultHasher::new();
                url.hash(&mut hash);
                format!("{id}:{:016x}", hash.finish())
            };
            if let Some(image) = self.images.get(&key) {
                self.icons.insert(id, image);
                continue;
            }
            let Some(ticket) = self.images.request(&key) else {
                self.icon_queue.push_front((id, url));
                break;
            };
            let window = self.window;
            let adapter = self.adapter.clone();
            self.tasks.push(cx.spawn(async move |this, cx| {
                let source = match url {
                    IconSource::Data(url) => Some(url),
                    IconSource::Asset { kind, path } => gpui_tokio::Tokio::spawn(cx, async move {
                        adapter.send(Request::AssetIcon { kind, path }).await
                    })
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .and_then(|v| v.as_str().map(str::to_owned)),
                };
                let data = cx
                    .background_executor()
                    .spawn(async move {
                        source
                            .and_then(|url| {
                                url.strip_prefix("data:image/png;base64,")
                                    .and_then(decode_base64)
                            })
                            .and_then(|bytes| tezbar_ui::image_cache::decode_png(&bytes).ok())
                    })
                    .await;
                let _ = window.update(cx, |_, w, cx| {
                    this.update(cx, |this, cx| {
                        this.images.complete(ticket, data, w, cx);
                        if generation == this.model.session.generation
                            && this.icon_admitted.contains(&id)
                        {
                            if let Some(image) = this.images.get(&key) {
                                this.icons.insert(id, image);
                            }
                        }
                        this.pump_icons(cx);
                        cx.notify();
                    })
                });
            }));
        }
    }
}
fn decode_base64(text: &str) -> Option<Vec<u8>> {
    if text.len() > 2 * 1024 * 1024 * 4 / 3 + 4 {
        return None;
    }
    let mut bytes = Vec::with_capacity(text.len() * 3 / 4);
    let mut acc = 0u32;
    let mut bits = 0;
    for c in text.bytes() {
        let n = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => return None,
        };
        acc = (acc << 6) | n as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push((acc >> bits) as u8);
        }
    }
    Some(bytes)
}

/// The leading character that only switches the mode: kept in the query, never shown in the field.
/// In the terminal a leading space belongs to the command.
fn mode_prefix(text: &str, terminal: bool) -> Option<char> {
    text.chars()
        .next()
        .filter(|c| matches!(c, '!' | '`' | '>') || (*c == ' ' && !terminal))
}
fn epoch_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[cfg(test)]
mod review_extension_access;

#[cfg(test)]
mod ui_parity_tests;
