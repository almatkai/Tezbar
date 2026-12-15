//! Lossless handoff to M6–M10. The app owns one inbox; a destination takes its matching intent.
//! Nonces are monotonic per launcher owner. Navigation is emitted by activation, never render.
use serde_json::Value;
use tezbar_ui_model::router::{NewItem, Surface};
/// A secret carried through navigation; `Debug` never prints it, so intents stay safe to log.
#[derive(Clone, PartialEq)]
pub struct SecretText(pub String);
impl std::fmt::Debug for SecretText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretText(<redacted>)")
    }
}
#[derive(Clone, Debug, PartialEq)]
pub enum Payload {
    None,
    Ai {
        prompt: Option<String>,
        cwd: Option<String>,
        resume: Option<String>,
        capture: bool,
    },
    Terminal {
        command: Option<String>,
        cwd: Option<String>,
        session: Option<String>,
        defaults: tezbar_ui_model::ui_state::TerminalDefaults,
    },
    Vault {
        item_id: String,
    },
    /// Opens the Vault with a new draft holding this secret (e.g. a generated password).
    VaultSeed(SecretText),
    Note {
        created_at: u64,
    },
    Extension {
        result: Value,
    },
    New(NewItem),
    Settings {
        tab: String,
    },
    ExtensionPreferences {
        extension: String,
        command: Option<String>,
    },
    Update(UpdateAction),
}
#[derive(Clone, Debug, PartialEq)]
pub enum UpdateAction {
    Check,
    Download,
    Restart,
    Installer(String),
}
pub fn surface_title(surface: &Surface) -> &'static str {
    match surface {
        Surface::Command => "Commands",
        Surface::AiChat => "AI Chat",
        Surface::Terminal => "Terminal",
        Surface::ExtensionRuntime => "Extension",
        Surface::Settings(_) => "Settings",
        Surface::Permissions => "Permissions",
        Surface::Extensions => "Extensions",
        Surface::SystemMonitor => "System Monitor",
        Surface::Indexing => "Indexing",
        Surface::Clipboard => "Clipboard History",
        Surface::Timers => "Timers",
        Surface::Snippets => "Snippets",
        Surface::Notes => "Notes",
        Surface::Vault => "Vault",
        Surface::Emoji => "Emoji",
        Surface::ReleaseNotes => "Release Notes",
        Surface::Onboarding => "Welcome to Tezbar",
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Navigation {
    pub nonce: u64,
    pub surface: Surface,
    pub payload: Payload,
}
#[derive(Default)]
pub struct NavigationInbox {
    pending: std::collections::VecDeque<Navigation>,
}
impl gpui::Global for NavigationInbox {}
impl NavigationInbox {
    /// Every admitted intent remains until its matching surface consumes/acknowledges it.
    /// A full inbox reports backpressure instead of silently replacing an older intent.
    pub fn put(&mut self, intent: Navigation) -> Result<(), String> {
        if intent.surface == Surface::Command {
            return Ok(());
        }
        if self.pending.contains(&intent) {
            return Ok(());
        }
        if self.pending.len() >= 16 {
            return Err("That screen is still opening. Try again shortly.".into());
        }
        self.pending.push_back(intent);
        Ok(())
    }
    pub fn pending(&self) -> Option<&Navigation> {
        self.pending.front()
    }
    pub fn take(&mut self, surface: &Surface) -> Option<Navigation> {
        let index = self
            .pending
            .iter()
            .position(|intent| &intent.surface == surface)?;
        self.pending.remove(index)
    }
    pub fn acknowledge(&mut self, intent: &Navigation) -> bool {
        self.pending
            .iter()
            .position(|pending| pending == intent)
            .and_then(|index| self.pending.remove(index))
            .is_some()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct UpdateIntent {
    pub nonce: u64,
    pub action: UpdateAction,
}
/// Updater work has its own typed owner; it can never be consumed as a Settings route.
#[derive(Default)]
pub struct UpdateInbox {
    next_nonce: u64,
    pending: std::collections::VecDeque<UpdateIntent>,
}
impl gpui::Global for UpdateInbox {}
impl UpdateInbox {
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }
    pub fn put(&mut self, action: UpdateAction) -> Result<u64, String> {
        // An identical outstanding check/download/restart already has an owner. Repeated clicks
        // do not create additional work while the production executor is being mounted.
        if let Some(pending) = self.pending.iter().find(|pending| pending.action == action) {
            return Ok(pending.nonce);
        }
        if self.pending.len() >= 16 {
            return Err("Update requests are still pending. Try again shortly.".into());
        }
        let nonce = self
            .next_nonce
            .checked_add(1)
            .ok_or("Update request limit reached")?;
        self.next_nonce = nonce;
        self.pending.push_back(UpdateIntent { nonce, action });
        Ok(nonce)
    }
    pub fn take(&mut self) -> Option<UpdateIntent> {
        self.pending.pop_front()
    }
}

impl Navigation {
    /// Canonical app:open-surface strings emitted by NativeCore command shortcuts.
    pub fn from_core(value: &Value, nonce: u64) -> Option<Self> {
        let name = value.as_str().or_else(|| value["surface"].as_str())?;
        let (surface, payload) = match name {
            "command" => (Surface::Command, Payload::None),
            "ai-chat" => (Surface::AiChat, Payload::None),
            "terminal" => (Surface::Terminal, Payload::None),
            "extension-runtime" => (
                Surface::ExtensionRuntime,
                Payload::Extension {
                    result: value.clone(),
                },
            ),
            "settings" => (
                Surface::Settings("general".into()),
                Payload::Settings {
                    tab: "general".into(),
                },
            ),
            "settings-ai" => (
                Surface::Settings("ai".into()),
                Payload::Settings { tab: "ai".into() },
            ),
            "settings-extensions" => (
                Surface::Settings("extensions".into()),
                Payload::Settings {
                    tab: "extensions".into(),
                },
            ),
            "permissions" => (Surface::Permissions, Payload::None),
            "extensions" => (Surface::Extensions, Payload::None),
            "system-monitor" => (Surface::SystemMonitor, Payload::None),
            "indexing" => (Surface::Indexing, Payload::None),
            "clipboard" => (Surface::Clipboard, Payload::None),
            "timers" => (Surface::Timers, Payload::None),
            "snippets" => (Surface::Snippets, Payload::None),
            "notes" => (Surface::Notes, Payload::None),
            "vault" => (Surface::Vault, Payload::None),
            "emoji-picker" => (Surface::Emoji, Payload::None),
            "release-notes" => (Surface::ReleaseNotes, Payload::None),
            "onboarding" => (Surface::Onboarding, Payload::None),
            _ => return None,
        };
        Some(Self {
            nonce,
            surface,
            payload,
        })
    }
}

/// Idle time after which reopening the launcher returns to the main search instead of
/// resuming `surface`. The launcher counts the time it stayed hidden. `None` keeps the
/// surface until the user leaves it (setting `0` = Never).
pub fn idle_return_ms(surface: &Surface, config: &Value) -> Option<u64> {
    let (key, default) = match surface {
        Surface::Terminal => ("terminalModeTimeoutMs", 120_000),
        Surface::AiChat => ("aiModeTimeoutMs", 120_000),
        Surface::ExtensionRuntime => ("extensionRuntimeTimeoutMs", 120_000),
        Surface::Settings(_) | Surface::Onboarding => return None,
        _ => ("uiStateRetentionMs", 120_000),
    };
    let ms = config
        .get(key)
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite() && *v >= 0.)
        .map(|v| v as u64)
        .unwrap_or(default);
    (ms > 0).then_some(ms)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn intent(nonce: u64, surface: Surface) -> Navigation {
        Navigation {
            nonce,
            surface,
            payload: Payload::None,
        }
    }
    #[test]
    fn pending_routes_are_preserved_per_surface_and_in_order() {
        let mut inbox = NavigationInbox::default();
        inbox.put(intent(1, Surface::Notes)).unwrap();
        inbox
            .put(intent(2, Surface::Settings("ai".into())))
            .unwrap();
        inbox.put(intent(3, Surface::Notes)).unwrap();
        assert_eq!(inbox.take(&Surface::Notes).unwrap().nonce, 1);
        assert_eq!(inbox.take(&Surface::Notes).unwrap().nonce, 3);
        assert_eq!(
            inbox.take(&Surface::Settings("ai".into())).unwrap().nonce,
            2
        );
        assert!(inbox.pending().is_none());
    }
    #[test]
    fn full_route_inbox_rejects_new_work_without_dropping_admitted_routes() {
        let mut inbox = NavigationInbox::default();
        for nonce in 1..=16 {
            inbox.put(intent(nonce, Surface::Notes)).unwrap();
        }
        assert!(inbox.put(intent(17, Surface::Notes)).is_err());
        for nonce in 1..=16 {
            assert_eq!(inbox.take(&Surface::Notes).unwrap().nonce, nonce);
        }
        let route = intent(18, Surface::Notes);
        inbox.put(route.clone()).unwrap();
        assert!(inbox.acknowledge(&route));
        assert!(!inbox.acknowledge(&route));
    }
    #[test]
    fn update_actions_have_a_separate_ordered_monotonic_owner() {
        let mut navigation = NavigationInbox::default();
        let mut updates = UpdateInbox::default();
        let settings = Surface::Settings("general".into());
        updates.put(UpdateAction::Download).unwrap();
        navigation.put(intent(10, settings.clone())).unwrap();
        updates.put(UpdateAction::Restart).unwrap();
        assert_eq!(navigation.take(&settings).unwrap().nonce, 10);
        assert!(navigation.take(&settings).is_none());
        assert_eq!(
            updates.take(),
            Some(UpdateIntent {
                nonce: 1,
                action: UpdateAction::Download
            })
        );
        assert_eq!(
            updates.take(),
            Some(UpdateIntent {
                nonce: 2,
                action: UpdateAction::Restart
            })
        );
        assert!(updates.take().is_none());
        assert_eq!(updates.put(UpdateAction::Check).unwrap(), 3);
    }
    #[test]
    fn repeated_pending_updates_coalesce_and_command_never_consumes_admission() {
        let mut updates = UpdateInbox::default();
        let mut navigation = NavigationInbox::default();
        for nonce in 1..=64 {
            navigation.put(intent(nonce, Surface::Command)).unwrap();
            assert!(navigation.pending().is_none());
            assert_eq!(updates.put(UpdateAction::Check).unwrap(), 1);
            assert_eq!(updates.put(UpdateAction::Download).unwrap(), 2);
            assert_eq!(updates.put(UpdateAction::Restart).unwrap(), 3);
        }
        for (nonce, action) in [
            (1, UpdateAction::Check),
            (2, UpdateAction::Download),
            (3, UpdateAction::Restart),
        ] {
            assert_eq!(updates.take(), Some(UpdateIntent { nonce, action }));
        }
        assert!(updates.take().is_none());
        assert_eq!(updates.put(UpdateAction::Check).unwrap(), 4);
    }
    #[test]
    fn idle_return_uses_the_setting_for_each_surface() {
        let config = serde_json::json!({
            "terminalModeTimeoutMs": 120_000,
            "aiModeTimeoutMs": 0,
            "extensionRuntimeTimeoutMs": 180_000,
            "uiStateRetentionMs": 30_000,
        });
        assert_eq!(idle_return_ms(&Surface::Terminal, &config), Some(120_000));
        assert_eq!(idle_return_ms(&Surface::AiChat, &config), None);
        assert_eq!(
            idle_return_ms(&Surface::ExtensionRuntime, &config),
            Some(180_000)
        );
        assert_eq!(idle_return_ms(&Surface::Clipboard, &config), Some(30_000));
        assert_eq!(idle_return_ms(&Surface::Onboarding, &config), None);
        let empty = serde_json::json!({});
        assert_eq!(idle_return_ms(&Surface::Terminal, &empty), Some(120_000));
        assert_eq!(idle_return_ms(&Surface::Notes, &empty), Some(120_000));
    }
}
