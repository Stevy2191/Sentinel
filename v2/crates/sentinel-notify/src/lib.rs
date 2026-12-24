//! The ways Sentinel can send a message: chats (Teams, Webex, Slack,
//! Discord), push (ntfy, Pushover, Gotify), text messages (Twilio, Telnyx,
//! Plivo, email gateways), alarm services (SIGNL4, PagerDuty), Apprise and a
//! generic webhook.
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

pub mod apprise;
pub mod discord;
pub mod gotify;
mod message;
pub mod ntfy;
pub mod outbound;
pub mod pagerduty;
pub mod pushover;
pub mod signed;
pub mod signl4;
pub mod slack;
pub mod sms;
pub mod teams;
pub mod texting;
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

/// A channel that sends over HTTP, with its settings. (SMS by email gateway
/// goes out as email: see [`sms`].)
#[derive(Debug, Clone)]
pub enum Channel {
    /// Microsoft Teams.
    Teams(teams::Settings),
    /// Webex messaging.
    Webex(webex::Settings),
    /// Slack.
    Slack(slack::Settings),
    /// Discord.
    Discord(discord::Settings),
    /// ntfy.
    Ntfy(ntfy::Settings),
    /// Pushover.
    Pushover(pushover::Settings),
    /// Gotify.
    Gotify(gotify::Settings),
    /// Text messages by Twilio.
    Twilio(texting::Twilio),
    /// Text messages by Telnyx.
    Telnyx(texting::Telnyx),
    /// Text messages by Plivo.
    Plivo(texting::Plivo),
    /// SIGNL4.
    Signl4(signl4::Settings),
    /// PagerDuty.
    PagerDuty(pagerduty::Settings),
    /// Apprise.
    Apprise(apprise::Settings),
    /// Any URL.
    Webhook(webhook::Settings),
}

impl Channel {
    /// Reads the settings of a kind, such as `teams`; `None` for a kind that
    /// this version does not know.
    pub fn read(kind: &str, settings: serde_json::Value) -> Option<Result<Self, serde_json::Error>> {
        use serde_json::from_value as read;
        Some(match kind {
            "teams" => read(settings).map(Self::Teams),
            "webex" => read(settings).map(Self::Webex),
            "slack" => read(settings).map(Self::Slack),
            "discord" => read(settings).map(Self::Discord),
            "ntfy" => read(settings).map(Self::Ntfy),
            "pushover" => read(settings).map(Self::Pushover),
            "gotify" => read(settings).map(Self::Gotify),
            "twilio" => read(settings).map(Self::Twilio),
            "telnyx" => read(settings).map(Self::Telnyx),
            "plivo" => read(settings).map(Self::Plivo),
            "signl4" => read(settings).map(Self::Signl4),
            "pagerduty" => read(settings).map(Self::PagerDuty),
            "apprise" => read(settings).map(Self::Apprise),
            "webhook" => read(settings).map(Self::Webhook),
            _ => return None,
        })
    }

    /// Checks the settings without sending anything.
    pub fn check(&self) -> Result<(), Invalid> {
        match self {
            Self::Teams(s) => s.check(),
            Self::Webex(s) => s.check(),
            Self::Slack(s) => s.check(),
            Self::Discord(s) => s.check(),
            Self::Ntfy(s) => s.check(),
            Self::Pushover(s) => s.check(),
            Self::Gotify(s) => s.check(),
            Self::Twilio(s) => s.check(),
            Self::Telnyx(s) => s.check(),
            Self::Plivo(s) => s.check(),
            Self::Signl4(s) => s.check(),
            Self::PagerDuty(s) => s.check(),
            Self::Apprise(s) => s.check(),
            Self::Webhook(s) => s.check(),
        }
    }

    /// Checks one person's or team's address for this channel.
    pub fn check_address(&self, to: &str) -> Result<(), Invalid> {
        match self {
            Self::Webex(_) => webex::check_address(to),
            Self::Ntfy(_) => ntfy::check_address(to),
            Self::Pushover(_) => pushover::check_address(to),
            Self::Twilio(_) | Self::Telnyx(_) | Self::Plivo(_) => texting::number("address", to).map(drop),
            // The settings already say where these go.
            Self::Teams(_)
            | Self::Slack(_)
            | Self::Discord(_)
            | Self::Gotify(_)
            | Self::Signl4(_)
            | Self::PagerDuty(_)
            | Self::Apprise(_)
            | Self::Webhook(_) => Ok(()),
        }
    }

    /// Sends one message.
    pub async fn send(&self, out: &Outbound, to: &str, message: &Message) -> Result<Receipt, SendError> {
        self.check()?;
        self.check_address(to)?;
        match self {
            Self::Teams(s) => teams::send(out, s, message).await,
            Self::Webex(s) => webex::send(out, s, to, message).await,
            Self::Slack(s) => slack::send(out, s, message).await,
            Self::Discord(s) => discord::send(out, s, message).await,
            Self::Ntfy(s) => ntfy::send(out, s, to, message).await,
            Self::Pushover(s) => pushover::send(out, s, to, message).await,
            Self::Gotify(s) => gotify::send(out, s, message).await,
            Self::Twilio(s) => s.send(out, to, message).await,
            Self::Telnyx(s) => s.send(out, to, message).await,
            Self::Plivo(s) => s.send(out, to, message).await,
            Self::Signl4(s) => signl4::send(out, s, message).await,
            Self::PagerDuty(s) => pagerduty::send(out, s, message).await,
            Self::Apprise(s) => apprise::send(out, s, message).await,
            Self::Webhook(s) => webhook::send(out, s, to, message).await,
        }
    }
}
