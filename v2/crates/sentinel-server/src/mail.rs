//! Sending email: invitations and password resets (plain text) and alerts
//! (with an HTML version, `alerts::email`).
//!
//! The SMTP settings (`smtp.*`) are read on every send, so a change takes
//! effect at once. `smtp.security` is `starttls` (default), `tls` or
//! `none`; with `starttls` and `tls` the server's certificate is checked
//! against the system's trusted certificates. Developer notes:
//! `v2/docs/dev/invitations.md`.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use lettre::message::header::ContentType;
use lettre::message::{Mailbox, MultiPart, SinglePart};
use lettre::transport::smtp::authentication::Credentials;
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use secrecy::ExposeSecret;
use serde_json::Value;

use crate::settings::{SettingDef, Settings};

/// How long one send may take.
pub const SEND_TIMEOUT: Duration = Duration::from_secs(20);

/// One email.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Email {
    /// Recipient address.
    pub to: String,
    /// Subject line.
    pub subject: String,
    /// Plain-text body.
    pub body: String,
    /// The same as HTML, for mail programs that show it.
    pub html: Option<String>,
    /// Files with it.
    pub attachments: Vec<Attachment>,
}

/// A file with an email.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attachment {
    /// Its name.
    pub name: String,
    /// What it is, such as `application/pdf`.
    pub media_type: &'static str,
    /// What is in it.
    pub bytes: Vec<u8>,
}

/// Why an email was not sent. Messages are shown to administrators.
#[derive(Debug, thiserror::Error)]
pub enum MailError {
    /// Email is not set up.
    #[error("{0}")]
    NotConfigured(String),
    /// An address is not valid.
    #[error("{0} is not a valid email address.")]
    BadAddress(String),
    /// The mail server refused or could not be reached.
    #[error("The mail server did not accept the message: {0}")]
    Send(String),
    /// Reading a setting failed.
    #[error("reading the email settings failed: {0}")]
    Settings(String),
}

/// Where email goes.
#[derive(Debug, Clone, Default)]
pub enum Mailer {
    /// To the SMTP server in the settings.
    #[default]
    Smtp,
    /// Into a list, for tests.
    Capture(Arc<Mutex<Vec<Email>>>),
}

impl Mailer {
    /// A mailer that keeps messages in memory, and the list it fills.
    pub fn capture() -> (Self, Arc<Mutex<Vec<Email>>>) {
        let outbox = Arc::new(Mutex::new(Vec::new()));
        (Self::Capture(outbox.clone()), outbox)
    }

    /// Whether email can be sent: a mail server and a sender are set.
    pub async fn is_configured(&self, settings: &Settings) -> Result<bool, MailError> {
        match self {
            Self::Capture(_) => Ok(true),
            Self::Smtp => {
                Ok(text(settings, "smtp.host").await?.is_some()
                    && text(settings, "smtp.from").await?.is_some())
            }
        }
    }

    /// Sends one message.
    pub async fn send(&self, settings: &Settings, email: Email) -> Result<(), MailError> {
        let to: Mailbox = email
            .to
            .parse()
            .map_err(|_| MailError::BadAddress(email.to.clone()))?;
        match self {
            Self::Capture(outbox) => {
                outbox
                    .lock()
                    .map_err(|e| MailError::Send(e.to_string()))?
                    .push(email);
                Ok(())
            }
            Self::Smtp => send_smtp(settings, to, &email).await,
        }
    }
}

/// Whether a value is a sender address, such as `Sentinel <a@example.org>`.
pub(crate) fn is_address(value: &Value) -> bool {
    value.as_str().is_some_and(|s| s.parse::<Mailbox>().is_ok())
}

async fn text(settings: &Settings, key: &str) -> Result<Option<String>, MailError> {
    let def = SettingDef::find(key).ok_or_else(|| MailError::Settings(format!("{key} is not registered")))?;
    let v = settings
        .get(def)
        .await
        .map_err(|e| MailError::Settings(e.to_string()))?;
    Ok(match v {
        Value::String(s) if !s.trim().is_empty() => Some(s),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    })
}

/// What to do before email works.
pub(crate) const NOT_SET_UP: &str = "Email is not set up. Set the mail server and the sender in \
                          Admin > Settings.";

async fn send_smtp(settings: &Settings, to: Mailbox, email: &Email) -> Result<(), MailError> {
    let host = text(settings, "smtp.host")
        .await?
        .ok_or_else(|| MailError::NotConfigured(NOT_SET_UP.to_owned()))?;
    let from_text = text(settings, "smtp.from")
        .await?
        .ok_or_else(|| MailError::NotConfigured(NOT_SET_UP.to_owned()))?;
    let from: Mailbox = from_text
        .parse()
        .map_err(|_| MailError::BadAddress(from_text.clone()))?;
    let port = text(settings, "smtp.port")
        .await?
        .and_then(|p| p.parse::<u16>().ok())
        .unwrap_or(587);
    let security = text(settings, "smtp.security")
        .await?
        .unwrap_or_else(|| "starttls".to_owned());
    let username = text(settings, "smtp.username").await?;
    let password = match SettingDef::find("smtp.password") {
        Some(def) => settings
            .get_secret(def)
            .await
            .map_err(|e| MailError::Settings(e.to_string()))?,
        None => None,
    };

    // Without an id, mail servers cannot tell two copies of one message from
    // two messages, and some take it for junk. lettre adds none by itself.
    let id = format!("<{}@{}>", uuid::Uuid::new_v4(), from.email.domain());
    let message = Message::builder()
        .message_id(Some(id))
        .from(from)
        .to(to)
        .subject(&email.subject);
    let message = match (&email.html, email.attachments.as_slice()) {
        (None, []) => message.header(ContentType::TEXT_PLAIN).body(email.body.clone()),
        (Some(html), []) => message.multipart(MultiPart::alternative_plain_html(
            email.body.clone(),
            html.clone(),
        )),
        (html, files) => {
            let mut parts = match html {
                Some(html) => MultiPart::mixed().multipart(MultiPart::alternative_plain_html(
                    email.body.clone(),
                    html.clone(),
                )),
                None => MultiPart::mixed().singlepart(SinglePart::plain(email.body.clone())),
            };
            for f in files {
                let kind = ContentType::parse(f.media_type).map_err(|e| MailError::Send(e.to_string()))?;
                parts = parts
                    .singlepart(lettre::message::Attachment::new(f.name.clone()).body(f.bytes.clone(), kind));
            }
            message.multipart(parts)
        }
    }
    .map_err(|e| MailError::Send(e.to_string()))?;

    let builder = match security.as_str() {
        "tls" => AsyncSmtpTransport::<Tokio1Executor>::relay(&host),
        "none" => Ok(AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&host)),
        _ => AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&host),
    }
    .map_err(|e| MailError::Send(e.to_string()))?;
    let mut builder = builder.port(port).timeout(Some(SEND_TIMEOUT));
    if let Some(user) = username {
        let pass = password.map(|p| p.expose_secret().to_owned()).unwrap_or_default();
        builder = builder.credentials(Credentials::new(user, pass));
    }
    builder
        .build()
        .send(message)
        .await
        .map_err(|e| MailError::Send(e.to_string()))?;
    Ok(())
}
