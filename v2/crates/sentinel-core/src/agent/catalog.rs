//! The values that agents send, by name. Both sides use this list: the agent
//! to write them, the server to know what they are. A value that is not in it
//! is skipped, so an agent cannot fill the database with names of its own, and
//! a newer agent can send more than its server knows.

/// What a value is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Metric {
    pub name: &'static str,
    /// `%`, `B`, `s`; empty for a word or a plain count.
    pub unit: &'static str,
    /// A word, and not a number.
    pub text: bool,
    /// The highest sample of a minute is kept as well, under this name.
    pub highest: Option<&'static str>,
}

const fn number(name: &'static str, unit: &'static str) -> Metric {
    Metric {
        name,
        unit,
        text: false,
        highest: None,
    }
}

/// CPU in use, of all cores together.
pub const CPU: Metric = Metric {
    highest: Some("cpu_util_highest"),
    ..number("cpu_util", "%")
};
/// What the agent uses itself, of one core.
pub const AGENT_CPU: Metric = number("agent_cpu", "%");
pub const AGENT_MEMORY: Metric = number("agent_memory", "B");
/// Reports that wait on the host's disk.
pub const AGENT_WAITING: Metric = number("agent_waiting", "");
/// How far the host's clock is ahead of the server's. The server measures it.
pub const CLOCK_DIFFERENCE: Metric = number("clock_difference", "s");

/// What an agent may put in a report. The others are filled in by the server.
const REPORTED: [Metric; 1] = [CPU];

/// The value with this name, if an agent may send it.
pub fn reported(name: &str) -> Option<Metric> {
    REPORTED.into_iter().find(|m| m.name == name)
}
