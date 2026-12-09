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
// Grammar data is kept separate from the parser so new word forms do not
// require new parsing branches. Phrase order is longest first.
struct Language {
    timers: &'static [&'static str],
    timer_suffixes: &'static [&'static str],
    alarms: &'static [&'static str],
    alarm_suffixes: &'static [&'static str],
    reminders: &'static [&'static str],
    numbers: &'static [(&'static str, u32)],
    units: &'static [(&'static str, i64)],
    durations: &'static [(&'static str, i64)],
    days: &'static [(&'static str, Day)],
    meridians: &'static [(&'static str, Meridian)],
    named_times: &'static [(&'static str, (u32, u32))],
    joiners: &'static [&'static str],
    relative: &'static str,
    label_joiner: &'static str,
    optional_person: &'static str,
    time_prefixes: &'static [&'static str],
    unit_suffixes: &'static [&'static str],
    after: &'static str,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Day {
    Offset(i64),
    Weekday(u32),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Meridian {
    Am,
    Pm,
    Night,
}
const EN: Language = Language {
    timers: &[
        "set a timer for",
        "start a timer for",
        "set timer for",
        "start timer for",
        "timer for",
        "set a timer",
        "start a timer",
        "set timer",
        "start timer",
        "timer",
    ],
    timer_suffixes: &["timer"],
    alarms: &[
        "set an alarm",
        "set alarm",
        "wake me up at",
        "wake me at",
        "wake me up",
        "alarm",
    ],
    alarm_suffixes: &["alarm"],
    reminders: &["remind me"],
    numbers: &[
        ("a", 1),
        ("an", 1),
        ("one", 1),
        ("two", 2),
        ("three", 3),
        ("four", 4),
        ("five", 5),
        ("six", 6),
        ("seven", 7),
        ("eight", 8),
        ("nine", 9),
        ("ten", 10),
        ("eleven", 11),
        ("twelve", 12),
    ],
    units: &[
        ("second", 1000),
        ("seconds", 1000),
        ("sec", 1000),
        ("secs", 1000),
        ("s", 1000),
        ("minute", 60000),
        ("minutes", 60000),
        ("min", 60000),
        ("mins", 60000),
        ("m", 60000),
        ("hour", 3600000),
        ("hours", 3600000),
        ("hr", 3600000),
        ("hrs", 3600000),
        ("h", 3600000),
    ],
    durations: &[("half an hour", 1800000), ("half hour", 1800000)],
    days: &[
        ("day after tomorrow", Day::Offset(2)),
        ("today", Day::Offset(0)),
        ("tomorrow", Day::Offset(1)),
        ("monday", Day::Weekday(0)),
        ("tuesday", Day::Weekday(1)),
        ("wednesday", Day::Weekday(2)),
        ("thursday", Day::Weekday(3)),
        ("friday", Day::Weekday(4)),
        ("saturday", Day::Weekday(5)),
        ("sunday", Day::Weekday(6)),
    ],
    meridians: &[("am", Meridian::Am), ("pm", Meridian::Pm)],
    named_times: &[("noon", (12, 0)), ("midnight", (0, 0))],
    joiners: &["for", "at", "to", "on"],
    relative: "in",
    label_joiner: "to",
    optional_person: "",
    time_prefixes: &["set an", "set a", "set"],
    unit_suffixes: &[],
    after: "",
};
const RU: Language = Language {
    timers: &[
        "поставь таймер на",
        "поставь таймер",
        "таймер на",
        "таймер",
        "засеки",
    ],
    timer_suffixes: &["таймер"],
    alarms: &[
        "поставь будильник",
        "заведи будильник",
        "разбуди меня",
        "разбуди",
        "будильник",
    ],
    alarm_suffixes: &["будильник"],
    reminders: &["напоминание", "напомни"],
    numbers: &[
        ("один", 1),
        ("одна", 1),
        ("одну", 1),
        ("два", 2),
        ("две", 2),
        ("три", 3),
        ("четыре", 4),
        ("пять", 5),
        ("шесть", 6),
        ("семь", 7),
        ("восемь", 8),
        ("девять", 9),
        ("десять", 10),
        ("одиннадцать", 11),
        ("двенадцать", 12),
        ("пятнадцать", 15),
        ("двадцать", 20),
        ("тридцать", 30),
        ("сорок", 40),
        ("пятьдесят", 50),
    ],
    units: &[
        ("секунда", 1000),
        ("секунды", 1000),
        ("секунд", 1000),
        ("секунду", 1000),
        ("сек", 1000),
        ("с", 1000),
        ("минута", 60000),
        ("минуты", 60000),
        ("минут", 60000),
        ("минуту", 60000),
        ("мин", 60000),
        ("м", 60000),
        ("час", 3600000),
        ("часа", 3600000),
        ("часов", 3600000),
        ("ч", 3600000),
    ],
    durations: &[
        ("полтора часа", 5400000),
        ("полчаса", 1800000),
        ("час", 3600000),
        ("минуту", 60000),
    ],
    days: &[
        ("сегодня", Day::Offset(0)),
        ("завтра", Day::Offset(1)),
        ("послезавтра", Day::Offset(2)),
        ("понедельник", Day::Weekday(0)),
        ("вторник", Day::Weekday(1)),
        ("среда", Day::Weekday(2)),
        ("среду", Day::Weekday(2)),
        ("четверг", Day::Weekday(3)),
        ("пятница", Day::Weekday(4)),
        ("пятницу", Day::Weekday(4)),
        ("суббота", Day::Weekday(5)),
        ("субботу", Day::Weekday(5)),
        ("воскресенье", Day::Weekday(6)),
    ],
    meridians: &[
        ("утра", Meridian::Am),
        ("дня", Meridian::Pm),
        ("вечера", Meridian::Pm),
        ("ночи", Meridian::Night),
    ],
    named_times: &[("полдень", (12, 0)), ("полночь", (0, 0))],
    joiners: &["на", "в", "во"],
    relative: "через",
    label_joiner: "",
    optional_person: "мне",
    time_prefixes: &[],
    unit_suffixes: &[],
    after: "",
};
const KK: Language = Language {
    timers: &["таймер"],
    timer_suffixes: &["таймер"],
    alarms: &["оятқыш", "ояту"],
    alarm_suffixes: &["оятқыш", "оят"],
    reminders: &["еске салу", "еске сал", "ескерт"],
    numbers: &[],
    units: &[
        ("секунд", 1000),
        ("сек", 1000),
        ("минут", 60000),
        ("мин", 60000),
        ("сағат", 3600000),
    ],
    durations: &[("жарты сағат", 1800000)],
    days: &[
        ("бүгін", Day::Offset(0)),
        ("ертең", Day::Offset(1)),
        ("бүрсігүні", Day::Offset(2)),
        ("дүйсенбі", Day::Weekday(0)),
        ("сейсенбі", Day::Weekday(1)),
        ("сәрсенбі", Day::Weekday(2)),
        ("бейсенбі", Day::Weekday(3)),
        ("жұма", Day::Weekday(4)),
        ("сенбі", Day::Weekday(5)),
        ("жексенбі", Day::Weekday(6)),
    ],
    meridians: &[("таңғы", Meridian::Am), ("кешкі", Meridian::Pm)],
    named_times: &[],
    joiners: &[],
    relative: "",
    label_joiner: "",
    optional_person: "",
    time_prefixes: &["мені"],
    unit_suffixes: &[
        "қа", "ке", "ға", "ге", "тан", "тен", "дан", "ден", "нан", "нен",
    ],
    after: "кейін",
};
const LANGUAGES: &[Language] = &[EN, RU, KK];

