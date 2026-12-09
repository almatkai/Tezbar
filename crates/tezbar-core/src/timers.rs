//! Core-owned bounded durable schedules. Never reads extension timer/PID files.
use crate::{
    common::{write_json_atomic, CoreContext},
    host::NotificationSpec,
    instant::reminder,
};
use chrono::{Local, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{path::PathBuf, sync::Arc, time::Duration};
use tokio::sync::{Mutex, Notify};
const MAX_BYTES: u64 = 524_288;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Pending,
    Fired,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub kind: reminder::Kind,
    pub label: String,
    pub created_ms: i64,
    pub due_ms: i64,
    pub duration_ms: Option<i64>,
    pub state: State,
    pub fired_ms: Option<i64>,
    pub scheduled: bool,
}
#[derive(Clone, Serialize, Deserialize)]
struct Store {
    version: u32,
    entries: Vec<Entry>,
}
impl Default for Store {
    fn default() -> Self {
        Self {
            version: 1,
            entries: vec![],
        }
    }
}
struct Inner {
    store: Option<Store>,
    task: Option<tokio::task::JoinHandle<()>>,
}
#[derive(Clone)]
pub struct Timers {
    ctx: CoreContext,
    path: PathBuf,
    inner: Arc<Mutex<Inner>>,
    changed: Arc<Notify>,
}
impl Timers {
    pub fn new(ctx: CoreContext) -> Self {
        Self {
            path: ctx.paths.data_dir.join("timers/v1.json"),
            ctx,
            inner: Arc::new(Mutex::new(Inner {
                store: None,
                task: None,
            })),
            changed: Arc::new(Notify::new()),
        }
    }
    async fn load(&self, inner: &mut Inner) -> Result<(), String> {
        if inner.store.is_some() {
            return Ok(());
        }
        let path = self.path.clone();
        let mut store = tokio::task::spawn_blocking(move || -> Result<Store, String> {
            let meta = match std::fs::metadata(&path) {
                Ok(m) => m,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Store::default()),
                Err(e) => return Err(e.to_string()),
            };
            if meta.len() > MAX_BYTES {
                return Err("Timer store exceeds size limit".into());
            }
            let store: Store =
                serde_json::from_slice(&std::fs::read(path).map_err(|e| e.to_string())?)
                    .map_err(|e| format!("Cannot read timer store: {e}"))?;
            if store.version != 1
                || store.entries.len() > 256
                || store
                    .entries
                    .iter()
                    .filter(|e| e.fired_ms.is_none())
                    .count()
                    > 64
            {
                return Err("Unsupported or invalid timer store".into());
            }
            let mut ids = std::collections::HashSet::new();
            for e in &store.entries {
                if uuid::Uuid::parse_str(&e.id).is_err()
                    || !ids.insert(&e.id)
                    || chrono::DateTime::from_timestamp_millis(e.due_ms).is_none()
                    || (e.state == State::Fired) != e.fired_ms.is_some()
                    || e.label.len() > 256
                    || e.due_ms <= e.created_ms
                    || e.duration_ms
                        .is_some_and(|d| !(1000..=86_400_000).contains(&d))
                {
                    return Err("Invalid timer entry".into());
                }
            }
            Ok(store)
        })
        .await
        .map_err(|e| e.to_string())??;
        // Recover the narrow crash window between OS acceptance and its durable acknowledgement.
        if store
            .entries
            .iter()
            .any(|e| !e.scheduled && e.fired_ms.is_none())
        {
            let ids = self.ctx.host.timer_notification_ids().await?;
            let mut recovered = false;
            for e in &mut store.entries {
                if !e.scheduled && ids.contains(&notification_id(&e.id)) {
                    e.scheduled = true;
                    recovered = true;
                }
            }
            if recovered {
                self.save(&store).await?;
            }
        }
        inner.store = Some(store);
        Ok(())
    }
    async fn save(&self, store: &Store) -> Result<(), String> {
        let value = json!(store);
        if serde_json::to_vec(&value).map_err(|e| e.to_string())?.len() as u64 > MAX_BYTES {
            return Err("Timer store exceeds size limit".into());
        }
        let path = self.path.clone();
        tokio::task::spawn_blocking(move || write_json_atomic(&path, &value))
            .await
            .map_err(|e| e.to_string())?
    }
    pub async fn start(&self) -> Result<(), String> {
        let mut inner = self.inner.lock().await;
        self.load(&mut inner).await?;
        if inner.task.is_some() {
            return Ok(());
        }
        let this = self.clone();
        inner.task = Some(tokio::spawn(async move {
            loop {
                // Notify permit survives a mutation between reconcile and select.
                let delay = match this.reconcile().await {
                    Ok(d) => d,
                    Err(e) => {
                        log::error!("Timer reconciliation failed: {e}");
                        Duration::from_secs(30)
                    }
                };
                tokio::select! {_ = this.changed.notified()=>{},_ = tokio::time::sleep(delay)=>{}}
            }
        }));
        Ok(())
    }
    pub async fn shutdown(&self) {
        if let Some(task) = self.inner.lock().await.task.take() {
            task.abort();
        }
    }
    pub async fn entries(&self) -> Result<Vec<Entry>, String> {
        self.reconcile().await?;
        let inner = self.inner.lock().await;
        let mut entries = inner.store.as_ref().unwrap().entries.clone();
        entries.sort_by_key(|e| (e.fired_ms.is_some(), e.due_ms));
        Ok(entries)
    }
    pub async fn create(&self, query: &str, id: &str) -> Result<Value, String> {
        uuid::Uuid::parse_str(id).map_err(|_| "Invalid timer identity")?;
        let activation_now = Local::now();
        let plan = reminder::parse(query, activation_now)
            .ok_or("Enter a valid future timer, alarm or reminder")?;
        if plan.label.len() > 256 {
            return Err("Reminder label is too long".into());
        }
        self.start().await?;
        let mut inner = self.inner.lock().await;
        self.load(&mut inner).await?;
        let old = inner.store.as_ref().unwrap();
        if old.entries.iter().any(|e| e.id == id) {
            return Ok(json!({"ok":true}));
        }
        if old.entries.iter().filter(|e| e.fired_ms.is_none()).count() >= 64 {
            return Err("You can have up to 64 pending timers".into());
        }
        let mut next = old.clone();
        next.entries.retain(|e| {
            e.fired_ms
                .is_none_or(|f| f > Utc::now().timestamp_millis() - 43_200_000)
        });
        while next.entries.len() >= 256 {
            if let Some(i) = next.entries.iter().position(|e| e.fired_ms.is_some()) {
                next.entries.remove(i);
            } else {
                return Err("Timer history is full".into());
            }
        }
        let mut e = Entry {
            id: id.into(),
            kind: plan.kind,
            label: plan.label,
            created_ms: activation_now.timestamp_millis(),
            due_ms: plan.due_ms,
            duration_ms: plan.duration_ms,
            state: State::Pending,
            fired_ms: None,
            scheduled: false,
        };
        // Durability precedes host scheduling. Failure never acknowledges a lost timer.
        next.entries.push(e.clone());
        self.save(&next).await?;
        inner.store = Some(next.clone());
        let scheduled = self
            .ctx
            .host
            .notify(NotificationSpec::ScheduleTimer {
                id: notification_id(id),
                title: e.label.clone(),
                due_ms: e.due_ms,
            })
            .await;
        let mut warning = scheduled.as_ref().err().cloned();
        if scheduled.is_ok() {
            e.scheduled = true;
            *next.entries.last_mut().unwrap() = e;
            if let Err(error) = self.save(&next).await {
                // Roll back the external request if its ownership cannot be persisted.
                let cleanup = self
                    .ctx
                    .host
                    .notify(NotificationSpec::Remove {
                        id: notification_id(id),
                    })
                    .await;
                if cleanup.is_err() {
                    // The OS accepted it; suppress a second in-process alert even if rollback fails.
                    // On restart the OS identity lookup repairs the durable acknowledgement.
                    inner.store = Some(next.clone());
                }
                warning = Some(
                    "Could not preserve scheduled notification. Timer remains in Tezbar.".into(),
                );
                log::warn!("Timer scheduling state persistence failed: {error}");
            } else {
                inner.store = Some(next);
            }
        }
        drop(inner);
        self.changed.notify_one();
        self.ctx.emit("background-tasks:changed", json!({}));
        Ok(
            json!({"ok":true,"keepOpen":warning.is_some(),"message":warning.map(|e|format!("Set. Only while Tezbar is open. {e}"))}),
        )
    }
    pub async fn remove(&self, id: &str, fired: bool) -> Result<Value, String> {
        let mut inner = self.inner.lock().await;
        self.load(&mut inner).await?;
        let mut next = inner.store.as_ref().unwrap().clone();
        let e = next
            .entries
            .iter()
            .find(|e| e.id == id)
            .ok_or("Timer no longer exists")?;
        if e.fired_ms.is_some() != fired {
            return Err("Timer changed. Refresh the list.".into());
        }
        // Keep ownership when cancellation fails so the user can retry.
        let removal = self
            .ctx
            .host
            .notify(NotificationSpec::Remove {
                id: notification_id(id),
            })
            .await;
        if e.scheduled {
            removal?;
        }
        next.entries.retain(|e| e.id != id);
        self.save(&next).await?;
        inner.store = Some(next);
        drop(inner);
        self.changed.notify_one();
        self.ctx.emit("background-tasks:changed", json!({}));
        Ok(json!({"ok":true,"keepOpen":true}))
    }
    async fn reconcile(&self) -> Result<Duration, String> {
        self.reconcile_at(Utc::now().timestamp_millis()).await
    }
    async fn reconcile_at(&self, now: i64) -> Result<Duration, String> {
        let mut inner = self.inner.lock().await;
        self.load(&mut inner).await?;
        let old = inner.store.as_ref().unwrap();
        let mut next = old.clone();
        next.entries.retain(|e| {
            e.fired_ms
                .is_none_or(|f| now.saturating_sub(f) < 43_200_000)
        });
        let mut due = Vec::new();
        for e in &mut next.entries {
            if e.fired_ms.is_none() && e.due_ms <= now {
                e.state = State::Fired;
                e.fired_ms = Some(now);
                due.push(e.clone());
            }
        }
        if !due.is_empty() || next.entries.len() != old.entries.len() {
            // Claim durably before delivery: at most once, including restart.
            self.save(&next).await?;
            inner.store = Some(next.clone());
            for e in &due {
                if !e.scheduled && now.saturating_sub(e.due_ms) <= 60_000 {
                    if let Err(error) = self
                        .ctx
                        .host
                        .notify(NotificationSpec::TimerAlert {
                            id: notification_id(&e.id),
                            title: e.label.clone(),
                        })
                        .await
                    {
                        log::warn!("Timer alert failed: {error}");
                    }
                }
            }
            self.ctx.emit("background-tasks:changed", json!({}));
        }
        // Wall-clock deadlines need a bounded recheck after sleep or a clock adjustment.
        let ms = next
            .entries
            .iter()
            .filter(|e| e.fired_ms.is_none())
            .map(|e| e.due_ms.saturating_sub(now).max(1) as u64)
            .min()
            .unwrap_or(60_000)
            .min(60_000);
        Ok(Duration::from_millis(ms))
    }
}
fn notification_id(id: &str) -> String {
    format!("tezbar.timer.{id}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{common::CorePaths, host::TestHost};
    fn fixture() -> (tempfile::TempDir, Timers, Arc<TestHost>) {
        let dir = tempfile::tempdir().unwrap();
        let host = Arc::new(TestHost::default());
        let path = dir.path().to_path_buf();
        let ctx = CoreContext::new(
            CorePaths {
                data_dir: path.clone(),
                config_dir: path.clone(),
                resource_dir: path.clone(),
                temp_dir: path.clone(),
                home_dir: path,
            },
            Some(host.clone()),
        );
        (dir, Timers::new(ctx), host)
    }
    fn entry(now: i64, delta: i64) -> Entry {
        Entry {
            id: uuid::Uuid::new_v4().to_string(),
            kind: reminder::Kind::Timer,
            label: "Stretch".into(),
            created_ms: now - 86_400_000,
            due_ms: now + delta,
            duration_ms: Some(1000),
            state: State::Pending,
            fired_ms: None,
            scheduled: false,
        }
    }
    async fn seed(t: &Timers, entries: Vec<Entry>) {
        let store = Store {
            version: 1,
            entries,
        };
        t.save(&store).await.unwrap();
        t.inner.lock().await.store = Some(store);
    }
    #[tokio::test]
    async fn durable_at_most_once_and_stale_silent() {
        let (_dir, t, host) = fixture();
        let now = Utc::now().timestamp_millis();
        let fresh = entry(now, -1000);
        let stale = entry(now, -61000);
        seed(&t, vec![fresh, stale]).await;
        t.reconcile_at(now).await.unwrap();
        t.reconcile_at(now + 1000).await.unwrap();
        assert_eq!(
            host.calls
                .lock()
                .unwrap()
                .iter()
                .filter(|s| s.contains("TimerAlert"))
                .count(),
            1
        );
        let recovered = Timers::new(t.ctx.clone());
        recovered.reconcile_at(now + 2000).await.unwrap();
        assert_eq!(
            host.calls
                .lock()
                .unwrap()
                .iter()
                .filter(|s| s.contains("TimerAlert"))
                .count(),
            1
        );
        assert!(recovered
            .entries()
            .await
            .unwrap()
            .iter()
            .all(|e| e.fired_ms.is_some()));
    }
    #[tokio::test]
    async fn scheduled_delivery_has_no_duplicate_and_prunes() {
        let (_dir, t, host) = fixture();
        let now = Utc::now().timestamp_millis();
        let mut e = entry(now, -1000);
        e.scheduled = true;
        seed(&t, vec![e]).await;
        t.reconcile_at(now).await.unwrap();
        assert!(host.calls.lock().unwrap().is_empty());
        t.reconcile_at(now + 43_200_000).await.unwrap();
        assert!(t
            .inner
            .lock()
            .await
            .store
            .as_ref()
            .unwrap()
            .entries
            .is_empty());
    }
    #[tokio::test]
    async fn cancel_and_dismiss_are_fenced() {
        let (_dir, t, host) = fixture();
        let now = Utc::now().timestamp_millis();
        let mut e = entry(now, 60000);
        e.scheduled = true;
        let id = e.id.clone();
        seed(&t, vec![e]).await;
        assert!(t.remove(&id, true).await.is_err());
        t.remove(&id, false).await.unwrap();
        assert!(host
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|s| s.contains("Remove") && s.contains("tezbar.timer.")));
        let recovered = Timers::new(t.ctx.clone());
        assert!(recovered.entries().await.unwrap().is_empty());
    }
    #[tokio::test]
    async fn create_limit_idempotence_and_activation_time() {
        let (_dir, t, _) = fixture();
        let id = uuid::Uuid::new_v4().to_string();
        let before = Utc::now().timestamp_millis();
        t.create("timer 10 minutes", &id).await.unwrap();
        t.create("timer 10 minutes", &id).await.unwrap();
        t.shutdown().await;
        let entries = t.entries().await.unwrap();
        assert_eq!(entries.len(), 1);
        assert!(entries[0].due_ms >= before + 600000);
        let now = Utc::now().timestamp_millis();
        seed(&t, (0..64).map(|_| entry(now, 600000)).collect()).await;
        assert!(t
            .create("timer 1m", &uuid::Uuid::new_v4().to_string())
            .await
            .unwrap_err()
            .contains("64"));
        t.shutdown().await;
    }
    #[tokio::test]
    async fn corrupt_and_future_schema_never_overwritten() {
        let (_dir, t, _) = fixture();
        std::fs::create_dir_all(t.path.parent().unwrap()).unwrap();
        std::fs::write(&t.path, b"{broken").unwrap();
        assert!(t
            .create("timer 1m", &uuid::Uuid::new_v4().to_string())
            .await
            .is_err());
        assert_eq!(std::fs::read(&t.path).unwrap(), b"{broken");
        std::fs::write(&t.path, b"{\"version\":2,\"entries\":[]}").unwrap();
        assert!(t.entries().await.is_err());
    }
    #[tokio::test]
    async fn failed_persistence_does_not_change_memory() {
        let (_dir, t, _) = fixture();
        let now = Utc::now().timestamp_millis();
        let e = entry(now, 60000);
        let id = e.id.clone();
        seed(&t, vec![e]).await;
        std::fs::remove_file(&t.path).unwrap();
        std::fs::create_dir(&t.path).unwrap();
        assert!(t.remove(&id, false).await.is_err());
        assert_eq!(
            t.inner.lock().await.store.as_ref().unwrap().entries.len(),
            1
        );
    }
}

