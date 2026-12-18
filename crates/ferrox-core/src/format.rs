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

/// Dates as file managers show them: time today, "Yesterday", the date otherwise.
pub fn date(ms: i64) -> String {
    let Some(t) = local(ms) else { return String::new() };
    let now = Local::now();
    let days = now.date_naive().signed_duration_since(t.date_naive()).num_days();
    match days {
        0 => format!("Today, {}", t.format("%H:%M")),
        1 => format!("Yesterday, {}", t.format("%H:%M")),
        _ if t.format("%Y").to_string() == now.format("%Y").to_string() => t.format("%d %b %H:%M").to_string(),
        _ => t.format("%d %b %Y").to_string(),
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
    fn unknown_date_is_blank() {
        assert_eq!(date(0), "");
        assert_eq!(date_full(0), "Unknown");
    }
}
