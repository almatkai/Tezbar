//! Generic OS notification identity; no extension domain logic.
use tezbar_core::host::TimerTrigger;

/// Call only where this host cannot hold future native-timer requests. Delivered
/// toast cleanup may be best effort there, but extension error behavior is unchanged.
fn removal_without_scheduled_timers(id: &str, result: Result<(), String>) -> Result<(), String> {
    if id.starts_with("tezbar.timer.") {
        if let Err(error) = result {
            log::debug!("Unscheduled timer toast cleanup: {error}");
        }
        Ok(())
    } else {
        result
    }
}

#[cfg(test)]
mod removal_tests {
    use super::*;
    #[test]
    fn unsupported_native_scheduling_does_not_strand_cancellation_or_mask_extension_errors() {
        assert!(
            removal_without_scheduled_timers("tezbar.timer.123", Err("Unsupported".into())).is_ok()
        );
        assert_eq!(
            removal_without_scheduled_timers("extension:123", Err("Unsupported".into())),
            Err("Unsupported".into())
        );
    }
}
#[cfg(target_os = "macos")]
fn bundled() -> bool {
    use objc2_foundation::NSBundle;
    let b = NSBundle::mainBundle();
    b.bundleIdentifier().is_some()
        && b.bundleURL()
            .path()
            .is_some_and(|p| p.to_string().ends_with(".app"))
}
#[cfg(target_os = "macos")]
pub async fn show(id: &str, title: &str, body: &str) -> Result<(), String> {
    if !bundled() {
        return Err("Removable notifications require a packaged Tezbar application".into());
    }
    authorize(false).await?;
    submit(id, title, body).await
}
#[cfg(target_os = "macos")]
async fn authorize(sound: bool) -> Result<(), String> {
    use block2::RcBlock;
    use objc2_user_notifications::UNUserNotificationCenter;
    // Permission is requested on explicit use, never app startup/catalog access.
    let permission = {
        use objc2::runtime::Bool;
        use objc2_user_notifications::UNAuthorizationOptions;
        let (tx, rx) = tokio::sync::oneshot::channel();
        let tx = std::sync::Arc::new(std::sync::Mutex::new(Some(tx)));
        let callback = RcBlock::new(
            move |granted: Bool, error: *mut objc2_foundation::NSError| {
                let result = if !granted.as_bool() {
                    Err("Notification permission was not granted".to_string())
                } else if let Some(e) = unsafe { error.as_ref() } {
                    Err(e.localizedDescription().to_string())
                } else {
                    Ok(())
                };
                if let Ok(mut tx) = tx.lock() {
                    if let Some(tx) = tx.take() {
                        let _ = tx.send(result);
                    }
                }
            },
        );
        UNUserNotificationCenter::currentNotificationCenter()
            .requestAuthorizationWithOptions_completionHandler(
                UNAuthorizationOptions::Alert
                    | if sound {
                        UNAuthorizationOptions::Sound
                    } else {
                        UNAuthorizationOptions::empty()
                    },
                &callback,
            );
        rx
    };
    tokio::time::timeout(std::time::Duration::from_secs(30), permission)
        .await
        .map_err(|_| "Notification permission timed out")?
        .map_err(|_| "Notification permission callback closed")??;
    Ok(())
}
#[cfg(target_os = "macos")]
async fn submit(id: &str, title: &str, body: &str) -> Result<(), String> {
    submit_timer(id, title, body, None, false).await
}
#[cfg(target_os = "macos")]
async fn submit_timer(
    id: &str,
    title: &str,
    body: &str,
    deadline: Option<(i64, TimerTrigger)>,
    sound: bool,
) -> Result<(), String> {
    use block2::RcBlock;
    use objc2_foundation::NSString;
    use objc2_user_notifications::{
        UNMutableNotificationContent, UNNotificationRequest, UNUserNotificationCenter,
    };
    let rx = {
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(title));
        content.setBody(&NSString::from_str(body));
        if sound {
            content.setSound(Some(
                &objc2_user_notifications::UNNotificationSound::defaultSound(),
            ));
        }
        let trigger = deadline.map(|(due_ms, trigger)| timer_trigger(due_ms, trigger));
        let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
            &NSString::from_str(id),
            &content,
            trigger.as_deref(),
        );
        let (tx, rx) = tokio::sync::oneshot::channel();
        let tx = std::sync::Arc::new(std::sync::Mutex::new(Some(tx)));
        let callback = RcBlock::new(move |error: *mut objc2_foundation::NSError| {
            let outcome = if let Some(e) = unsafe { error.as_ref() } {
                Err(e.localizedDescription().to_string())
            } else {
                Ok(())
            };
            if let Ok(mut tx) = tx.lock() {
                if let Some(tx) = tx.take() {
                    let _ = tx.send(outcome);
                }
            }
        });
        UNUserNotificationCenter::currentNotificationCenter()
            .addNotificationRequest_withCompletionHandler(&request, Some(&callback));
        rx
    };
    tokio::time::timeout(std::time::Duration::from_secs(5), rx)
        .await
        .map_err(|_| "Notification timed out")?
        .map_err(|_| "Notification callback closed")?
}
#[cfg(target_os = "macos")]
fn timer_trigger(
    due_ms: i64,
    trigger: TimerTrigger,
) -> objc2::rc::Retained<objc2_user_notifications::UNNotificationTrigger> {
    use objc2_foundation::{
        NSCalendar, NSCalendarIdentifierGregorian, NSCalendarUnit, NSDate, NSTimeZone,
    };
    use objc2_user_notifications::{
        UNCalendarNotificationTrigger, UNTimeIntervalNotificationTrigger,
    };
    if trigger == TimerTrigger::Relative {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as i64;
        UNTimeIntervalNotificationTrigger::triggerWithTimeInterval_repeats(
            ((due_ms - now) as f64 / 1000.).max(0.1),
            false,
        )
        .into_super()
    } else {
        // Resolve local wall time once at activation. Pin the calendar request to
        // that UTC instant so travel/timezone changes agree with the durable store.
        let calendar =
            NSCalendar::calendarWithIdentifier(unsafe { NSCalendarIdentifierGregorian }).unwrap();
        let zone = NSTimeZone::timeZoneForSecondsFromGMT(0);
        calendar.setTimeZone(&zone);
        let components = calendar.components_fromDate(
            NSCalendarUnit::Year
                | NSCalendarUnit::Month
                | NSCalendarUnit::Day
                | NSCalendarUnit::Hour
                | NSCalendarUnit::Minute
                | NSCalendarUnit::Second,
            &NSDate::dateWithTimeIntervalSince1970(due_ms as f64 / 1000.),
        );
        components.setCalendar(Some(&calendar));
        components.setTimeZone(Some(&zone));
        UNCalendarNotificationTrigger::triggerWithDateMatchingComponents_repeats(&components, false)
            .into_super()
    }
}
#[cfg(target_os = "macos")]
pub async fn remove(id: &str) -> Result<(), String> {
    if !bundled() {
        // Native timers cannot leave future OS requests in a bundleless process.
        return removal_without_scheduled_timers(
            id,
            Err("Removable notifications require a packaged Tezbar application".into()),
        );
    }
    use objc2_foundation::{NSArray, NSString};
    use objc2_user_notifications::UNUserNotificationCenter;
    let id = NSString::from_str(id);
    let ids = NSArray::from_slice(&[&*id]);
    let center = UNUserNotificationCenter::currentNotificationCenter();
    center.removePendingNotificationRequestsWithIdentifiers(&ids);
    center.removeDeliveredNotificationsWithIdentifiers(&ids);
    Ok(())
}
#[cfg(target_os = "windows")]
fn tag(id: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(id.as_bytes()))[..16].to_string()
}
#[cfg(target_os = "windows")]
const APP_ID: &str = "Tezbar";
#[cfg(target_os = "windows")]
const GROUP: &str = "TezbarExtensions";
#[cfg(target_os = "windows")]
fn toast_xml(title: &str, body: &str) -> String {
    fn xml(s: &str) -> String {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
            .replace('\'', "&apos;")
    }
    format!(
        "<toast><visual><binding template='ToastGeneric'><text>{}</text><text>{}</text></binding></visual></toast>",
        xml(title),
        xml(body)
    )
}
/// Toasts go through WinRT in-process (no PowerShell child).
#[cfg(target_os = "windows")]
pub async fn show(id: &str, title: &str, body: &str) -> Result<(), String> {
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
    use windows::core::HSTRING;
    let (xml, tag) = (toast_xml(title, body), tag(id));
    tokio::task::spawn_blocking(move || -> windows::core::Result<()> {
        let document = XmlDocument::new()?;
        document.LoadXml(&HSTRING::from(xml))?;
        let toast = ToastNotification::CreateToastNotification(&document)?;
        toast.SetTag(&HSTRING::from(tag))?;
        toast.SetGroup(&HSTRING::from(GROUP))?;
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_ID))?.Show(&toast)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|_| "Windows notification submission failed".to_string())
}
#[cfg(target_os = "windows")]
pub async fn remove(id: &str) -> Result<(), String> {
    use windows::UI::Notifications::ToastNotificationManager;
    use windows::core::HSTRING;
    let tag = tag(id);
    let result = tokio::task::spawn_blocking(move || -> windows::core::Result<()> {
        ToastNotificationManager::History()?.RemoveGroupedTagWithId(
            &HSTRING::from(tag),
            &HSTRING::from(GROUP),
            &HSTRING::from(APP_ID),
        )
    })
    .await
    .map_err(|e| e.to_string())
    .and_then(|result| result.map_err(|_| "Windows notification submission failed".to_string()));
    // Windows currently never schedules future native timer requests. Do not let
    // an unavailable delivered-toast history strand a durable cancellation.
    removal_without_scheduled_timers(id, result)
}
#[cfg(all(test, target_os = "windows"))]
mod windows_tests {
    #[test]
    fn toast_xml_escapes_user_text() {
        let xml = super::toast_xml("a <b> & 'c'", "\"d\"");
        assert!(xml.contains("a &lt;b&gt; &amp; &apos;c&apos;"));
        assert!(xml.contains("&quot;d&quot;"));
        windows::Data::Xml::Dom::XmlDocument::new()
            .unwrap()
            .LoadXml(&windows::core::HSTRING::from(xml))
            .unwrap();
    }
}
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub async fn show(_id: &str, _title: &str, _body: &str) -> Result<(), String> {
    Err("Notifications unsupported on this platform".into())
}
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub async fn remove(id: &str) -> Result<(), String> {
    removal_without_scheduled_timers(id, Err("Notifications unsupported on this platform".into()))
}

