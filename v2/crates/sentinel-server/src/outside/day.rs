//! One line for a day: the worst of several checks at each moment.

use serde::Serialize;
use utoipa::ToSchema;

/// A piece of time in which the state was the same.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Piece {
    /// Start (Unix seconds).
    pub from: i64,
    /// End.
    pub to: i64,
    /// `OK`, `WARNING`, `CRITICAL`, `UNKNOWN`; null when nothing was checked.
    pub state: Option<&'static str>,
}

/// One check: how it was at the start, and its confirmed changes since, the
/// oldest first.
#[derive(Debug, Clone, Default)]
pub struct Line {
    /// At the start.
    pub first: Option<String>,
    /// When it changed, and to what.
    pub changes: Vec<(i64, String)>,
}

fn known(state: &str) -> Option<(u8, &'static str)> {
    Some(match state {
        "OK" | "UP" => (0, "OK"),
        "WARNING" => (1, "WARNING"),
        "UNKNOWN" | "UNREACHABLE" => (2, "UNKNOWN"),
        "CRITICAL" | "DOWN" => (3, "CRITICAL"),
        _ => return None,
    })
}

/// The worst of the checks from `from` to `to`.
pub fn worst(lines: &[Line], from: i64, to: i64) -> Vec<Piece> {
    let mut cuts: Vec<i64> = lines
        .iter()
        .flat_map(|l| l.changes.iter().map(|c| c.0))
        .filter(|at| *at > from && *at < to)
        .chain([from])
        .collect();
    cuts.sort_unstable();
    cuts.dedup();
    let mut out: Vec<Piece> = Vec::new();
    for (n, at) in cuts.iter().enumerate() {
        let end = cuts.get(n + 1).copied().unwrap_or(to);
        let state = lines
            .iter()
            .filter_map(|l| {
                let now = l.changes.iter().rev().find(|c| c.0 <= *at).map(|c| c.1.as_str());
                known(now.or(l.first.as_deref())?)
            })
            .max()
            .map(|s| s.1);
        match out.last_mut() {
            Some(last) if last.state == state => last.to = end,
            _ => out.push(Piece {
                from: *at,
                to: end,
                state,
            }),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_worst_of_each_moment() {
        let ping = Line {
            first: Some("UP".to_owned()),
            changes: vec![(300, "DOWN".to_owned()), (400, "UP".to_owned())],
        };
        let web = Line {
            first: None,
            changes: vec![(200, "OK".to_owned()), (350, "WARNING".to_owned())],
        };
        let got: Vec<_> = worst(&[ping, web], 100, 500)
            .into_iter()
            .map(|p| (p.from, p.to, p.state))
            .collect();
        assert_eq!(
            got,
            [
                (100, 300, Some("OK")),
                (300, 400, Some("CRITICAL")),
                (400, 500, Some("WARNING"))
            ]
        );
        assert_eq!(worst(&[], 0, 10).len(), 1);
        assert_eq!(
            worst(&[Line::default()], 0, 10).first().and_then(|p| p.state),
            None
        );
    }
}
