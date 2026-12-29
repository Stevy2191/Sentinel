//! A pretend network device to sign in to over SSH: its command line, its
//! pager and its bad habits, as far as Sentinel meets them.

use std::borrow::Cow;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use russh::keys::{Algorithm, PrivateKey, PublicKey};
use russh::server::{Auth, ChannelOpenHandle, Config, Handler, Msg, Response, Session, VerifiedPublicKey};
use russh::{Channel, ChannelId, MethodKind, MethodSet, Preferred, SshId, cipher, kex, mac};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

/// Made-up configurations, in the form the real devices show them.
pub mod configs {
    /// A Catalyst access switch.
    pub const CISCO_IOS: &str = include_str!("../configs/cisco_ios.txt");
    /// A small firewall.
    pub const FORTIGATE: &str = include_str!("../configs/fortigate.txt");
    /// An access switch.
    pub const EDGESWITCH: &str = include_str!("../configs/edgeswitch.txt");
    /// A switch without a FortiGate above it.
    pub const FORTISWITCH: &str = include_str!("../configs/fortiswitch.txt");
}

/// How the command line talks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Talk {
    /// `acc-sw-01>`, `show privilege`, levels.
    Cisco,
    /// `fw-annex-01 #`, a pager that is always on.
    Forti,
    /// `(annex-sw-01) >`.
    EdgeSwitch,
}

/// A device to be.
#[derive(Debug, Clone)]
pub struct Cli {
    /// How it talks.
    pub talk: Talk,
    /// Its name, in the prompt.
    pub name: String,
    /// What it shows as its configuration.
    pub config: String,
    /// Who may sign in.
    pub user: String,
    /// With this password.
    pub password: String,
    /// Or this key, in the form of `authorized_keys`.
    pub key: Option<String>,
    /// The level after the sign-in (Cisco); 15 starts at `#`.
    pub level: u8,
    /// A user below 15 was given `show running-config view full`.
    pub full: bool,
    /// The enable password. `None` is a device without one.
    pub enable: Option<String>,
    /// Asks "Password:" instead of taking one.
    pub questions: bool,
    /// Only has what switches had in 2010.
    pub old: bool,
    /// Shown before the first prompt.
    pub welcome: String,
    /// Hangs up after this many lines of the configuration.
    pub cut: Option<usize>,
    /// Never answers a command.
    pub mute: bool,
    /// Traces only from the address it chooses itself, like IOS 12.2.
    pub plain_trace: bool,
    /// What it answers to ping and traceroute instead of what others do.
    pub strange: Option<String>,
    /// Answers no password as long as a test has this locked.
    pub held: Option<Arc<tokio::sync::Mutex<()>>>,
}

impl Cli {
    /// A Catalyst whose user has every right.
    pub fn cisco() -> Self {
        Self::new(Talk::Cisco, "acc-sw-01", configs::CISCO_IOS)
    }

    /// A FortiGate.
    pub fn fortigate() -> Self {
        Self::new(Talk::Forti, "fw-annex-01", configs::FORTIGATE)
    }

    /// A FortiSwitch.
    pub fn fortiswitch() -> Self {
        Self::new(Talk::Forti, "fsw-01", configs::FORTISWITCH)
    }

    /// An EdgeSwitch.
    pub fn edgeswitch() -> Self {
        Self::new(Talk::EdgeSwitch, "annex-sw-01", configs::EDGESWITCH)
    }

    fn new(talk: Talk, name: &str, config: &str) -> Self {
        Self {
            talk,
            name: name.to_owned(),
            config: config.to_owned(),
            user: "sentinel".to_owned(),
            password: "example-password".to_owned(),
            key: None,
            level: if talk == Talk::Cisco { 15 } else { 1 },
            full: false,
            enable: None,
            questions: false,
            old: false,
            welcome: String::new(),
            cut: None,
            mute: false,
            plain_trace: false,
            strange: None,
            held: None,
        }
    }
}

/// What people and programs did on the device.
#[derive(Debug, Default, Clone)]
pub struct Seen {
    /// Passwords that came, right or wrong.
    pub passwords: usize,
    /// Lines that were typed, without passwords.
    pub typed: Vec<String>,
}

/// A device that is on. It goes off when this is dropped.
#[derive(Debug)]
pub struct ServingSsh {
    /// Where it listens.
    pub addr: SocketAddr,
    /// Can be changed while it is on.
    pub device: Arc<Mutex<Cli>>,
    seen: Arc<Mutex<Seen>>,
    task: JoinHandle<()>,
}

