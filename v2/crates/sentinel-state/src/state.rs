//! States and severities.

use serde::{Deserialize, Serialize};

/// A service's state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ServiceState {
    /// All good.
    Ok,
    /// Past the warning level.
    Warning,
    /// Past the critical level, or the check failed.
    Critical,
    /// The check could not tell (no data, timeout, bad answer).
    Unknown,
    /// Not checked yet.
    Pending,
}

/// A host's state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum HostState {
    /// Answers its host check.
    Up,
    /// Does not answer.
    Down,
    /// Does not answer, and every parent on the way to it is down too, so
    /// it is probably fine and stays quiet.
    Unreachable,
    /// Not checked yet.
    Pending,
}

/// Whether a state is confirmed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum StateType {
    /// Not confirmed yet: being retried (up to `max_attempts`).
    Soft,
    /// Confirmed. Only hard states open and close problems.
    Hard,
}

/// How bad a problem is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// For the record.
    Information,
    /// Look soon.
    Warning,
    /// Look today.
    Average,
    /// Look now.
    High,
    /// Everything stops.
    Disaster,
}

/// Which severity each bad state gets (settable per rule).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SeverityMap {
    /// For WARNING.
    pub warning: Severity,
    /// For CRITICAL, and for a host that is DOWN.
    pub critical: Severity,
    /// For UNKNOWN.
    pub unknown: Severity,
}

impl Default for SeverityMap {
    fn default() -> Self {
        Self {
            warning: Severity::Warning,
            critical: Severity::High,
            unknown: Severity::Average,
        }
    }
}

/// What the state machine needs to know about a kind of state.
pub trait Kind: Copy + Eq + std::fmt::Debug {
    /// The "nothing to do" state.
    const OK: Self;
    /// The state before the first check.
    const PENDING: Self;
    /// Good (OK or UP).
    fn is_ok(self) -> bool;
    /// The severity of a problem in this state; `None` means no problem
    /// is opened (OK, PENDING, and UNREACHABLE, which stays quiet).
    fn severity(self, map: &SeverityMap) -> Option<Severity>;
}

impl Kind for ServiceState {
    const OK: Self = Self::Ok;
    const PENDING: Self = Self::Pending;

    fn is_ok(self) -> bool {
        self == Self::Ok
    }

    fn severity(self, map: &SeverityMap) -> Option<Severity> {
        match self {
            Self::Warning => Some(map.warning),
            Self::Critical => Some(map.critical),
            Self::Unknown => Some(map.unknown),
            Self::Ok | Self::Pending => None,
        }
    }
}

impl Kind for HostState {
    const OK: Self = Self::Up;
    const PENDING: Self = Self::Pending;

    fn is_ok(self) -> bool {
        self == Self::Up
    }

    fn severity(self, map: &SeverityMap) -> Option<Severity> {
        match self {
            Self::Down => Some(map.critical),
            Self::Up | Self::Unreachable | Self::Pending => None,
        }
    }
}

impl ServiceState {
    /// How bad, for "worst of": OK < WARNING < UNKNOWN < CRITICAL
    /// (PENDING counts as OK).
    pub fn rank(self) -> u8 {
        match self {
            Self::Ok | Self::Pending => 0,
            Self::Warning => 1,
            Self::Unknown => 2,
            Self::Critical => 3,
        }
    }

    /// The worse of two states.
    #[must_use]
    pub fn worst(self, other: Self) -> Self {
        if other.rank() > self.rank() { other } else { self }
    }

    /// The word shown to people.
    pub fn word(self) -> &'static str {
        match self {
            Self::Ok => "OK",
            Self::Warning => "WARNING",
            Self::Critical => "CRITICAL",
            Self::Unknown => "UNKNOWN",
            Self::Pending => "PENDING",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn severities_follow_the_map() {
        let map = SeverityMap::default();
        assert_eq!(ServiceState::Critical.severity(&map), Some(Severity::High));
        assert_eq!(ServiceState::Ok.severity(&map), None);
        assert_eq!(HostState::Down.severity(&map), Some(Severity::High));
        assert_eq!(HostState::Unreachable.severity(&map), None, "stays quiet");
        let map = SeverityMap {
            critical: Severity::Disaster,
            ..map
        };
        assert_eq!(ServiceState::Critical.severity(&map), Some(Severity::Disaster));
    }

    #[test]
    fn worst_of() {
        use ServiceState::*;
        assert_eq!(Ok.worst(Warning), Warning);
        assert_eq!(Critical.worst(Unknown), Critical);
        assert_eq!(Warning.worst(Unknown), Unknown);
        assert_eq!(Pending.worst(Ok), Pending);
    }

    #[test]
    fn states_serialize_as_words() {
        assert_eq!(
            serde_json::to_string(&ServiceState::Critical).ok().as_deref(),
            Some("\"CRITICAL\"")
        );
        assert_eq!(
            serde_json::to_string(&HostState::Unreachable).ok().as_deref(),
            Some("\"UNREACHABLE\"")
        );
    }
}
