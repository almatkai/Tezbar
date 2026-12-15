//! Core-owned bounded durable schedules. Never reads extension timer/PID files.
use crate::{
    common::{write_json_atomic, CoreContext},
    host::{AlarmOp, NotificationSpec, SurfaceOp, TimerTrigger},
    instant::reminder,
};
use chrono::{Local, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{path::PathBuf, sync::Arc, time::Duration};
use tokio::sync::{Mutex, Notify};
const MAX_BYTES: u64 = 524_288;
/// A finished timer or alarm rings until stopped, like a clock app, but never forever.
pub const RING_LIMIT_MS: i64 = 600_000;
pub const SNOOZE_MS: i64 = 540_000;
const MAX_LAPS: usize = 100;
/// Only alerts that fire on time ring; a deadline missed while Tezbar was closed stays silent.
const FRESH_MS: i64 = 60_000;
fn valid_sound(sound: &str) -> bool {
    !sound.is_empty()
        && sound.len() <= 64
        && sound
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.'))
        && !sound.contains("..")
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stopwatch {
    /// Wall-clock start of the current run; `None` while stopped.
    pub started_ms: Option<i64>,
    /// Time accumulated by earlier runs.
    pub elapsed_ms: i64,
    /// Cumulative split times, oldest first.
    pub laps: Vec<i64>,
}
impl Stopwatch {
    pub fn total_ms(&self, now: i64) -> i64 {
        self.elapsed_ms
            + self
                .started_ms
                .map(|s| now.saturating_sub(s).max(0))
                .unwrap_or(0)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Pending,
    Paused,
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
    /// Durable cancellation intent. Never deliver fallback after this is committed.
    #[serde(default)]
    pub cancel_requested: bool,
    /// Frozen relative duration. Absent in v1 stores written before pause support.
    #[serde(default)]
    pub paused_remaining_ms: Option<i64>,
    /// Durable intent to remove an OS request before a paused timer may resume.
    #[serde(default)]
    pub pause_cleanup: bool,
    /// Alert sound chosen when the timer was set; `None` uses the default sound.
    #[serde(default)]
    pub sound: Option<String>,
    /// A fired timer or alarm whose sound is still playing until Stop.
    #[serde(default)]
    pub ringing: bool,
}
impl Entry {
    pub fn pausable(&self) -> bool {
        !self.cancel_requested && self.fired_ms.is_none() && self.duration_ms.is_some()
    }
    pub fn remaining_ms(&self, now: i64) -> i64 {
        self.paused_remaining_ms
            .unwrap_or_else(|| self.due_ms.saturating_sub(now))
            .max(0)
    }
}
#[derive(Clone, Serialize, Deserialize)]
struct Store {
    version: u32,
    entries: Vec<Entry>,
    /// Default alert sound for new timers and alarms.
    #[serde(default)]
    sound: Option<String>,
    #[serde(default)]
    stopwatch: Stopwatch,
}
impl Default for Store {
    fn default() -> Self {
        Self {
            version: 1,
            entries: vec![],
            sound: None,
            stopwatch: Stopwatch::default(),
        }
    }
}
struct Inner {
    store: Option<Store>,
    task: Option<tokio::task::JoinHandle<()>>,
    scheduling: std::collections::HashSet<String>,
    cleaning: std::collections::HashSet<String>,
    /// The ringing alert whose sound the host is currently looping: (entry id, sound).
    ringing: Option<(String, Option<String>)>,
}
/// The newest ringing entry owns the speaker.
fn ringing_alert(store: &Store) -> Option<(String, Option<String>)> {
    store
        .entries
        .iter()
        .filter(|e| e.ringing && !e.cancel_requested)
        .max_by_key(|e| e.fired_ms.unwrap_or(0))
        .map(|e| (e.id.clone(), e.sound.clone().or_else(|| store.sound.clone())))
}
#[derive(Clone)]
pub struct Timers {
    ctx: CoreContext,
    path: PathBuf,
    inner: Arc<Mutex<Inner>>,
    changed: Arc<Notify>,
    #[cfg(test)]
    fail_save: Arc<std::sync::atomic::AtomicUsize>,
}
impl Timers {
    pub fn new(ctx: CoreContext) -> Self {
        Self {
            path: ctx.paths.data_dir.join("timers/v1.json"),
            ctx,
            inner: Arc::new(Mutex::new(Inner {
                store: None,
                task: None,
                scheduling: Default::default(),
                cleaning: Default::default(),
                ringing: None,
            })),
            changed: Arc::new(Notify::new()),
            #[cfg(test)]
            fail_save: Default::default(),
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
                    || (e.state == State::Paused) != e.paused_remaining_ms.is_some()
                    || (e.pause_cleanup && e.state != State::Paused)
                    || e.paused_remaining_ms.is_some_and(|ms| {
                        !(0..=86_400_000).contains(&ms) || e.duration_ms.is_none()
                    })
                    || e.label.len() > 256
                    || e.due_ms <= e.created_ms
                    || e.duration_ms
                        .is_some_and(|d| !(1000..=86_400_000).contains(&d))
                    || e.sound.as_deref().is_some_and(|s| !valid_sound(s))
                    || (e.ringing && e.fired_ms.is_none())
                {
                    return Err("Invalid timer entry".into());
                }
            }
            if store.sound.as_deref().is_some_and(|s| !valid_sound(s))
                || store.stopwatch.laps.len() > MAX_LAPS
            {
                return Err("Invalid timer settings".into());
            }
            Ok(store)
        })
        .await
        .map_err(|e| e.to_string())??;
        // Recover the narrow crash window between OS acceptance and its durable acknowledgement.
        if store
            .entries
            .iter()
            .any(|e| !e.scheduled && !e.cancel_requested && e.state == State::Pending)
        {
            let ids = self.ctx.host.timer_notification_ids().await?;
            let mut recovered = false;
            for e in &mut store.entries {
                if !e.cancel_requested
                    && e.state == State::Pending
                    && !e.scheduled
                    && ids.contains(&notification_id(&e.id))
                {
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
        #[cfg(test)]
        if self.fail_save.fetch_update(
            std::sync::atomic::Ordering::SeqCst,
            std::sync::atomic::Ordering::SeqCst,
            |n| n.checked_sub(1),
        ) == Ok(1)
        {
            return Err("Injected persistence failure".into());
        }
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
        let mut inner = self.inner.lock().await;
        if let Some(task) = inner.task.take() {
            task.abort();
        }
        if inner.ringing.take().is_some() {
            drop(inner);
            let _ = self.ctx.host.alarm(AlarmOp::Stop).await;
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
        self.create_with(query, id, None).await
    }
    /// Same grammar as search, with the alert sound picked on the Timers screen.
    pub async fn create_with(
        &self,
        query: &str,
        id: &str,
        sound: Option<String>,
    ) -> Result<Value, String> {
        uuid::Uuid::parse_str(id).map_err(|_| "Invalid timer identity")?;
        let activation_now = Local::now();
        let plan = reminder::parse(query, activation_now)
            .ok_or("Enter a valid future timer, alarm or reminder")?;
        self.create_plan(plan, id, activation_now.timestamp_millis(), sound)
            .await
    }
    async fn create_plan(
        &self,
        plan: reminder::Plan,
        id: &str,
        created_ms: i64,
        sound: Option<String>,
    ) -> Result<Value, String> {
        if plan.label.len() > 256 {
            return Err("Reminder label is too long".into());
        }
        if sound.as_deref().is_some_and(|s| !valid_sound(s)) {
            return Err("Unknown alert sound".into());
        }
        self.start().await?;
        let mut inner = self.inner.lock().await;
        self.load(&mut inner).await?;
        let old = inner.store.as_ref().unwrap();
        if let Some(e) = old.entries.iter().find(|e| e.id == id) {
            // A repeat while the first submission is in flight: that reply owns the notice.
            if inner.scheduling.contains(id) {
                return Ok(json!({"ok":true}));
            }
            let message = if e.cancel_requested {
                Some("Cancellation requested")
            } else if !e.scheduled && e.fired_ms.is_none() {
                Some("Set. It will ring only while Tezbar is running.")
            } else {
                None
            };
            return Ok(json!({"ok":true,"keepOpen":message.is_some(),"message":message}));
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
        let e = Entry {
            id: id.into(),
            kind: plan.kind,
            label: plan.label,
            created_ms,
            due_ms: plan.due_ms,
            duration_ms: plan.duration_ms,
            state: State::Pending,
            fired_ms: None,
            scheduled: false,
            cancel_requested: false,
            paused_remaining_ms: None,
            pause_cleanup: false,
            sound,
            ringing: false,
        };
        // Durability precedes host scheduling. Failure never acknowledges a lost timer.
        next.entries.push(e.clone());
        self.save(&next).await?;
        inner.store = Some(next);
        inner.scheduling.insert(id.into());
        drop(inner);
        self.changed.notify_one();
        self.schedule(e, true).await
    }
    /// A single in-flight submission per identity fences create/resume against pause/delete.
    async fn schedule(&self, e: Entry, announce: bool) -> Result<Value, String> {
        let id = e.id.as_str();
        let scheduled = self
            .ctx
            .host
            .notify(NotificationSpec::ScheduleTimer {
                id: notification_id(id),
                title: e.label.clone(),
                due_ms: e.due_ms,
                trigger: if e.duration_ms.is_some() {
                    TimerTrigger::Relative
                } else {
                    TimerTrigger::Absolute
                },
            })
            .await;
        let mut inner = self.inner.lock().await;
        inner.scheduling.remove(id);
        let mut next = inner.store.as_ref().unwrap().clone();
        let cancelled = next
            .entries
            .iter()
            .find(|e| e.id == id)
            .is_none_or(|e| e.cancel_requested || e.fired_ms.is_some());
        let paused = next
            .entries
            .iter()
            .any(|e| e.id == id && e.state == State::Paused);
        let fallback = scheduled.is_err();
        let mut warning = scheduled.err().and_then(|error| {
            log::info!("Timer notification not scheduled: {error}");
            // Say it once, when the timer is set, in plain words; never echo host errors.
            announce.then(|| fallback_notice(&error))
        });
        if !cancelled && !paused && !fallback {
            let entry = next.entries.iter_mut().find(|e| e.id == id).unwrap();
            entry.scheduled = true;
            // Keep OS ownership in memory on failed acknowledgement. Restart recovers
            // the same identity from pending/delivered requests; never create a second alert.
            if let Err(error) = self.save(&next).await {
                warning = Some("Set. Notification status could not be saved; keep Tezbar open and check Timers.".into());
                log::warn!("Timer scheduling acknowledgement failed: {error}");
            }
            inner.store = Some(next);
        }
        drop(inner);
        if cancelled {
            self.finish_cancel(id).await?;
            warning = Some("Cancellation requested.".into());
        } else if paused {
            self.finish_pause(id).await?;
        }
        self.changed.notify_one();
        self.ctx.emit("background-tasks:changed", json!({}));
        Ok(json!({"ok":true,"keepOpen":cancelled || warning.is_some(),"message":warning}))
    }
    pub async fn pause(&self, id: &str) -> Result<Value, String> {
        let mut inner = self.inner.lock().await;
        self.load(&mut inner).await?;
        let mut next = inner.store.as_ref().unwrap().clone();
        let e = next
            .entries
            .iter_mut()
            .find(|e| e.id == id)
            .ok_or("Timer no longer exists")?;
        if !e.pausable() {
            return Err("This schedule cannot be paused".into());
        }
        if e.state != State::Paused {
            e.paused_remaining_ms = Some(
                e.remaining_ms(Utc::now().timestamp_millis())
                    .min(86_400_000),
            );
            e.state = State::Paused;
            e.pause_cleanup = true;
            // Persist no-fire intent before removing the OS notification.
            self.save(&next).await?;
            inner.store = Some(next);
        }
        drop(inner);
        self.changed.notify_one();
        self.ctx.emit("background-tasks:changed", json!({}));
        self.finish_pause(id).await?;
        Ok(json!({"ok":true,"keepOpen":true}))
    }
    async fn finish_pause(&self, id: &str) -> Result<(), String> {
        let mut inner = self.inner.lock().await;
        if !inner
            .store
            .as_ref()
            .unwrap()
            .entries
            .iter()
            .any(|e| e.id == id && e.pause_cleanup && !e.cancel_requested)
        {
            return Ok(());
        }
        if inner.scheduling.contains(id) || inner.cleaning.contains(id) {
            return Ok(());
        }
        inner.cleaning.insert(id.into());
        drop(inner);
        let removal = self
            .ctx
            .host
            .notify(NotificationSpec::Remove {
                id: notification_id(id),
            })
            .await;
        let mut inner = self.inner.lock().await;
        inner.cleaning.remove(id);
        removal?;
        let mut next = inner.store.as_ref().unwrap().clone();
        if let Some(e) = next.entries.iter_mut().find(|e| e.id == id) {
            e.scheduled = false;
            e.pause_cleanup = false;
        }
        self.save(&next).await?;
        inner.store = Some(next);
        self.changed.notify_one();
        Ok(())
    }
    pub async fn resume(&self, id: &str) -> Result<Value, String> {
        self.start().await?;
        self.finish_pause(id).await?;
        let mut inner = self.inner.lock().await;
        let mut next = inner.store.as_ref().unwrap().clone();
        let e = next
            .entries
            .iter_mut()
            .find(|e| e.id == id)
            .ok_or("Timer no longer exists")?;
        if !e.pausable() {
            return Err("This schedule cannot be resumed".into());
        }
        if e.state != State::Paused {
            return Ok(json!({"ok":true,"keepOpen":true}));
        }
        if e.pause_cleanup || inner.scheduling.contains(id) || inner.cleaning.contains(id) {
            return Err("Timer notification cleanup is pending. Try again.".into());
        }
        e.due_ms = Utc::now()
            .timestamp_millis()
            .saturating_add(e.paused_remaining_ms.unwrap_or(0).max(1));
        e.paused_remaining_ms = None;
        e.state = State::Pending;
        e.scheduled = false;
        let e = e.clone();
        self.save(&next).await?;
        inner.store = Some(next);
        inner.scheduling.insert(id.into());
        drop(inner);
        self.changed.notify_one();
        self.schedule(e, false).await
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
        // Commit intent BEFORE touching the OS. A crash or failed final delete can
        // only leave a retryable cancellation, never a scheduled=true silent timer.
        next.entries
            .iter_mut()
            .find(|e| e.id == id)
            .unwrap()
            .cancel_requested = true;
        self.save(&next).await?;
        inner.store = Some(next);
        drop(inner);
        self.changed.notify_one();
        // Silence first: a failed OS cleanup must not leave a deleted alarm ringing.
        self.sync_alarm().await;
        self.finish_cancel(id).await?;
        self.ctx.emit("background-tasks:changed", json!({}));
        Ok(json!({"ok":true,"keepOpen":true}))
    }
    /// Stop ringing: one alert, or every ringing alert when `id` is `None`.
    pub async fn stop(&self, id: Option<&str>) -> Result<Value, String> {
        let mut inner = self.inner.lock().await;
        self.load(&mut inner).await?;
        let mut next = inner.store.as_ref().unwrap().clone();
        let mut changed = false;
        for e in &mut next.entries {
            if e.ringing && id.is_none_or(|id| id == e.id) {
                e.ringing = false;
                changed = true;
            }
        }
        if changed {
            self.save(&next).await?;
            inner.store = Some(next);
        }
        drop(inner);
        self.sync_alarm().await;
        self.ctx.emit("background-tasks:changed", json!({}));
        Ok(json!({"ok":true,"keepOpen":true}))
    }
    /// Stop a ringing alert and ring again after the snooze interval.
    pub async fn snooze(&self, id: &str) -> Result<Value, String> {
        let entry = {
            let mut inner = self.inner.lock().await;
            self.load(&mut inner).await?;
            inner
                .store
                .as_ref()
                .unwrap()
                .entries
                .iter()
                .find(|e| e.id == id)
                .cloned()
                .ok_or("Timer no longer exists")?
        };
        self.stop(Some(id)).await?;
        let now = Utc::now().timestamp_millis();
        let plan = reminder::Plan {
            kind: reminder::Kind::Timer,
            label: entry.label,
            due_ms: now + SNOOZE_MS,
            duration_ms: Some(SNOOZE_MS),
        };
        self.create_plan(plan, &uuid::Uuid::new_v4().to_string(), now, entry.sound)
            .await?;
        Ok(json!({"ok":true,"keepOpen":true,"message":"Snoozed for 9 minutes"}))
    }
    pub async fn set_sound(&self, sound: &str) -> Result<Value, String> {
        if !valid_sound(sound) {
            return Err("Unknown alert sound".into());
        }
        let mut inner = self.inner.lock().await;
        self.load(&mut inner).await?;
        let mut next = inner.store.as_ref().unwrap().clone();
        next.sound = Some(sound.into());
        self.save(&next).await?;
        inner.store = Some(next);
        Ok(json!({"ok":true,"keepOpen":true}))
    }
    /// Play a sound once so it can be chosen by ear.
    pub async fn preview(&self, sound: &str) -> Result<Value, String> {
        if !valid_sound(sound) {
            return Err("Unknown alert sound".into());
        }
        self.ctx
            .host
            .alarm(AlarmOp::Chime {
                sound: Some(sound.into()),
            })
            .await?;
        Ok(json!({"ok":true,"keepOpen":true}))
    }
    /// `toggle` starts or pauses, `lap` records a split, `reset` clears.
    pub async fn stopwatch(&self, action: &str) -> Result<Value, String> {
        let now = Utc::now().timestamp_millis();
        let mut inner = self.inner.lock().await;
        self.load(&mut inner).await?;
        let mut next = inner.store.as_ref().unwrap().clone();
        let sw = &mut next.stopwatch;
        match action {
            "toggle" => {
                if let Some(started) = sw.started_ms.take() {
                    sw.elapsed_ms += now.saturating_sub(started).max(0);
                } else {
                    sw.started_ms = Some(now);
                }
            }
            "lap" => {
                if sw.started_ms.is_none() {
                    return Err("Start the stopwatch first".into());
                }
                if sw.laps.len() >= MAX_LAPS {
                    sw.laps.remove(0);
                }
                let total = sw.total_ms(now);
                sw.laps.push(total);
            }
            "reset" => *sw = Stopwatch::default(),
            _ => return Err("Unknown stopwatch action".into()),
        }
        self.save(&next).await?;
        inner.store = Some(next);
        Ok(json!({"ok":true,"keepOpen":true}))
    }
    /// Everything the Timers screen renders: schedules, default sound and stopwatch.
    pub async fn state(&self) -> Result<Value, String> {
        let entries = self.entries().await?;
        let inner = self.inner.lock().await;
        let store = inner.store.as_ref().unwrap();
        Ok(json!({
            "entries": entries,
            "sound": store.sound,
            "stopwatch": store.stopwatch,
            "now": Utc::now().timestamp_millis(),
        }))
    }
    /// Bring the host speaker in line with the durable ringing state.
    async fn sync_alarm(&self) {
        let mut inner = self.inner.lock().await;
        let Some(store) = inner.store.as_ref() else {
            return;
        };
        let wanted = ringing_alert(store);
        if wanted == inner.ringing {
            return;
        }
        inner.ringing = wanted.clone();
        drop(inner);
        let op = match wanted {
            Some((_, sound)) => AlarmOp::Ring { sound },
            None => AlarmOp::Stop,
        };
        if let Err(error) = self.ctx.host.alarm(op).await {
            log::warn!("Timer alarm sound failed: {error}");
        }
    }
    async fn finish_cancel(&self, id: &str) -> Result<(), String> {
        let mut inner = self.inner.lock().await;
        if !inner
            .store
            .as_ref()
            .unwrap()
            .entries
            .iter()
            .any(|e| e.id == id && e.cancel_requested)
        {
            return Ok(());
        }
        if inner.scheduling.contains(id) || inner.cleaning.contains(id) {
            // The in-flight submission owns cleanup; deleting this tombstone early
            // could let that submission resurrect a cancelled timer.
            return Ok(());
        }
        inner.cleaning.insert(id.into());
        drop(inner);
        let removal = self
            .ctx
            .host
            .notify(NotificationSpec::Remove {
                id: notification_id(id),
            })
            .await;
        let mut inner = self.inner.lock().await;
        inner.cleaning.remove(id);
        // scheduled=false can still mean OS acceptance without a durable acknowledgement,
        // including cancellation during submission. Only the host knows when future
        // scheduling is impossible; never discard its cleanup failure here.
        removal?;
        let mut next = inner.store.as_ref().unwrap().clone();
        next.entries.retain(|e| e.id != id);
        self.save(&next).await?;
        inner.store = Some(next);
        Ok(())
    }
    async fn reconcile(&self) -> Result<Duration, String> {
        self.reconcile_at(Utc::now().timestamp_millis()).await
    }
    async fn reconcile_at(&self, now: i64) -> Result<Duration, String> {
        let mut inner = self.inner.lock().await;
        self.load(&mut inner).await?;
        let paused: Vec<_> = inner
            .store
            .as_ref()
            .unwrap()
            .entries
            .iter()
            .filter(|e| e.pause_cleanup && !e.cancel_requested)
            .map(|e| e.id.clone())
            .collect();
        let cancelled: Vec<_> = inner
            .store
            .as_ref()
            .unwrap()
            .entries
            .iter()
            .filter(|e| e.cancel_requested)
            .map(|e| e.id.clone())
            .collect();
        drop(inner);
        for id in paused {
            if let Err(error) = self.finish_pause(&id).await {
                log::warn!("Paused timer cleanup failed: {error}");
            }
        }
        for id in cancelled {
            if let Err(error) = self.finish_cancel(&id).await {
                log::warn!("Timer cancellation cleanup failed: {error}");
            }
        }
        let mut inner = self.inner.lock().await;
        let old = inner.store.as_ref().unwrap();
        let mut next = old.clone();
        next.entries.retain(|e| {
            e.cancel_requested
                || e.fired_ms
                    .is_none_or(|f| now.saturating_sub(f) < 43_200_000)
        });
        let mut due = Vec::new();
        let mut silenced = false;
        for e in &mut next.entries {
            if !e.cancel_requested
                && e.state == State::Pending
                && !inner.scheduling.contains(&e.id)
                && e.fired_ms.is_none()
                && e.due_ms <= now
            {
                e.state = State::Fired;
                e.fired_ms = Some(now);
                // Timers and alarms ring until stopped; reminders chime once.
                e.ringing = e.kind != reminder::Kind::Reminder
                    && now.saturating_sub(e.due_ms) <= FRESH_MS;
                due.push(e.clone());
            } else if e.ringing
                && e
                    .fired_ms
                    .is_some_and(|f| now.saturating_sub(f) >= RING_LIMIT_MS)
            {
                e.ringing = false;
                silenced = true;
            }
        }
        if !due.is_empty() || silenced || next.entries.len() != old.entries.len() {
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
            .filter(|e| {
                !e.cancel_requested
                    && e.state == State::Pending
                    && !inner.scheduling.contains(&e.id)
                    && e.fired_ms.is_none()
            })
            .map(|e| e.due_ms.saturating_sub(now).max(1))
            .chain(next.entries.iter().filter(|e| e.ringing).map(|e| {
                (e.fired_ms.unwrap_or(now) + RING_LIMIT_MS)
                    .saturating_sub(now)
                    .max(1)
            }))
            .min()
            .unwrap_or(60_000)
            .min(60_000) as u64;
        let ring = due.iter().any(|e| e.ringing);
        let chime = due
            .iter()
            .find(|e| e.kind == reminder::Kind::Reminder && now.saturating_sub(e.due_ms) <= FRESH_MS)
            .map(|e| e.sound.clone().or_else(|| next.sound.clone()));
        drop(inner);
        if ring {
            // A real alarm: bring Tezbar forward on the Timers screen with Stop at hand.
            if let Err(error) = self.ctx.host.surface(SurfaceOp::ShowLauncher).await {
                log::info!("Timer could not show the launcher: {error}");
            }
            self.ctx.emit("app:open-surface", json!("timers"));
        } else if let Some(sound) = chime {
            if let Err(error) = self.ctx.host.alarm(AlarmOp::Chime { sound }).await {
                log::warn!("Reminder chime failed: {error}");
            }
        }
        self.sync_alarm().await;
        Ok(Duration::from_millis(ms))
    }
}
/// Plain-language set-time notice when the OS cannot hold the alert for us.
fn fallback_notice(error: &str) -> String {
    if error.contains("permission") {
        "Set. Notifications are off for Tezbar, so it will ring only while Tezbar is running.".into()
    } else {
        "Set. It will ring only while Tezbar is running.".into()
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
            cancel_requested: false,
            paused_remaining_ms: None,
            pause_cleanup: false,
            sound: None,
            ringing: false,
        }
    }
    async fn seed(t: &Timers, entries: Vec<Entry>) {
        let store = Store {
            entries,
            ..Store::default()
        };
        t.save(&store).await.unwrap();
        t.inner.lock().await.store = Some(store);
    }
    #[tokio::test]
    async fn pause_removes_request_freezes_and_never_fires_even_after_restart() {
        let (_dir, t, host) = fixture();
        let now = Utc::now().timestamp_millis();
        let mut e = entry(now, 60_000);
        e.scheduled = true;
        let id = e.id.clone();
        seed(&t, vec![e]).await;
        t.pause(&id).await.unwrap();
        let paused = t.entries().await.unwrap().remove(0);
        assert_eq!(paused.state, State::Paused);
        assert!((59_000..=60_000).contains(&paused.remaining_ms(now)));
        assert!(!paused.scheduled && !paused.pause_cleanup);
        assert!(host
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|c| c.contains("Remove")));
        let restarted = Timers::new(t.ctx.clone());
        assert_eq!(
            restarted.reconcile_at(now + 120_000).await.unwrap(),
            Duration::from_secs(60)
        );
        let e = restarted.entries().await.unwrap().remove(0);
        assert_eq!(e.state, State::Paused);
        assert_eq!(e.remaining_ms(now + 120_000), paused.remaining_ms(now));
        assert!(!host
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|c| c.contains("TimerAlert")));
    }
    #[tokio::test]
    async fn resume_reschedules_frozen_duration_once() {
        let (_dir, t, host) = fixture();
        let now = Utc::now().timestamp_millis();
        let mut e = entry(now, 60_000);
        e.state = State::Paused;
        e.paused_remaining_ms = Some(20_000);
        let id = e.id.clone();
        seed(&t, vec![e]).await;
        t.resume(&id).await.unwrap();
        t.resume(&id).await.unwrap();
        t.shutdown().await;
        let resumed = t.entries().await.unwrap().remove(0);
        assert_eq!(resumed.state, State::Pending);
        assert!(resumed.scheduled && resumed.paused_remaining_ms.is_none());
        assert!((now + 20_000..=Utc::now().timestamp_millis() + 20_000).contains(&resumed.due_ms));
        assert_eq!(
            host.calls
                .lock()
                .unwrap()
                .iter()
                .filter(|c| c.contains("ScheduleTimer"))
                .count(),
            1
        );
    }
    #[tokio::test]
    async fn failed_pause_cleanup_is_durable_no_fire_and_cannot_resume_until_clean() {
        let (_dir, t, host) = fixture();
        let now = Utc::now().timestamp_millis();
        let e = entry(now, 1000);
        let id = e.id.clone();
        seed(&t, vec![e]).await;
        *host.notification_handler.lock().unwrap() =
            Some(Arc::new(|_| Box::pin(async { Err("OS busy".into()) })));
        assert!(t.pause(&id).await.is_err());
        let restarted = Timers::new(t.ctx.clone());
        restarted.reconcile_at(now + 2000).await.unwrap();
        assert!(restarted.entries().await.unwrap()[0].pause_cleanup);
        assert!(restarted.resume(&id).await.is_err());
        restarted.shutdown().await;
        assert!(!host
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|c| c.contains("TimerAlert") || c.contains("ScheduleTimer")));
        *host.notification_handler.lock().unwrap() = None;
        restarted.resume(&id).await.unwrap();
        restarted.shutdown().await;
        assert!(restarted.entries().await.unwrap()[0].scheduled);
    }
    #[tokio::test]
    async fn pause_persistence_failure_before_os_removal_keeps_running() {
        let (_dir, t, host) = fixture();
        let now = Utc::now().timestamp_millis();
        let e = entry(now, 60_000);
        let id = e.id.clone();
        seed(&t, vec![e]).await;
        t.fail_save.store(1, std::sync::atomic::Ordering::SeqCst);
        assert!(t.pause(&id).await.is_err());
        assert_eq!(t.entries().await.unwrap()[0].state, State::Pending);
        assert!(host.calls.lock().unwrap().is_empty());
    }
    #[tokio::test]
    async fn pause_ack_save_failure_and_resume_save_failure_preserve_paused_store() {
        let (_dir, t, host) = fixture();
        let now = Utc::now().timestamp_millis();
        let e = entry(now, 1000);
        let id = e.id.clone();
        seed(&t, vec![e]).await;
        t.fail_save.store(2, std::sync::atomic::Ordering::SeqCst);
        assert!(t.pause(&id).await.is_err());
        let restarted = Timers::new(t.ctx.clone());
        restarted.reconcile_at(now + 2000).await.unwrap();
        assert_eq!(restarted.entries().await.unwrap()[0].state, State::Paused);
        restarted
            .fail_save
            .store(1, std::sync::atomic::Ordering::SeqCst);
        assert!(restarted.resume(&id).await.is_err());
        restarted.shutdown().await;
        assert_eq!(restarted.entries().await.unwrap()[0].state, State::Paused);
        assert!(!host
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|c| c.contains("TimerAlert") || c.contains("ScheduleTimer")));
    }
    #[tokio::test]
    async fn resume_racing_cancel_is_fenced_and_cleans_new_os_request() {
        let (_dir, t, host) = fixture();
        let now = Utc::now().timestamp_millis();
        let mut e = entry(now, 60_000);
        e.state = State::Paused;
        e.paused_remaining_ms = Some(60_000);
        let id = e.id.clone();
        seed(&t, vec![e]).await;
        let (started, release) = delay_schedule(&host, true);
        let pending = {
            let t = t.clone();
            let id = id.clone();
            tokio::spawn(async move { t.resume(&id).await })
        };
        started.notified().await;
        t.remove(&id, false).await.unwrap();
        release.notify_one();
        pending.await.unwrap().unwrap();
        t.shutdown().await;
        assert!(t.entries().await.unwrap().is_empty());
        let calls = host.calls.lock().unwrap();
        assert_eq!(
            calls.iter().filter(|c| c.contains("ScheduleTimer")).count(),
            1
        );
        assert!(calls.iter().any(|c| c.contains("Remove")));
        assert!(!calls.iter().any(|c| c.contains("TimerAlert")));
    }
    #[tokio::test]
    async fn pause_during_submission_cannot_be_resumed_until_submission_cleanup() {
        let (_dir, t, host) = fixture();
        let (started, release) = delay_schedule(&host, true);
        let id = uuid::Uuid::new_v4().to_string();
        let pending = {
            let t = t.clone();
            let id = id.clone();
            tokio::spawn(async move { t.create("timer 10m", &id).await })
        };
        started.notified().await;
        t.pause(&id).await.unwrap();
        t.pause(&id).await.unwrap();
        assert!(t.resume(&id).await.is_err());
        release.notify_one();
        pending.await.unwrap().unwrap();
        t.shutdown().await;
        let e = t.entries().await.unwrap().remove(0);
        assert_eq!(e.state, State::Paused);
        assert!(!e.scheduled && !e.pause_cleanup);
        assert_eq!(
            host.calls
                .lock()
                .unwrap()
                .iter()
                .filter(|c| c.contains("ScheduleTimer"))
                .count(),
            1
        );
    }
    #[tokio::test]
    async fn resume_racing_pause_cannot_acknowledge_or_fire_the_new_request() {
        let (_dir, t, host) = fixture();
        let now = Utc::now().timestamp_millis();
        let mut e = entry(now, 60_000);
        e.state = State::Paused;
        e.paused_remaining_ms = Some(30_000);
        let id = e.id.clone();
        seed(&t, vec![e]).await;
        let (started, release) = delay_schedule(&host, true);
        let pending = {
            let t = t.clone();
            let id = id.clone();
            tokio::spawn(async move { t.resume(&id).await })
        };
        started.notified().await;
        t.pause(&id).await.unwrap();
        assert!(t.resume(&id).await.is_err());
        release.notify_one();
        pending.await.unwrap().unwrap();
        t.shutdown().await;
        t.reconcile_at(now + 120_000).await.unwrap();
        let e = t.entries().await.unwrap().remove(0);
        assert_eq!(e.state, State::Paused);
        assert!(!e.scheduled && !e.pause_cleanup && e.fired_ms.is_none());
        let calls = host.calls.lock().unwrap();
        assert_eq!(
            calls.iter().filter(|c| c.contains("ScheduleTimer")).count(),
            1
        );
        assert!(calls.iter().any(|c| c.contains("Remove")));
        assert!(!calls.iter().any(|c| c.contains("TimerAlert")));
    }
    #[test]
    fn fallback_notice_is_plain_language() {
        let denied = fallback_notice("Notification permission was not granted");
        assert!(denied.contains("Notifications are off") && !denied.contains("granted"));
        let unsupported = fallback_notice("Scheduled notifications require the packaged app.");
        assert_eq!(unsupported, "Set. It will ring only while Tezbar is running.");
    }
    #[tokio::test]
    async fn resume_with_denied_os_scheduling_retains_durable_fallback() {
        let (_dir, t, host) = fixture();
        let now = Utc::now().timestamp_millis();
        let mut e = entry(now, 60_000);
        e.state = State::Paused;
        e.paused_remaining_ms = Some(10_000);
        let id = e.id.clone();
        seed(&t, vec![e]).await;
        *host.notification_handler.lock().unwrap() = Some(Arc::new(|_| {
            Box::pin(async { Err("Permission denied".into()) })
        }));
        let result = t.resume(&id).await.unwrap();
        t.shutdown().await;
        // The fallback was announced when the timer was set; resume stays quiet.
        assert!(result["message"].is_null());
        let e = t.entries().await.unwrap().remove(0);
        assert_eq!(e.state, State::Pending);
        assert!(!e.scheduled);
        *host.notification_handler.lock().unwrap() = None;
        t.reconcile_at(e.due_ms + 1).await.unwrap();
        t.reconcile_at(e.due_ms + 2).await.unwrap();
        assert_eq!(
            host.calls
                .lock()
                .unwrap()
                .iter()
                .filter(|c| c.contains("TimerAlert"))
                .count(),
            1
        );
    }
    #[tokio::test]
    async fn clock_time_schedules_are_not_pausable_and_legacy_store_loads() {
        let (_dir, t, _host) = fixture();
        let now = Utc::now().timestamp_millis();
        let mut e = entry(now, 60_000);
        e.duration_ms = None;
        let id = e.id.clone();
        let mut legacy = json!(Store {
            entries: vec![e],
            ..Store::default()
        });
        for key in ["paused_remaining_ms", "pause_cleanup", "sound", "ringing"] {
            legacy["entries"][0].as_object_mut().unwrap().remove(key);
        }
        for key in ["sound", "stopwatch"] {
            legacy.as_object_mut().unwrap().remove(key);
        }
        std::fs::create_dir_all(t.path.parent().unwrap()).unwrap();
        std::fs::write(&t.path, serde_json::to_vec(&legacy).unwrap()).unwrap();
        assert_eq!(t.entries().await.unwrap()[0].state, State::Pending);
        assert!(t.pause(&id).await.is_err());
        assert!(t.resume(&id).await.is_err());
        t.shutdown().await;
    }
    #[tokio::test]
    async fn cancellation_intent_survives_failure_after_os_removal() {
        let (_dir, t, host) = fixture();
        let now = Utc::now().timestamp_millis();
        let mut e = entry(now, 1000);
        e.scheduled = true;
        let id = e.id.clone();
        seed(&t, vec![e]).await;
        t.fail_save.store(2, std::sync::atomic::Ordering::SeqCst);
        assert!(t.remove(&id, false).await.unwrap_err().contains("Injected"));
        assert!(host
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|c| c.contains("Remove")));
        let disk: Store = serde_json::from_slice(&std::fs::read(&t.path).unwrap()).unwrap();
        assert!(
            disk.entries[0].cancel_requested,
            "OS removal must have durable cancellation intent"
        );
        let restarted = Timers::new(t.ctx.clone());
        restarted.reconcile_at(now + 2000).await.unwrap();
        assert!(restarted.entries().await.unwrap().is_empty());
        assert!(!host
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|c| c.contains("TimerAlert")));
    }
    #[tokio::test]
    async fn failure_before_cancellation_commit_keeps_live_schedule() {
        let (_dir, t, host) = fixture();
        let now = Utc::now().timestamp_millis();
        let mut e = entry(now, 1000);
        e.scheduled = true;
        let id = e.id.clone();
        seed(&t, vec![e]).await;
        t.fail_save.store(1, std::sync::atomic::Ordering::SeqCst);
        assert!(t.remove(&id, false).await.is_err());
        assert!(host.calls.lock().unwrap().is_empty());
        let disk: Store = serde_json::from_slice(&std::fs::read(&t.path).unwrap()).unwrap();
        assert!(disk.entries[0].scheduled && !disk.entries[0].cancel_requested);
    }
    #[tokio::test]
    async fn unacknowledged_cancel_retains_intent_when_host_cannot_confirm_removal() {
        let (_dir, t, host) = fixture();
        let now = Utc::now().timestamp_millis();
        let e = entry(now, 60_000);
        let id = e.id.clone();
        seed(&t, vec![e]).await;
        *host.notification_handler.lock().unwrap() = Some(Arc::new(|_| {
            Box::pin(async { Err("Notifications unsupported".into()) })
        }));
        assert!(t.remove(&id, false).await.is_err());
        assert!(t.entries().await.unwrap()[0].cancel_requested);
        *host.notification_handler.lock().unwrap() = None;
        assert!(t.entries().await.unwrap().is_empty());
    }
    #[tokio::test]
    async fn failed_os_removal_keeps_retryable_intent() {
        let (_dir, t, host) = fixture();
        let now = Utc::now().timestamp_millis();
        let mut e = entry(now, 1000);
        e.scheduled = true;
        let id = e.id.clone();
        seed(&t, vec![e]).await;
        *host.notification_handler.lock().unwrap() =
            Some(Arc::new(|_| Box::pin(async { Err("OS busy".into()) })));
        assert!(t.remove(&id, false).await.is_err());
        let restarted = Timers::new(t.ctx.clone());
        restarted.reconcile_at(now + 2000).await.unwrap();
        assert!(restarted.inner.lock().await.store.as_ref().unwrap().entries[0].cancel_requested);
        *host.notification_handler.lock().unwrap() = None;
        restarted.reconcile_at(now + 3000).await.unwrap();
        assert!(restarted.entries().await.unwrap().is_empty());
        assert!(!host
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|c| c.contains("TimerAlert")));
    }
    fn delay_schedule(host: &TestHost, accepted: bool) -> (Arc<Notify>, Arc<Notify>) {
        let started = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let (s, r) = (started.clone(), release.clone());
        *host.notification_handler.lock().unwrap() = Some(Arc::new(move |spec| {
            let (s, r) = (s.clone(), r.clone());
            Box::pin(async move {
                if matches!(spec, NotificationSpec::ScheduleTimer { .. }) {
                    s.notify_one();
                    r.notified().await;
                    if !accepted {
                        return Err("Permission denied".into());
                    }
                }
                Ok(())
            })
        }));
        (started, release)
    }
    #[tokio::test]
    async fn slow_permission_does_not_block_due_timer_or_cancellation() {
        let (_dir, t, host) = fixture();
        let now = Utc::now().timestamp_millis();
        seed(&t, vec![entry(now, 1000)]).await;
        let (started, release) = delay_schedule(&host, true);
        let id = uuid::Uuid::new_v4().to_string();
        let pending = {
            let t = t.clone();
            let id = id.clone();
            tokio::spawn(async move { t.create("timer 10m", &id).await })
        };
        started.notified().await;
        tokio::time::timeout(Duration::from_secs(1), t.reconcile_at(now + 2000))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            host.calls
                .lock()
                .unwrap()
                .iter()
                .filter(|c| c.contains("TimerAlert"))
                .count(),
            1
        );
        tokio::time::timeout(Duration::from_secs(1), t.entries())
            .await
            .unwrap()
            .unwrap();
        t.create("timer 10m", &id).await.unwrap(); // no second OS request
        tokio::time::timeout(Duration::from_secs(1), t.remove(&id, false))
            .await
            .unwrap()
            .unwrap();
        assert!(!host
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|c| c.contains("Remove")));
        release.notify_one();
        pending.await.unwrap().unwrap();
        t.shutdown().await;
        assert_eq!(
            host.calls
                .lock()
                .unwrap()
                .iter()
                .filter(|c| c.contains("ScheduleTimer"))
                .count(),
            1
        );
        assert!(host
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|c| c.contains("Remove")));
        assert!(!t.entries().await.unwrap().iter().any(|e| e.id == id));
    }
    #[tokio::test]
    async fn cancelled_submission_retains_intent_until_os_cleanup_succeeds() {
        let (_dir, t, host) = fixture();
        let (started, release) = delay_schedule(&host, true);
        let id = uuid::Uuid::new_v4().to_string();
        let pending = {
            let t = t.clone();
            let id = id.clone();
            tokio::spawn(async move { t.create("timer 10m", &id).await })
        };
        started.notified().await;
        t.remove(&id, false).await.unwrap();
        *host.notification_handler.lock().unwrap() = Some(Arc::new(|_| {
            Box::pin(async { Err("OS cleanup failed".into()) })
        }));
        release.notify_one();
        assert!(pending.await.unwrap().is_err());
        t.shutdown().await;
        let restarted = Timers::new(t.ctx.clone());
        let entries = restarted.entries().await.unwrap();
        assert!(entries[0].cancel_requested && !entries[0].scheduled);
        restarted
            .reconcile_at(entries[0].due_ms + 1000)
            .await
            .unwrap();
        assert!(!host
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|call| call.contains("TimerAlert")));
        *host.notification_handler.lock().unwrap() = None;
        assert!(restarted.entries().await.unwrap().is_empty());
    }
    #[tokio::test]
    async fn expiry_during_submission_waits_for_single_delivery_owner() {
        for accepted in [true, false] {
            let (_dir, t, host) = fixture();
            let (started, release) = delay_schedule(&host, accepted);
            let id = uuid::Uuid::new_v4().to_string();
            let pending = {
                let t = t.clone();
                let id = id.clone();
                tokio::spawn(async move { t.create("timer 1s", &id).await })
            };
            started.notified().await;
            let due = t.inner.lock().await.store.as_ref().unwrap().entries[0].due_ms;
            t.reconcile_at(due + 1000).await.unwrap();
            assert!(!host
                .calls
                .lock()
                .unwrap()
                .iter()
                .any(|c| c.contains("TimerAlert")));
            release.notify_one();
            pending.await.unwrap().unwrap();
            t.shutdown().await;
            t.reconcile_at(due + 1000).await.unwrap();
            t.reconcile_at(due + 2000).await.unwrap();
            assert_eq!(
                host.calls
                    .lock()
                    .unwrap()
                    .iter()
                    .filter(|c| c.contains("TimerAlert"))
                    .count(),
                if accepted { 0 } else { 1 }
            );
            assert_eq!(
                t.inner.lock().await.store.as_ref().unwrap().entries[0].state,
                State::Fired
            );
        }
    }
    #[tokio::test]
    async fn failed_schedule_acknowledgement_keeps_single_os_owner() {
        let (_dir, t, host) = fixture();
        let (started, release) = delay_schedule(&host, true);
        let id = uuid::Uuid::new_v4().to_string();
        let pending = {
            let t = t.clone();
            let id = id.clone();
            tokio::spawn(async move { t.create("timer 10m", &id).await })
        };
        started.notified().await;
        t.fail_save.store(1, std::sync::atomic::Ordering::SeqCst);
        release.notify_one();
        let reply = pending.await.unwrap().unwrap();
        assert_eq!(reply["keepOpen"], true);
        assert!(t.entries().await.unwrap()[0].scheduled);
        assert!(!host
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|c| c.contains("Remove")));
        t.shutdown().await;
        host.timer_notification_ids
            .lock()
            .unwrap()
            .push(notification_id(&id));
        let restarted = Timers::new(t.ctx.clone());
        let entries = restarted.entries().await.unwrap();
        assert!(entries[0].scheduled);
        restarted
            .reconcile_at(entries[0].due_ms + 1000)
            .await
            .unwrap();
        assert!(!host
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|c| c.contains("TimerAlert")));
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
        // The OS owns the banner; Tezbar only adds its own ringing, never a second banner.
        assert!(!host
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|c| c.starts_with("notify:")));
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
        assert_eq!(host.alarms.lock().unwrap().last(), Some(&AlarmOp::Stop));
    }
    #[tokio::test]
    async fn fired_timer_rings_with_its_sound_until_stopped_and_shows_timers() {
        let (_dir, t, host) = fixture();
        let now = Utc::now().timestamp_millis();
        let mut e = entry(now, -500);
        e.sound = Some("Glass".into());
        let id = e.id.clone();
        seed(&t, vec![e]).await;
        t.reconcile_at(now).await.unwrap();
        t.reconcile_at(now + 1000).await.unwrap();
        assert_eq!(
            *host.alarms.lock().unwrap(),
            vec![AlarmOp::Ring {
                sound: Some("Glass".into())
            }],
            "one ring, not restarted by later reconciles"
        );
        assert!(host
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|c| c == "surface:ShowLauncher"));
        assert!(host
            .events
            .lock()
            .unwrap()
            .contains(&("app:open-surface".into(), json!("timers"))));
        assert!(t.entries().await.unwrap()[0].ringing);
        t.stop(Some(&id)).await.unwrap();
        assert_eq!(host.alarms.lock().unwrap().last(), Some(&AlarmOp::Stop));
        let e = t.entries().await.unwrap().remove(0);
        assert!(!e.ringing && e.fired_ms.is_some());
        t.shutdown().await;
    }
    #[tokio::test]
    async fn ringing_stops_by_itself_and_missed_or_reminder_alerts_never_ring() {
        let (_dir, t, host) = fixture();
        let now = Utc::now().timestamp_millis();
        let fresh = entry(now, -500);
        let missed = entry(now, -(FRESH_MS + 5000));
        let mut reminder = entry(now, -500);
        reminder.kind = reminder::Kind::Reminder;
        let (fresh_id, missed_id, reminder_id) =
            (fresh.id.clone(), missed.id.clone(), reminder.id.clone());
        seed(&t, vec![fresh, missed, reminder]).await;
        t.reconcile_at(now).await.unwrap();
        let ringing = |entries: &[Entry], id: &str| entries.iter().find(|e| e.id == id).unwrap().ringing;
        let entries = t.inner.lock().await.store.as_ref().unwrap().entries.clone();
        assert!(ringing(&entries, &fresh_id));
        assert!(!ringing(&entries, &missed_id));
        assert!(!ringing(&entries, &reminder_id));
        t.reconcile_at(now + RING_LIMIT_MS).await.unwrap();
        let entries = t.inner.lock().await.store.as_ref().unwrap().entries.clone();
        assert!(!ringing(&entries, &fresh_id));
        assert_eq!(host.alarms.lock().unwrap().last(), Some(&AlarmOp::Stop));
        // A reminder on its own chimes once with its sound and never opens the launcher.
        let (_dir, t, host) = fixture();
        let mut reminder = entry(now, -500);
        reminder.kind = reminder::Kind::Reminder;
        reminder.sound = Some("Ping".into());
        seed(&t, vec![reminder]).await;
        t.reconcile_at(now).await.unwrap();
        assert_eq!(
            *host.alarms.lock().unwrap(),
            vec![AlarmOp::Chime {
                sound: Some("Ping".into())
            }]
        );
        assert!(!host.calls.lock().unwrap().iter().any(|c| c.starts_with("surface:")));
    }
    #[tokio::test]
    async fn dismissing_a_ringing_alarm_silences_it_and_snooze_rings_again_later() {
        let (_dir, t, host) = fixture();
        let now = Utc::now().timestamp_millis();
        let a = entry(now, -500);
        let b = entry(now, -500);
        let (a_id, b_id) = (a.id.clone(), b.id.clone());
        seed(&t, vec![a, b]).await;
        t.reconcile_at(now).await.unwrap();
        t.remove(&a_id, true).await.unwrap();
        assert!(matches!(
            host.alarms.lock().unwrap().last(),
            Some(AlarmOp::Ring { .. })
        ), "the other alarm keeps ringing");
        t.snooze(&b_id).await.unwrap();
        assert_eq!(host.alarms.lock().unwrap().last(), Some(&AlarmOp::Stop));
        t.shutdown().await;
        let entries = t.entries().await.unwrap();
        let snoozed = entries.iter().find(|e| e.fired_ms.is_none()).unwrap();
        assert_eq!(snoozed.duration_ms, Some(SNOOZE_MS));
        assert!(snoozed.due_ms >= now + SNOOZE_MS);
    }
    #[tokio::test]
    async fn sound_choice_and_stopwatch_persist() {
        let (_dir, t, host) = fixture();
        assert!(t.set_sound("../../etc/passwd").await.is_err());
        t.set_sound("Submarine").await.unwrap();
        t.preview("Ping").await.unwrap();
        assert_eq!(
            host.alarms.lock().unwrap().last(),
            Some(&AlarmOp::Chime {
                sound: Some("Ping".into())
            })
        );
        t.stopwatch("toggle").await.unwrap();
        t.stopwatch("lap").await.unwrap();
        t.stopwatch("toggle").await.unwrap();
        assert!(t.stopwatch("lap").await.is_err());
        let restarted = Timers::new(t.ctx.clone());
        let state = restarted.state().await.unwrap();
        assert_eq!(state["sound"], "Submarine");
        assert!(state["stopwatch"]["started_ms"].is_null());
        assert_eq!(state["stopwatch"]["laps"].as_array().unwrap().len(), 1);
        restarted.stopwatch("reset").await.unwrap();
        let state = restarted.state().await.unwrap();
        assert_eq!(state["stopwatch"], json!(Stopwatch::default()));
        // The chosen default applies to alarms set without an explicit sound.
        let id = uuid::Uuid::new_v4().to_string();
        restarted
            .create_with("timer 10 minutes", &id, None)
            .await
            .unwrap();
        restarted.shutdown().await;
        let store = restarted.inner.lock().await.store.clone().unwrap();
        let mut ringing = store.clone();
        ringing.entries[0].fired_ms = Some(1);
        ringing.entries[0].ringing = true;
        assert_eq!(
            ringing_alert(&ringing),
            Some((id, Some("Submarine".into())))
        );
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
                cancel_requested: false,
                paused_remaining_ms: None,
                pause_cleanup: false,
                sound: None,
                ringing: false,
            }],
            ..Store::default()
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
