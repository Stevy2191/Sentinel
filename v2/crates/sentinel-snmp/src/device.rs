//! One device, for the length of one poll.

use std::collections::{BTreeMap, HashMap};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use async_snmp::transport::UdpHandle;
use async_snmp::{
    Client, CommandContext, EngineCache, Error, ErrorStatus, Oid, Retry, RunningUdpEndpoint, UdpEndpoint,
    WalkAbortReason, WalkMethod, WalkOptions,
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::login::Version;
use crate::{Login, SYSTEM, SnmpError, Value};

/// Room for a few answers of one device, the longest there are.
const RECEIVE_BUFFER: usize = 256 << 10;

/// Where to look for anything at all: from the very first name on, and in
/// the two places where nearly everything is, for a device that does not know
/// what to do with the first.
const ANYWHERE: [(&[u32], &[u32]); 3] = [
    (&[1], &[1, 0]),
    (&[1, 3, 6, 1, 2, 1], &[1, 3, 6, 1, 2, 1]),
    (&[1, 3, 6, 1, 4, 1], &[1, 3, 6, 1, 4, 1]),
];

/// `hrSystemUptime.0`.
const HR_UPTIME: [u32; 10] = [1, 3, 6, 1, 2, 1, 25, 1, 1, 0];

/// What one device may cost.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// How long to wait for one answer.
    pub timeout: Duration,
    /// How often to ask again after silence.
    pub retries: u32,
    /// How long the whole poll may take.
    pub deadline: Duration,
    /// Values asked for in one message.
    pub per_get: usize,
    /// Values a device may send at once while a table is read.
    pub per_walk: u32,
    /// Values taken from the device in the whole poll.
    pub values: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(2),
            retries: 1,
            deadline: Duration::from_secs(30),
            per_get: 20,
            per_walk: 25,
            values: 100_000,
        }
    }
}

impl Limits {
    /// For a try that someone waits for.
    pub fn quick() -> Self {
        Self {
            deadline: Duration::from_secs(10),
            ..Self::default()
        }
    }
}

/// The SNMP side of Sentinel. Cheap to clone; nothing is opened before a device
/// is read.
///
/// Every poll has a socket, and so a source port, of its own. With one that
/// stays, a firewall that sent it the wrong way during an outage goes on doing
/// so for as long as polls keep that session alive: the device is back and
/// still does not answer.
#[derive(Clone, Default)]
pub struct Snmp(Arc<Shared>);

#[derive(Default)]
struct Shared {
    engines: Arc<EngineCache>,
    /// Devices being read. One poll at a time each.
    busy: Mutex<HashMap<SocketAddr, Arc<Semaphore>>>,
}

impl std::fmt::Debug for Snmp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Snmp")
    }
}

/// A new socket for one device.
async fn socket(to: SocketAddr) -> Result<RunningUdpEndpoint, SnmpError> {
    UdpEndpoint::builder()
        .bind(if to.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" })
        .recv_buffer_size(RECEIVE_BUFFER)
        .spawn()
        .await
        .map_err(|e| SnmpError::Setup(e.to_string()))
}

impl Snmp {
    /// A turn with the device.
    async fn turn(&self, addr: SocketAddr, wait: Duration) -> Result<OwnedSemaphorePermit, SnmpError> {
        let slot = {
            let mut busy = self.0.busy.lock().unwrap_or_else(PoisonError::into_inner);
            // Nobody holds or waits for those only the map knows.
            busy.retain(|_, s| Arc::strong_count(s) > 1);
            busy.entry(addr)
                .or_insert_with(|| Arc::new(Semaphore::new(1)))
                .clone()
        };
        match tokio::time::timeout(wait, slot.acquire_owned()).await {
            Ok(Ok(permit)) => Ok(permit),
            _ => Err(SnmpError::OutOfTime),
        }
    }

    /// Starts a poll: waits until no other one reads this device (at most
    /// as long as a poll may take), then starts the clock. Nothing is sent
    /// yet.
    pub async fn device(&self, addr: SocketAddr, login: &Login, limits: Limits) -> Result<Device, SnmpError> {
        let turn = self.turn(addr, limits.deadline).await?;
        let socket = socket(addr).await?;
        let mut device = Device {
            snmp: self.clone(),
            client: self.client(&socket, addr, login, &limits, None).await?,
            socket,
            addr,
            login: login.clone(),
            limits,
            until: Instant::now() + limits.deadline,
            left: limits.values,
            _turn: turn,
        };
        device.limits.per_get = limits.per_get.max(1);
        Ok(device)
    }

    async fn client(
        &self,
        socket: &RunningUdpEndpoint,
        addr: SocketAddr,
        login: &Login,
        limits: &Limits,
        context: Option<String>,
    ) -> Result<Client<UdpHandle>, SnmpError> {
        let setup = |e: String| SnmpError::Setup(e);
        let retry = Retry::fixed(limits.retries, Duration::ZERO).map_err(|e| setup(e.to_string()))?;
        let mut b = Client::builder(addr, login.wire.clone())
            .request_timeout(limits.timeout)
            .retry(retry)
            .engine_cache(self.0.engines.clone());
        if let Some(name) = context {
            b = b.command_context(CommandContext::authoritative(name));
        }
        b.build_with(socket).await.map_err(|e| setup(e.to_string()))
    }

    /// Tries a sign-in: reads the device's name and description. Says as
    /// exactly as a device lets on what is wrong, for people who set one up.
    pub async fn hello(&self, addr: SocketAddr, login: &Login, limits: Limits) -> Result<Hello, SnmpError> {
        let mut device = self.device(addr, login, limits).await?;
        match device.hello().await {
            // SNMPv3 devices ignore what they cannot decrypt. Whether this
            // one is there at all shows when it turns down a user that
            // does not exist.
            Err(SnmpError::NoAnswer { v3: true }) if device.speaks_v3().await => Err(SnmpError::WrongPrivacy),
            other => other,
        }
    }
}

/// Who a device says it is.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Hello {
    /// How long the answer took.
    pub time: Duration,
    /// Its name (sysName).
    pub name: Option<String>,
    /// What it is, in its maker's words (sysDescr).
    pub description: Option<String>,
    /// What it is, as a number of the maker's (sysObjectID).
    pub object_id: Option<Oid>,
    /// How long it has been up, in hundredths of a second (sysUpTime).
    pub uptime: Option<u32>,
    /// The same of the device and not of its SNMP agent (hrSystemUptime);
    /// many have only the other.
    pub system_uptime: Option<u32>,
}