#[cfg(target_os = "macos")]
pub async fn show_if_authorized(id: &str, title: &str, body: &str) -> Result<(), String> {
    if !bundled() {
        return Err("Terminal feedback requires a packaged Tezbar application".into());
    }
    use block2::RcBlock;
    use objc2_user_notifications::{
        UNAuthorizationStatus, UNNotificationSetting, UNNotificationSettings,
        UNUserNotificationCenter,
    };
    let rx = {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let tx = std::sync::Mutex::new(Some(tx));
        let callback = RcBlock::new(move |settings: std::ptr::NonNull<UNNotificationSettings>| {
            let settings = unsafe { settings.as_ref() };
            let allowed = settings.authorizationStatus() == UNAuthorizationStatus::Authorized
                && settings.alertSetting() == UNNotificationSetting::Enabled;
            if let Ok(mut tx) = tx.lock() {
                if let Some(tx) = tx.take() {
                    let _ = tx.send(allowed);
                }
            }
        });
        UNUserNotificationCenter::currentNotificationCenter()
            .getNotificationSettingsWithCompletionHandler(&callback);
        rx
    };
    let allowed = tokio::time::timeout(std::time::Duration::from_secs(2), rx)
        .await
        .map_err(|_| "Notification settings timed out")?
        .map_err(|_| "Notification settings callback closed")?;
    if !allowed {
        return Err(
            "Terminal feedback requires notification alerts enabled in system settings".into(),
        );
    }
    submit(id, title, body).await
}
#[cfg(target_os = "windows")]
pub async fn show_if_authorized(id: &str, title: &str, body: &str) -> Result<(), String> {
    use windows::{
        UI::Notifications::{NotificationSetting, ToastNotificationManager},
        core::HSTRING,
    };
    let setting = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_ID))
        .and_then(|notifier| notifier.Setting())
        .map_err(|e| e.to_string())?;
    if setting != NotificationSetting::Enabled {
        return Err("Notification alerts are disabled".into());
    }
    show(id, title, body).await
}
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub async fn show_if_authorized(id: &str, title: &str, body: &str) -> Result<(), String> {
    show(id, title, body).await
}

