//! Traceroute: the routers between Sentinel and an address (task E5).
//!
//! Sends UDP packets to high ports with a growing hop limit, like the
//! classic `traceroute`, and reads who gave up on them from the socket's
//! error queue (`IP_RECVERR`). That needs no privileges, unlike a raw
//! ICMP socket. Linux only, like the server.

use std::io::{self, IoSliceMut};
use std::net::{IpAddr, SocketAddr};
use std::os::fd::AsRawFd;
use std::time::{Duration, Instant};

use nix::sys::socket::sockopt::{Ipv4RecvErr, Ipv4Ttl, Ipv6RecvErr, Ipv6Ttl};
use nix::sys::socket::{ControlMessageOwned, MsgFlags, SockaddrStorage, recvmsg, setsockopt};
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

/// How to trace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TraceOptions {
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

/// What an ICMP answer to one packet means.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Answer {
    from: IpAddr,
    /// The path ends here: the address answered, or a router refused.
    last: bool,
    ms: f64,
}

/// Traces the path to `address`.
///
/// # Errors
/// When no socket can be opened or nothing can be sent (no route).
pub async fn trace(address: IpAddr, options: TraceOptions) -> io::Result<TraceReport> {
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
                    let port = PORT + u16::from(number - 1) * 3 + u16::from(n);
                    if let Some(a) = ask(SocketAddr::new(address, port), number, timeout).await? {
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
                return Ok(TraceReport { hops, reached });
            }
        }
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

/// Sends one packet that may pass `hop_limit - 1` routers and waits for
/// the ICMP answer.
async fn ask(to: SocketAddr, hop_limit: u8, timeout: Duration) -> io::Result<Option<Answer>> {
    let any: SocketAddr = if to.is_ipv6() {
        ([0_u16; 8], 0).into()
    } else {
        ([0_u8; 4], 0).into()
    };
    let socket = UdpSocket::bind(any).await?;
    if to.is_ipv6() {
        setsockopt(&socket, Ipv6RecvErr, &true)?;
        setsockopt(&socket, Ipv6Ttl, &i32::from(hop_limit))?;
    } else {
        setsockopt(&socket, Ipv4RecvErr, &true)?;
        setsockopt(&socket, Ipv4Ttl, &i32::from(hop_limit))?;
    }
    socket.connect(to).await?;
    let sent = Instant::now();
    socket.send(&[0x53; 32]).await?;
    let wait = async {
        loop {
            socket.ready(Interest::ERROR).await?;
            match socket.try_io(Interest::ERROR, || read_answer(socket.as_raw_fd(), sent)) {
                Ok(Some(a)) => return Ok(a),
                Ok(None) => {}
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                Err(e) => return Err(e),
            }
        }
    };
    match tokio::time::timeout(timeout, wait).await {
        Ok(a) => a.map(Some),
        Err(_) => Ok(None),
    }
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
        let me = IpAddr::from([127, 0, 0, 1]);
        let r = trace(me, TraceOptions::default())
            .await
            .expect("loopback answers");
        assert!(r.reached, "{r:?}");
        assert_eq!(r.hops.len(), 1);
        assert_eq!(r.hops[0].address, Some(me));
        assert_eq!(r.hops[0].times_ms.len(), 3);
    }
}