/// The values below one name.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Walk {
    /// In the device's order.
    pub values: Vec<(Oid, Value)>,
    /// There were no more. Otherwise something may be missing, because the
    /// device went in circles or there was too much: what is not here must
    /// not be taken for gone.
    pub complete: bool,
}

/// A table: column number to value, for each row by its index.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Table {
    /// The rows.
    pub rows: BTreeMap<Vec<u32>, BTreeMap<u32, Value>>,
    /// See [`Walk::complete`].
    pub complete: bool,
}

/// A device being read. Holds the device's only turn, so drop it when done.
pub struct Device {
    snmp: Snmp,
    client: Client<UdpHandle>,
    /// Closes with the device.
    socket: RunningUdpEndpoint,
    addr: SocketAddr,
    login: Login,
    limits: Limits,
    until: Instant,
    left: usize,
    _turn: OwnedSemaphorePermit,
}

impl Device {
    fn v3(&self) -> bool {
        self.login.version == Version::V3
    }

    fn error(&self, e: &Error) -> SnmpError {
        SnmpError::from_wire(e, self.v3())
    }

    /// For a device that did not even say who it is: [`SnmpError::NoData`]
    /// when it has nothing else either. One that only hides who it is, or
    /// that cannot say, is fine.
    pub async fn has_data(&mut self) -> Result<(), SnmpError> {
        for (below, after) in ANYWHERE {
            let (below, after) = (Oid::from_slice(below), Oid::from_slice(after));
            // No time to go on: one answer is enough. Not every device ends
            // properly where it has nothing, so only a value counts.
            match self.walk_on(&below, Some(&after), Instant::now()).await {
                Ok((walk, _)) if walk.values.is_empty() => {}
                Ok(_) => return Ok(()),
                Err(e) if e.answered() => return Ok(()),
                Err(e) => return Err(e),
            }
        }
        Err(SnmpError::NoData)
    }

    /// Asks the device who it is. An error when it has nothing to read at
    /// all.
    pub async fn hello(&mut self) -> Result<Hello, SnmpError> {
        let started = Instant::now();
        let oid = |n: u32| Oid::from_slice(&SYSTEM).child(n).child(0);
        let system = Oid::from_slice(&HR_UPTIME);
        let got = self
            .get(&[oid(5), oid(1), oid(2), oid(3), system.clone()])
            .await?;
        let time = started.elapsed();
        if got.is_empty() {
            self.has_data().await?;
        }
        let text = |n| got.get(&oid(n)).and_then(Value::text).filter(|s| !s.is_empty());
        let ticks = |o: &Oid| match got.get(o) {
            Some(Value::Ticks(t)) => Some(*t),
            _ => None,
        };
        Ok(Hello {
            time,
            name: text(5),
            description: text(1),
            object_id: match got.get(&oid(2)) {
                Some(Value::Oid(o)) => Some(o.clone()),
                _ => None,
            },
            uptime: ticks(&oid(3)),
            system_uptime: ticks(&system),
        })
    }

