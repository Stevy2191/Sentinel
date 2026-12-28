//! Asks a device what it calls itself over NetBIOS (RFC 1002, node status),
//! which Windows computers, NAS boxes and many printers answer.

use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

use tokio::net::UdpSocket;

/// The port of the NetBIOS name service.
const PORT: u16 = 137;

/// A node status request for the name `*`.
fn request(id: u16) -> Vec<u8> {
    let mut out = Vec::with_capacity(50);
    out.extend(id.to_be_bytes());
    // No flags, one question, nothing else.
    out.extend([0, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
    // "*" and 15 zeros, each half byte as a letter from A.
    out.extend([0x20, b'C', b'K']);
    out.extend([b'A'; 30]);
    // End of the name, NBSTAT, IN.
    out.extend([0, 0, 0x21, 0, 1]);
    out
}

/// The name of the computer in an answer: the first unique name of the
/// workstation service.
fn name_in(answer: &[u8], id: u16) -> Option<String> {
    if answer.get(..2)? != id.to_be_bytes() || answer.get(2)? & 0x80 == 0 {
        return None;
    }
    // The header, the name asked for, type, class, time to live and length.
    let mut at = 12 + 34 + 10;
    let count = *answer.get(at)?;
    at += 1;
    for _ in 0..count {
        let entry = answer.get(at..at + 18)?;
        at += 18;
        let (name, kind, group) = (&entry[..15], entry[15], entry[16] & 0x80 != 0);
        if kind != 0 || group {
            continue;
        }
        let name: String = name
            .iter()
            .map(|b| char::from(*b))
            .filter(|c| c.is_ascii_graphic() || *c == ' ')
            .collect();
        let name = name.trim();
        if !name.is_empty() {
            return Some(name.to_owned());
        }
    }
    None
}

async fn ask(to: SocketAddr, timeout: Duration) -> Option<String> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await.ok()?;
    // Only answers from this address arrive.
    socket.connect(to).await.ok()?;
    let id = socket.local_addr().ok()?.port();
    socket.send(&request(id)).await.ok()?;
    let mut answer = [0_u8; 1500];
    let n = tokio::time::timeout(timeout, socket.recv(&mut answer))
        .await
        .ok()?
        .ok()?;
    name_in(answer.get(..n)?, id)
}

/// What the device at this address calls itself, if it says so in time.
pub async fn name(address: Ipv4Addr, timeout: Duration) -> Option<String> {
    ask((address, PORT).into(), timeout).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(id: u16, names: &[(&str, u8, u8)]) -> Vec<u8> {
        let mut out = request(id);
        out[2] = 0x84;
        out.extend([0, 0, 0, 0, 0, 100]);
        out.push(u8::try_from(names.len()).expect("few"));
        for (name, kind, flags) in names {
            out.extend(format!("{name:<15}").bytes());
            out.extend([*kind, *flags, 0]);
        }
        out
    }

    #[test]
    fn finds_the_name_of_the_computer() {
        let all = [("EXAMPLE", 0, 0x84), ("FILE-SRV", 0x20, 4), ("PC-0042", 0, 4)];
        assert_eq!(name_in(&answer(7, &all), 7).as_deref(), Some("PC-0042"));
        assert_eq!(name_in(&answer(7, &all), 8), None, "not an answer to this");
        assert_eq!(name_in(&answer(7, &all[..2]), 7), None);
        // Cut off, or claiming more than there is.
        let whole = answer(7, &all);
        for n in 0..whole.len() {
            let _ = name_in(&whole[..n], 7);
        }
        assert_eq!(name_in(&whole[..70], 7), None);
        assert_eq!(name_in(&request(7), 7), None, "a question");
    }

    #[tokio::test]
    async fn asks_and_waits() {
        let there = UdpSocket::bind("127.0.0.1:0").await.expect("a socket");
        let to = there.local_addr().expect("an address");
        tokio::spawn(async move {
            let mut b = [0; 100];
            let (n, from) = there.recv_from(&mut b).await.expect("a question");
            assert_eq!(n, 50);
            let id = u16::from_be_bytes([b[0], b[1]]);
            there
                .send_to(&answer(id, &[("PC-0042", 0, 4)]), from)
                .await
                .expect("sent");
            // The next one gets no answer.
            let _ = there.recv_from(&mut b).await;
        });
        let wait = Duration::from_millis(500);
        assert_eq!(ask(to, wait).await.as_deref(), Some("PC-0042"));
        assert_eq!(ask(to, wait).await, None);
    }
}
