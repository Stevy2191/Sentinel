//! A signed-in session: a command line, typed into and read like a person
//! would, because that is the one way all of these devices have.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use regex::Regex;
use russh::client::{self, AuthResult, GexParams, Handle, KeyboardInteractiveAuthResponse, Msg};
use russh::keys::{PrivateKeyWithHashAlg, PublicKeyOrCertificate};
use russh::{Channel, ChannelMsg, Disconnect, MethodKind};
use secrecy::ExposeSecret;
use tokio::time::MissedTickBehavior;
use zeroize::Zeroizing;

use crate::algorithms::{nothing_in_common, preferred};
use crate::commands::{Command, System};
use crate::login::{By, private_key};
use crate::reach::{self, Heard, Reach, Way};
use crate::screen::Screen;
use crate::{Device, HostKey, Limits, Login, SshError};

/// A prompt counts when nothing follows it for this long.
const QUIET: Duration = Duration::from_millis(400);

/// Checks the host key before anything secret is sent.
struct Guard {
    known: Option<HostKey>,
    seen: Arc<Mutex<Option<HostKey>>>,
}

impl client::Handler for Guard {
    type Error = russh::Error;

    async fn check_server_key(&mut self, key: &PublicKeyOrCertificate) -> Result<bool, Self::Error> {
        let PublicKeyOrCertificate::PublicKey { key, .. } = key else {
            return Ok(false);
        };
        let now = HostKey::of(key);
        let same = self.known.as_ref().is_none_or(|k| *k == now);
        if let Ok(mut seen) = self.seen.lock() {
            *seen = Some(now);
        }
        Ok(same)
    }
}

pub(crate) struct Session {
    handle: Handle<Guard>,
    channel: Channel<Msg>,
    screen: Screen,
    limits: Limits,
    /// Bytes that came so far.
    came: usize,
    prompt: String,
    pager: Regex,
    /// A command line that waits.
    waiting: Regex,
}

/// Regular expressions here are constants, tested below.
fn regex(text: &str) -> Result<Regex, SshError> {
    Regex::new(text).map_err(|e| SshError::Broken(e.to_string()))
}

impl Session {
    /// Connects and signs in. `key` gets the device's host key as soon as it
    /// is proved.
    pub(crate) async fn open(
        device: &Device<'_>,
        login: &Login,
        key: &mut Option<HostKey>,
    ) -> Result<Self, SshError> {
        // Before anything is sent, so that a bad key is no failed sign-in.
        let private = match &login.by {
            By::Key(text) => Some(Arc::new(private_key(text)?)),
            By::Password(_) => None,
        };
        let seen = Arc::new(Mutex::new(None));
        let guard = Guard {
            known: device.known.cloned(),
            seen: seen.clone(),
        };
        let connected = connect(device, guard).await;
        let now: Option<HostKey> = seen.lock().ok().and_then(|s| s.clone());
        key.clone_from(&now);
        let mut handle = match (connected, now) {
            (Err(_), Some(now)) if device.known.is_some_and(|k| *k != now) => {
                return Err(SshError::KeyChanged(Box::new(now)));
            }
            (Err(russh::Error::NoCommonAlgo { kind, theirs, .. }), _) => {
                return Err(nothing_in_common(&kind, &theirs, device.old_encryption));
            }
            (Err(e), _) => return Err(SshError::Unreachable(in_words(&e))),
            (Ok(handle), _) => handle,
        };
        sign_in(&mut handle, login, private, device.old_encryption).await?;
        let channel = handle.channel_open_session().await.map_err(broken)?;
        // Wide, so that no line is broken.
        channel
            .request_pty(false, "vt100", 500, 1000, 0, 0, &[])
            .await
            .map_err(broken)?;
        channel.request_shell(false).await.map_err(broken)?;
        let mut session = Self {
            handle,
            channel,
            screen: Screen::default(),
            limits: device.limits,
            came: 0,
            prompt: String::new(),
            pager: regex(r"(?i)-+ ?more ?-+( or \(q\)uit)?\s*$|<-+ ?more ?-+>\s*$")?,
            waiting: regex(r"^\S(.{0,126}\S)? ?[>#$] ?$")?,
        };
        session.find_prompt().await?;
        Ok(session)
    }

    /// The name before the sign, `core-sw-01`.
    pub(crate) fn prompt(&self) -> &str {
        base(&self.prompt)
    }

