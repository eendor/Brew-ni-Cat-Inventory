//! What the app keeps on the device (sign-in, unsent entries, last data, drafts), plus the
//! clock and new ids.

use chrono::{DateTime, Datelike, FixedOffset, SecondsFormat, TimeZone, Utc};
use serde::{de::DeserializeOwned, Serialize};

fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

pub fn load<T: DeserializeOwned>(key: &str) -> Option<T> {
    let text = storage()?.get_item(key).ok().flatten()?;
    serde_json::from_str(&text).ok()
}

/// True only if the browser actually retained the value.
pub fn save<T: Serialize>(key: &str, value: &T) -> bool {
    if let (Some(s), Ok(text)) = (storage(), serde_json::to_string(value)) {
        s.set_item(key, &text).is_ok()
    } else {
        false
    }
}

pub fn remove(key: &str) {
    if let Some(s) = storage() {
        let _ = s.remove_item(key);
    }
}

pub fn online() -> bool {
    web_sys::window().map(|w| w.navigator().on_line()).unwrap_or(true)
}

pub fn page_visible() -> bool {
    web_sys::window()
        .and_then(|w| w.document())
        .map(|d| d.visibility_state() == web_sys::VisibilityState::Visible)
        .unwrap_or(true)
}

/// Milliseconds since 1970.
pub fn now_ms() -> i64 {
    js_sys::Date::now() as i64
}

/// A new random id (UUID v4).
pub fn new_id() -> String {
    if let Some(crypto) = web_sys::window().and_then(|w| w.crypto().ok()) {
        let has = js_sys::Reflect::has(&crypto, &wasm_bindgen::JsValue::from_str("randomUUID")).unwrap_or(false);
        if has {
            return crypto.random_uuid();
        }
    }
    let hex = |n: usize| -> String {
        (0..n)
            .map(|_| format!("{:x}", (js_sys::Math::random() * 16.0) as u8 & 0xf))
            .collect()
    };
    let variant = ["8", "9", "a", "b"][(js_sys::Math::random() * 4.0) as usize & 3];
    format!("{}-{}-4{}-{}{}-{}", hex(8), hex(4), hex(3), variant, hex(3), hex(12))
}

/// The shop's clock: Philippine time, UTC+8 all year.
pub fn manila() -> FixedOffset {
    FixedOffset::east_opt(8 * 3600).expect("valid offset")
}

fn local_time(ms: i64) -> Option<DateTime<FixedOffset>> {
    DateTime::from_timestamp_millis(ms).map(|t| t.with_timezone(&manila()))
}

/// The database's time text for a moment.
pub fn iso(ms: i64) -> String {
    DateTime::from_timestamp_millis(ms)
        .unwrap_or_default()
        .to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// Reads the database's time text.
pub fn parse_iso(text: &str) -> Option<i64> {
    DateTime::parse_from_rfc3339(text)
        .map(|t| t.with_timezone(&Utc).timestamp_millis())
        .ok()
}

/// "Dec 7"
pub fn day(ms: i64) -> String {
    local_time(ms).map(|t| t.format("%b %-d").to_string()).unwrap_or_default()
}

/// "Mon, Dec 7"
pub fn weekday(ms: i64) -> String {
    local_time(ms).map(|t| t.format("%a, %b %-d").to_string()).unwrap_or_default()
}

/// "3:05 PM"
pub fn clock(ms: i64) -> String {
    local_time(ms).map(|t| t.format("%-I:%M %p").to_string()).unwrap_or_default()
}

/// "Dec 7, 3:05 PM"
pub fn day_clock(ms: i64) -> String {
    format!("{}, {}", day(ms), clock(ms))
}

/// A key for grouping by day: 20261207.
pub fn day_key(ms: i64) -> i64 {
    local_time(ms)
        .map(|t| t.year() as i64 * 10_000 + t.month() as i64 * 100 + t.day() as i64)
        .unwrap_or(0)
}

/// "just now", "5 min ago", "3 h ago", "yesterday", "4 days ago", or the date.
pub fn ago(ms: i64) -> String {
    let secs = (now_ms() - ms) / 1000;
    let days = match (local_time(now_ms()), local_time(ms)) {
        (Some(now), Some(then)) => (now.date_naive() - then.date_naive()).num_days(),
        _ => 0,
    };
    match days {
        _ if secs < 60 => "just now".into(),
        _ if secs < 3600 => format!("{} min ago", secs / 60),
        0 => format!("{} h ago", secs / 3600),
        1 => "yesterday".into(),
        2..=6 => format!("{days} days ago"),
        _ => day(ms),
    }
}

/// A month as (year, month).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Month {
    pub year: i32,
    pub month: u32,
}

impl Month {
    pub fn now() -> Month {
        let t = local_time(now_ms()).unwrap_or_default();
        Month { year: t.year(), month: t.month() }
    }

    pub fn add(self, months: i32) -> Month {
        let index = self.year * 12 + self.month as i32 - 1 + months;
        Month { year: index.div_euclid(12), month: (index.rem_euclid(12) + 1) as u32 }
    }

    /// First moment of the month, in ms.
    pub fn start(self) -> i64 {
        manila()
            .with_ymd_and_hms(self.year, self.month, 1, 0, 0, 0)
            .single()
            .map(|t| t.timestamp_millis())
            .unwrap_or(0)
    }

    pub fn end(self) -> i64 {
        self.add(1).start()
    }

    pub fn days(self) -> u32 {
        ((self.end() - self.start()) / 86_400_000) as u32
    }

    /// "December 2026"
    pub fn label(self) -> String {
        manila()
            .with_ymd_and_hms(self.year, self.month, 1, 0, 0, 0)
            .single()
            .map(|t| t.format("%B %Y").to_string())
            .unwrap_or_default()
    }
}