impl ServingSsh {
    /// What was done on it so far.
    pub fn seen(&self) -> Seen {
        self.seen.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

impl Drop for ServingSsh {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// A new identity. An old device only has RSA.
pub fn host_key(old: bool) -> anyhow::Result<PrivateKey> {
    let kind = if old {
        Algorithm::Rsa { hash: None }
    } else {
        Algorithm::Ed25519
    };
    Ok(PrivateKey::random(&mut russh::keys::key::safe_rng(), kind)?)
}

/// Turns a device on, at any free port of this computer.
pub async fn serve_ssh(device: Cli, key: PrivateKey) -> anyhow::Result<ServingSsh> {
    serve_ssh_at(device, key, (Ipv4Addr::LOCALHOST, 0).into()).await
}

/// Turns a device on.
pub async fn serve_ssh_at(device: Cli, key: PrivateKey, at: SocketAddr) -> anyhow::Result<ServingSsh> {
    let listener = TcpListener::bind(at).await?;
    let addr = listener.local_addr()?;
    let config = Arc::new(config(&device, key));
    let device = Arc::new(Mutex::new(device));
    let seen = Arc::new(Mutex::new(Seen::default()));
    let (of, saw) = (device.clone(), seen.clone());
    let task = tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let device = of.lock().unwrap_or_else(PoisonError::into_inner).clone();
            let user = Person::new(device, saw.clone());
            let config = config.clone();
            tokio::spawn(async move {
                if let Ok(running) = russh::server::run_stream(config, stream, user).await {
                    let _ = running.await;
                }
            });
        }
    });
    Ok(ServingSsh {
        addr,
        device,
        seen,
        task,
    })
}

fn config(device: &Cli, key: PrivateKey) -> Config {
    let methods = [if device.questions {
        MethodKind::KeyboardInteractive
    } else {
        MethodKind::Password
    }];
    let mut methods = MethodSet::from(&methods[..]);
    if device.key.is_some() {
        methods.push(MethodKind::PublicKey);
    }
    let mut config = Config::default();
    let id = if device.old {
        "SSH-2.0-Cisco-1.25"
    } else {
        "SSH-2.0-Example"
    };
    config.server_id = SshId::Standard(id.into());
    config.methods = methods;
    config.auth_rejection_time = Duration::from_millis(20);
    config.auth_rejection_time_initial = Some(Duration::ZERO);
    config.keys = vec![key];
    if device.old {
        config.preferred = Preferred {
            kex: Cow::Borrowed(&[kex::DH_G14_SHA1, kex::DH_G1_SHA1]),
            key: Cow::Borrowed(&[Algorithm::Rsa { hash: None }]),
            cipher: Cow::Borrowed(&[cipher::AES_128_CBC, cipher::TRIPLE_DES_CBC, cipher::AES_256_CBC]),
            mac: Cow::Borrowed(&[mac::HMAC_SHA1]),
            ..Preferred::DEFAULT
        };
    }
    config
}

fn reaches(command: &str) -> bool {
    let c = command.strip_prefix("execute ").unwrap_or(command);
    c.starts_with("ping") || c.starts_with("traceroute")
}

/// What it says to ping and traceroute. Everything in 10.20.0.0/16 answers,
/// behind the router 10.20.0.1.
fn reach(talk: Talk, command: &str) -> String {
    let Some(to) = command
        .split(' ')
        .find_map(|w| w.parse::<Ipv4Addr>().ok())
        .filter(|_| !command.contains("-options"))
    else {
        // "execute ping-options ..." says nothing.
        return String::new();
    };
    let there = to.octets()[..2] == [10, 20];
    if command.contains("trace") {
        let head = match talk {
            Talk::Cisco => format!("Type escape sequence to abort.\nTracing the route to {to}\n"),
            Talk::Forti => {
                format!("traceroute to {to} ({to}), 32 hops max, 3 probe packets per hop, 84 byte packets")
            }
            Talk::EdgeSwitch => format!("Traceroute to {to} ,30 hops max 0 byte packets:"),
        };
        let unit = if talk == Talk::Forti { "ms" } else { "msec" };
        let first = format!("  1  10.20.0.1  4 {unit}  1 {unit}  1 {unit}");
        let rest = if there {
            format!("  2  {to}  8 {unit}  *  8 {unit}")
        } else {
            (2..=30).map(|n| format!("  {n}  *  *  *\n")).collect()
        };
        return format!("{head}\n{first}\n{rest}");
    }
    match (talk, there) {
        (Talk::Cisco, true) => format!(
            "Type escape sequence to abort.\nSending 1, 100-byte ICMP Echos to {to}, timeout is 2 seconds:\n!\nSuccess rate is 100 percent (1/1), round-trip min/avg/max = 4/4/4 ms"
        ),
        (Talk::Cisco, false) => format!(
            "Type escape sequence to abort.\nSending 1, 100-byte ICMP Echos to {to}, timeout is 2 seconds:\n.\nSuccess rate is 0 percent (0/1)"
        ),
        (Talk::Forti, true) => format!(
            "PING {to} ({to}): 56 data bytes\n64 bytes from {to}: icmp_seq=0 ttl=64 time=0.3 ms\n\n--- {to} ping statistics ---\n1 packets transmitted, 1 packets received, 0% packet loss"
        ),
        (Talk::Forti, false) => format!(
            "PING {to} ({to}): 56 data bytes\nTimeout ...\n\n--- {to} ping statistics ---\n1 packets transmitted, 0 packets received, 100% packet loss"
        ),
        (Talk::EdgeSwitch, true) => {
            format!("Pinging {to} with 0 bytes of data:\n\nReply From {to}: icmp_seq = 0. time= 5278 usec.")
        }
        (Talk::EdgeSwitch, false) => {
            format!("Pinging {to} with 0 bytes of data:\n\nRequest timed out.")
        }
    }
}