    /// Waits for the command line, and asks for it a second time: a line of
    /// a welcome text can look like one.
    async fn find_prompt(&mut self) -> Result<(), SshError> {
        let first = self.wait_for(|s, line| s.waiting.is_match(line)).await?;
        self.screen.take();
        self.type_in("").await?;
        let second = self.wait_for(|s, line| s.waiting.is_match(line)).await?;
        self.screen.take();
        if first.trim_end() != second.trim_end() {
            return Err(SshError::NoPrompt);
        }
        second.trim_end().clone_into(&mut self.prompt);
        Ok(())
    }

    /// Reads until the last line is what it waits for and nothing follows.
    async fn wait_for(&mut self, wanted: impl Fn(&Self, &str) -> bool) -> Result<String, SshError> {
        self.watch(wanted, &mut |_| None).await
    }

    /// The same, and shows the lines so far each time something came. What
    /// `each` answers is sent once, to end the command early.
    async fn watch(
        &mut self,
        wanted: impl Fn(&Self, &str) -> bool,
        each: &mut (dyn FnMut(&[String]) -> Option<&'static [u8]> + Send),
    ) -> Result<String, SshError> {
        let mut ended = false;
        loop {
            let line = self.screen.prompt();
            let there = wanted(self, &line);
            let patience = match there {
                true => QUIET,
                // Within the time of the sign-in, so that the reason is told.
                false if self.prompt.is_empty() => self.limits.sign_in / 2,
                false => self.limits.silence,
            };
            let message = match tokio::time::timeout(patience, self.channel.wait()).await {
                Err(_) if there => return Ok(line),
                Err(_) if self.prompt.is_empty() => return Err(SshError::NoPrompt),
                Err(_) => return Err(SshError::Timeout),
                Ok(message) => message,
            };
            match message {
                Some(ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. }) => {
                    self.came = self.came.saturating_add(data.len());
                    if self.came > self.limits.bytes {
                        return Err(SshError::TooMuch);
                    }
                    self.screen.feed(&data);
                    if self.screen.too_many() {
                        return Err(SshError::TooMuch);
                    }
                    if let Some(end) = each(self.screen.lines())
                        && !ended
                    {
                        ended = true;
                        self.send(end).await?;
                    }
                    let line = self.screen.prompt();
                    if self.pager.is_match(&line) {
                        self.screen.wipe();
                        self.send(b" ").await?;
                    } else if line.trim_end() == "(Press 'a' to accept):" {
                        // A FortiGate with a text to agree to.
                        self.screen.wipe();
                        self.send(b"a").await?;
                    }
                }
                Some(ChannelMsg::Close | ChannelMsg::Eof) | None => {
                    return Err(SshError::Broken("the device hung up".to_owned()));
                }
                Some(_) => {}
            }
        }
    }

    async fn send(&self, bytes: &[u8]) -> Result<(), SshError> {
        self.channel.data(bytes).await.map_err(broken)
    }

    async fn type_in(&self, line: &str) -> Result<(), SshError> {
        let line = Zeroizing::new(format!("{line}\n"));
        self.send(line.as_bytes()).await
    }

    /// Runs a command; answers with what came, without the command.
    async fn ask(&mut self, command: Command) -> Result<Vec<String>, SshError> {
        self.ask_and_watch(command.text(), &mut |_| None).await
    }

