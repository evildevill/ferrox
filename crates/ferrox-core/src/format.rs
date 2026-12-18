//! Human-readable sizes, dates and permissions.

use chrono::{DateTime, Local, TimeZone};

/// `1.5 MB`-style sizes. Decimal units (as GNOME and KDE show them by default).
pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["KB", "MB", "GB", "TB", "PB", "EB"];
    if bytes < 1000 {
        return if bytes == 1 { "1 byte".into() } else { format!("{bytes} bytes") };
    }
    let mut v = bytes as f64 / 1000.0;
    let mut unit = 0;
    while v >= 999.95 && unit < UNITS.len() - 1 {
        v /= 1000.0;
        unit += 1;
    }
    if v < 10.0 { format!("{v:.1} {}", UNITS[unit]) } else { format!("{v:.0} {}", UNITS[unit]) }
}

/// Dates as rustyfiles shows them: how long ago for the last week ("Just now", "5 min ago",
/// "3 h ago", "2 d ago"), the date and time before that.
pub fn date(ms: i64) -> String {
    date_at(ms, Local::now())
}

fn date_at(ms: i64, now: DateTime<Local>) -> String {
    let Some(t) = local(ms) else { return String::new() };
    let secs = now.signed_duration_since(t).num_seconds();
    match secs {
        // (a little ahead counts as now: clocks of mounted shares drift)
        -120..60 => "Just now".into(),
        60..3_600 => format!("{} min ago", secs / 60),
        3_600..86_400 => format!("{} h ago", secs / 3_600),
        86_400..604_800 => format!("{} d ago", secs / 86_400),
        _ => t.format("%d.%m.%Y %H:%M").to_string(),
    }
}

/// The full date and time, for properties and tooltips.
pub fn date_full(ms: i64) -> String {
    local(ms).map(|t| t.format("%A, %d %B %Y, %H:%M:%S").to_string()).unwrap_or_else(|| "Unknown".into())
}

fn local(ms: i64) -> Option<DateTime<Local>> {
    if ms <= 0 {
        return None;
    }
    Local.timestamp_millis_opt(ms).single()
}

/// `rwxr-xr-x`, with a leading type letter (`d`, `l`, `-`).
pub fn permissions(mode: u32, type_char: char) -> String {
    let mut s = String::with_capacity(10);
    s.push(type_char);
    for shift in [6, 3, 0] {
        let bits = (mode >> shift) & 7;
        s.push(if bits & 4 != 0 { 'r' } else { '-' });
        s.push(if bits & 2 != 0 { 'w' } else { '-' });
        s.push(if bits & 1 != 0 { 'x' } else { '-' });
    }
    s
}

/// "3 items" / "1 item".
pub fn count(n: usize, one: &str, many: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {many}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        assert_eq!(size(0), "0 bytes");
        assert_eq!(size(1), "1 byte");
        assert_eq!(size(999), "999 bytes");
        assert_eq!(size(1_500), "1.5 KB");
        assert_eq!(size(999_999), "1.0 MB");
        assert_eq!(size(123_456_789), "123 MB");
        assert_eq!(size(u64::MAX), "18 EB");
    }

    #[test]
    fn perms() {
        assert_eq!(permissions(0o755, 'd'), "drwxr-xr-x");
        assert_eq!(permissions(0o640, '-'), "-rw-r-----");
    }

    #[test]
    fn dates_read_as_time_ago() {
        assert_eq!(date(0), "");
        let now = Local::now();
        let ago = |secs: i64| date_at(now.timestamp_millis() - secs * 1000, now);
        assert_eq!(ago(5), "Just now");
        assert_eq!(ago(-30), "Just now");
        assert_eq!(ago(5 * 60), "5 min ago");
        assert_eq!(ago(3 * 3600 + 59), "3 h ago");
        assert_eq!(ago(2 * 86_400), "2 d ago");
        assert!(ago(30 * 86_400).contains('.'));
        assert_eq!(date_full(0), "Unknown");
    }
}
