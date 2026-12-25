//! Production native composition with disposable files and synthetic core transport.
use super::*;
use crate::surfaces::{
    command_bar::settings_integration_tests::{Backend, backend},
    settings::tests::{runtime, settle},
    settings::{EffectBarrier, SettingsEffect, SettingsStore},
};
use ::core::prelude::v1::test;
use tezbar_ui_model::ui_state::{Clarity, Look, Theme, UiState};
fn await_ui(
    rt: &tokio::runtime::Runtime,
    cx: &mut VisualTestContext,
    task: Task<Result<(), String>>,
) -> Result<(), String> {
    rt.block_on(async {
        let until = tokio::time::Instant::now() + Duration::from_secs(3);
        while !task.is_ready() {
            cx.run_until_parked();
            assert!(
                tokio::time::Instant::now() < until,
                "UI persistence did not settle"
            );
            tokio::task::yield_now().await;
        }
        task.await
    })
}
#[gpui::test]
fn settings_preferences_use_the_launcher_atomic_owner_and_retry_real_file_failure(
    cx: &mut TestAppContext,
) {
    let rt = runtime(cx);
    let f = backend();
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("ui-state-v1.json");
    let store = SettingsStore::new(f.clone());
    let (relay, _) = Relay::new();
    let (view, cx) = cx.add_window_view(|w, cx| {
        Launcher::with_adapter_and_settings(
            Arc::new(Backend(f)),
            relay,
            Some(path.clone()),
            Some(store),
            w,
            cx,
        )
    });
    // Fail the actual atomic replacement after a valid initial load. An unreadable
    // initial file deliberately disables writes to preserve the original bytes.
    std::fs::create_dir(&path).unwrap();
    let write = view.update(cx, |v, cx| {
        v.save_settings_ui(&SettingsEffect::Theme(Theme::Dark), cx)
    });
    assert!(await_ui(&rt, cx, write).is_err());
    assert!(view.read_with(cx, |v, _| v.state_write_error().is_some()));
    std::fs::remove_dir(&path).unwrap();
    let write = view.update(cx, |v, cx| {
        v.state.currency.pinned = Some("KZT".into());
        v.save_settings_ui(&SettingsEffect::RetryPersistence, cx)
    });
    await_ui(&rt, cx, write).unwrap();
    let saved: UiState = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(saved.theme, Theme::Dark);
    assert_eq!(saved.currency.pinned.as_deref(), Some("KZT"));
}
#[gpui::test]
fn the_chosen_look_is_saved_and_worn_at_once(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let f = backend();
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("ui-state-v1.json");
    let store = SettingsStore::new(f.clone());
    let (relay, _) = Relay::new();
    let (view, cx) = cx.add_window_view(|w, cx| {
        Launcher::with_adapter_and_settings(
            Arc::new(Backend(f)),
            relay,
            Some(path.clone()),
            Some(store),
            w,
            cx,
        )
    });
    for look in [Look::Classic, Look::Frosted, Look::Glass] {
        let write = view.update(cx, |v, cx| {
            v.save_settings_ui(&SettingsEffect::Look(look), cx)
        });
        cx.update(|w, cx| {
            view.update(cx, |v, cx| v.apply_look(w, cx));
            // A test window has no glass to put on, whichever look is chosen.
            assert!(!tezbar_ui::tokens::tokens(w).glass);
        });
        await_ui(&rt, cx, write).unwrap();
        let saved: UiState = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(saved.look, look);
    }
    let write = view.update(cx, |v, cx| {
        v.save_settings_ui(&SettingsEffect::Clarity(Clarity::Tinted), cx)
    });
    await_ui(&rt, cx, write).unwrap();
    let saved: UiState = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!((saved.look, saved.clarity), (Look::Glass, Clarity::Tinted));
}
#[gpui::test]
fn boot_gate_mounts_without_a_launcher_flash_and_finish_is_source_fenced(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let f = backend();
    f.fail_reads.store(1, std::sync::atomic::Ordering::SeqCst);
    let store = SettingsStore::new(f.clone());
    let (relay, mut rx) = Relay::new();
    let injected = store.clone();
    let (view, cx) = cx.add_window_view(|w, cx| {
        Launcher::with_adapter_and_settings(
            Arc::new(Backend(f.clone())),
            relay,
            None,
            Some(injected),
            w,
            cx,
        )
    });
    assert!(!view.read_with(cx, |v, _| v.visible));
    assert!(
        rt.block_on(crate::surfaces::onboarding::boot_gate(store))
            .unwrap()
    );
    assert!(!view.read_with(cx, |v, _| v.visible));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.ready = true;
            v.mount_onboarding(w, cx).unwrap();
        })
    });
    settle(&rt, cx);
    let onboarding = view.read_with(cx, |v, _| v.onboarding.as_ref().unwrap().clone());
    assert!(view.read_with(cx, |v, _| v.onboarding_active));
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.hide(w, cx);
            v.show(w, cx);
        })
    });
    assert_eq!(
        view.read_with(cx, |v, _| v.onboarding.as_ref().unwrap().entity_id()),
        onboarding.entity_id()
    );
    f.fail.store(true, std::sync::atomic::Ordering::SeqCst);
    onboarding.update(cx, |v, cx| v.finish(cx));
    settle(&rt, cx);
    assert!(view.read_with(cx, |v, _| v.onboarding_active));
    f.fail.store(false, std::sync::atomic::Ordering::SeqCst);
    onboarding.update(cx, |v, cx| v.retry_finish(cx));
    settle(&rt, cx);
    let id = rt.block_on(async {
        loop {
            if let Some(Event::OnboardingFinished(id)) = rx.recv().await {
                break id;
            }
        }
    });
    cx.update(|w, cx| {
        view.update(cx, |v, cx| {
            assert!(v.finish_onboarding(id, w, cx));
            assert!(!v.finish_onboarding(id, w, cx));
        })
    });
    assert!(!view.read_with(cx, |v, _| v.onboarding_active));
    assert_eq!(f.config.lock().unwrap()["hasCompletedOnboarding"], true);
}
#[tokio::test]
async fn close_barrier_keeps_latest_failure_and_waits_for_all_parent_writes() {
    let barrier = EffectBarrier::default();
    let old = barrier.begin("ui-state");
    let newer = barrier.begin("ui-state");
    assert!(barrier.finish("ui-state", newer, false));
    assert!(!barrier.finish("ui-state", old, true));
    assert!(barrier.drain().await.is_err());
    let retry = barrier.begin("ui-state");
    assert!(
        tokio::time::timeout(Duration::from_millis(5), barrier.drain())
            .await
            .is_err()
    );
    barrier.finish("ui-state", retry, true);
    barrier.drain().await.unwrap();
}

