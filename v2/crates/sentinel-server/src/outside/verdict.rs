//! "Is it them or us?": worked out from what the vendor says and from
//! Sentinel's own checks. It never says more than those two show.

use serde::Serialize;
use utoipa::ToSchema;

/// Whose trouble it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// Nothing is wrong.
    Fine,
    /// The vendor reports trouble, and Sentinel's checks fail too.
    Them,
    /// The vendor reports trouble; Sentinel's checks are fine.
    ThemUnfelt,
    /// Most of the other outside services fail from here as well.
    Us,
    /// Only Sentinel's own checks fail, and nobody else says so.
    Unclear,
    /// Nothing was checked yet, or the checks are off.
    Unknown,
}

/// What is known about one service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Signs {
    /// Whether the vendor reports trouble; `None` without a feed, or when it
    /// cannot be read.
    pub theirs: Option<bool>,
    /// Whether Sentinel's own checks fail; `None` without any.
    pub ours: Option<bool>,
}

/// Whose trouble it is with the service at `i`, given all of them.
pub fn verdict(all: &[Signs], i: usize) -> Verdict {
    let Some(it) = all.get(i) else {
        return Verdict::Unknown;
    };
    match (it.theirs, it.ours) {
        (Some(true), Some(true)) => Verdict::Them,
        (Some(true), _) => Verdict::ThemUnfelt,
        (_, Some(true)) => {
            let (failing, checked) = others(all, i);
            if failing > 0 && failing * 2 >= checked {
                Verdict::Us
            } else {
                Verdict::Unclear
            }
        }
        (None, None) => Verdict::Unknown,
        _ => Verdict::Fine,
    }
}

/// How many of the others fail from here, and how many are checked. One whose
/// vendor reports trouble says nothing about this side.
pub fn others(all: &[Signs], i: usize) -> (usize, usize) {
    let rest = || {
        all.iter()
            .enumerate()
            .filter(|(n, s)| *n != i && s.theirs != Some(true))
            .filter_map(|(_, s)| s.ours)
    };
    (rest().filter(|bad| *bad).count(), rest().count())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(theirs: Option<bool>, ours: Option<bool>) -> Signs {
        Signs { theirs, ours }
    }

    #[test]
    fn them_or_us() {
        let (no, yes) = (Some(false), Some(true));
        let of = |all: &[Signs]| verdict(all, 0);
        assert_eq!(of(&[s(no, no)]), Verdict::Fine);
        assert_eq!(of(&[s(None, no)]), Verdict::Fine);
        assert_eq!(of(&[s(no, None)]), Verdict::Fine);
        assert_eq!(of(&[s(None, None)]), Verdict::Unknown);
        assert_eq!(of(&[s(yes, yes), s(no, yes)]), Verdict::Them);
        assert_eq!(of(&[s(yes, no)]), Verdict::ThemUnfelt);
        // Alone: nobody can tell.
        assert_eq!(of(&[s(no, yes)]), Verdict::Unclear);
        assert_eq!(of(&[s(no, yes), s(no, no), s(no, no)]), Verdict::Unclear);
        assert_eq!(of(&[s(no, yes), s(no, yes), s(None, no)]), Verdict::Us);
        assert_eq!(
            of(&[s(no, yes), s(no, yes), s(no, no), s(no, no)]),
            Verdict::Unclear
        );
        // That one is the vendor's own trouble.
        assert_eq!(of(&[s(no, yes), s(yes, yes), s(no, no)]), Verdict::Unclear);
        assert_eq!(verdict(&[], 3), Verdict::Unknown);
    }
}
