//! What agent and server say to each other.
//!
//! **Older and newer.** A field that is added later has a default, a field
//! nobody knows is skipped, and a word nobody knows reads as `Unknown`. So
//! either side may be newer. Only a change that breaks this needs a new
//! [`PROTOCOL`](super::frame::PROTOCOL).
//!
//! **Limits.** Both sides check them, before sending and after reading.
//! What the server says is checked too: an agent does not hurt its host
//! because a server asks for it.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// Values in one report.
pub const MAX_VALUES: usize = 10_000;
/// Late reports in one message.
pub const MAX_LATE: usize = 120;
/// Instructions in one answer.
pub const MAX_INSTRUCTIONS: usize = 50;
/// Network cards of a machine.
pub const MAX_MACS: usize = 256;
/// Characters of a name.
pub const MAX_NAME: usize = 256;
/// Characters of a text value.
pub const MAX_TEXT: usize = 4_096;

/// Why a message is not sent, or not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Unfit(pub &'static str);

/// Something that goes in a frame.
pub trait Message: Serialize + DeserializeOwned {
    /// Whether it keeps to the limits.
    fn check(&self) -> Result<(), Unfit>;
}

/// Something an agent sends, with what the server says to it.
pub trait Ask: Message {
    /// Its number in the frame, below 128. Never used again for another.
    const KIND: u8;
    type Reply: Message;
}

fn name(text: &str) -> Result<(), Unfit> {
    fits(text, MAX_NAME, Unfit("a name is too long"))
}

fn fits(text: &str, max: usize, otherwise: Unfit) -> Result<(), Unfit> {
    // Bytes first: counting characters of a long text takes time.
    if text.len() <= max || (text.len() <= 4 * max && text.chars().count() <= max) {
        Ok(())
    } else {
        Err(otherwise)
    }
}

// --- What the agent sends ---

/// The first message of a new agent, and of one with a new key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Enroll {
    /// The install token. Without a good one the agent waits for approval.
    pub token: Option<String>,
    /// Version of the agent.
    pub version: String,
    pub machine: Machine,
}

/// What tells one machine from another, and which host it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Machine {
    pub hostname: String,
    pub os: Os,
    /// `Debian GNU/Linux 13 (trixie)`, `Windows Server 2025 Standard`.
    pub os_name: String,
    /// The running kernel or Windows build.
    pub kernel: String,
    /// `x86_64`, `aarch64`.
    pub arch: String,
    /// The one in the BIOS, as the system writes it.
    pub uuid: Option<String>,
    /// Hardware addresses of the network cards.
    #[serde(default)]
    pub macs: Vec<[u8; 6]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Os {
    Linux,
    Windows,
    #[serde(other)]
    Unknown,
}

impl Message for Enroll {
    fn check(&self) -> Result<(), Unfit> {
        let m = &self.machine;
        let texts = [&self.version, &m.hostname, &m.os_name, &m.kernel, &m.arch];
        for text in texts.into_iter().chain(&self.token).chain(&m.uuid) {
            name(text)?;
        }
        if m.macs.len() > MAX_MACS {
            return Err(Unfit("too many network cards"));
        }
        Ok(())
    }
}

impl Ask for Enroll {
    const KIND: u8 = 1;
    type Reply = Enrolled;
}

/// How the host is now, and the last minute for the graphs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    /// When, by the host's clock (milliseconds since 1970).
    pub at: i64,
    /// What the checks look at.
    pub values: Vec<Value>,
    /// Once a minute: what the graphs keep.
    #[serde(default)]
    pub minute: Vec<Average>,
    /// What the agent itself uses.
    pub agent: Own,
}

/// One value as it is now.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Value {
    /// `cpu_util`.
    pub metric: String,
    /// Which one, such as a disk; empty when there is one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub instance: String,
    pub is: Is,
}

/// A number or a word.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Is {
    Number(f64),
    Text(String),
}

/// One value over a minute.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Average {
    pub metric: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub instance: String,
    pub average: f64,
    /// The highest of the samples, where that matters (CPU).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highest: Option<f64>,
}

/// What the agent uses, and what it still has to send.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Own {
    /// Percent of one core.
    pub cpu_percent: f64,
    pub memory_bytes: u64,
    /// Reports that wait on disk.
    #[serde(default)]
    pub waiting: u32,
}

impl Message for Report {
    fn check(&self) -> Result<(), Unfit> {
        if self.values.len().max(self.minute.len()) > MAX_VALUES {
            return Err(Unfit("too many values"));
        }
        for value in &self.values {
            name(&value.metric)?;
            name(&value.instance)?;
            match &value.is {
                Is::Number(n) => finite(*n)?,
                Is::Text(t) => fits(t, MAX_TEXT, Unfit("a text is too long"))?,
            }
        }
        for value in &self.minute {
            name(&value.metric)?;
            name(&value.instance)?;
            finite(value.average)?;
            finite(value.highest.unwrap_or(0.0))?;
        }
        finite(self.agent.cpu_percent)
    }
}