    /// Reads single values. What the device does not have is not in the
    /// answer. An error means that it refused some and had none of the others.
    ///
    /// Some devices refuse a whole message over one value they do not like,
    /// or over too many. The values are then asked for one at a time. Silence
    /// is never tried again that way: a dead device would cost its timeout
    /// for every value.
    pub async fn get(&mut self, oids: &[Oid]) -> Result<BTreeMap<Oid, Value>, SnmpError> {
        let mut out = BTreeMap::new();
        let mut refused = None;
        let mut got_some = false;
        for some in oids.chunks(self.limits.per_get) {
            match self.ask(some).await? {
                Ok(values) => {
                    got_some |= !values.is_empty();
                    out.extend(values);
                }
                Err(why) if some.len() == 1 => refused = refused.or(why),
                Err(_) => {
                    for one in some {
                        match self.ask(std::slice::from_ref(one)).await? {
                            Ok(values) => {
                                got_some |= !values.is_empty();
                                out.extend(values);
                            }
                            Err(why) => refused = refused.or(why),
                        }
                    }
                }
            }
        }
        match refused {
            Some(why) if !got_some => Err(why),
            _ => Ok(out),
        }
    }

    /// One message. The inner error is a refusal that asking for less may
    /// get around; `None` when the device means that it has no such value,
    /// as SNMPv1 says it.
    #[allow(clippy::type_complexity)]
    async fn ask(&mut self, oids: &[Oid]) -> Result<Result<Vec<(Oid, Value)>, Option<SnmpError>>, SnmpError> {
        let answer = tokio::time::timeout_at(self.until.into(), self.client.get_many(oids))
            .await
            .map_err(|_| SnmpError::OutOfTime)?;
        let answer = match answer {
            Ok(a) => a,
            Err(e) => {
                let why = self.error(&e);
                return match e.exchange_source() {
                    Error::Snmp {
                        status: ErrorStatus::NoSuchName,
                        ..
                    } if self.login.version == Version::V1 => Ok(Err(None)),
                    Error::Snmp { .. } if !matches!(why, SnmpError::NotAllowed) => Ok(Err(Some(why))),
                    Error::ResponseShape { .. } => Ok(Err(Some(why))),
                    _ => Err(why),
                };
            }
        };
        self.left = self
            .left
            .checked_sub(answer.varbinds.len())
            .ok_or_else(|| SnmpError::Garbled("too many values".to_owned()))?;
        Ok(Ok(answer
            .varbinds
            .into_iter()
            .filter_map(|v| Some((v.oid, Value::from_wire(v.value)?)))
            .collect()))
    }

    /// Reads everything below a name.
    pub async fn walk(&mut self, below: &Oid) -> Result<Walk, SnmpError> {
        let bulk = self.login.version != Version::V1;
        match self.walk_by(below, bulk).await {
            // Some devices refuse to send many at once and are fine with
            // one after the other.
            Err((SnmpError::Refused(_) | SnmpError::Garbled(_), true)) if bulk => {
                self.walk_by(below, false).await.map_err(|(e, _)| e)
            }
            other => other.map_err(|(e, _)| e),
        }
    }

    /// The error comes with whether nothing had been read.
    async fn walk_by(&mut self, below: &Oid, bulk: bool) -> Result<Walk, (SnmpError, bool)> {
        let options = WalkOptions {
            method: if bulk {
                WalkMethod::GetBulk
            } else {
                WalkMethod::GetNext
            },
            max_repetitions: self.limits.per_walk.max(1),
            result_limit: Some(self.left),
            ..WalkOptions::default()
        };
        if self.left == 0 {
            return Ok(Walk::default());
        }
        let mut stream = self
            .client
            .walk_with(below.clone(), options)
            .map_err(|e| (self.error(&e), true))?;
        let mut out = Walk::default();
        let mut taken = 0;
        let end = loop {
            match tokio::time::timeout_at(self.until.into(), stream.next()).await {
                Err(_) => break Err(SnmpError::OutOfTime),
                Ok(None) => break Ok(true),
                Ok(Some(Ok(v))) => {
                    taken += 1;
                    if let Some(value) = Value::from_wire(v.value) {
                        out.values.push((v.oid, value));
                    }
                }
                Ok(Some(Err(e))) => match e.exchange_source() {
                    Error::WalkAborted { reason, .. } if *reason != WalkAbortReason::NoProgress => {
                        tracing::debug!(device = %self.addr, %below, %reason, "a table was read in part");
                        break Ok(false);
                    }
                    // How SNMPv1 says that there is no more.
                    Error::Snmp {
                        status: ErrorStatus::NoSuchName,
                        ..
                    } if self.login.version == Version::V1 => break Ok(true),
                    _ => break Err(self.error(&e)),
                },
            }
        };
        self.left = self.left.saturating_sub(taken);
        match end {
            Ok(complete) => Ok(Walk { complete, ..out }),
            Err(e) => Err((e, taken == 0)),
        }
    }

