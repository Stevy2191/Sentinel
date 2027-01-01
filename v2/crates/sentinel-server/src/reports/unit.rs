//! Numbers with their unit, as reports write them. Pure.

use super::time::thousands;

/// What to divide by, and the unit after that.
pub fn scaled(highest: f64, unit: &str) -> (f64, String) {
    let steps: &[(f64, &str)] = match unit {
        "bps" => &[(1e9, "Gb/s"), (1e6, "Mb/s"), (1e3, "kb/s"), (1.0, "b/s")],
        "B" | "bytes" => &[
            (1e12, "TB"),
            (1e9, "GB"),
            (1e6, "MB"),
            (1e3, "kB"),
            (1.0, "bytes"),
        ],
        "C" => return (1.0, "°C".to_owned()),
        _ => return (1.0, unit.to_owned()),
    };
    let step = steps.iter().find(|(n, _)| highest >= *n).or(steps.last());
    step.map_or((1.0, unit.to_owned()), |(n, u)| (*n, (*u).to_owned()))
}

/// The next round number: 1, 1.5, 2, 3, 4, 5, 6, 8 or 10 times a power of ten.
pub fn round_up(v: f64) -> f64 {
    if !v.is_finite() || v <= 0.0 {
        return 1.0;
    }
    let ten = 10f64.powf(v.log10().floor());
    let step = [1.0, 1.5, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0]
        .into_iter()
        .find(|s| s * ten >= v)
        .unwrap_or(10.0);
    step * ten
}

/// `1,500`, `0.15`, `-22`.
pub fn figure(v: f64) -> String {
    if v < 0.0 {
        format!("-{}", figure(-v))
    } else if v >= 10.0 {
        thousands(v.round() as usize)
    } else {
        let text = format!("{v:.3}");
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}

/// `9 %`, `1.2 GB`, which never break between the two.
pub fn amount(v: f64, unit: &str) -> String {
    let (by, unit) = scaled(v.abs(), unit);
    // One place is enough to read.
    let number = figure((v / by * 10.0).round() / 10.0);
    format!("{number}\u{a0}{unit}").trim_end().to_owned()
}
