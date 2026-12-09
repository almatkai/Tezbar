//! Conservative, entirely local scheduling grammar. Relative plans resolve on activation.
use chrono::{DateTime, Datelike, Duration, LocalResult, NaiveTime, TimeZone, Utc};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Timer,
    Alarm,
    Reminder,
}
impl Kind {
    pub fn title(self) -> &'static str {
        match self {
            Self::Timer => "Timer",
            Self::Alarm => "Alarm",
            Self::Reminder => "Reminder",
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    pub kind: Kind,
    pub label: String,
    pub due_ms: i64,
    pub duration_ms: Option<i64>,
}
fn duration(s: &str) -> Option<i64> {
    if s == "half an hour" || s == "half hour" {
        return Some(1_800_000);
    }
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"^(an|a|one|two|three|four|five|six|seven|eight|nine|ten|eleven|twelve|[0-9]+(?:\.[0-9]+)?)\s*(seconds?|secs?|s|minutes?|mins?|m|hours?|hrs?|h)").unwrap());
    let mut rest = s.trim();
    let mut total = 0f64;
    let mut count = 0;
    while !rest.is_empty() {
        let c = re.captures(rest)?;
        let n = match &c[1] {
            "a" | "an" | "one" => 1.,
            "two" => 2.,
            "three" => 3.,
            "four" => 4.,
            "five" => 5.,
            "six" => 6.,
            "seven" => 7.,
            "eight" => 8.,
            "nine" => 9.,
            "ten" => 10.,
            "eleven" => 11.,
            "twelve" => 12.,
            n => n.parse().ok()?,
        };
        if n <= 0. {
            return None;
        }
        let unit = &c[2];
        total += n * if unit.starts_with('h') {
            3_600_000.
        } else if unit.starts_with('m') {
            60_000.
        } else {
            1000.
        };
        count += 1;
        if count > 12 || total > 86_400_000. {
            return None;
        }
        rest = rest[c.get(0)?.end()..].trim_start();
    }
    (total >= 1000. && total <= 86_400_000. && total.fract() == 0.).then_some(total as i64)
}
/// Extracts the time phrase from the supported alarm wordings, either
/// command-first ("set an alarm for 7am") or time-first ("set 23:00 alarm").
fn alarm_when(s: &str) -> Option<String> {
    const PREFIXES: [&str; 14] = [
        "set an alarm for ",
        "set alarm for ",
        "alarm for ",
        "set an alarm at ",
        "set alarm at ",
        "alarm at ",
        "wake me up at ",
        "wake me at ",
        "wake me up ",
        "set an alarm to ",
        "set alarm to ",
        "set an alarm ",
        "set alarm ",
        "alarm ",
    ];
    if let Some(when) = PREFIXES.iter().find_map(|p| s.strip_prefix(p)) {
        return Some(when.into());
    }
    let s = ["set an ", "set a ", "set "]
        .iter()
        .find_map(|p| s.strip_prefix(p))
        .unwrap_or(s);
    let (when, day) = match s.split_once(" alarm") {
        Some((when, "")) => (when, ""),
        Some((when, day)) => (when, day.strip_prefix(' ')?),
        None => return None,
    };
    if when.is_empty() || when.contains(" alarm") {
        return None;
    }
    Some(if day.is_empty() {
        when.into()
    } else {
        format!("{when} {day}")
    })
}
const DAYS: [&str; 7] = [
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
];
/// Puts a leading day word last ("tomorrow at 7am" -> "7am tomorrow") and drops
/// the connecting "at"/"on", so `clock` sees one canonical shape.
fn canonical_clock(s: &str) -> String {
    let s = s.trim();
    let s = s.strip_prefix("at ").unwrap_or(s);
    let day = |w: &str| w == "today" || w == "tomorrow" || DAYS.contains(&w);
    if let Some((first, rest)) = s.split_once(' ') {
        if day(first) {
            let rest = rest.strip_prefix("at ").unwrap_or(rest);
            return format!("{rest} {first}");
        }
    }
    if let Some((time, last)) = s.rsplit_once(' ') {
        for joiner in [" on", " at"] {
            if let Some(time) = time.strip_suffix(joiner) {
                if day(last) {
                    return format!("{time} {last}");
                }
            }
        }
    }
    s.into()
}
fn clock<T: TimeZone>(s: &str, now: &DateTime<T>) -> Option<i64> {
    let s = canonical_clock(s);
    let mut time = s.as_str();
    let mut date = None;
    if let Some((a, b)) = time.rsplit_once(' ') {
        let delta = match b {
            "today" => Some(0),
            "tomorrow" => Some(1),
            _ => DAYS
                .iter()
                .position(|d| *d == b)
                .map(|i| (i as i64 - now.weekday().num_days_from_monday() as i64).rem_euclid(7)),
        };
        if let Some(delta) = delta {
            date = Some((
                now.date_naive().checked_add_signed(Duration::days(delta))?,
                b == "today",
                b != "today" && b != "tomorrow",
            ));
            time = a;
        }
    }
    let (h, m) = match time {
        "noon" => (12, 0),
        "midnight" => (0, 0),
        _ => {
            let (raw, meridian) = if let Some(t) = time.strip_suffix("am") {
                (t.trim(), Some(false))
            } else if let Some(t) = time.strip_suffix("pm") {
                (t.trim(), Some(true))
            } else {
                (time, None)
            };
            if !raw.bytes().all(|b| b.is_ascii_digit() || b == b':') {
                return None;
            }
            let (h, m) = if let Some((h, m)) = raw.split_once(':') {
                if m.len() != 2 {
                    return None;
                }
                (h.parse::<u32>().ok()?, m.parse::<u32>().ok()?)
            } else {
                if meridian.is_none() {
                    return None;
                }
                (raw.parse::<u32>().ok()?, 0)
            };
            if m > 59
                || meridian.is_some() && !(1..=12).contains(&h)
                || meridian.is_none() && h > 23
            {
                return None;
            }
            (
                if let Some(pm) = meridian {
                    h % 12 + if pm { 12 } else { 0 }
                } else {
                    h
                },
                m,
            )
        }
    };
    let t = NaiveTime::from_hms_opt(h, m, 0)?;
    let (mut day, explicit_today, weekday) = date.unwrap_or((now.date_naive(), false, false));
    for _ in 0..3 {
        // Ambiguous wall times use the first future occurrence. An unqualified
        // alarm skips a spring gap; explicit dates never silently change day.
        let resolved = match now.timezone().from_local_datetime(&day.and_time(t)) {
            LocalResult::Single(d) => Some(d),
            LocalResult::Ambiguous(a, b) => {
                if a > *now {
                    Some(a)
                } else {
                    Some(b)
                }
            }
            LocalResult::None if date.is_none() => {
                day = day.checked_add_signed(Duration::days(1))?;
                continue;
            }
            LocalResult::None => return None,
        }?;
        if resolved > *now {
            return Some(resolved.with_timezone(&Utc).timestamp_millis());
        }
        if explicit_today || date.is_some() && !weekday {
            return None;
        }
        day = day.checked_add_signed(Duration::days(if weekday { 7 } else { 1 }))?;
    }
    None
}
pub fn parse<T: TimeZone>(input: &str, now: DateTime<T>) -> Option<Plan> {
    if input.len() > 512 {
        return None;
    }
    let normalized = input
        .trim()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();
    let s = normalized.as_str();
    let timer = [
        "set a timer for ",
        "start a timer for ",
        "set timer for ",
        "start timer for ",
        "timer for ",
        "set a timer ",
        "start a timer ",
        "set timer ",
        "start timer ",
        "timer ",
    ]
    .iter()
    .find_map(|p| s.strip_prefix(p))
    .or_else(|| s.strip_suffix(" timer"));
    if let Some(s) = timer {
        let ms = duration(s)?;
        return Some(Plan {
            kind: Kind::Timer,
            label: "Timer".into(),
            due_ms: now.timestamp_millis().checked_add(ms)?,
            duration_ms: Some(ms),
        });
    }
    // A phrase that only mentions "alarm" (e.g. a reminder about one) falls
    // through unless it carries a valid clock time.
    if let Some(due_ms) = alarm_when(s).and_then(|when| clock(&when, &now)) {
        return Some(Plan {
            kind: Kind::Alarm,
            label: "Alarm".into(),
            due_ms,
            duration_ms: None,
        });
    }
    let rest = s.strip_prefix("remind me ")?;
    // Split the original normalized text to preserve label case.
    let original = input
        .trim()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let original = &original[10..];
    let (when, label, relative) = if let Some(r) = rest.strip_prefix("in ") {
        let (w, l) = r.split_once(" to ").unwrap_or((r, ""));
        (
            w,
            if l.is_empty() {
                ""
            } else {
                &original[3 + w.len() + 4..]
            },
            true,
        )
    } else if let Some((r, skip)) = rest.strip_prefix("at ").map(|r| (r, 3)).or_else(|| {
        let first = rest.split(' ').next()?;
        (first == "today" || first == "tomorrow" || DAYS.contains(&first)).then_some((rest, 0))
    }) {
        let (w, l) = r.split_once(" to ").unwrap_or((r, ""));
        (
            w,
            if l.is_empty() {
                ""
            } else {
                &original[skip + w.len() + 4..]
            },
            false,
        )
    } else if let Some(r) = rest.strip_prefix("to ") {
        let (l, w) = r.rsplit_once(" in ")?;
        (w, &original[3..3 + l.len()], true)
    } else {
        return None;
    };
    let ms = if relative {
        Some(duration(when)?)
    } else {
        None
    };
    let due = if let Some(ms) = ms {
        now.timestamp_millis().checked_add(ms)?
    } else {
        clock(when, &now)?
    };
    Some(Plan {
        kind: Kind::Reminder,
        label: if label.trim().is_empty() {
            "Reminder".into()
        } else {
            label.trim().into()
        },
        due_ms: due,
        duration_ms: ms,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Timelike;
    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 9, 10, 0, 0).unwrap()
    }
    #[test]
    fn phrases() {
        for (s, secs) in [
            ("timer 10 minutes", 600),
            ("set a timer for 1h 30m", 5400),
            ("10m timer", 600),
            ("timer half an hour", 1800),
            ("timer a minute", 60),
            ("timer an hour", 3600),
            ("remind me in a minute to stretch", 60),
            ("timer 1.5h", 5400),
            ("timer twelve seconds", 12),
            ("remind me in 20 minutes to stretch", 1200),
            ("remind me to stretch in 20m", 1200),
            ("remind me to set the alarm in 5m", 300),
        ] {
            let p = parse(s, now()).unwrap_or_else(|| panic!("{s}"));
            assert_eq!(p.due_ms - now().timestamp_millis(), secs * 1000);
        }
    }
    #[test]
    fn strict() {
        for s in [
            "timer",
            "timers",
            "kitchen timer app",
            "alarm clock",
            "alarm at 25:00",
            "timer 0m",
            "timer -1m",
            "timer 25h",
            "timer 1h garbage",
            "timer 1h and 2m",
            "alarm at 9:00 today",
            "remind me in",
            "timer 0.1s",
        ] {
            assert!(parse(s, now()).is_none(), "{s}");
        }
    }
    #[test]
    fn clocks() {
        for (s, h, d) in [
            ("alarm at 7:30 tomorrow", 7, 10),
            ("alarm 6am", 6, 10),
            ("wake me at 07:15", 7, 10),
            ("remind me at 5pm to call Mom", 17, 9),
            ("alarm at noon today", 12, 9),
            ("alarm at midnight", 0, 10),
        ] {
            let p = parse(s, now()).unwrap();
            let t = Utc.timestamp_millis_opt(p.due_ms).unwrap();
            assert_eq!((t.hour(), t.day()), (h, d));
        }
        assert_eq!(
            parse("remind me at 5pm to call Mom", now()).unwrap().label,
            "call Mom"
        );
        assert_eq!(
            parse("remind me tomorrow at 9am to Pay Rent", now())
                .unwrap()
                .label,
            "Pay Rent"
        );
    }
    #[test]
    fn natural_alarm_phrasings() {
        // now() is Wednesday 2026-12-09 10:00 UTC.
        for (s, h, m, d) in [
            ("set 23:00 alarm", 23, 0, 9),
            ("23:00 alarm", 23, 0, 9),
            ("Set an 7:30 alarm tomorrow", 7, 30, 10),
            ("7am alarm", 7, 0, 10),
            ("alarm for 23:00", 23, 0, 9),
            ("set alarm for 6:45", 6, 45, 10),
            ("set an alarm for 7am tomorrow", 7, 0, 10),
            ("set an alarm for tomorrow at 7am", 7, 0, 10),
            ("set an alarm to 8pm", 20, 0, 9),
            ("wake me up at 6am", 6, 0, 10),
            ("wake me up at 6:30 on friday", 6, 30, 11),
            ("alarm tomorrow 9:15", 9, 15, 10),
            ("alarm 7am on monday", 7, 0, 14),
            ("remind me at 17:00 to stretch", 17, 0, 9),
            ("remind me tomorrow at 9am to pay rent", 9, 0, 10),
            ("remind me friday at noon to call", 12, 0, 11),
            ("remind me at 6pm to check the alarm", 18, 0, 9),
        ] {
            let p = parse(s, now()).unwrap_or_else(|| panic!("{s}"));
            let t = Utc.timestamp_millis_opt(p.due_ms).unwrap();
            assert_eq!((t.hour(), t.minute(), t.day()), (h, m, d), "{s}");
        }
    }
    #[test]
    fn natural_alarm_phrasings_stay_strict() {
        for s in [
            "set alarm",
            "alarm",
            "set alarm clock",
            "fire alarm",
            "car alarm sound",
            "alarm alarm",
            "set 25:00 alarm",
            "set the alarm",
            "remind me tomorrow",
            "wake me up",
            "smoke alarm settings",
        ] {
            assert!(parse(s, now()).is_none(), "{s}");
        }
    }
}

