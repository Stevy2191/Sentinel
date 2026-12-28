//! Answers SNMP for a device on a UDP socket: v1 and v2c with its quirks, and
//! v3 through the library's agent when it has users.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context as _;
use async_snmp::handler::{BoxFuture, GetNextResult, GetResult, HandlerResult, MibHandler, RequestContext};
use async_snmp::message::{CommunityMessage, CommunityPdu};
use async_snmp::pdu::{Pdu, PduBody, PduType};
use async_snmp::{
    AuthProtocol, AuthoritativeEngine, CommandProcessor, CommunityVersion, EndpointId, ErrorStatus,
    LocalEngine, Oid, PersistedAuthoritativeEngine, PrivProtocol, ProcessingLimits, ReceivedMessageInfo,
    ReceivedPacket, UsmConfig, UsmSecurityContext, UsmUserEntry, Value, VarBind, Version,
};
use bytes::Bytes;
use tokio::net::UdpSocket;

use crate::device::Device;

/// An SNMPv3 user of a simulated device.
#[derive(Debug, Clone)]
pub struct User {
    /// Name.
    pub name: String,
    /// Authentication protocol and password.
    pub auth: (AuthProtocol, String),
    /// Privacy protocol and password.
    pub privacy: Option<(PrivProtocol, String)>,
}

/// Who may ask a device.
#[derive(Debug, Clone, Default)]
pub struct Access {
    /// Communities for v1 and v2c. `name@10` reads context `vlan-10`.
    pub communities: Vec<String>,
    /// SNMPv3 users.
    pub users: Vec<User>,
    /// How often the SNMPv3 engine started (0 counts as 1).
    pub engine_boots: u32,
}

impl Access {
    /// Only this community.
    pub fn community(name: &str) -> Self {
        Self {
            communities: vec![name.to_owned()],
            ..Self::default()
        }
    }
}