#[cfg(test)]
mod recovery_tests {
    use super::*;
    use crate::{common::CorePaths, host::TestHost};
    #[tokio::test]
    async fn recovers_os_acceptance_before_store_acknowledgement() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().to_path_buf();
        let host = Arc::new(TestHost::default());
        let ctx = CoreContext::new(
            CorePaths {
                data_dir: p.clone(),
                config_dir: p.clone(),
                resource_dir: p.clone(),
                temp_dir: p.clone(),
                home_dir: p,
            },
            Some(host.clone()),
        );
        let t = Timers::new(ctx);
        let now = Utc::now().timestamp_millis();
        let id = uuid::Uuid::new_v4().to_string();
        let store = Store {
            version: 1,
            entries: vec![Entry {
                id: id.clone(),
                kind: reminder::Kind::Timer,
                label: "Timer".into(),
                created_ms: now - 10000,
                due_ms: now - 1000,
                duration_ms: Some(9000),
                state: State::Pending,
                fired_ms: None,
                scheduled: false,
            }],
        };
        t.save(&store).await.unwrap();
        host.timer_notification_ids
            .lock()
            .unwrap()
            .push(notification_id(&id));
        t.reconcile_at(now).await.unwrap();
        assert!(t.inner.lock().await.store.as_ref().unwrap().entries[0].scheduled);
        assert!(!host
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|s| s.contains("TimerAlert")));
    }
    #[tokio::test]
    async fn store_size_budget_is_enforced_before_decoding() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().to_path_buf();
        let t = Timers::new(CoreContext::new(
            CorePaths {
                data_dir: p.clone(),
                config_dir: p.clone(),
                resource_dir: p.clone(),
                temp_dir: p.clone(),
                home_dir: p,
            },
            None,
        ));
        std::fs::create_dir_all(t.path.parent().unwrap()).unwrap();
        std::fs::write(&t.path, vec![b' '; MAX_BYTES as usize + 1]).unwrap();
        assert!(t.entries().await.unwrap_err().contains("size limit"));
    }
}
