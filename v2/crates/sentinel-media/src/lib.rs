//! Asks media servers how they are and what they play (later plan, L2).
//! Every one becomes the same kind of answer: values with a name, and who is
//! watching. The module of a server knows its API; what is a problem is for
//! the server to say.
//!
//! This crate only sends requests that read (GET), and the key goes only to
//! the address it was entered for: redirects are not followed. What comes
//! back is not trusted: its size, the time it takes and the length of names
//! are limited. Developer notes: `v2/docs/dev/media-servers.md`.

pub mod http;
pub mod silo;

use std::time::Duration;

use zeroize::Zeroizing;

pub use http::{Address, Client};

/// The longest name or title that is kept.
const MAX_NAME: usize = 200;

/// The media servers that Sentinel can ask.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum App {
    /// Silo (siloserver.org).
    Silo,
}

impl App {
    /// All of them.
    pub const ALL: [Self; 1] = [Self::Silo];

    /// From the word in the settings of a check.
    pub fn parse(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.as_str() == word)
    }

    /// The word.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Silo => "silo",
        }
    }

    /// Its name for people.
    pub fn name(self) -> &'static str {
        match self {
            Self::Silo => "Silo",
        }
    }
}

/// A media server, and how to get in.
#[derive(Clone)]
pub struct Server {
    /// Which one it is.
    pub app: App,
    /// Where it is.
    pub address: Address,
    /// Check its certificate.
    pub tls_verify: bool,
    /// The key.
    pub key: Zeroizing<String>,
}

impl std::fmt::Debug for Server {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Server")
            .field("app", &self.app)
            .field("address", &self.address)
            .finish_non_exhaustive()
    }
}

/// Why a media server did not say what was asked.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MediaError {
    /// The address cannot be used. Nothing was sent.
    #[error("{0}")]
    Address(String),
    /// Nothing came back.
    #[error("No answer: {0}.")]
    Quiet(String),
    /// The key is wrong, or was withdrawn.
    #[error("It refused the key.")]
    Refused,
    /// The key is not allowed to read this.
    #[error("The key may not read this.")]
    Forbidden,
    /// It has no such thing: an older or a newer version.
    #[error("It does not know this question.")]
    Missing,
    /// It answered with an error.
    #[error("It answered with status {0}.")]
    Status(u16),
    /// It answered something else than expected.
    #[error("{0}")]
    Odd(String),
}

impl MediaError {
    /// Asking again will not help: it does not report this.
    fn is_final(&self) -> bool {
        matches!(self, Self::Forbidden | Self::Missing)
    }
}

/// What a value is.
#[derive(Debug, Clone, PartialEq)]
pub enum Is {
    /// A number.
    Number(f64),
    /// A word.
    Word(String),
}

/// One value of a media server.
#[derive(Debug, Clone, PartialEq)]
pub struct Value {
    /// Its name; all begin with `media_`, since the machine below can report
    /// a CPU too.
    pub metric: &'static str,
    /// Which one; empty when there is one.
    pub instance: String,
    /// `%`, `B`, `ms`, `s`, `bps`; empty for a word or a count.
    pub unit: &'static str,
    /// The value.
    pub is: Is,
    /// Kept as a graph, and not only as it is now.
    pub graph: bool,
}

/// How something is played.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    /// The file as it is.
    Direct,
    /// The same picture and sound in another container.
    Repacked,
    /// Only the sound is converted.
    Sound,
    /// The picture is converted, which takes the most work.
    Converted,
}

/// Somebody who watches or listens. This is private: see the developer notes
/// before it is shown or kept anywhere.
#[derive(Debug, Clone, PartialEq)]
pub struct Stream {
    /// Who.
    pub who: String,
    /// What: a film, an episode, a song.
    pub title: String,
    /// The show that an episode is of.
    pub show: Option<String>,
    /// Its season and number.
    pub episode: Option<(u32, u32)>,
    /// The app it is played in.
    pub player: String,
    /// How it is played; `None` when the server did not say.
    pub method: Option<Method>,
    /// The size of the picture in the file and as it is sent, such as `1080p`.
    pub picture: (Option<String>, Option<String>),
    /// Bits per second.
    pub bandwidth: Option<f64>,
    /// How far it is.
    pub position: Option<Duration>,
    /// How long it is.
    pub length: Option<Duration>,
    /// It stands still.
    pub paused: bool,
    /// From inside the server's own network.
    pub local: Option<bool>,
}