/// A device that is being served; it stops when this is dropped.
#[derive(Debug)]
pub struct Serving {
    /// Where it answers.
    pub addr: SocketAddr,
    /// The device, to change it while it runs.
    pub device: Device,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Serving {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Largest answer, as devices on Ethernet have it.
const REPLY_LIMIT: usize = 1472;

/// Serves a device on `addr` (port 0: any free port).
pub async fn serve(addr: SocketAddr, device: Device, access: Access) -> anyhow::Result<Serving> {
    let socket = Arc::new(
        UdpSocket::bind(addr)
            .await
            .with_context(|| format!("binding {addr}"))?,
    );
    let addr = socket.local_addr()?;
    let v3 = if access.users.is_empty() {
        None
    } else {
        Some(processor(&device, &access, addr)?)
    };
    let served = device.clone();
    let task = tokio::spawn(async move {
        let limits = async_snmp::ReceiveLimits::udp(REPLY_LIMIT)
            .ok()
            .and_then(|r| ProcessingLimits::new(r, REPLY_LIMIT).ok());
        let v3 = v3.zip(limits).map(|(p, l)| {
            let endpoint = p.endpoint(EndpointId::new(), l);
            Arc::new((p, endpoint))
        });
        let mut buffer = vec![0; 65_535];
        loop {
            let Ok((len, peer)) = socket.recv_from(&mut buffer).await else {
                // An ICMP error for an earlier answer: not ours to stop for.
                continue;
            };
            let data = Bytes::copy_from_slice(&buffer[..len]);
            let Some(delay) = served.request() else { continue };
            let (socket, device, access) = (socket.clone(), served.clone(), access.clone());
            if let Some(v3) = v3.clone().filter(|_| is_v3(&data)) {
                tokio::spawn(async move {
                    tokio::time::sleep(delay).await;
                    let info = ReceivedMessageInfo::udp(
                        v3.1.endpoint_id(),
                        addr,
                        peer,
                        None,
                        tokio::time::Instant::now(),
                        data.len(),
                    );
                    if let Ok(Some(r)) = v3.1.process(ReceivedPacket::new(data, info)).await {
                        let _ = socket.send_to(&r.bytes, peer).await;
                    }
                });
            } else if delay.is_zero() {
                if let Some(reply) = answer(&device, &access, data) {
                    let _ = socket.send_to(&reply, peer).await;
                }
            } else {
                tokio::spawn(async move {
                    tokio::time::sleep(delay).await;
                    if let Some(reply) = answer(&device, &access, data) {
                        let _ = socket.send_to(&reply, peer).await;
                    }
                });
            }
        }
    });
    Ok(Serving { addr, device, task })
}

/// `SEQUENCE { INTEGER 3, ...`: the length has one to three octets.
fn is_v3(data: &[u8]) -> bool {
    let skip = match data.get(1) {
        Some(n) if *n < 0x80 => 2,
        Some(n) => 2 + usize::from(n & 0x7f),
        None => return false,
    };
    data.get(skip..skip + 3) == Some(&[2, 1, 3])
}

fn processor(device: &Device, access: &Access, addr: SocketAddr) -> anyhow::Result<CommandProcessor> {
    // One engine per address, the same after a restart.
    let mut id = vec![0x80, 0, 0x7a, 0x69, 4];
    id.extend_from_slice(addr.to_string().as_bytes());
    let boots = access.engine_boots.max(1);
    let keep = |_: &PersistedAuthoritativeEngine| Ok::<(), std::io::Error>(());
    let engine = if boots == 1 {
        AuthoritativeEngine::install(id.clone(), keep)?
    } else {
        AuthoritativeEngine::restart(PersistedAuthoritativeEngine::new(id.clone(), boots - 1)?, keep)?
    };
    let mut users = Vec::new();
    for u in &access.users {
        let config = UsmConfig::new(u.name.clone());
        let config = match &u.privacy {
            Some((p, secret)) => config.auth_priv(u.auth.0, &u.auth.1, *p, secret)?,
            None => config.auth(u.auth.0, &u.auth.1)?,
        };
        users.push(UsmUserEntry::localized(
            u.name.clone(),
            config.provision_localized_keys(id.clone())?,
        ));
    }
    let mut builder = CommandProcessor::builder()
        .local_engine(LocalEngine::new(engine)?)
        .security_context(UsmSecurityContext::new(users)?)
        .allow_all_access()
        .without_builtin_handlers()
        .request_deadline(Some(Duration::from_secs(10)));
    for vlan in device.context_names() {
        builder = builder.command_context(vlan);
    }
    // Everything a device has, LLDP's old tree included, is below ISO.
    builder = builder.read_handler(Oid::from_slice(&[1]), Arc::new(Reader(device.clone())));
    Ok(builder.build()?)
}

struct Reader(Device);

impl MibHandler for Reader {
    fn get<'a>(&'a self, ctx: &'a RequestContext, oid: &'a Oid) -> BoxFuture<'a, HandlerResult<GetResult>> {
        Box::pin(async move {
            let context = String::from_utf8_lossy(ctx.context_name());
            Ok(match self.0.get(&context, oid) {
                Some(v) => GetResult::Value(v),
                None if self.0.has_object(&context, oid) => GetResult::NoSuchInstance,
                None => GetResult::NoSuchObject,
            })
        })
    }

    fn get_next<'a>(
        &'a self,
        ctx: &'a RequestContext,
        prefix: &'a Oid,
        after: &'a Oid,
        before: Option<&'a Oid>,
    ) -> BoxFuture<'a, HandlerResult<GetNextResult>> {
        Box::pin(async move {
            let context = String::from_utf8_lossy(ctx.context_name());
            let from = if after.starts_with(prefix) || after > prefix {
                after
            } else {
                prefix
            };
            Ok(match self.0.next(&context, from) {
                Some((oid, v)) if oid.starts_with(prefix) && before.is_none_or(|b| &oid < b) => {
                    GetNextResult::Value(VarBind::new(oid, v))
                }
                _ => GetNextResult::EndOfMibView,
            })
        })
    }
}

