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