#[cfg(all(test, target_os = "macos"))]
mod timer_trigger_tests {
    use super::*;
    use objc2_user_notifications::{
        UNCalendarNotificationTrigger, UNTimeIntervalNotificationTrigger,
    };
    #[test]
    fn absolute_calendar_and_elapsed_duration_are_distinct() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;
        let due = ((now + 3_600_000) / 1000) * 1000;
        let calendar = timer_trigger(due, TimerTrigger::Absolute)
            .downcast::<UNCalendarNotificationTrigger>()
            .unwrap();
        assert!(!calendar.repeats());
        let next = calendar.nextTriggerDate().unwrap().timeIntervalSince1970();
        assert!((next - due as f64 / 1000.).abs() < 1.);
        let elapsed = timer_trigger(due, TimerTrigger::Relative)
            .downcast::<UNTimeIntervalNotificationTrigger>()
            .unwrap();
        assert!(!elapsed.repeats());
        assert!((elapsed.timeInterval() - (due - now) as f64 / 1000.).abs() < 2.);
    }
}

/// Explicit set-time authorization. Accepted requests belong to the OS until cancellation.
#[cfg(target_os = "macos")]
pub async fn schedule_timer(
    id: &str,
    title: &str,
    due_ms: i64,
    trigger: TimerTrigger,
) -> Result<(), String> {
    if !bundled() {
        return Err("Scheduled notifications require the packaged app.".into());
    }
    authorize(true).await?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_millis() as i64;
    if due_ms <= now {
        return Err("Deadline passed while enabling notifications.".into());
    }
    let result = submit_timer(id, title, "Time is up", Some((due_ms, trigger)), true).await;
    if result.is_err() {
        let _ = remove(id).await;
    }
    result
}
#[cfg(not(target_os = "macos"))]
pub async fn schedule_timer(
    _id: &str,
    _title: &str,
    _due_ms: i64,
    _trigger: TimerTrigger,
) -> Result<(), String> {
    Err("Scheduled notifications are unavailable on this platform.".into())
}
/// One-shot in-process fallback, never the legacy extension timer stop path.
pub async fn timer_alert(id: &str, title: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        // Do not prompt at expiry. An unbundled/denied app still provides one audible signal.
        if bundled() && show_if_authorized(id, title, "Time is up").await.is_ok() {
            beep();
            return Ok(());
        }
        beep();
        Ok(())
    }
    #[cfg(target_os = "windows")]
    {
        if show_if_authorized(id, title, "Time is up").await.is_err() {
            #[link(name = "user32")]
            unsafe extern "system" {
                fn MessageBeep(kind: u32) -> i32;
            }
            unsafe {
                MessageBeep(u32::MAX);
            }
        }
        Ok(())
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        show_if_authorized(id, title, "Time is up").await
    }
}
#[cfg(target_os = "macos")]
fn beep() {
    #[link(name = "AppKit", kind = "framework")]
    unsafe extern "C" {
        fn NSBeep();
    }
    unsafe {
        NSBeep();
    }
}

