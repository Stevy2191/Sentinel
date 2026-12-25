//! Traceroute: the routers between Sentinel and an address (task E5).
//!
//! Sends packets with a growing hop limit and reads who gave up on them from
//! the socket's error queue (`IP_RECVERR`). That needs no privileges, unlike a
//! raw ICMP socket. Pings (as `tracert` of Windows and MTR do) get through more
//! firewalls; UDP to high ports is what the classic `traceroute` sends, and
//! what is left where pings are not allowed. Linux only, like the server.

use std::io::{self, IoSliceMut};
use std::net::{IpAddr, SocketAddr};
use std::os::fd::AsRawFd;
use std::time::{Duration, Instant};

use nix::sys::socket::sockopt::{Ipv4RecvErr, Ipv4Ttl, Ipv6RecvErr, Ipv6Ttl};
use nix::sys::socket::{
    AddressFamily, ControlMessageOwned, MsgFlags, SockFlag, SockProtocol, SockType, SockaddrStorage, recvmsg,
    setsockopt, socket,
};
use tokio::io::Interest;
use tokio::net::UdpSocket;
use tokio::task::JoinSet;

use crate::millis;

/// Destination port of the first packet; the classic traceroute's.
const PORT: u16 = 33434;
/// Hops asked at the same time.
const AT_ONCE: u8 = 6;
/// Stop after this many hops in a row said nothing.
const SILENT_LIMIT: u8 = 12;

/// What to send.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Packets {
    /// Pings; UDP where this server may not send pings.
    #[default]
    Icmp,
    /// UDP to high ports.
    Udp,
}

/// How to trace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TraceOptions {
    /// What to send.
    pub packets: Packets,
    /// Longest path (1 to 30).
    pub max_hops: u8,
    /// Packets per hop (1 to 3).
    pub tries: u8,
    /// How long to wait for each answer.
    pub timeout: Duration,
}

impl Default for TraceOptions {
    fn default() -> Self {
        Self {
            packets: Packets::default(),
            max_hops: 30,
            tries: 3,
            timeout: Duration::from_secs(1),
        }
    }
}

/// One step of the path.
#[derive(Debug, Clone, PartialEq)]
pub struct Hop {
    /// 1 for the first router.
    pub number: u8,
    /// Who answered; `None` when nobody did.
    pub address: Option<IpAddr>,
    /// Round-trip time of each answer, in ms.
    pub times_ms: Vec<f64>,
}

/// The path.
#[derive(Debug, Clone, PartialEq)]
pub struct TraceReport {
    /// Steps in order, ending with the last that said something.
    pub hops: Vec<Hop>,
    /// The address itself answered.
    pub reached: bool,
}

/// An answer to one packet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Answer {
    /// Who answered.
    pub from: IpAddr,
    /// The path ends here: the address answered, or a router refused.
    pub last: bool,
    /// Round trip (ms).
    pub ms: f64,
}

/// Sends one packet to each step of a path whose length is known, all at
/// once, and says who answered; for watching a path (MTR). `round` keeps
/// the packets of one round apart from those of the next.
///
/// # Errors
/// When no socket can be opened or nothing can be sent (no route).
pub async fn round(
    address: IpAddr,
    hops: u8,
    packets: Packets,
    round: u16,
    timeout: Duration,
) -> io::Result<Vec<Option<Answer>>> {
    let mut tasks = JoinSet::new();
    for number in 1..=hops.clamp(1, 30) {
        let n = u16::from(number - 1) + round.wrapping_mul(30) % 900;
        tasks.spawn(async move { (number, ask(address, packets, n, number, timeout).await) });
    }
    let mut out = vec![None; tasks.len()];
    while let Some(done) = tasks.join_next().await {
        let (number, answer) = done.map_err(io::Error::other)?;
        out[usize::from(number - 1)] = answer?;
    }
    Ok(out)
}

/// Traces the path to `address`.
///
/// # Errors
/// When no socket can be opened or nothing can be sent (no route).
pub async fn trace(address: IpAddr, options: TraceOptions) -> io::Result<TraceReport> {
    trace_with(address, options, |_| {}).await
}