#[cfg(test)]
mod dst_tests {
    use super::*;
    use chrono::{FixedOffset, NaiveDate, NaiveDateTime, Offset};
    // A deterministic zone with a spring gap and autumn fold on test dates.
    #[derive(Clone)]
    struct Zone;
    impl TimeZone for Zone {
        type Offset = FixedOffset;
        fn from_offset(_: &FixedOffset) -> Self {
            Self
        }
        fn offset_from_local_date(&self, _: &NaiveDate) -> LocalResult<FixedOffset> {
            LocalResult::Single(Utc.fix())
        }
        fn offset_from_local_datetime(&self, t: &NaiveDateTime) -> LocalResult<FixedOffset> {
            use chrono::Timelike;
            if t.month() == 3 && t.day() == 29 && t.hour() == 2 {
                LocalResult::None
            } else if t.month() == 10 && t.day() == 25 && t.hour() == 2 {
                LocalResult::Ambiguous(FixedOffset::east_opt(3600).unwrap(), Utc.fix())
            } else {
                LocalResult::Single(Utc.fix())
            }
        }
        fn offset_from_utc_date(&self, _: &NaiveDate) -> FixedOffset {
            Utc.fix()
        }
        fn offset_from_utc_datetime(&self, _: &NaiveDateTime) -> FixedOffset {
            Utc.fix()
        }
    }
    #[test]
    fn rejects_gap_and_chooses_first_future_fold() {
        let now = Zone.with_ymd_and_hms(2026, 3, 29, 0, 0, 0).unwrap();
        assert!(parse("alarm at 02:30 today", now.clone()).is_none());
        let next = parse("alarm at 02:30", now).unwrap();
        assert_eq!(
            next.due_ms,
            Utc.with_ymd_and_hms(2026, 3, 30, 2, 30, 0)
                .unwrap()
                .timestamp_millis()
        );
        let now = Zone.with_ymd_and_hms(2026, 10, 25, 0, 0, 0).unwrap();
        let p = parse("alarm at 02:30 today", now).unwrap();
        assert_eq!(
            p.due_ms,
            Utc.with_ymd_and_hms(2026, 10, 25, 1, 30, 0)
                .unwrap()
                .timestamp_millis()
        );
    }
}
