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

use std::net::IpAddr;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use super::files::MAX_PATHS;
use super::logs::{Log, MAX_LOGS};
use super::programs::MAX_WATCHED;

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
/// Characters of what an instruction brought.
pub const MAX_RESULT: usize = 256 * 1024;
/// The longest that a request waits at the server: common proxies give up on
/// it after 60 seconds.
pub const HOLD_SECONDS: u32 = 50;
/// The longest that an instruction may take.
pub const MAX_JOB_SECONDS: u32 = 600;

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
    /// It found itself on another machine than before, and made a new key.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub copied: bool,
    /// The SHA-256 of its program, by which the server knows whether it has a
    /// newer one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    /// Why its last update did not work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_failed: Option<String>,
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
    /// The address that it speaks to the server from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<IpAddr>,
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
        let more = self.token.iter().chain(&self.program).chain(&m.uuid);
        for text in texts.into_iter().chain(more) {
            name(text)?;
        }
        if let Some(why) = &self.update_failed {
            fits(why, MAX_TEXT, Unfit("a text is too long"))?;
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
    /// `cpu_pct`.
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
/// after a while that there is not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wait {
    /// The version of the settings that the agent has; 0 for none.
    pub settings: u64,
    /// How long the server may take to answer. Shorter where a proxy does not
    /// wait for [`HOLD_SECONDS`].
    #[serde(default = "hold_seconds", skip_serializing_if = "is_usual")]
    pub seconds: u32,
}

fn hold_seconds() -> u32 {
    HOLD_SECONDS
}

#[allow(clippy::trivially_copy_pass_by_ref, reason = "serde asks for it")]
fn is_usual(seconds: &u32) -> bool {
    *seconds == HOLD_SECONDS
}

impl Wait {
    /// The time to take, whatever was asked for.
    pub fn hold(&self) -> u32 {
        self.seconds.clamp(1, HOLD_SECONDS)
    }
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

/// The last message before the agent stops.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Leave {
    pub why: Why,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// The whole system stops or starts again.
    Shutdown,
    /// Only the agent does, as far as this server knows.
    #[serde(other)]
    Stopped,
}

impl Message for Leave {
    fn check(&self) -> Result<(), Unfit> {
        Ok(())
    }
}

impl Ask for Leave {
    const KIND: u8 = 6;
    type Reply = Noted;
}

/// What came of an [`Instruction`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Done {
    pub id: u64,
    #[serde(flatten)]
    pub outcome: Outcome,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum Outcome {
    Done {
        /// What there is to show.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        text: String,
    },
    /// It did not work, and why.
    Failed { why: String },
    /// It took too long and was stopped.
    TooLong,
    /// This agent does not know how.
    #[serde(other)]
    Cannot,
}

impl Message for Done {
    fn check(&self) -> Result<(), Unfit> {
        match &self.outcome {
            Outcome::Done { text } => fits(text, MAX_RESULT, Unfit("a result is too long")),
            Outcome::Failed { why } => fits(why, MAX_TEXT, Unfit("a text is too long")),
            Outcome::TooLong | Outcome::Cannot => Ok(()),
        }
    }
}

impl Ask for Done {
    const KIND: u8 = 5;
    type Reply = Noted;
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
        /// Why, such as `same_name`; only said to an agent with a token that
        /// works, or about its token.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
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
            Self::Waiting {
                reason: Some(reason), ..
            } if reason.len() > 40 => Err(Unfit("a reason is too long")),
            Self::Waiting { seconds, .. } | Self::Later { seconds } => {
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

/// The server has the result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Noted {}

impl Message for Noted {
    fn check(&self) -> Result<(), Unfit> {
        Ok(())
    }
}

/// How the agent works, set in Sentinel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    /// Another one for every other content; 0 before the server said any.
    pub version: u64,
    /// Time between reports.
    pub report_seconds: u32,
    /// Files and folders to look at ([`super::files`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    /// Names of programs to count ([`super::programs`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub programs: Vec<String>,
    /// Log files to search ([`super::logs`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub logs: Vec<Log>,
}

impl Message for Settings {
    fn check(&self) -> Result<(), Unfit> {
        if !(10..=3_600).contains(&self.report_seconds) {
            return Err(Unfit("an odd time between reports"));
        }
        if self.files.len() > MAX_PATHS {
            return Err(Unfit("too many files to look at"));
        }
        if self.programs.len() > MAX_WATCHED {
            return Err(Unfit("too many programs to count"));
        }
        if self.logs.len() > MAX_LOGS {
            return Err(Unfit("too many log files to search"));
        }
        // What is wrong with one of them does not cost the others: the agent
        // leaves it out.
        Ok(())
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
    /// How long it may take.
    pub seconds: u32,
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
    /// Look at a file or folder once, and tell what is there as [`Found`](super::files::Found).
    /// Never what is in a file.
    LookAt { path: String },
    /// Tell which programs run, as a list of [`Running`](super::programs::Running).
    Programs,
    /// Get the release of the agent that the server has, and update to it. The
    /// host takes only what is signed (`super::release`).
    Update,
    /// From a newer server: say that this agent cannot.
    #[serde(other)]
    Unknown,
}

impl Message for ToDo {
    fn check(&self) -> Result<(), Unfit> {
        if self.instructions.len() > MAX_INSTRUCTIONS {
            return Err(Unfit("too many instructions"));
        }
        let odd = |i: &Instruction| !(1..=MAX_JOB_SECONDS).contains(&i.seconds);
        if self.instructions.iter().any(odd) {
            return Err(Unfit("an odd time for an instruction"));
        }
        self.settings.as_ref().map_or(Ok(()), Message::check)
    }
}