/// [`trace`], which also tells the steps it knows every time there are more.
///
/// # Errors
/// As [`trace`].
pub async fn trace_with(
    address: IpAddr,
    options: TraceOptions,
    mut known: impl FnMut(&[Hop]) + Send,
) -> io::Result<TraceReport> {
    let max = options.max_hops.clamp(1, 30);
    let tries = options.tries.clamp(1, 3);
    let timeout = options
        .timeout
        .clamp(Duration::from_millis(100), Duration::from_secs(3));
    let mut hops: Vec<Hop> = Vec::new();
    let mut first = 1;
    while first <= max {
        let end = max.min(first + AT_ONCE - 1);
        let mut tasks = JoinSet::new();
        for number in first..=end {
            tasks.spawn(async move {
                let mut hop = Hop {
                    number,
                    address: None,
                    times_ms: Vec::new(),
                };
                let mut last = false;
                for n in 0..tries {
                    let n_of_all = u16::from(number - 1) * 3 + u16::from(n);
                    if let Some(a) = ask(address, options.packets, n_of_all, number, timeout).await? {
                        hop.address = hop.address.or(Some(a.from));
                        hop.times_ms.push(a.ms);
                        last |= a.last;
                    } else if n == 0 && tries > 1 {
                        // Silent routers stay silent; one more try is enough.
                        continue;
                    } else if hop.address.is_none() {
                        break;
                    }
                }
                Ok::<_, io::Error>((hop, last))
            });
        }
        let mut round = Vec::new();
        while let Some(done) = tasks.join_next().await {
            round.push(done.map_err(io::Error::other)??);
        }
        round.sort_by_key(|(h, _)| h.number);
        for (hop, last) in round {
            let reached = hop.address == Some(address);
            hops.push(hop);
            if last || reached {
                known(&hops);
                return Ok(TraceReport { hops, reached });
            }
        }
        known(&hops);
        let silent = hops.iter().rev().take_while(|h| h.address.is_none()).count();
        if silent >= usize::from(SILENT_LIMIT) {
            break;
        }
        first = end + 1;
    }
    while hops.last().is_some_and(|h| h.address.is_none()) {
        hops.pop();
    }
    Ok(TraceReport { hops, reached: false })
}