/// Rows of the terminal.
const ROWS: usize = 24;

#[derive(Debug, PartialEq)]
enum At {
    Prompt,
    /// It asked for the enable password.
    Password,
    /// It waits for a key at "--More--".
    More,
}

struct Person {
    device: Cli,
    seen: Arc<Mutex<Seen>>,
    at: At,
    line: Vec<u8>,
    privileged: bool,
    paging: bool,
    /// What is still to be shown.
    rest: Vec<String>,
}

impl Person {
    fn new(device: Cli, seen: Arc<Mutex<Seen>>) -> Self {
        let privileged = device.talk == Talk::Forti || device.level == 15;
        Self {
            device,
            seen,
            at: At::Prompt,
            line: Vec::new(),
            privileged,
            paging: true,
            rest: Vec::new(),
        }
    }

    fn note(&self, what: impl FnOnce(&mut Seen)) {
        what(&mut self.seen.lock().unwrap_or_else(PoisonError::into_inner));
    }

    async fn password(&self, user: &str, password: &str) -> Auth {
        self.note(|s| s.passwords += 1);
        if let Some(held) = &self.device.held {
            drop(held.lock().await);
        }
        if user == self.device.user && password == self.device.password {
            Auth::Accept
        } else {
            Auth::reject()
        }
    }

    fn prompt(&self) -> String {
        let (name, sign) = (&self.device.name, if self.privileged { '#' } else { '>' });
        match self.device.talk {
            Talk::Cisco => format!("{name}{sign}"),
            Talk::Forti => format!("{name} {sign} "),
            Talk::EdgeSwitch => format!("({name}) {sign}"),
        }
    }

    /// The next page, and the prompt after the last one.
    fn page(&mut self) -> String {
        let n = if self.paging { ROWS - 1 } else { usize::MAX };
        let rest = self.rest.split_off(n.min(self.rest.len()));
        let mut out = std::mem::replace(&mut self.rest, rest)
            .iter()
            .fold(String::new(), |s, l| s + l + "\r\n");
        if self.rest.is_empty() {
            self.at = At::Prompt;
            out += &self.prompt();
        } else {
            self.at = At::More;
            out += match self.device.talk {
                Talk::Cisco => " --More-- ",
                Talk::Forti => "--More-- ",
                Talk::EdgeSwitch => "--More-- or (q)uit",
            };
        }
        out
    }