    /// Reads on below a name, after `after`, until `until`. For tables that
    /// are too long for one go: the device is free for others in between.
    pub async fn walk_on(
        &mut self,
        below: &Oid,
        after: Option<&Oid>,
        until: Instant,
    ) -> Result<(Walk, Option<Oid>), SnmpError> {
        let mut out = Walk::default();
        let mut last = after.unwrap_or(below).clone();
        let mut bulk = self.login.version != Version::V1;
        loop {
            if self.left == 0 {
                return Ok((out, None));
            }
            let ask = std::slice::from_ref(&last);
            let answer = async {
                if bulk {
                    let max = self.limits.per_walk.max(1);
                    self.client.get_bulk(ask, 0, max).await.map(|a| a.varbinds)
                } else {
                    self.client.get_next_many(ask).await.map(|a| a.varbinds)
                }
            };
            let got = match tokio::time::timeout_at(self.until.into(), answer).await {
                Err(_) => return Err(SnmpError::OutOfTime),
                Ok(Ok(got)) => got,
                Ok(Err(e)) => match (e.exchange_source(), self.error(&e)) {
                    // How SNMPv1 says that there is no more.
                    (
                        Error::Snmp {
                            status: ErrorStatus::NoSuchName,
                            ..
                        },
                        _,
                    ) if self.login.version == Version::V1 => {
                        out.complete = true;
                        return Ok((out, None));
                    }
                    (_, SnmpError::Refused(_) | SnmpError::Garbled(_)) if bulk => {
                        bulk = false;
                        continue;
                    }
                    (_, why) => return Err(why),
                },
            };
            // Nothing at all, or in circles: what is missing is not gone.
            if got.is_empty() {
                return Ok((out, None));
            }
            for v in got {
                if matches!(v.value, async_snmp::Value::EndOfMibView) || !v.oid.starts_with(below) {
                    out.complete = true;
                    return Ok((out, None));
                }
                if v.oid <= last {
                    return Ok((out, None));
                }
                self.left = self.left.saturating_sub(1);
                last = v.oid.clone();
                if let Some(value) = Value::from_wire(v.value) {
                    out.values.push((v.oid, value));
                }
            }
            if Instant::now() >= until {
                return Ok((out, Some(last)));
            }
        }
    }

    /// Where it is and how to sign in, to ask it again later.
    pub fn again(&self) -> (SocketAddr, Login) {
        (self.addr, self.login.clone())
    }

    /// Reads some columns of a table. `entry` is the name of its row
    /// (`ifEntry`, `1.3.6.1.2.1.2.2.1`), below which the columns are.
    pub async fn table(&mut self, entry: &Oid, columns: &[u32]) -> Result<Table, SnmpError> {
        let mut table = Table {
            complete: true,
            ..Table::default()
        };
        for column in columns {
            let name = entry.child(*column);
            let walk = self.walk(&name).await?;
            table.complete &= walk.complete;
            for (oid, value) in walk.values {
                if let Some(index) = oid.strip_prefix(&name) {
                    table
                        .rows
                        .entry(index.arcs().to_vec())
                        .or_default()
                        .insert(*column, value);
                }
            }
        }
        Ok(table)
    }

    /// From here on asks about one VLAN, or about the device again with
    /// `None`. Cisco switches keep a MAC address table for each VLAN: SNMPv3
    /// reaches it with a context, older versions with `community@vlan`.
    pub async fn in_vlan(&mut self, vlan: Option<u16>) -> Result<(), SnmpError> {
        let (login, context) = match vlan {
            None => (None, None),
            Some(v) => match self.login.community_in(v) {
                Some(login) => (Some(login), None),
                None => (None, Some(format!("vlan-{v}"))),
            },
        };
        self.client = self
            .snmp
            .client(
                &self.socket,
                self.addr,
                login.as_ref().unwrap_or(&self.login),
                &self.limits,
                context,
            )
            .await?;
        Ok(())
    }

    /// Whether the device answers SNMPv3 to anyone, if only with a no.
    async fn speaks_v3(&self) -> bool {
        let limits = Limits {
            retries: 0,
            ..self.limits
        };
        let nobody = Login::nobody();
        let client = self.snmp.client(&self.socket, self.addr, &nobody, &limits, None);
        let Ok(client) = client.await else {
            return false;
        };
        let name = Oid::from_slice(&SYSTEM).child(5).child(0);
        match tokio::time::timeout_at(self.until.into(), client.get(&name)).await {
            Ok(Ok(_)) => true,
            Ok(Err(e)) => self.error(&e).answered(),
            Err(_) => false,
        }
    }
}