/// A socket for pings, which the kernel numbers and matches. `None` where
/// this server may not send any.
fn ping_socket(v6: bool) -> io::Result<Option<std::net::UdpSocket>> {
    let (family, protocol) = if v6 {
        (AddressFamily::Inet6, SockProtocol::IcmpV6)
    } else {
        (AddressFamily::Inet, SockProtocol::Icmp)
    };
    let flags = SockFlag::SOCK_NONBLOCK | SockFlag::SOCK_CLOEXEC;
    match socket(family, SockType::Datagram, flags, protocol) {
        Ok(fd) => Ok(Some(std::net::UdpSocket::from(fd))),
        Err(nix::Error::EACCES | nix::Error::EPERM | nix::Error::EPROTONOSUPPORT) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// An echo request; the kernel fills in the number of the socket and the
/// checksum.
fn echo(v6: bool, sequence: u16) -> [u8; 40] {
    let mut packet = [0x53_u8; 40];
    packet[..8].copy_from_slice(&[if v6 { 128 } else { 8 }, 0, 0, 0, 0, 0, 0, 0]);
    packet[6..8].copy_from_slice(&sequence.to_be_bytes());
    packet
}

/// Sends packet number `n`, which may pass `hop_limit - 1` routers, and
/// waits for the answer.
async fn ask(
    to: IpAddr,
    packets: Packets,
    n: u16,
    hop_limit: u8,
    timeout: Duration,
) -> io::Result<Option<Answer>> {
    let v6 = to.is_ipv6();
    let pings = match packets {
        Packets::Icmp => ping_socket(v6)?,
        Packets::Udp => None,
    };
    let is_ping = pings.is_some();
    let socket = match pings {
        Some(s) => UdpSocket::from_std(s)?,
        None => {
            let any: IpAddr = if v6 { [0_u16; 8].into() } else { [0_u8; 4].into() };
            UdpSocket::bind((any, 0)).await?
        }
    };
    if v6 {
        setsockopt(&socket, Ipv6RecvErr, &true)?;
        setsockopt(&socket, Ipv6Ttl, &i32::from(hop_limit))?;
    } else {
        setsockopt(&socket, Ipv4RecvErr, &true)?;
        setsockopt(&socket, Ipv4Ttl, &i32::from(hop_limit))?;
    }
    socket
        .connect(SocketAddr::new(to, if is_ping { 0 } else { PORT + n }))
        .await?;
    let sent = Instant::now();
    if is_ping {
        socket.send(&echo(v6, n)).await?;
    } else {
        socket.send(&[0x53; 32]).await?;
    }
    let wait = async {
        loop {
            let ready = socket.ready(Interest::ERROR | Interest::READABLE).await?;
            if ready.is_error() {
                match socket.try_io(Interest::ERROR, || read_answer(socket.as_raw_fd(), sent)) {
                    Ok(Some(a)) => return Ok(a),
                    Ok(None) => {}
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                    Err(e) => return Err(e),
                }
            }
            if ready.is_readable() {
                let mut data = [0_u8; 64];
                // An error here is one that the queue also has.
                if let Ok(size) = socket.try_recv(&mut data)
                    && (!is_ping || is_reply(&data[..size], v6, n))
                {
                    return Ok(Answer {
                        from: to,
                        last: true,
                        ms: millis(sent.elapsed()),
                    });
                }
            }
        }
    };
    match tokio::time::timeout(timeout, wait).await {
        Ok(a) => a.map(Some),
        Err(_) => Ok(None),
    }
}

/// The echo reply to packet number `n`.
fn is_reply(data: &[u8], v6: bool, n: u16) -> bool {
    data.first() == Some(&if v6 { 129 } else { 0 }) && data.get(6..8) == Some(&n.to_be_bytes()[..])
}

/// Reads one entry of the socket's error queue.
fn read_answer(fd: std::os::fd::RawFd, sent: Instant) -> io::Result<Option<Answer>> {
    let mut data = [0_u8; 64];
    let mut iov = [IoSliceMut::new(&mut data)];
    let mut space = nix::cmsg_space!([u8; 256]);
    let flags = MsgFlags::MSG_ERRQUEUE | MsgFlags::MSG_DONTWAIT;
    let msg = recvmsg::<SockaddrStorage>(fd, &mut iov, Some(&mut space), flags)?;
    let ms = millis(sent.elapsed());
    for c in msg.cmsgs()? {
        match c {
            ControlMessageOwned::Ipv4RecvErr(e, Some(from)) => {
                let from = IpAddr::from(u32::from_be(from.sin_addr.s_addr).to_be_bytes());
                // Time exceeded (11) comes from a router on the way.
                let last = e.ee_type != 11;
                return Ok(Some(Answer { from, last, ms }));
            }
            ControlMessageOwned::Ipv6RecvErr(e, Some(from)) => {
                let from = IpAddr::from(from.sin6_addr.s6_addr);
                let last = e.ee_type != 3;
                return Ok(Some(Answer { from, last, ms }));
            }
            _ => {}
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn this_computer_is_one_step_away() {
        for me in [
            IpAddr::from([127, 0, 0, 1]),
            IpAddr::from([0, 0, 0, 0, 0, 0, 0, 1]),
        ] {
            for packets in [Packets::Icmp, Packets::Udp] {
                let options = TraceOptions {
                    packets,
                    ..TraceOptions::default()
                };
                // Not every computer that builds this has IPv6.
                let r = match trace(me, options).await {
                    Err(_) if me.is_ipv6() => continue,
                    r => r.expect("loopback answers"),
                };
                assert!(r.reached, "{packets:?} {r:?}");
                assert_eq!(r.hops.len(), 1);
                assert_eq!(r.hops[0].address, Some(me));
                assert_eq!(r.hops[0].times_ms.len(), 3);
            }
        }
    }

    #[tokio::test]
    async fn a_round_asks_every_step_once() {
        let me = IpAddr::from([127, 0, 0, 1]);
        for packets in [Packets::Icmp, Packets::Udp] {
            for n in 0..2 {
                let r = round(me, 3, packets, n, Duration::from_secs(1))
                    .await
                    .expect("loopback answers");
                assert_eq!(r.len(), 3);
                assert!(r.iter().flatten().all(|a| a.from == me && a.last), "{r:?}");
                assert_eq!(r.iter().flatten().count(), 3);
            }
        }
    }

    #[test]
    fn only_the_reply_to_this_packet_counts() {
        let mut reply = echo(false, 700);
        assert!(!is_reply(&reply, false, 700), "a request is no reply");
        reply[0] = 0;
        assert!(is_reply(&reply, false, 700));
        assert!(!is_reply(&reply, false, 701));
        assert!(!is_reply(&[], false, 0));
    }
}