    /// Wipes "--More--", each in the way of its maker.
    fn wiped(&self) -> &'static str {
        match self.device.talk {
            Talk::Cisco => {
                "\x08\x08\x08\x08\x08\x08\x08\x08\x08\x08          \x08\x08\x08\x08\x08\x08\x08\x08\x08\x08"
            }
            Talk::Forti => "\r         \r",
            Talk::EdgeSwitch => "\r                  \r",
        }
    }

    fn show(&mut self, text: &str) -> String {
        self.rest = text.lines().map(ToOwned::to_owned).collect();
        self.page()
    }

    /// What it says to a command; `None` hangs up.
    fn answer(&mut self, command: &str) -> Option<String> {
        let talk = self.device.talk;
        Some(match (talk, command) {
            (_, "") => self.prompt(),
            (_, "exit") => return None,
            (Talk::Cisco | Talk::EdgeSwitch, "enable") if !self.privileged => match &self.device.enable {
                None if talk == Talk::Cisco => format!("% Error in authentication.\r\n\r\n{}", self.prompt()),
                _ => {
                    self.at = At::Password;
                    "Password:".to_owned()
                }
            },
            (Talk::Cisco, "terminal length 0") => {
                self.paging = false;
                self.prompt()
            }
            (Talk::EdgeSwitch, "terminal length 0") if self.privileged => {
                self.paging = false;
                format!("\r\n{}", self.prompt())
            }
            (Talk::Cisco, "show privilege") => {
                let level = if self.privileged { 15 } else { self.device.level };
                self.show(&format!("Current privilege level is {level}"))
            }
            (Talk::Cisco | Talk::EdgeSwitch, "show running-config") if self.privileged => self.config(),
            (Talk::Cisco, "show running-config view full") if self.privileged || self.device.full => {
                self.config()
            }
            (Talk::Forti, "show") => self.config(),
            (_, c) if reaches(c) => {
                let from = c.contains(" source ");
                if from && c.starts_with("trace") && self.device.plain_trace {
                    return Some(self.show("                ^\n% Invalid input detected at '^' marker.\n"));
                }
                let text = match &self.device.strange {
                    Some(strange) => strange.clone(),
                    None => reach(talk, c),
                };
                self.show(&text)
            }
            (Talk::Forti, _) => self.show("Unknown action 0\n\nCommand fail. Return code -1"),
            _ => self.show("                ^\n% Invalid input detected at '^' marker.\n"),
        })
    }

    fn config(&mut self) -> String {
        let text = self.device.config.clone();
        match self.device.cut {
            Some(n) => {
                self.paging = false;
                self.rest = text.lines().take(n).map(ToOwned::to_owned).collect();
                self.page().trim_end_matches(self.prompt().as_str()).to_owned()
            }
            None => self.show(&text),
        }
    }

    fn enabled(&mut self, password: &str) -> String {
        self.at = At::Prompt;
        self.privileged = self.device.enable.as_deref().unwrap_or_default() == password;
        let wrong = if self.privileged {
            ""
        } else {
            "% Access denied\r\n"
        };
        format!("\r\n{wrong}{}", self.prompt())
    }
}

impl Handler for Person {
    type Error = russh::Error;

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        Ok(self.password(user, password).await)
    }

    async fn auth_publickey(&mut self, user: &str, key: VerifiedPublicKey<'_>) -> Result<Auth, Self::Error> {
        let mine = self
            .device
            .key
            .as_deref()
            .and_then(|k| PublicKey::from_openssh(k).ok());
        let fits = mine.is_some_and(|k| k.key_data() == key.public_key.key_data());
        Ok(if fits && user == self.device.user {
            Auth::Accept
        } else {
            Auth::reject()
        })
    }

    async fn auth_keyboard_interactive<'a>(
        &'a mut self,
        user: &str,
        _submethods: &str,
        response: Option<Response<'a>>,
    ) -> Result<Auth, Self::Error> {
        let Some(mut response) = response else {
            return Ok(Auth::Partial {
                name: "".into(),
                instructions: "".into(),
                prompts: Cow::Borrowed(&[(Cow::Borrowed("Password: "), false)]),
            });
        };
        let said = response
            .next()
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .unwrap_or_default();
        Ok(self.password(user, &said).await)
    }

    async fn channel_open_session(
        &mut self,
        _channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        Ok(())
    }

    async fn shell_request(&mut self, channel: ChannelId, session: &mut Session) -> Result<(), Self::Error> {
        session.channel_success(channel)?;
        let hello = format!(
            "\r\n{}{}",
            self.device.welcome.replace('\n', "\r\n"),
            self.prompt()
        );
        session.data(channel, hello.into_bytes())
    }

    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        for &b in data {
            if self.at == At::More {
                let out = self.wiped().to_owned() + &self.page();
                session.data(channel, out.into_bytes())?;
                continue;
            }
            if b != b'\n' && b != b'\r' {
                // Ctrl-C and the like: nothing takes long here.
                if b >= b' ' {
                    self.line.push(b);
                }
                continue;
            }
            let line = String::from_utf8_lossy(&std::mem::take(&mut self.line)).into_owned();
            if self.at == At::Password {
                let out = self.enabled(&line);
                session.data(channel, out.into_bytes())?;
                continue;
            }
            if !line.is_empty() {
                self.note(|s| s.typed.push(line.clone()));
                if self.device.mute {
                    continue;
                }
            }
            let said = self.answer(line.trim());
            let ends = said.is_none() || (self.device.cut.is_some() && line.starts_with("show run"));
            session.data(
                channel,
                format!("{line}\r\n{}", said.unwrap_or_default()).into_bytes(),
            )?;
            if ends {
                session.close(channel)?;
            }
        }
        Ok(())
    }
}