    /// `text` is a [`Command`], or comes from [`crate::reach`].
    async fn ask_and_watch(
        &mut self,
        text: &str,
        each: &mut (dyn FnMut(&[String]) -> Option<&'static [u8]> + Send),
    ) -> Result<Vec<String>, SshError> {
        self.screen.take();
        self.type_in(text).await?;
        self.watch(|s, line| line.trim_end() == s.prompt, each).await?;
        Ok(without(text, self.screen.take()))
    }

    /// Asks for the mode that may see the configuration.
    async fn enable(&mut self, login: &Login) -> Result<(), SshError> {
        if self.prompt.ends_with('#') {
            return Ok(());
        }
        let name = self.prompt().to_owned();
        let at_prompt = move |line: &str| base(line) == name;
        let asks = |line: &str| line.trim_end().to_ascii_lowercase().ends_with("password:");
        self.screen.take();
        self.type_in(Command::Enable.text()).await?;
        let mut line = self.wait_for(|_, l| asks(l) || at_prompt(l)).await?;
        if asks(&line) {
            self.screen.take();
            // Without one, just Enter: that is right where none is set.
            let secret = login.enable.as_ref().map_or("", |s| s.expose_secret());
            self.type_in(secret).await?;
            line = self.wait_for(|_, l| asks(l) || at_prompt(l)).await?;
        }
        self.screen.take();
        if !line.trim_end().ends_with('#') {
            return Err(SshError::Enable(if login.enable.is_some() {
                ", and refused the one of the credential"
            } else {
                ""
            }));
        }
        line.trim_end().clone_into(&mut self.prompt);
        Ok(())
    }

    pub(crate) async fn read_config(&mut self, system: System, login: &Login) -> Result<String, SshError> {
        let lines = match system {
            System::CiscoIos => self.cisco(login).await?,
            System::EdgeSwitch => {
                self.enable(login).await?;
                self.ask(Command::NoPaging).await?;
                self.ask(Command::Running).await?
            }
            System::FortiGate | System::FortiSwitch => self.ask(Command::Show).await?,
        };
        whole(system, &lines)?;
        Ok(lines.join("\n"))
    }

    async fn cisco(&mut self, login: &Login) -> Result<Vec<String>, SshError> {
        if login.enable.is_some() {
            self.enable(login).await?;
        }
        self.ask(Command::NoPaging).await?;
        // Below level 15, "show running-config" leaves out what the user may
        // not change, without a word.
        let level = self.ask(Command::Privilege).await?;
        let limited = level
            .iter()
            .filter_map(|l| l.trim().strip_prefix("Current privilege level is "))
            .any(|l| l.trim() != "15");
        if !limited {
            let lines = self.ask(Command::Running).await?;
            return if refused(&lines) {
                Err(may_not(System::CiscoIos))
            } else {
                Ok(lines)
            };
        }
        let lines = self.ask(Command::RunningFull).await?;
        if refused(&lines) {
            return Err(may_not(System::CiscoIos));
        }
        Ok(lines)
    }

    pub(crate) async fn reach(
        &mut self,
        login: &Login,
        system: System,
        what: Reach,
        way: Way,
        heard: &mut (dyn FnMut(Heard) + Send),
    ) -> Result<(), SshError> {
        if system == System::CiscoIos {
            if login.enable.is_some() {
                self.enable(login).await?;
            }
            self.ask(Command::NoPaging).await?;
        }
        let will = |lines: &[String]| match lines.iter().any(|l| will_not(l)) {
            false => Ok(()),
            true if what == Reach::Trace && way.from.is_some() => Err(SshError::WillNot(
                "Some versions can only trace from the address they choose themselves.",
            )),
            true => Err(SshError::WillNot(
                "Its user needs the right to ping and trace, as the Help article shows.",
            )),
        };
        // Everything so far, for people: a first try with a new kind of device
        // that goes wrong should say why.
        let mut said = Vec::new();
        match what {
            Reach::Ping { count, every } => {
                let mut all = reach::ping(system, way);
                let ping = all.pop().unwrap_or_default();
                for set in all {
                    let got = self.ask_and_watch(&set, &mut |_| None).await;
                    will(&self.told(&set, got, &mut said, heard)?)?;
                }
                let mut tick = tokio::time::interval(every);
                tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
                for _ in 0..count {
                    tick.tick().await;
                    let got = self.ask_and_watch(&ping, &mut |_| None).await;
                    let lines = self.told(&ping, got, &mut said, heard)?;
                    will(&lines)?;
                    heard(Heard::Ping(reach::ping_answer(&lines)?));
                }
            }
            Reach::Trace => {
                let mut all = reach::trace(system, way);
                let trace = all.pop().unwrap_or_default();
                for set in all {
                    let got = self.ask_and_watch(&set, &mut |_| None).await;
                    will(&self.told(&set, got, &mut said, heard)?)?;
                }
                // Ctrl-Shift-6 on Cisco, Ctrl-C elsewhere.
                let end: &'static [u8] = match system {
                    System::CiscoIos => b"\x1e",
                    _ => b"\x03",
                };
                let mut before = 0;
                let got = self
                    .ask_and_watch(&trace, &mut |lines| {
                        if lines.len() == before {
                            return None;
                        }
                        before = lines.len();
                        // Somebody may stop it, or it takes too long.
                        let mut now = said.clone();
                        now.extend_from_slice(lines);
                        heard(Heard::Said(now));
                        let steps = reach::steps(lines);
                        let hopeless = reach::hopeless(&steps);
                        if !steps.is_empty() {
                            heard(Heard::Steps(steps));
                        }
                        hopeless.then_some(end)
                    })
                    .await;
                let lines = self.told(&trace, got, &mut said, heard)?;
                will(&lines)?;
                let steps = reach::steps(&lines);
                if steps.is_empty() {
                    return Err(SshError::Unreadable);
                }
                heard(Heard::Steps(steps));
            }
        }
        Ok(())
    }

