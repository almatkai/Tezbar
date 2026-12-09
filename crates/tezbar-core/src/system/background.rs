use super::*;
impl SystemCore {
    pub(super) async fn background_tasks(&self) -> CoreResult {
        // The knowledge route is expressly cached; never perform corpus/SQL counts here.
        let cached = self
            .ctx
            .request("core:knowledge:background", vec![])
            .await?;
        #[cfg(feature = "native-ui-instant")]
        let native = self.ctx.request("timers:list", vec![]).await.unwrap_or_else(|e|{log::warn!("Timer footer: {e}");json!([])});
        let root = self.ctx.paths.data_dir.clone();
        blocking(move || {
            let mut tasks = knowledge_tasks(&cached);
            let candidates = [
                "extensions/timers",
                "extensions/raycast.timers",
                "extensions/packages/raycast.timers",
                "extension-registry/packages/raycast.timers",
            ];
            if let Some(package) = candidates
                .iter()
                .map(|p| root.join(p))
                .find(|p| p.join("package.json").exists())
            {
                let mut timers = Vec::new();
                if let Ok(entries) = std::fs::read_dir(package.join(".tezbar-support")) {
                    for e in entries.flatten() {
                        if let (Some(name), Ok(raw)) =
                            (e.file_name().to_str(), std::fs::read_to_string(e.path()))
                        {
                            if let Some(v) = timer(name, &raw, now_ms()) {
                                timers.push(v);
                            }
                        }
                    }
                }
                timers.sort_by_key(|v| std::cmp::Reverse(v["startedAt"].as_i64().unwrap_or(0)));
                tasks.extend(timers);
            }
            #[cfg(feature = "native-ui-instant")]
            tasks.extend(native_tasks(&native, now_ms()));
            Ok(json!(tasks))
        })
        .await
    }
}
#[cfg(feature = "native-ui-instant")]
fn native_tasks(native: &Value, now: u64) -> Vec<Value> {
    let mut entries: Vec<_> = native.as_array().into_iter().flatten()
        .filter(|e| e["fired_ms"].is_null() && e["cancel_requested"] != true).collect();
    entries.sort_by_key(|e| e["due_ms"].as_i64().unwrap_or(i64::MAX));
    entries.into_iter().map(|e| {
        let due = e["due_ms"].as_i64().unwrap_or(0);
        let (kind, label) = match e["kind"].as_str() { Some("alarm") => ("alarm", "Alarm"), Some("reminder") => ("reminder", "Reminder"), _ => ("timer", "Timer") };
        let title = e["label"].as_str().unwrap_or(label);
        let title = if title.eq_ignore_ascii_case(label) { label.to_string() } else { format!("{label} · {title}") };
        let paused = e["state"] == "paused";
        let relative = !e["duration_ms"].is_null();
        let remaining = if paused { e["paused_remaining_ms"].as_i64().unwrap_or(0).max(0) as u64 } else { (due as i128-now as i128).max(0) as u64 };
        json!({"id":format!("native-timer:{}",e["id"].as_str().unwrap_or("")),"kind":kind,"title":title,"detail":if paused { "Paused" } else if relative { "Running" } else { label },"remainingSeconds":remaining.div_ceil(1000),"pausable":relative,"paused":paused,"dueMs":due})
    }).collect()
}
fn progress(v: &Value) -> Value {
    v.as_f64()
        .filter(|n| n.is_finite())
        .map(|n| json!(n.clamp(0.0, 1.0)))
        .unwrap_or(Value::Null)
}
fn knowledge_tasks(k: &Value) -> Vec<Value> {
    let mut tasks = Vec::new();
    let s = &k["status"];
    let semantic = &k["semanticSearch"];
    if matches!(s["state"].as_str(), Some("scanning" | "indexing")) {
        tasks.push(json!({"id":format!("indexing:{}",s["jobId"].as_str().unwrap_or("active")),"kind":"indexing","title":"Indexing…","detail":s["detail"].as_str().unwrap_or(if s["state"]=="scanning"{"Scanning folders"}else{"Building local index"}),"progress":progress(&s["progress"])}));
    }
    if semantic["modelState"] == "downloading" {
        let bytes = semantic["downloadBytes"].as_f64().unwrap_or(0.0) / 1e6;
        let total = semantic["downloadTotalBytes"].as_f64().unwrap_or(0.0) / 1e6;
        tasks.push(json!({"id":"semantic-downloading:active","kind":"indexing","title":"Downloading model…","detail":if total>0.0{format!("EmbeddingGemma 2 · {bytes:.1} / {total:.1} MB")}else{format!("EmbeddingGemma 2 · {bytes:.1} MB")},"progress":progress(&semantic["downloadProgress"])}));
    }
    let total = semantic["totalChunks"].as_f64().unwrap_or(0.0);
    let indexed = semantic["indexedChunks"].as_f64().unwrap_or(0.0);
    if k["settings"]["embeddingModel"] == "embeddinggemma-2"
        && semantic["modelState"] == "ready"
        && s["state"] != "paused"
        && semantic["error"].as_str().is_none_or(str::is_empty)
        && (semantic["indexing"] == true || total > indexed)
        && !(total > 0.0 && indexed >= total)
    {
        tasks.push(json!({"id":"semantic-indexing:active","kind":"indexing","title":"Semantic indexing…","detail":if total>0.0{format!("{} / {} chunks",grouped(indexed as u64),grouped(total as u64))}else{"Preparing semantic index…".into()},"progress":if total>0.0{json!((indexed/total).clamp(0.0,1.0))}else{Value::Null}}));
    }
    tasks
}
fn grouped(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}
#[cfg(all(test, feature = "native-ui-instant"))]
mod native_tests {
    use super::*;
    #[test]
    fn native_paused_footer_remaining_is_frozen_and_relative_rows_have_plain_status() {
        let entries = json!([
            {"id":"paused","kind":"timer","state":"paused","duration_ms":60000,"paused_remaining_ms":34500,"due_ms":1000,"fired_ms":null},
            {"id":"running","kind":"reminder","state":"pending","duration_ms":60000,"due_ms":120000,"fired_ms":null}
        ]);
        for now in [0, 90000] {
            let tasks = native_tasks(&entries, now);
            assert_eq!(tasks[0]["detail"], "Paused");
            assert_eq!(tasks[0]["remainingSeconds"], 35);
            assert_eq!(tasks[0]["pausable"], true);
            assert_eq!(tasks[1]["detail"], "Running");
            assert_eq!(tasks[1]["pausable"], true);
        }
    }
    #[test]
    fn native_due_order_appends_without_reordering_existing_tasks() {
        let mut tasks = vec![json!({"id":"indexing","kind":"indexing"}), json!({"id":"legacy-latest","remainingSeconds":50}), json!({"id":"legacy-older","remainingSeconds":10})];
        tasks.extend(native_tasks(&json!([
            {"id":"later","kind":"reminder","label":"Stretch","due_ms":100000,"fired_ms":null},
            {"id":"cancelled","cancel_requested":true,"due_ms":1,"fired_ms":null},
            {"id":"earlier","kind":"alarm","label":"Alarm","due_ms":10000,"fired_ms":null}
        ]), 0));
        assert_eq!(tasks.iter().map(|v|v["id"].as_str().unwrap()).collect::<Vec<_>>(), ["indexing","legacy-latest","legacy-older","native-timer:earlier","native-timer:later"]);
        assert_eq!(tasks[3]["kind"], "alarm");
        assert_eq!(tasks[3]["detail"], "Alarm");
        assert_eq!(tasks[4]["kind"], "reminder");
        assert_eq!(tasks[4]["detail"], "Reminder");
    }
}
pub(super) fn timer(name: &str, raw: &str, now: u64) -> Option<Value> {
    let stem = name.strip_suffix(".timer")?;
    let (date, duration) = stem.rsplit_once("---")?;
    if !regex::Regex::new(r"^\d+(?:\.\d+)?$")
        .unwrap()
        .is_match(duration)
    {
        return None;
    }
    let duration = duration
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite() && *n > 0.0)?;
    let date = date.replace("__", ":");
    let started = chrono::DateTime::parse_from_rfc3339(&date)
        .map(|d| d.timestamp_millis())
        .or_else(|_| {
            chrono::NaiveDateTime::parse_from_str(&date, "%Y-%m-%dT%H:%M:%S%.f")
                .map(|d| d.and_utc().timestamp_millis())
        })
        .ok()?;
    let v: Value = serde_json::from_str(raw).ok()?;
    v["pid"].as_f64().filter(|n| n.is_finite())?;
    let pause = v["pauseElapsed"]
        .as_f64()
        .filter(|n| n.is_finite())
        .unwrap_or(0.0)
        .max(0.0);
    let remaining = ((started as f64 + (duration + pause) * 1000.0 - now as f64) / 1000.0)
        .ceil()
        .max(0.0);
    Some(
        json!({"id":format!("timer:{name}"),"kind":"timer","title":v["name"].as_str().map(str::trim).filter(|s|!s.is_empty()).unwrap_or("Timer"),"detail":if remaining>0.0{"Timer running"}else{"Timer complete"},"startedAt":started,"remainingSeconds":remaining as u64,"extensionId":"timers","commandName":"manageTimers"}),
    )
}
