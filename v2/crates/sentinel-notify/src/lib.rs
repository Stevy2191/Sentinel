//! The ways Sentinel can send a message: Microsoft Teams, Webex, ntfy, SMS
//! by email gateway and a generic webhook.
//!
//! This crate only sends. It knows nothing about problems, people, the
//! database or retries: the caller gives it a channel's settings, an
//! address and a [`Message`], and gets back a [`Receipt`], or a
//! [`SendError`] that says whether trying again makes sense.
//!
//! The text of a message is always plain text, and partly comes from
//! devices. Each channel escapes it for its own format, so a switch port
//! named with a link or a mention can't become one. Developer notes:
//! `v2/docs/dev/alert-channels.md`.

mod message;
pub mod ntfy;
pub mod outbound;
pub mod sms;
pub mod teams;
pub mod webex;
pub mod webhook;

pub use message::{Kind, Link, Message, Severity};
pub use outbound::{Outbound, Receipt, Retry, SendError};

/// A setting or an address that can't work, for the form it was typed in.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct Invalid {
    /// Name of the setting, or `address`.
    pub field: &'static str,
    /// What is wrong, for the administrator.
    pub message: String,
}

impl Invalid {
    pub(crate) fn new(field: &'static str, message: impl Into<String>) -> Self {
        Self {
            field,
            message: message.into(),
        }
    }
}

impl From<Invalid> for SendError {
    fn from(e: Invalid) -> Self {
        Self::not_sent(e.message)
    }
}

/// A channel that sends over HTTP, with its settings. (SMS goes out as
/// email: see [`sms`].)
#[derive(Debug, Clone)]
pub enum Channel {
    /// Microsoft Teams.
    Teams(teams::Settings),
    /// Webex messaging.
    Webex(webex::Settings),
    /// ntfy.
    Ntfy(ntfy::Settings),
    /// Any URL.
    Webhook(webhook::Settings),
}

impl Channel {
    /// Checks the settings without sending anything.
    pub fn check(&self) -> Result<(), Invalid> {
        match self {
            Self::Teams(s) => s.check(),
            Self::Webex(s) => s.check(),
            Self::Ntfy(s) => s.check(),
            Self::Webhook(s) => s.check(),
        }
    }

    /// Checks one person's or team's address for this channel.
    pub fn check_address(&self, to: &str) -> Result<(), Invalid> {
        match self {
            // The settings already say where these go.
            Self::Teams(_) | Self::Webhook(_) => Ok(()),
            Self::Webex(_) => webex::check_address(to),
            Self::Ntfy(_) => ntfy::check_address(to),
        }
    }

    /// Sends one message.
    pub async fn send(&self, out: &Outbound, to: &str, message: &Message) -> Result<Receipt, SendError> {
        self.check()?;
        self.check_address(to)?;
        match self {
            Self::Teams(s) => teams::send(out, s, message).await,
            Self::Webex(s) => webex::send(out, s, to, message).await,
            Self::Ntfy(s) => ntfy::send(out, s, to, message).await,
            Self::Webhook(s) => webhook::send(out, s, to, message).await,
        }
    }
}