/// Something that somebody watched or listened to. As private as a [`Stream`].
#[derive(Debug, Clone, PartialEq)]
pub struct Watched {
    /// Who.
    pub who: String,
    /// What: a film, an episode, a song.
    pub title: String,
    /// The show that an episode is of.
    pub show: Option<String>,
    /// Its season and number.
    pub episode: Option<(u32, u32)>,
    /// The app it was played in.
    pub player: String,
    /// How it was played; `None` when the server did not say.
    pub method: Option<Method>,
    /// When it began (Unix seconds).
    pub started: Option<i64>,
    /// How long it was really played, pauses left out.
    pub played: Option<Duration>,
    /// How long it is.
    pub length: Option<Duration>,
}

/// What a media server said.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Answer {
    /// How long the first answer took.
    pub time: Duration,
    /// Everything with a value.
    pub values: Vec<Value>,
    /// Who is watching; `None` when it did not say.
    pub streams: Option<Vec<Stream>>,
    /// Parts that should have been read and were not, and why.
    pub failed: Vec<(&'static str, MediaError)>,
}

impl Answer {
    fn number(&mut self, metric: &'static str, instance: &str, unit: &'static str, value: f64) -> &mut Value {
        self.push(metric, instance, unit, Is::Number(value))
    }

    fn word(&mut self, metric: &'static str, instance: &str, word: impl Into<String>) -> &mut Value {
        self.push(metric, instance, "", Is::Word(word.into()))
    }

    fn push(&mut self, metric: &'static str, instance: &str, unit: &'static str, is: Is) -> &mut Value {
        self.values.push(Value {
            metric,
            instance: clean(instance),
            unit,
            is,
            graph: false,
        });
        let last = self.values.len() - 1;
        &mut self.values[last]
    }

    /// The part that was asked for, if it came. What a server does not report
    /// is not a failure.
    fn part<T>(&mut self, name: &'static str, got: Result<T, MediaError>) -> Option<T> {
        match got {
            Ok(part) => Some(part),
            Err(e) => {
                if !e.is_final() {
                    self.failed.push((name, e));
                }
                None
            }
        }
    }
}

impl Value {
    fn graphed(&mut self) {
        self.graph = true;
    }
}

/// What is said of a server before it is added.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct About {
    /// Its version.
    pub version: Option<String>,
    /// The key can only read; `None` when that cannot be found out.
    pub read_only: Option<bool>,
}

impl Client {
    /// Asks what changes all the time. It is an error when the server does not
    /// answer at all or refuses the key; one part less is not.
    pub async fn now(&self, server: &Server) -> Result<Answer, MediaError> {
        match server.app {
            App::Silo => silo::now(self, server).await,
        }
    }

    /// Asks what changes slowly, or is much work for the server.
    pub async fn seldom(&self, server: &Server) -> Answer {
        match server.app {
            App::Silo => silo::seldom(self, server).await,
        }
    }

    /// Who is watching now. For a person who may see that, and never kept.
    pub async fn watching(&self, server: &Server) -> Result<Vec<Stream>, MediaError> {
        match server.app {
            App::Silo => silo::watching(self, server).await,
        }
    }

    /// What was watched last, the newest first; the same goes for it.
    pub async fn watched(&self, server: &Server, limit: u16) -> Result<Vec<Watched>, MediaError> {
        match server.app {
            App::Silo => silo::watched(self, server, limit).await,
        }
    }

    /// Whether this is the server that a person says it is, and the key works.
    pub async fn about(&self, server: &Server) -> Result<About, MediaError> {
        match server.app {
            App::Silo => silo::about(self, server).await,
        }
    }
}

/// A name from a server, on one line and not too long.
fn clean(name: &str) -> String {
    let line: String = name
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_NAME)
        .collect();
    line.trim().to_owned()
}

/// The same, if there is anything left.
fn given(name: &str) -> Option<String> {
    Some(clean(name)).filter(|n| !n.is_empty())
}
