//! Report rows, the summary, and the server's CPU and memory from `/proc`.

use std::fmt::Write as _;

use anyhow::{Context, Result};
use serde_json::Value;

/// One sample.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Row {
    /// Seconds since the server started.
    pub uptime: u64,
    pub checks_per_second: f64,
    pub results_per_minute: f64,
    pub lag_p50: u64,
    pub lag_p95: u64,
    pub lag_p99: u64,
    pub lag_max: u64,
    pub queued: u64,
    pub refused: u64,
    pub write_errors: u64,
    pub services: i64,
    pub db_bytes: i64,
    pub metrics_bytes: i64,
    /// Server CPU (% of one core) since the previous sample.
    pub cpu_pct: Option<f64>,
    /// Server resident memory (bytes).
    pub rss_bytes: Option<u64>,
}

impl Row {
    pub const HEADER: &'static str = "uptime_s,checks_per_s,results_per_min,lag_p50_ms,lag_p95_ms,lag_p99_ms,lag_max_ms,queued,refused,write_errors,services,db_bytes,metrics_bytes,cpu_pct,rss_bytes\n";

    pub fn from_health(h: &Value, cpu_pct: Option<f64>, rss_bytes: Option<u64>) -> Self {
        let u = |v: &Value| v.as_u64().unwrap_or_default();
        Self {
            uptime: u(&h["uptime_seconds"]),
            checks_per_second: h["checks_per_second"].as_f64().unwrap_or_default(),
            results_per_minute: h["results_per_minute"].as_f64().unwrap_or_default(),
            lag_p50: u(&h["poll_lag"]["p50_ms"]),
            lag_p95: u(&h["poll_lag"]["p95_ms"]),
            lag_p99: u(&h["poll_lag"]["p99_ms"]),
            lag_max: u(&h["poll_lag"]["max_ms"]),
            queued: u(&h["intake"]["queued"]),
            refused: u(&h["intake"]["refused"]),
            write_errors: u(&h["intake"]["errors"]),
            services: h["monitored"]["services"].as_i64().unwrap_or_default(),
            db_bytes: h["storage"]["database_bytes"].as_i64().unwrap_or_default(),
            metrics_bytes: h["storage"]["metrics_bytes"].as_i64().unwrap_or_default(),
            cpu_pct,
            rss_bytes,
        }
    }

    pub fn csv(&self) -> String {
        let opt = |v: Option<String>| v.unwrap_or_default();
        format!(
            "{},{:.2},{:.1},{},{},{},{},{},{},{},{},{},{},{},{}\n",
            self.uptime,
            self.checks_per_second,
            self.results_per_minute,
            self.lag_p50,
            self.lag_p95,
            self.lag_p99,
            self.lag_max,
            self.queued,
            self.refused,
            self.write_errors,
            self.services,
            self.db_bytes,
            self.metrics_bytes,
            opt(self.cpu_pct.map(|c| format!("{c:.1}"))),
            opt(self.rss_bytes.map(|r| r.to_string())),
        )
    }
}

fn pct(sorted: &[f64], q: usize) -> f64 {
    if sorted.is_empty() {
        0.0
    } else {
        sorted[(sorted.len() - 1) * q / 100]
    }
}

fn sorted(v: impl Iterator<Item = f64>) -> Vec<f64> {
    let mut v: Vec<f64> = v.collect();
    v.sort_by(f64::total_cmp);
    v
}

fn mb(b: f64) -> String {
    format!("{:.0} MB", b / 1_048_576.0)
}