#[gpui::test]
fn review_layout_changes_coalesce_without_leaving_active_barrier_tickets(cx: &mut TestAppContext) {
    let rt = runtime(cx);
    let entity = cx.new(|_| ());
    let id = entity.entity_id();
    let mut state = m7::State::new(SettingsStore::new(backend()));
    let effect = |width, zoom, reset| SettingsEffect::LauncherLayout {
        width,
        height: None,
        zoom,
        reset,
    };
    let (_, first) = state
        .schedule_layout(id, effect(None, Some(1.05), false))
        .unwrap();
    state.layout_pending = true;
    assert!(
        state
            .schedule_layout(id, effect(Some(800.), None, false))
            .is_none()
    );
    assert!(
        state
            .schedule_layout(id, effect(None, Some(1.15), false))
            .is_none()
    );
    let (_, next, last) = state.queued_layout.take().unwrap();
    assert!(
        matches!(next, SettingsEffect::LauncherLayout { width: Some(800.), zoom: Some(z), .. } if z == 1.15)
    );
    state.barrier.finish("layout", first, false);
    assert!(
        rt.block_on(async {
            tokio::time::timeout(Duration::from_millis(1), state.barrier.drain()).await
        })
        .is_err()
    );
    state.barrier.finish("layout", last, true);
    rt.block_on(state.barrier.drain()).unwrap();
    let merged = m7::merge_layout(effect(None, None, true), effect(None, Some(1.2), false));
    assert!(matches!(
        merged,
        SettingsEffect::LauncherLayout {
            reset: false,
            width: Some(_),
            zoom: Some(1.2),
            ..
        }
    ));
}
#[test]
fn review_failed_start_gate_stays_decided_when_the_core_recovers() {
    let mut state = m7::State::new(SettingsStore::new(backend()));
    state.fail_open();
    assert!(state.decided);
    assert!(matches!(state.boot, m7::Boot::Ready));
}