/// The answer to a v1 or v2c request, or `None` to stay silent (a wrong
/// community gets no answer, as with real devices).
pub fn answer(device: &Device, access: &Access, data: Bytes) -> Option<Bytes> {
    let message = CommunityMessage::decode(data, async_snmp::DecodeConfig::default())
        .ok()?
        .value;
    let (version, community, pdu) = message.into_parts();
    let CommunityPdu::Standard(pdu) = pdu else {
        return None;
    };
    let name = String::from_utf8_lossy(community.as_bytes()).into_owned();
    let (name, context) = match name.split_once('@') {
        Some((n, vlan)) => (n.to_owned(), format!("vlan-{vlan}")),
        None => (name, String::new()),
    };
    if !access.communities.contains(&name) {
        return None;
    }
    let quirks = device.quirks_now();
    let v1 = version == Version::V1;
    if quirks.only_v1 && !v1 || quirks.deaf_to.contains(&context) {
        return None;
    }
    let kind = pdu.pdu_type();
    let (id, body, asked) = pdu.into_raw_parts();
    let reply = |status: ErrorStatus, index: usize, binds: Vec<VarBind>| {
        let body = PduBody::Standard {
            pdu_type: async_snmp::StandardPduType::Response,
            error_status: status.as_i32(),
            error_index: i32::try_from(index).unwrap_or(0),
        };
        CommunityMessage::new(
            if v1 {
                CommunityVersion::V1
            } else {
                CommunityVersion::V2c
            },
            community.clone(),
            Pdu::from_raw_parts(id, body, binds),
        )
        .and_then(|m| m.encode())
        .ok()
    };
    let refused = |status, index| reply(status, index, asked.clone());
    if quirks.max_values.is_some_and(|n| asked.len() > n) {
        return reply(ErrorStatus::TooBig, 0, if v1 { asked } else { Vec::new() });
    }
    let touched = |oid: &Oid| {
        quirks
            .refuse
            .iter()
            .find(|(p, _)| oid.starts_with(p))
            .map(|r| r.1)
    };
    let mut out = Vec::new();
    match (kind, body) {
        (PduType::GetRequest, _) => {
            for (i, v) in asked.iter().enumerate() {
                if let Some(status) = touched(&v.oid) {
                    return refused(status, i + 1);
                }
                let value = match device.get(&context, &v.oid) {
                    Some(Value::Counter64(_)) | None if v1 => return refused(ErrorStatus::NoSuchName, i + 1),
                    Some(value) => value,
                    None if device.has_object(&context, &v.oid) => Value::NoSuchInstance,
                    None => Value::NoSuchObject,
                };
                out.push(VarBind::new(v.oid.clone(), value));
            }
        }
        (PduType::GetNextRequest, _) => {
            for (i, v) in asked.iter().enumerate() {
                match following(device, &context, &v.oid, v1) {
                    Some((oid, _)) if touched(&oid).is_some() => {
                        return refused(touched(&oid)?, i + 1);
                    }
                    Some((oid, value)) => out.push(VarBind::new(oid, value)),
                    None if v1 => return refused(ErrorStatus::NoSuchName, i + 1),
                    None => out.push(VarBind::new(v.oid.clone(), Value::EndOfMibView)),
                }
            }
        }
        (
            PduType::GetBulkRequest,
            PduBody::GetBulk {
                non_repeaters,
                max_repetitions,
            },
        ) if !v1 => {
            let once = usize::try_from(non_repeaters).unwrap_or(0).min(asked.len());
            let mut at: Vec<Oid> = asked.iter().map(|v| v.oid.clone()).collect();
            let mut size = 60 + community.as_bytes().len();
            'fill: for round in 0..max_repetitions.max(1) {
                let from = if round == 0 { 0 } else { once };
                if round > 0 && max_repetitions == 0 || from >= at.len() {
                    break;
                }
                let mut ended = true;
                for oid in at.iter_mut().skip(from) {
                    let bind = match following(device, &context, oid, false) {
                        Some((next, _)) if touched(&next).is_some() => {
                            return refused(touched(&next)?, 1);
                        }
                        Some((next, value)) => {
                            ended = false;
                            VarBind::new(next, value)
                        }
                        None => VarBind::new(oid.clone(), Value::EndOfMibView),
                    };
                    // Roughly what it takes on the wire; stop before the limit.
                    size += 16 + bind.oid.len() * 2 + bind.value.as_bytes().map_or(9, <[u8]>::len);
                    if size > REPLY_LIMIT && !out.is_empty() {
                        break 'fill;
                    }
                    *oid = bind.oid.clone();
                    out.push(bind);
                }
                if ended {
                    break;
                }
            }
        }
        // Nothing here can be written.
        (PduType::SetRequest, _) => return refused(ErrorStatus::NotWritable, 1),
        _ => return None,
    }
    let encoded = reply(ErrorStatus::NoError, 0, out)?;
    if encoded.len() > REPLY_LIMIT {
        return reply(ErrorStatus::TooBig, 0, if v1 { asked } else { Vec::new() });
    }
    Some(encoded)
}

/// The next value; SNMP v1 has no 64-bit counters and skips them.
fn following(device: &Device, context: &str, oid: &Oid, v1: bool) -> Option<(Oid, Value)> {
    let mut at = oid.clone();
    loop {
        let (next, value) = device.next(context, &at)?;
        if !(v1 && matches!(value, Value::Counter64(_))) {
            return Some((next, value));
        }
        at = next;
    }
}
