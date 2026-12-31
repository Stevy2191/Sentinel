//! What can go wrong, in words people can act on.

use async_snmp::{Error, ErrorStatus};

/// Why a device could not be read. The messages are shown to people; none
/// holds a community or a password.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SnmpError {
    /// Silence. With a community this is also what a wrong one looks like:
    /// devices ignore it without a word.
    #[error(
        "No answer. SNMP may be turned off there, may not allow Sentinel's address, or the {} is wrong.",
        if *.v3 { "sign-in" } else { "community or the SNMP version" }
    )]
    NoAnswer {
        /// SNMPv3 was used, which does say when the user or password is wrong.
        v3: bool,
    },
    /// The device does not know the SNMPv3 user.
    #[error("The device answers, but does not know this user name.")]
    UnknownUser,
    /// The SNMPv3 password, or how it is used, is wrong.
    #[error("The device knows this user, but the password or the SHA method is wrong.")]
    WrongPassword,
    /// The device answers SNMPv3, but not what is encrypted this way.
    #[error("The device answers, but not to this sign-in. Check the privacy password and the AES method.")]
    WrongPrivacy,
    /// The user is set up without, or only with, encryption there.
    #[error("The device wants a different security level for this user. Check whether it uses encryption.")]
    SecurityLevel,
    /// Signed in, but not allowed to read.
    #[error(
        "The device accepts this sign-in, but does not let it read. Check its view there, and whether it asks for encryption."
    )]
    NotAllowed,
    /// Signed in, but there is nothing to read: how most devices show a view
    /// that is empty or does not exist. None of them says so.
    #[error(
        "The device answers, but gives no data. Check its SNMP view there: it decides what this sign-in may read."
    )]
    NoData,
    /// The device answers everything asked with an error.
    #[error("The device answered with an error ({0}).")]
    Refused(String),
    /// An answer that is not SNMP as it should be.
    #[error("The device sent an answer that makes no sense ({0}).")]
    Garbled(String),
    /// The poll took longer than it may.
    #[error("The device is too slow: it was not done in time.")]
    OutOfTime,
    /// The network says it cannot be reached.
    #[error("The device cannot be reached ({0}).")]
    Network(String),
    /// Sentinel's side: a value that cannot be used, or no socket.
    #[error("SNMP could not be used ({0}).")]
    Setup(String),
}

impl SnmpError {
    /// The device is there and speaks SNMP, whatever it said.
    pub fn answered(&self) -> bool {
        !matches!(
            self,
            Self::NoAnswer { .. } | Self::OutOfTime | Self::Network(_) | Self::Setup(_)
        )
    }

    /// The sign-in is what is wrong, as far as the device lets on.
    pub fn sign_in(&self) -> bool {
        matches!(
            self,
            Self::UnknownUser
                | Self::WrongPassword
                | Self::WrongPrivacy
                | Self::SecurityLevel
                | Self::NotAllowed
                | Self::NoData
        )
    }

    pub(crate) fn from_wire(e: &Error, v3: bool) -> Self {
        use async_snmp::RejectionReason;
        use async_snmp::v3::ReportStatus;
        match e.exchange_source() {
            Error::Timeout(t) => match t.rejections().map(|r| r.representative().reason()) {
                Some(RejectionReason::UnverifiedUnknownUserName { .. }) => Self::UnknownUser,
                Some(RejectionReason::UnverifiedWrongDigest { .. } | RejectionReason::HmacMismatch) => {
                    Self::WrongPassword
                }
                Some(RejectionReason::DecryptionFailed) => Self::WrongPrivacy,
                Some(RejectionReason::SecurityLevelMismatch) => Self::SecurityLevel,
                _ => Self::NoAnswer { v3 },
            },
            Error::Auth { .. } => Self::WrongPassword,
            Error::Report { status, .. } => match **status {
                ReportStatus::UnknownUserName { .. } => Self::UnknownUser,
                ReportStatus::WrongDigest { .. } => Self::WrongPassword,
                ReportStatus::DecryptionError { .. } => Self::WrongPrivacy,
                ReportStatus::UnsupportedSecurityLevel { .. } => Self::SecurityLevel,
                ReportStatus::UnknownContext { .. } => Self::Refused("unknown context".to_owned()),
                _ => Self::Garbled(status.to_string()),
            },
            Error::Snmp { status, .. } => match status {
                ErrorStatus::AuthorizationError | ErrorStatus::NoAccess => Self::NotAllowed,
                other => Self::Refused(other.to_string()),
            },
            e @ (Error::Network { .. } | Error::Closed { .. }) => Self::Network(e.to_string()),
            e
            @ (Error::Config(_) | Error::Privacy(_) | Error::RandomSource { .. } | Error::InvalidOid(_)) => {
                Self::Setup(e.to_string())
            }
            e => Self::Garbled(e.to_string()),
        }
    }
}