struct Token<'a> {
    original: &'a str,
    word: String,
    last: bool,
}
impl Token<'_> {
    fn matches(&self, expected: &str) -> bool {
        self.word == expected
            || (self.last && self.word.chars().count() >= 2 && expected.starts_with(&self.word))
    }
}
fn phrase_len(tokens: &[Token<'_>], phrase: &str) -> Option<usize> {
    let mut count = 0;
    for word in phrase.split_whitespace() {
        if !tokens.get(count)?.matches(word) {
            return None;
        }
        count += 1;
    }
    (count > 0).then_some(count)
}
fn command_len(tokens: &[Token<'_>], phrases: &[&str]) -> Option<usize> {
    phrases.iter().find_map(|p| phrase_len(tokens, p))
}
// Match only a final-token prefix, and only if all matching words have the
// same meaning. In particular "to" cannot choose between today and tomorrow.
fn vocabulary<V: Copy + PartialEq>(
    tokens: &[Token<'_>],
    table: &[(&str, V)],
) -> Option<(V, usize)> {
    for &(word, value) in table {
        let n = word.split_whitespace().count();
        if tokens.len() >= n
            && tokens[..n]
                .iter()
                .map(|t| t.word.as_str())
                .eq(word.split_whitespace())
        {
            return Some((value, n));
        }
    }
    let mut found = None;
    for &(word, value) in table {
        if let Some(n) = phrase_len(tokens, word) {
            if let Some((previous, _)) = found {
                if previous != value {
                    return None;
                }
            }
            found = Some((value, n));
        }
    }
    found
}
fn strip_case<'a>(s: &'a str, lang: &Language) -> &'a str {
    lang.unit_suffixes
        .iter()
        .find_map(|suffix| s.strip_suffix(suffix))
        .unwrap_or(s)
}
fn unit(t: &Token<'_>, lang: &Language) -> Option<i64> {
    let word = strip_case(&t.word, lang);
    if let Some(&(_, ms)) = lang.units.iter().find(|(name, _)| *name == word) {
        return Some(ms);
    }
    if !t.last || t.word.chars().count() < 2 {
        return None;
    }
    let mut found = None;
    for &(name, ms) in lang.units {
        let matches = name.starts_with(&t.word)
            || t.word.strip_prefix(name).is_some_and(|tail| {
                lang.unit_suffixes
                    .iter()
                    .any(|suffix| suffix.starts_with(tail))
            });
        if matches {
            if found.is_some_and(|previous| previous != ms) {
                return None;
            }
            found = Some(ms);
        }
    }
    found
}
fn duration_literal(tokens: &[Token<'_>], lang: &Language) -> Option<(i64, usize)> {
    // Case endings belong to the unit, including in "жарты сағатқа".
    // Check exact forms before considering an unfinished final word.
    for partial in [false, true] {
        let mut found = None;
        for &(phrase, ms) in lang.durations {
            let n = phrase.split_whitespace().count();
            if tokens.len() < n {
                continue;
            }
            let matches = tokens
                .iter()
                .zip(phrase.split_whitespace())
                .enumerate()
                .all(|(i, (t, w))| {
                    t.word == w
                        || (i + 1 == n && strip_case(&t.word, lang) == w)
                        || (partial && t.matches(w))
                        || (partial
                            && i + 1 == n
                            && t.last
                            && t.word.chars().count() >= 2
                            && t.word.strip_prefix(w).is_some_and(|tail| {
                                lang.unit_suffixes
                                    .iter()
                                    .any(|suffix| suffix.starts_with(tail))
                            }))
                });
            if matches {
                if found.is_some_and(|(previous, _)| previous != ms) {
                    return None;
                }
                found = Some((ms, n));
            }
        }
        if found.is_some() {
            return found;
        }
    }
    None
}
fn number(word: &str, lang: &Language) -> Option<f64> {
    lang.numbers
        .iter()
        .find_map(|&(s, n)| (s == word).then_some(n as f64))
        .or_else(|| {
            word.parse::<f64>()
                .ok()
                .filter(|_| word.bytes().all(|b| b.is_ascii_digit() || b == b'.'))
        })
}
fn compact_duration(t: &Token<'_>, lang: &Language) -> Option<f64> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"^([0-9]+(?:\.[0-9]+)?)(\p{L}+)").unwrap());
    let mut rest = t.word.as_str();
    let mut total = 0.;
    while !rest.is_empty() {
        let captures = re.captures(rest)?;
        let matched = captures.get(0)?;
        let n: f64 = captures[1].parse().ok()?;
        if n <= 0. {
            return None;
        }
        let u = Token {
            original: t.original,
            word: captures[2].into(),
            last: t.last && matched.end() == rest.len(),
        };
        total += n * unit(&u, lang)? as f64;
        rest = &rest[matched.end()..];
    }
    Some(total)
}
/// The duration grammar consumes complete components only, leaving reminder
/// text untouched. Callers requiring a full duration also check the count.
fn duration(tokens: &[Token<'_>], lang: &Language) -> Option<(i64, usize)> {
    let mut i = 0;
    let mut total = 0.;
    let mut count = 0;
    while i < tokens.len() {
        let part = if let Some((ms, n)) = duration_literal(&tokens[i..], lang) {
            Some((ms as f64, n))
        } else if let Some(mut n) = number(&tokens[i].word, lang) {
            let mut width = 1;
            // Simple word compounds, e.g. "двадцать пять". Numeric tokens
            // are kept separate so "20 5 minutes" cannot become 25 minutes.
            if lang.numbers.iter().any(|(word, _)| *word == tokens[i].word)
                && (20. ..=50.).contains(&n)
                && n % 10. == 0.
            {
                if let Some((_, ones)) = tokens.get(i + 1).and_then(|t| {
                    lang.numbers
                        .iter()
                        .find(|(word, ones)| *word == t.word && (1..=9).contains(ones))
                }) {
                    n += *ones as f64;
                    width += 1;
                }
            }
            let u = tokens.get(i + width).and_then(|t| unit(t, lang));
            u.filter(|_| n > 0.).map(|u| (n * u as f64, width + 1))
        } else {
            compact_duration(&tokens[i], lang).map(|ms| (ms, 1))
        };
        let Some((ms, n)) = part else {
            break;
        };
        total += ms;
        i += n;
        count += 1;
        if count > 12 || total > 86_400_000. {
            return None;
        }
    }
    (i > 0 && total >= 1000. && total <= 86_400_000. && total.fract() == 0.)
        .then_some((total as i64, i))
}
fn joiner(tokens: &[Token<'_>], i: &mut usize, lang: &Language) -> bool {
    if tokens
        .get(*i)
        .is_some_and(|t| lang.joiners.contains(&t.word.as_str()))
    {
        *i += 1;
        true
    } else {
        false
    }
}
fn raw_time(word: &str, bare: bool, meridian: Option<Meridian>) -> Option<(u32, u32)> {
    if word.is_empty() || !word.bytes().all(|b| b.is_ascii_digit() || b == b':') {
        return None;
    }
    let (h, m) = if let Some((h, m)) = word.split_once(':') {
        if h.is_empty() || h.len() > 2 || m.len() != 2 {
            return None;
        }
        (h.parse::<u32>().ok()?, m.parse::<u32>().ok()?)
    } else {
        if !bare && meridian.is_none() || word.len() > 2 {
            return None;
        }
        (word.parse::<u32>().ok()?, 0)
    };
    if m > 59 {
        return None;
    }
    let h = match meridian {
        Some(Meridian::Am) if (1..=12).contains(&h) => h % 12,
        Some(Meridian::Pm) if (1..=12).contains(&h) => h % 12 + 12,
        Some(Meridian::Night) if h == 12 => 0,
        Some(Meridian::Night) if (1..=4).contains(&h) => h,
        None if h <= 23 => h,
        _ => return None,
    };
    Some((h, m))
}
fn clock<T: TimeZone>(
    tokens: &[Token<'_>],
    lang: &Language,
    now: &DateTime<T>,
    bare: bool,
) -> Option<(i64, usize)> {
    let mut i = 0;
    let mut connector = joiner(tokens, &mut i, lang);
    let mut day_word = None;
    if let Some((day, n)) = vocabulary(&tokens[i..], lang.days) {
        day_word = Some(day);
        i += n;
        connector |= joiner(tokens, &mut i, lang);
    }
    let mut meridian = None;
    if let Some((m, n)) = vocabulary(&tokens[i..], lang.meridians) {
        meridian = Some(m);
        i += n;
    }
    let token = tokens.get(i)?;
    i += 1;
    let mut word = token.word.as_str();
    // Kazakh clock endings use a hyphen and include locative -да/-де.
    if !lang.unit_suffixes.is_empty() {
        if let Some((time, suffix)) = word.rsplit_once('-') {
            if !lang.unit_suffixes.contains(&suffix) && suffix != "да" && suffix != "де" {
                return None;
            }
            word = time;
        }
    }
    if let Some((m, n)) = vocabulary(&tokens[i..], lang.meridians) {
        if meridian.is_some() {
            return None;
        }
        meridian = Some(m);
        i += n;
    } else if let Some(raw) = word.strip_suffix("am") {
        if meridian.is_some() {
            return None;
        }
        meridian = Some(Meridian::Am);
        word = raw;
    } else if let Some(raw) = word.strip_suffix("pm") {
        if meridian.is_some() {
            return None;
        }
        meridian = Some(Meridian::Pm);
        word = raw;
    }
    let before_day = i;
    joiner(tokens, &mut i, lang);
    if let Some((day, n)) = vocabulary(&tokens[i..], lang.days) {
        if day_word.is_some() {
            return None;
        }
        day_word = Some(day);
        i += n;
    } else {
        i = before_day;
    }
    let (h, m) = if let Some((time, _)) = vocabulary(std::slice::from_ref(token), lang.named_times)
    {
        if meridian.is_some() {
            return None;
        }
        time
    } else {
        raw_time(word, bare || (day_word.is_some() && connector), meridian)?
    };
    let date = match day_word {
        Some(day) => {
            let delta = match day {
                Day::Offset(n) => n,
                Day::Weekday(n) => {
                    (n as i64 - now.weekday().num_days_from_monday() as i64).rem_euclid(7)
                }
            };
            Some((
                now.date_naive().checked_add_signed(Duration::days(delta))?,
                day == Day::Offset(0),
                matches!(day, Day::Weekday(_)),
            ))
        }
        None => None,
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
            return Some((resolved.with_timezone(&Utc).timestamp_millis(), i));
        }
        if explicit_today || date.is_some() && !weekday {
            return None;
        }
        day = day.checked_add_signed(Duration::days(if weekday { 7 } else { 1 }))?;
    }
    None
}
fn label(tokens: &[Token<'_>]) -> String {
    if tokens.is_empty() {
        "Reminder".into()
    } else {
        tokens
            .iter()
            .map(|t| t.original)
            .collect::<Vec<_>>()
            .join(" ")
    }
}
fn relative_plan<T: TimeZone>(
    tokens: &[Token<'_>],
    lang: &Language,
    now: &DateTime<T>,
    label_before: Option<&[Token<'_>]>,
) -> Option<Plan> {
    let (ms, n) = duration(tokens, lang)?;
    let mut remaining = &tokens[n..];
    if !lang.after.is_empty() {
        if remaining.first()?.word != lang.after {
            return None;
        }
        remaining = &remaining[1..];
    }
    if !lang.label_joiner.is_empty() && !remaining.is_empty() {
        if remaining[0].word != lang.label_joiner {
            return None;
        }
        remaining = &remaining[1..];
    }
    let label_tokens = if let Some(before) = label_before {
        if !remaining.is_empty() {
            return None;
        }
        before
    } else {
        remaining
    };
    Some(Plan {
        kind: Kind::Reminder,
        label: label(label_tokens),
        due_ms: now.timestamp_millis().checked_add(ms)?,
        duration_ms: Some(ms),
    })
}
fn reminder<T: TimeZone>(tokens: &[Token<'_>], lang: &Language, now: &DateTime<T>) -> Option<Plan> {
    if let Some(n) = command_len(tokens, lang.reminders) {
        let mut rest = &tokens[n..];
        if !lang.optional_person.is_empty()
            && rest.first().is_some_and(|t| t.word == lang.optional_person)
        {
            rest = &rest[1..];
        }
        if !lang.relative.is_empty() {
            if rest.first()?.word == lang.relative {
                return relative_plan(&rest[1..], lang, now, None);
            }
            if let Some(split) = rest.iter().rposition(|t| t.word == lang.relative) {
                let mut before = &rest[..split];
                if !lang.label_joiner.is_empty() {
                    if before.first()?.word != lang.label_joiner {
                        return None;
                    }
                    before = &before[1..];
                }
                if before.is_empty() {
                    return None;
                }
                return relative_plan(&rest[split + 1..], lang, now, Some(before));
            }
        } else if let Some(plan) = relative_plan(rest, lang, now, None) {
            return Some(plan);
        }
        let (due, n) = clock(rest, lang, now, false)?;
        let mut remaining = &rest[n..];
        if !lang.label_joiner.is_empty() && !remaining.is_empty() {
            if remaining[0].word != lang.label_joiner {
                return None;
            }
            remaining = &remaining[1..];
        }
        return Some(Plan {
            kind: Kind::Reminder,
            label: label(remaining),
            due_ms: due,
            duration_ms: None,
        });
    }
    // Kazakh naturally puts the scheduling phrase before "еске сал".
    if !lang.after.is_empty() {
        for split in 1..tokens.len() {
            if let Some(n) = command_len(&tokens[split..], lang.reminders) {
                let before = &tokens[..split];
                let mut plan = relative_plan(before, lang, now, Some(&[])).or_else(|| {
                    let (due, n) = clock(before, lang, now, false)?;
                    (n == before.len()).then(|| Plan {
                        kind: Kind::Reminder,
                        label: String::new(),
                        due_ms: due,
                        duration_ms: None,
                    })
                })?;
                plan.label = label(&tokens[split + n..]);
                return Some(plan);
            }
        }
    }
    None
}
/// Entirely local and bounded by 512 input bytes. Only the final input token
/// may be completed; labels always come from the corresponding original tokens.
pub fn parse<T: TimeZone>(input: &str, now: DateTime<T>) -> Option<Plan> {
    if input.len() > 512 {
        return None;
    }
    let mut tokens: Vec<_> = input
        .split_whitespace()
        .map(|original| Token {
            original,
            word: original.to_lowercase().replace('ё', "е"),
            last: false,
        })
        .collect();
    tokens.last_mut()?.last = true;
    for lang in LANGUAGES {
        if let Some(plan) = reminder(&tokens, lang, &now) {
            return Some(plan);
        }
        let timer = command_len(&tokens, lang.timers)
            .map(|n| &tokens[n..])
            .or_else(|| {
                let split = tokens.len().checked_sub(1)?;
                command_len(&tokens[split..], lang.timer_suffixes).map(|_| &tokens[..split])
            });
        if let Some((ms, _)) =
            timer.and_then(|ts| duration(ts, lang).filter(|(_, n)| *n == ts.len()))
        {
            return Some(Plan {
                kind: Kind::Timer,
                label: "Timer".into(),
                due_ms: now.timestamp_millis().checked_add(ms)?,
                duration_ms: Some(ms),
            });
        }
        if let Some(n) = command_len(&tokens, lang.alarms) {
            if let Some((due, _)) =
                clock(&tokens[n..], lang, &now, true).filter(|(_, used)| *used == tokens.len() - n)
            {
                return Some(Plan {
                    kind: Kind::Alarm,
                    label: "Alarm".into(),
                    due_ms: due,
                    duration_ms: None,
                });
            }
        }
        let skip = command_len(&tokens, lang.time_prefixes).unwrap_or(0);
        let rest = &tokens[skip..];
        // Parse the time prefix once instead of trying every occurrence of
        // an alarm word (ordinary searches can repeat that word many times).
        if let Some((due, split)) = clock(rest, lang, &now, true) {
            if let Some(n) = command_len(&rest[split..], lang.alarm_suffixes) {
                let due = if split + n == rest.len() {
                    Some(due)
                } else {
                    // English also permits "7:30 alarm tomorrow". Only this
                    // one recognized placement needs a temporary token view.
                    let when: Vec<_> = rest[..split]
                        .iter()
                        .chain(rest[split + n..].iter())
                        .map(|t| Token {
                            original: t.original,
                            word: t.word.clone(),
                            last: t.last,
                        })
                        .collect();
                    clock(&when, lang, &now, true)
                        .filter(|(_, n)| *n == when.len())
                        .map(|(due, _)| due)
                };
                if let Some(due) = due {
                    return Some(Plan {
                        kind: Kind::Alarm,
                        label: "Alarm".into(),
                        due_ms: due,
                        duration_ms: None,
                    });
                }
            }
        }
    }
    None
}
#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Timelike;
    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 9, 10, 0, 0).unwrap()
    }
    #[test]
    fn multilingual_timers_and_partial_units() {
        for (s, seconds) in [
            ("timer 10 mi", 600),
            ("таймер на 10 минут", 600),
            ("таймер 10 мин", 600),
            ("поставь таймер на полчаса", 1800),
            ("засеки 5 минут", 300),
            ("10 минут таймер", 600),
            ("таймер на полтора часа", 5400),
            ("таймер на час", 3600),
            ("таймер на минуту", 60),
            ("таймер 1 ч 30 мин", 5400),
            ("таймер 10 минут", 600),
            ("10 минутқа таймер", 600),
            ("таймер жарты сағат", 1800),
            ("таймер жарты сағатқа", 1800),
            ("таймер жарты сағатқ", 1800),
            ("жарты сағатқа таймер", 1800),
            ("таймер 10 минутта", 600),
            ("таймер 2 сағат", 7200),
            ("таймер 10 ми", 600),
            ("таймер 10 мину", 600),
            ("таймер полтора ча", 5400),
            ("10 минут тай", 600),
            ("таймер 10 секу", 10),
            ("таймер жарты са", 1800),
            ("10 минутқа та", 600),
            ("timer 1h30m", 5400),
            ("ТАЙМЕР ПЯТЬ МИНУТ", 300),
            ("таймер двадцать пять минут", 1500),
        ] {
            let p = parse(s, now()).unwrap_or_else(|| panic!("{s}"));
            assert_eq!(p.kind, Kind::Timer, "{s}");
            assert_eq!(p.label, "Timer", "{s}");
            assert_eq!(p.duration_ms, Some(seconds * 1000), "{s}");
            assert_eq!(p.due_ms - now().timestamp_millis(), seconds * 1000, "{s}");
        }
    }
    #[test]
    fn multilingual_clocks_and_partial_keywords() {
        for (s, h, m, d) in [
            ("set 23:00 ala", 23, 0, 9),
            ("set 23:00 al", 23, 0, 9),
            ("будильник на 7:30 за", 7, 30, 10),
            ("23:00 буд", 23, 0, 9),
            ("alarm 7", 7, 0, 10),
            ("wake me up at 7", 7, 0, 10),
            ("будильник на 7", 7, 0, 10),
            ("разбуди в 7", 7, 0, 10),
            ("будильник на 7:30", 7, 30, 10),
            ("будильник в 7 утра", 7, 0, 10),
            ("поставь будильник на 23:00", 23, 0, 9),
            ("заведи будильник на 6:45", 6, 45, 10),
            ("разбуди меня в 6:30", 6, 30, 10),
            ("разбуди в 7 завтра", 7, 0, 10),
            ("будильник на завтра 7:00", 7, 0, 10),
            ("будильник на завтра в 7:00", 7, 0, 10),
            ("будильник на 7:00 в понедельник", 7, 0, 14),
            ("23:00 будильник", 23, 0, 9),
            ("будильник в полдень", 12, 0, 9),
            ("будильник в полночь", 0, 0, 10),
            ("будильник в 12 ночи", 0, 0, 10),
            ("будильник в 4 ночи", 4, 0, 10),
            ("будильник в 12 дня", 12, 0, 9),
            ("будильник в 7 вечера", 19, 0, 9),
            ("будильник в 7 послезавтра", 7, 0, 11),
            ("alarm 7 day after tomorrow", 7, 0, 11),
            ("alarm day after tomorrow at 7", 7, 0, 11),
            ("оятқыш 7:00", 7, 0, 10),
            ("ертең 7:30-ға оятқыш", 7, 30, 10),
            ("мені 6:30-да оят", 6, 30, 10),
            ("ояту 7", 7, 0, 10),
            ("оятқыш таңғы 7", 7, 0, 10),
            ("оятқыш бүгін 17:00", 17, 0, 9),
            ("будильник сегодня в 17:00", 17, 0, 9),
            ("оятқыш 7:30-да", 7, 30, 10),
            ("оятқыш кешкі 7", 19, 0, 9),
            ("оятқыш бүрсігүні 7:00", 7, 0, 11),
            ("ертең 7:30-ға оят", 7, 30, 10),
            ("7:30 оятқ", 7, 30, 10),
            ("оятқыш 7:00 ер", 7, 0, 10),
            ("оятқыш 7:00 сей", 7, 0, 15),
            ("оятқыш 7:00 сен", 7, 0, 12),
            ("будильник на 7:00 пон", 7, 0, 14),
            ("alarm noo", 12, 0, 9),
            ("будильник в полд", 12, 0, 9),
            ("alarm 0", 0, 0, 10),
            ("alarm 23", 23, 0, 9),
        ] {
            let p = parse(s, now()).unwrap_or_else(|| panic!("{s}"));
            let t = Utc.timestamp_millis_opt(p.due_ms).unwrap();
            assert_eq!(p.kind, Kind::Alarm, "{s}");
            assert_eq!((t.hour(), t.minute(), t.day()), (h, m, d), "{s}");
            assert_eq!(p.duration_ms, None, "{s}");
        }
    }
    #[test]
    fn multilingual_reminders_preserve_original_labels() {
        for (s, seconds, text) in [
            (
                "напомни через 20 минут позвонить маме",
                1200,
                "позвонить маме",
            ),
            ("напомни мне через час выпить воды", 3600, "выпить воды"),
            (
                "напомни позвонить маме через 20 минут",
                1200,
                "позвонить маме",
            ),
            ("напоминание через 10 минут", 600, "Reminder"),
            ("20 минуттан кейін еске сал су іш", 1200, "су іш"),
            ("20 минуттан кейін еске салу Су Іш", 1200, "Су Іш"),
            ("20 минуттан кейін ескерт Су Іш", 1200, "Су Іш"),
            ("еске сал 20 минуттан кейін Су Іш", 1200, "Су Іш"),
            (
                "Напомни МНЕ через ПЯТЬ МИНУТ Позвонить МАМЕ",
                300,
                "Позвонить МАМЕ",
            ),
            ("НАПОМНИ через час Купить МЁД", 3600, "Купить МЁД"),
            // U+0130 lowercases to two code points: label offsets must never
            // be derived from a lowercased string's byte length.
            ("remind me in 5m to İSTANBUL", 300, "İSTANBUL"),
            ("remind me to İSTANBUL in 5m", 300, "İSTANBUL"),
            ("напомни İSTANBUL через 5 минут", 300, "İSTANBUL"),
            ("напомни\tмне через час\nВыпить   ВОДЫ", 3600, "Выпить ВОДЫ"),
            ("напоминание через 10 ми", 600, "Reminder"),
        ] {
            let p = parse(s, now()).unwrap_or_else(|| panic!("{s}"));
            assert_eq!(p.kind, Kind::Reminder, "{s}");
            assert_eq!(p.duration_ms, Some(seconds * 1000), "{s}");
            assert_eq!(p.due_ms - now().timestamp_millis(), seconds * 1000, "{s}");
            assert_eq!(p.label, text, "{s}");
        }
        for (s, h, m, d, text) in [
            (
                "напомни завтра в 9 оплатить аренду",
                9,
                0,
                10,
                "оплатить аренду",
            ),
            ("напомни в 17:00 позвонить", 17, 0, 9, "позвонить"),
            ("ертең 9:00-да еске сал төлем", 9, 0, 10, "төлем"),
            (
                "напомни мне завтра в 9 Оплатить АРЕНДУ",
                9,
                0,
                10,
                "Оплатить АРЕНДУ",
            ),
            ("напомни в 17:00", 17, 0, 9, "Reminder"),
            ("Ертең 9:00-да ЕСКЕ САЛ Төлем", 9, 0, 10, "Төлем"),
        ] {
            let p = parse(s, now()).unwrap_or_else(|| panic!("{s}"));
            let t = Utc.timestamp_millis_opt(p.due_ms).unwrap();
            assert_eq!(p.kind, Kind::Reminder, "{s}");
            assert_eq!((t.hour(), t.minute(), t.day()), (h, m, d), "{s}");
            assert_eq!(p.label, text, "{s}");
        }
    }
    #[test]
    fn multilingual_searches_and_incomplete_times_stay_strict() {
        for s in [
            "fire alarm",
            "set alarm clock",
            "smoke alarm settings",
            "будильник скачать",
            "будильник онлайн",
            "таймер онлайн",
            "оятқыш әуені",
            "напомни пароль",
            "часы",
            "7 минут назад",
            "сколько минут в часе",
            "alarm",
            "будильник",
            "set 23:00",
            "23:00",
            "s",
            "ti",
            "alarm 7:3",
            "будильник на 7:3",
            "оятқыш 7:3",
            "alarm 24",
            "alarm -1",
            "alarm 7 to",
            "alarm 7 t",
            "23:00 a",
            "23:00 б",
            "remind me at 7",
            "remind me tomorrow 7",
            "напомни в 7",
            "напомни 7",
            "напомни завтра 7",
            "timer 10 q",
            "timer 10 minutez",
            "timer 10.0.1m",
            "будильник в 5 ночи",
            "будильник в 0 утра",
            "таймер 1 час мусор",
            "таймер 10 ми потом",
            "timer 10 mi later",
            "al 7:00",
            "буд 7:00",
            "timer 1h and 2m",
            "оятқыш 7:00-foo",
            "оятқыш 7:30:10",
            "таймер 10 минутан",
            "будильник в пол",
            "alarm at 7:3 pm",
            "7:3 alarm",
            "alarm 7 toda",
            "таймер на м",
            "таймер на ч",
            "таймер 20 5 минут",
            "10 ми таймер",
            "будильник на 7:00 по",
            "оятқыш 7:00 се",
            "оятқыш 7:00 е",
            "таймер 10 минутта кейін",
        ] {
            assert!(parse(s, now()).is_none(), "{s}");
        }
        assert!(parse(&"a".repeat(513), now()).is_none());
    }
    #[test]
    fn russian_number_and_unit_tables() {
        for &(word, n) in RU.numbers {
            let p = parse(&format!("таймер {word} минут"), now()).unwrap();
            assert_eq!(p.duration_ms, Some(n as i64 * 60000), "{word}");
        }
        for &(word, ms) in RU.units {
            let p = parse(&format!("таймер 2 {word}"), now()).unwrap();
            assert_eq!(p.duration_ms, Some(2 * ms), "{word}");
        }
        for &suffix in KK.unit_suffixes {
            let p = parse(&format!("10 минут{suffix} таймер"), now()).unwrap();
            assert_eq!(p.duration_ms, Some(600000), "{suffix}");
        }
    }
    #[test]
    fn all_weekday_forms() {
        for lang in [&RU, &KK] {
            for &(word, day) in lang.days {
                let Day::Weekday(weekday) = day else {
                    continue;
                };
                let query = if lang.relative == "через" {
                    format!("будильник на 7:00 во {word}")
                } else {
                    format!("оятқыш {word} 7:00")
                };
                let p = parse(&query, now()).unwrap_or_else(|| panic!("{query}"));
                let t = Utc.timestamp_millis_opt(p.due_ms).unwrap();
                let mut delta = (weekday as i64 - 2).rem_euclid(7);
                if delta == 0 {
                    delta = 7;
                }
                assert_eq!(
                    (t.hour(), t.minute(), t.day()),
                    (7, 0, 9 + delta as u32),
                    "{query}"
                );
            }
        }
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