fn finite(number: f64) -> Result<(), Unfit> {
    if number.is_finite() {
        Ok(())
    } else {
        Err(Unfit("a value is not a number"))
    }
}

impl Ask for Report {
    const KIND: u8 = 2;
    type Reply = Taken;
}

/// Reports from while the server could not be reached. They fill graphs and
/// history and never alert.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Late {
    pub reports: Vec<Report>,
}

impl Message for Late {
    fn check(&self) -> Result<(), Unfit> {
        if self.reports.len() > MAX_LATE {
            return Err(Unfit("too many late reports"));
        }
        self.reports.iter().try_for_each(Message::check)
    }
}

impl Ask for Late {
    const KIND: u8 = 3;
    type Reply = Taken;
}

/// Asks whether there is something to do. The server answers when there is, or
/// after 50 seconds that there is not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wait {
    /// The version of the settings that the agent has; 0 for none.
    pub settings: u64,
}

impl Message for Wait {
    fn check(&self) -> Result<(), Unfit> {
        Ok(())
    }
}

impl Ask for Wait {
    const KIND: u8 = 4;
    type Reply = ToDo;
}

// --- What the server answers ---

/// The server's answer to anything.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "answer", rename_all = "snake_case")]
pub enum Answer<T> {
    Ok(T),
    /// A person must approve this agent first. Nothing it sent was kept.
    Waiting {
        /// Ask again after this long.
        seconds: u32,
    },
    /// The server is busy. Keep it, and send it again.
    Later {
        seconds: u32,
    },
    Refused {
        reason: Refusal,
        /// With `old_number`: the last one the server took.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        last_number: Option<u64>,
    },
    /// From a newer server. Treat it as `Later`.
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    /// Someone took away this agent's trust.
    Revoked,
    /// The server does not know this key: enroll first.
    NotEnrolled,
    /// Two machines have this key, or a person asked for another one: make a
    /// new key and enroll with it.
    NewKey,
    /// The number was not above the last one.
    OldNumber,
    /// The server could not read the content.
    Unreadable,
    #[serde(other)]
    Unknown,
}

/// The longest wait that a server can ask for.
pub const MAX_WAIT_SECONDS: u32 = 3_600;

impl<T: Message> Message for Answer<T> {
    fn check(&self) -> Result<(), Unfit> {
        match self {
            Self::Ok(inner) => inner.check(),
            Self::Waiting { seconds } | Self::Later { seconds } => {
                if (1..=MAX_WAIT_SECONDS).contains(seconds) {
                    Ok(())
                } else {
                    Err(Unfit("an odd time to wait"))
                }
            }
            Self::Refused { .. } | Self::Unknown => Ok(()),
        }
    }
}

/// The agent is trusted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Enrolled {
    pub settings: Settings,
}

impl Message for Enrolled {
    fn check(&self) -> Result<(), Unfit> {
        self.settings.check()
    }
}

/// How the agent works, set in Sentinel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    /// Goes up with every change.
    pub version: u64,
    /// Time between reports.
    pub report_seconds: u32,
}

impl Message for Settings {
    fn check(&self) -> Result<(), Unfit> {
        if (10..=3_600).contains(&self.report_seconds) {
            Ok(())
        } else {
            Err(Unfit("an odd time between reports"))
        }
    }
}

/// The server has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Taken {
    /// How fast late reports may come.
    pub late: Pace,
}

/// At most this many late reports in the next message, this long from now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pace {
    pub reports: u32,
    pub seconds: u32,
}

impl Message for Taken {
    fn check(&self) -> Result<(), Unfit> {
        if self.late.reports as usize <= MAX_LATE && self.late.seconds <= MAX_WAIT_SECONDS {
            Ok(())
        } else {
            Err(Unfit("an odd pace"))
        }
    }
}

/// What the agent is asked to do; often nothing.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ToDo {
    /// When they changed.
    #[serde(default)]
    pub settings: Option<Settings>,
    #[serde(default)]
    pub instructions: Vec<Instruction>,
}

/// One thing to do, once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Instruction {
    /// An agent does nothing twice with the same one.
    pub id: u64,
    #[serde(flatten)]
    pub what: What,
}

/// The things a server can ask for. There is no "run this command", and there
/// will not be one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum What {
    /// Look at everything now and report.
    CheckNow,
    /// From a newer server: say that this agent cannot.
    #[serde(other)]
    Unknown,
}

impl Message for ToDo {
    fn check(&self) -> Result<(), Unfit> {
        if self.instructions.len() > MAX_INSTRUCTIONS {
            return Err(Unfit("too many instructions"));
        }
        self.settings.as_ref().map_or(Ok(()), Message::check)
    }
}
