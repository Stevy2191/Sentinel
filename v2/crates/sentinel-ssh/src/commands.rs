//! Everything Sentinel can type into a device. All of it reads.
//!
//! Do not add a command that takes text from anywhere else: whoever controls
//! that text controls the device. `tests/fixed.rs` has the whole list, so
//! that a new one is seen in review. Ping and traceroute ([`crate::reach`])
//! have an IP address in them, as a number and never as text.

/// What a device runs, which decides what is typed and what comes back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum System {
    /// Cisco IOS and IOS-XE.
    CiscoIos,
    /// Fortinet FortiGate.
    FortiGate,
    /// Ubiquiti EdgeSwitch.
    EdgeSwitch,
    /// Fortinet FortiSwitch that is not managed by a FortiGate.
    FortiSwitch,
}

impl System {
    /// All of them.
    pub const ALL: [Self; 4] = [
        Self::CiscoIos,
        Self::FortiGate,
        Self::EdgeSwitch,
        Self::FortiSwitch,
    ];

    /// The word for it in settings, the database and the API.
    pub const fn key(self) -> &'static str {
        match self {
            Self::CiscoIos => "cisco_ios",
            Self::FortiGate => "fortigate",
            Self::EdgeSwitch => "edgeswitch",
            Self::FortiSwitch => "fortiswitch",
        }
    }

    /// The one with this key.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.key() == key)
    }

    /// For people.
    pub const fn name(self) -> &'static str {
        match self {
            Self::CiscoIos => "Cisco IOS",
            Self::FortiGate => "FortiGate",
            Self::EdgeSwitch => "EdgeSwitch",
            Self::FortiSwitch => "FortiSwitch",
        }
    }
}

/// A command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Command {
    /// Asks for the mode that may see the configuration. It changes what
    /// this session may do, not the device.
    Enable,
    /// No "--More--" for this session.
    NoPaging,
    /// How much this session may do (Cisco).
    Privilege,
    /// The configuration.
    Running,
    /// The whole of it for a user below level 15 (Cisco).
    RunningFull,
    /// The configuration (Fortinet).
    Show,
    /// Ends the session.
    Exit,
}

impl Command {
    /// All of them.
    pub(crate) const ALL: [Self; 7] = [
        Self::Enable,
        Self::NoPaging,
        Self::Privilege,
        Self::Running,
        Self::RunningFull,
        Self::Show,
        Self::Exit,
    ];

    /// What is typed.
    pub(crate) const fn text(self) -> &'static str {
        match self {
            Self::Enable => "enable",
            Self::NoPaging => "terminal length 0",
            Self::Privilege => "show privilege",
            Self::Running => "show running-config",
            Self::RunningFull => "show running-config view full",
            Self::Show => "show",
            Self::Exit => "exit",
        }
    }
}

/// Every line Sentinel can type.
pub fn all() -> Vec<&'static str> {
    Command::ALL.iter().map(|c| c.text()).collect()
}