/// The end-of-run summary. Poll lag columns are the distribution of each
/// sample's percentile over the run.
pub fn summary(rows: &[Row]) -> String {
    let mut s = String::new();
    let Some((first, last)) = rows.first().zip(rows.last()) else {
        return "report: no samples".to_owned();
    };
    let hours = last.uptime.saturating_sub(first.uptime) as f64 / 3600.0;
    let _ = writeln!(
        s,
        "report: {} samples over {hours:.1} h, {} services",
        rows.len(),
        last.services
    );
    for (name, f) in [
        ("poll lag p50", (|r: &Row| r.lag_p50 as f64) as fn(&Row) -> f64),
        ("poll lag p95", |r: &Row| r.lag_p95 as f64),
        ("poll lag p99", |r: &Row| r.lag_p99 as f64),
    ] {
        let v = sorted(rows.iter().map(f));
        let _ = writeln!(
            s,
            "  {name:<14} median {:>7.0} ms, 95% of samples under {:>7.0} ms, worst {:>7.0} ms",
            pct(&v, 50),
            pct(&v, 95),
            v.last().copied().unwrap_or_default()
        );
    }
    let cps = sorted(rows.iter().map(|r| r.checks_per_second));
    let rpm = sorted(rows.iter().map(|r| r.results_per_minute));
    let _ = writeln!(
        s,
        "  checks/s       median {:.1}, lowest {:.1}; results/min median {:.0}",
        pct(&cps, 50),
        cps.first().copied().unwrap_or_default(),
        pct(&rpm, 50)
    );
    let _ = writeln!(
        s,
        "  intake         queue peak {}, refused {}, write errors {}",
        rows.iter().map(|r| r.queued).max().unwrap_or_default(),
        last.refused.saturating_sub(first.refused),
        last.write_errors.saturating_sub(first.write_errors)
    );
    let cpu = sorted(rows.iter().filter_map(|r| r.cpu_pct));
    if !cpu.is_empty() {
        let _ = writeln!(
            s,
            "  server CPU     median {:.0} %, peak {:.0} % (of one core)",
            pct(&cpu, 50),
            cpu.last().copied().unwrap_or_default()
        );
    }
    if let Some(peak) = rows.iter().filter_map(|r| r.rss_bytes).max() {
        let _ = writeln!(s, "  server memory  peak {}", mb(peak as f64));
    }
    let grew = (last.db_bytes - first.db_bytes) as f64;
    let per_day = if hours > 0.0 { grew * 24.0 / hours } else { 0.0 };
    let _ = writeln!(
        s,
        "  database       {} now ({} metrics), grew {} ({} a day)",
        mb(last.db_bytes as f64),
        mb(last.metrics_bytes as f64),
        mb(grew),
        mb(per_day)
    );
    s
}

/// CPU seconds used and resident bytes of a process (Linux `/proc`).
pub fn proc_usage(pid: u32) -> Result<(f64, u64)> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .with_context(|| format!("reading /proc/{pid}/stat"))?;
    let (ticks, rss_pages) = parse_stat(&stat).context("unexpected /proc stat format")?;
    // USER_HZ is 100 on Linux; the page size 4 KiB on the platforms we ship.
    Ok((ticks as f64 / 100.0, rss_pages * 4096))
}

/// (utime + stime ticks, rss pages) from a `/proc/PID/stat` line. The
/// command name is in parentheses and may hold spaces.
pub fn parse_stat(stat: &str) -> Option<(u64, u64)> {
    let rest = &stat[stat.rfind(')')? + 2..];
    let f: Vec<&str> = rest.split_whitespace().collect();
    // Fields after the name start at field 3 (state); utime is 14, stime
    // 15, rss 24.
    let utime: u64 = f.get(11)?.parse().ok()?;
    let stime: u64 = f.get(12)?.parse().ok()?;
    let rss: u64 = f.get(21)?.parse().ok()?;
    Some((utime + stime, rss))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn stat_lines() {
        let line = "1234 (sentinel server) S 1 1234 1234 0 -1 4194560 100 0 0 0 250 50 0 0 20 0 8 0 100 123456789 5000 18446744073709551615";
        assert_eq!(parse_stat(line), Some((300, 5000)));
        assert_eq!(parse_stat("garbage"), None);
    }

    #[test]
    fn rows_and_summary() {
        let h = json!({
            "uptime_seconds": 3600, "checks_per_second": 335.5, "results_per_minute": 20100.0,
            "poll_lag": {"p50_ms": 12, "p95_ms": 80, "p99_ms": 400, "max_ms": 900},
            "intake": {"queued": 3, "refused": 0, "errors": 0},
            "monitored": {"services": 20100},
            "storage": {"database_bytes": 1_048_576_000, "metrics_bytes": 524_288_000}
        });
        let a = Row::from_health(&h, None, Some(200 * 1_048_576));
        assert_eq!(a.lag_p99, 400);
        assert!(
            a.csv()
                .starts_with("3600,335.50,20100.0,12,80,400,900,3,0,0,20100,1048576000,524288000,,")
        );
        let mut b = a.clone();
        b.uptime = 7200;
        b.db_bytes += 104_857_600;
        b.cpu_pct = Some(40.0);
        let s = summary(&[a, b]);
        assert!(s.contains("2 samples over 1.0 h"), "{s}");
        assert!(s.contains("grew 100 MB (2400 MB a day)"), "{s}");
        assert!(s.contains("server memory  peak 200 MB"), "{s}");
        assert_eq!(summary(&[]), "report: no samples");
    }
}