    /// Passes on what was typed and what came, also when it broke off.
    fn told(
        &mut self,
        typed: &str,
        got: Result<Vec<String>, SshError>,
        said: &mut Vec<String>,
        heard: &mut (dyn FnMut(Heard) + Send),
    ) -> Result<Vec<String>, SshError> {
        said.push(format!("{} {typed}", self.prompt));
        if let Ok(lines) = &got {
            said.extend_from_slice(lines);
        } else {
            let last = self.screen.current();
            said.extend(without(typed, self.screen.take()));
            said.extend((!last.trim().is_empty()).then_some(last));
        }
        heard(Heard::Said(said.clone()));
        got
    }

    /// Says goodbye. Switches have few places for sessions.
    pub(crate) async fn close(self) {
        let bye = async {
            let _ = self.type_in(Command::Exit.text()).await;
            let _ = self.channel.close().await;
            let _ = self.handle.disconnect(Disconnect::ByApplication, "", "en").await;
        };
        let _ = tokio::time::timeout(Duration::from_secs(2), bye).await;
    }
}

/// An answer without the command, which the device writes first.
fn without(typed: &str, mut lines: Vec<String>) -> Vec<String> {
    if lines.first().is_some_and(|l| l.trim_end().ends_with(typed)) {
        lines.remove(0);
    }
    lines
}

/// A prompt without its sign.
fn base(prompt: &str) -> &str {
    prompt.trim_end().trim_end_matches(['>', '#', '$']).trim_end()
}

fn refused(lines: &[String]) -> bool {
    lines.iter().take(6).any(|l| {
        let l = l.trim();
        l.starts_with("% Invalid input")
            || l.starts_with("% Incomplete command")
            || l.starts_with("% Authorization failed")
            || l.starts_with("Command authorization failed")
            || l.starts_with("% Permission denied")
    })
}

/// A line that says that a ping or traceroute does not even start.
fn will_not(line: &str) -> bool {
    let l = line.trim();
    refused(&[l.to_owned()])
        || l.starts_with("% Invalid source")
        || l.starts_with("% Unrecognized")
        || l.starts_with("Command fail")
        || l.starts_with("Unknown action")
}

fn may_not(system: System) -> SshError {
    SshError::NotAllowed(match system {
        System::CiscoIos => {
            "Give it \"show running-config view full\" and \"file privilege\", as the Help article shows."
        }
        System::FortiGate | System::FortiSwitch => {
            "Give it an administrator profile that may read everything."
        }
        System::EdgeSwitch => "It has to be an administrator of the switch.",
    })
}

/// Whether this is a configuration from its first line to its last. Half of
/// one would look like a big change, and be useless on the day it is needed.
fn whole(system: System, lines: &[String]) -> Result<(), SshError> {
    let has = |start: &str| lines.iter().any(|l| l.trim_start().starts_with(start));
    let last = lines
        .iter()
        .map(|l| l.trim())
        .rfind(|l| !l.is_empty())
        .unwrap_or_default();
    let fine = match system {
        System::CiscoIos => {
            if last == "end" && !(has("version ") && has("hostname ") && has("interface ")) {
                return Err(may_not(system));
            }
            last == "end"
        }
        System::EdgeSwitch => has("configure") && last == "exit",
        System::FortiGate | System::FortiSwitch => {
            if lines.len() < 20
                && lines
                    .iter()
                    .any(|l| l.contains("Command fail") || l.contains("Unknown action"))
            {
                return Err(may_not(system));
            }
            has("#config-version=") && has("config system global") && last == "end"
        }
    };
    if fine {
        Ok(())
    } else {
        Err(SshError::Incomplete(system.name()))
    }
}

/// The host key a device proves. The connection ends there.
pub(crate) async fn identity(device: &Device<'_>) -> Result<HostKey, SshError> {
    let seen = Arc::new(Mutex::new(None));
    let guard = Guard {
        known: None,
        seen: seen.clone(),
    };
    let connected = connect(device, guard).await;
    let now: Option<HostKey> = seen.lock().ok().and_then(|s| s.clone());
    match (connected, now) {
        (Ok(handle), Some(now)) => {
            // It is gone either way.
            let _ = handle.disconnect(russh::Disconnect::ByApplication, "", "").await;
            Ok(now)
        }
        (Err(russh::Error::NoCommonAlgo { kind, theirs, .. }), _) => {
            Err(nothing_in_common(&kind, &theirs, device.old_encryption))
        }
        (Err(e), _) => Err(SshError::Unreachable(in_words(&e))),
        (Ok(_), None) => Err(SshError::Broken("it did not say who it is".to_owned())),
    }
}

