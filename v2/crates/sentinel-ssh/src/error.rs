use crate::HostKey;

/// Why nothing came of it. Messages are shown to people.
#[derive(Debug, thiserror::Error)]
pub enum SshError {
    /// Nobody there, or nobody who speaks SSH.
    #[error("No SSH answer: {0}.")]
    Unreachable(String),
    /// It took too long.
    #[error("The device did not answer in time.")]
    Timeout,
    /// The device only has encryption that is off.
    #[error(
        "The device only offers old encryption ({0}). Allow it in the device's SSH settings, or update the device."
    )]
    OldEncryption(String),
    /// Nothing in common, old encryption included.
    #[error("Sentinel and the device have no encryption in common. The device offers {0}.")]
    NothingInCommon(String),
    /// It is not the device that was there before, or it has a new key.
    #[error("The device has another SSH key than before. No password was sent.")]
    KeyChanged(Box<HostKey>),
    /// Wrong user name, password or key.
    #[error("The device refused the user name or the {0}.")]
    Refused(&'static str),
    /// It wants to be signed in to in another way.
    #[error("The device does not take a {0} for this.")]
    WrongKind(&'static str),
    /// The key of the credential cannot be used.
    #[error("The private key cannot be read: {0}.")]
    BadKey(String),
    /// Signed in, but nothing that looks like a command line came.
    #[error("The device did not show a command line after the sign-in.")]
    NoPrompt,
    /// The second password is missing or wrong.
    #[error("The device wants an enable password{0}.")]
    Enable(&'static str),
    /// The user may not see the configuration.
    #[error("This user may not see the whole configuration. {0}")]
    NotAllowed(&'static str),
    /// It does not ping or trace for this user, or not from there.
    #[error("The device refused the command. {0}")]
    WillNot(&'static str),
    /// It pinged or traced, but the answer looks like none that is known.
    #[error("Sentinel cannot read what the device answered.")]
    Unreadable,
    /// It ended too early or is something else. It is never kept.
    #[error("What the device sent is not a whole {0} configuration.")]
    Incomplete(&'static str),
    /// More than it may be.
    #[error("The device sent more than Sentinel takes.")]
    TooMuch,
    /// The connection broke.
    #[error("The connection ended early: {0}.")]
    Broken(String),
}