#[cfg(target_os = "macos")]
pub async fn timer_notification_ids() -> Result<Vec<String>, String> {
    if !bundled() {
        return Ok(vec![]);
    }
    use block2::RcBlock;
    use objc2_foundation::NSArray;
    use objc2_user_notifications::{
        UNNotification, UNNotificationRequest, UNUserNotificationCenter,
    };
    let pending = {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let tx = std::sync::Mutex::new(Some(tx));
        let block = RcBlock::new(
            move |requests: std::ptr::NonNull<NSArray<UNNotificationRequest>>| {
                let ids: Vec<String> = unsafe { requests.as_ref() }
                    .iter()
                    .map(|r| r.identifier().to_string())
                    .filter(|id| id.starts_with("tezbar.timer."))
                    .collect();
                if let Some(tx) = tx.lock().unwrap().take() {
                    let _ = tx.send(ids);
                }
            },
        );
        UNUserNotificationCenter::currentNotificationCenter()
            .getPendingNotificationRequestsWithCompletionHandler(&block);
        rx
    };
    let mut ids = tokio::time::timeout(std::time::Duration::from_secs(5), pending)
        .await
        .map_err(|_| "Pending notification lookup timed out")?
        .map_err(|_| "Pending notification lookup closed")?;
    let delivered = {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let tx = std::sync::Mutex::new(Some(tx));
        let block = RcBlock::new(
            move |notifications: std::ptr::NonNull<NSArray<UNNotification>>| {
                let ids: Vec<String> = unsafe { notifications.as_ref() }
                    .iter()
                    .map(|n| n.request().identifier().to_string())
                    .filter(|id| id.starts_with("tezbar.timer."))
                    .collect();
                if let Some(tx) = tx.lock().unwrap().take() {
                    let _ = tx.send(ids);
                }
            },
        );
        UNUserNotificationCenter::currentNotificationCenter()
            .getDeliveredNotificationsWithCompletionHandler(&block);
        rx
    };
    ids.extend(
        tokio::time::timeout(std::time::Duration::from_secs(5), delivered)
            .await
            .map_err(|_| "Delivered notification lookup timed out")?
            .map_err(|_| "Delivered notification lookup closed")?,
    );
    Ok(ids)
}
#[cfg(not(target_os = "macos"))]
pub async fn timer_notification_ids() -> Result<Vec<String>, String> {
    Ok(vec![])
}