async fn connect(device: &Device<'_>, guard: Guard) -> Result<Handle<Guard>, russh::Error> {
    let mut config = client::Config::default();
    config.preferred = preferred(device.old_encryption, device.known);
    // An IOS that was not updated has no larger group.
    config.gex = GexParams::new(2048, if device.old_encryption { 2048 } else { 4096 }, 8192)?;
    config.max_channels = 1;
    config.client_id = russh::SshId::Standard("SSH-2.0-Sentinel".into());
    client::connect(Arc::new(config), device.to, guard).await
}

async fn sign_in(
    handle: &mut Handle<Guard>,
    login: &Login,
    private: Option<Arc<russh::keys::PrivateKey>>,
    old: bool,
) -> Result<(), SshError> {
    let user = login.user.as_str();
    let done = |r: &AuthResult| r.success();
    // What it takes, before a try with the wrong one counts as a failure.
    let takes = match handle.authenticate_none(user).await.map_err(broken)? {
        AuthResult::Success => return Ok(()),
        AuthResult::Failure {
            remaining_methods, ..
        } => remaining_methods,
    };
    if handle.is_closed() {
        return Err(SshError::Broken("the device hung up at the sign-in".to_owned()));
    }
    let good = if let Some(key) = private {
        if !takes.contains(&MethodKind::PublicKey) {
            return Err(SshError::WrongKind("key"));
        }
        let hash = if key.algorithm().is_rsa() {
            let best = handle.best_supported_rsa_hash().await.map_err(broken)?;
            match best {
                Some(None) | None if old => None,
                Some(None) => return Err(SshError::OldEncryption("ssh-rsa".to_owned())),
                Some(hash) => hash,
                None => Some(russh::keys::HashAlg::Sha256),
            }
        } else {
            None
        };
        let key = PrivateKeyWithHashAlg::new(key, hash);
        done(&handle.authenticate_publickey(user, key).await.map_err(broken)?)
    } else if let By::Password(password) = &login.by {
        if takes.contains(&MethodKind::Password) {
            done(
                &handle
                    .authenticate_password(user, password.expose_secret())
                    .await
                    .map_err(broken)?,
            )
        } else if takes.contains(&MethodKind::KeyboardInteractive) {
            by_questions(handle, user, password.expose_secret()).await?
        } else {
            return Err(SshError::WrongKind("password"));
        }
    } else {
        false
    };
    if good {
        Ok(())
    } else {
        Err(SshError::Refused(login.word()))
    }
}

/// Devices that ask "Password:" instead of taking one. The answer goes only
/// to one hidden question; a second one is a second factor we do not have.
async fn by_questions(handle: &mut Handle<Guard>, user: &str, password: &str) -> Result<bool, SshError> {
    let mut answer = handle
        .authenticate_keyboard_interactive_start(user, None)
        .await
        .map_err(broken)?;
    let mut said = false;
    for _ in 0..5 {
        let prompts = match answer {
            KeyboardInteractiveAuthResponse::Success => return Ok(true),
            KeyboardInteractiveAuthResponse::Failure { .. } => return Ok(false),
            KeyboardInteractiveAuthResponse::InfoRequest { prompts, .. } => prompts,
        };
        let say = match prompts.as_slice() {
            [] => Vec::new(),
            [one] if !one.echo && !said => {
                said = true;
                vec![password.to_owned()]
            }
            _ => return Err(SshError::WrongKind("password")),
        };
        answer = handle
            .authenticate_keyboard_interactive_respond(say)
            .await
            .map_err(broken)?;
    }
    Ok(false)
}

fn broken(e: russh::Error) -> SshError {
    SshError::Broken(in_words(&e))
}

/// Without what a device could put there.
fn in_words(e: &russh::Error) -> String {
    match e {
        russh::Error::IO(e) => match e.kind() {
            std::io::ErrorKind::ConnectionRefused => "nothing listens there".to_owned(),
            std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::UnexpectedEof => {
                "the device hung up".to_owned()
            }
            std::io::ErrorKind::HostUnreachable | std::io::ErrorKind::NetworkUnreachable => {
                "no way there".to_owned()
            }
            _ => "the connection failed".to_owned(),
        },
        russh::Error::HUP | russh::Error::Disconnect | russh::Error::SendError | russh::Error::RecvError => {
            "the device hung up".to_owned()
        }
        russh::Error::Version => "it speaks no SSH version 2".to_owned(),
        russh::Error::WrongServerSig | russh::Error::UnknownKey => "it could not prove who it is".to_owned(),
        russh::Error::SshKey(_) | russh::Error::Keys(_) => {
            "its host key cannot be used; an RSA key needs 1024 bits at least".to_owned()
        }
        _ => "the two could not agree on how to talk".to_owned(),
    }
}
