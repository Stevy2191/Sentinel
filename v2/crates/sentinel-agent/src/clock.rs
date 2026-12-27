//! What time it is, and how long the system has been running. The second
//! cannot be set, so it tells how long ago something was.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The host's clock, in milliseconds since 1970.
pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// Since the system started, also while it slept.
#[cfg(target_os = "linux")]
pub fn up() -> Duration {
    let time = rustix::time::clock_gettime(rustix::time::ClockId::Boottime);
    Duration::from_secs(time.tv_sec.unsigned_abs())
}

/// Since the agent first asked. Windows counts the time it slept.
#[cfg(windows)]
pub fn up() -> Duration {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed()
}

/// The time in a `Date` header, in seconds since 1970:
/// `Sun, 06 Nov 1994 08:49:37 GMT`.
pub fn from_http(date: &str) -> Option<i64> {
    let mut parts = date.split_once(", ")?.1.split(' ');
    let mut number = || parts.next()?.parse::<i64>().ok();
    let day = number()?;
    const MONTHS: &str = "JanFebMarAprMayJunJulAugSepOctNovDec";
    let month = i64::try_from(MONTHS.find(parts.next()?)? / 3).ok()? + 1;
    let year: i64 = parts.next()?.parse().ok()?;
    let mut time = parts.next()?.split(':').map(|p| p.parse::<i64>().ok());
    let (h, m, s) = (time.next()??, time.next()??, time.next()??);
    // Days since 1970, counted in years that begin in March.
    let year = if month <= 2 { year - 1 } else { year };
    let (era, month) = (year.div_euclid(400), (month + 9) % 12);
    let of_era = year.rem_euclid(400);
    let of_year = (153 * month + 2) / 5 + day - 1;
    let days = era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468;
    Some(days * 86_400 + h * 3_600 + m * 60 + s)
}

#[cfg(test)]
mod tests {
    use super::from_http;

    #[test]
    fn a_date_header_is_a_time() {
        assert_eq!(from_http("Sun, 06 Nov 1994 08:49:37 GMT"), Some(784_111_777));
        assert_eq!(from_http("Thu, 01 Jan 1970 00:00:00 GMT"), Some(0));
        assert_eq!(from_http("Thu, 29 Feb 2024 23:59:59 GMT"), Some(1_709_251_199));
        for wrong in [
            "",
            "Sun, ",
            "Sun, 06 Abc 1994 08:49:37 GMT",
            "Sun, 06 Nov 1994 08:49",
        ] {
            assert_eq!(from_http(wrong), None, "{wrong}");
        }
    }
}
