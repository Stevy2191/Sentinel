use std::ffi::c_void;
use std::io;
use std::net::IpAddr;

use windows_sys::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER;
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, GetExtendedUdpTable, TCP_TABLE_OWNER_PID_LISTENER, UDP_TABLE_OWNER_PID,
};

/// `AF_INET` and `AF_INET6`.
const FAMILIES: [u32; 2] = [2, 23];
const MOST: usize = 16 * 1024 * 1024;

/// A port on which a program waits for others.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenPort {
    pub udp: bool,
    pub address: IpAddr,
    pub port: u16,
    /// 4 is Windows itself.
    pub pid: u32,
}

/// All ports on which something listens. Windows tells everyone.
pub fn open_ports() -> io::Result<Vec<OpenPort>> {
    let mut all = Vec::new();
    for family in FAMILIES {
        let tcp = table(|buffer, size| {
            // SAFETY: the buffer has `size` bytes, and both outlive the call.
            unsafe { GetExtendedTcpTable(buffer, size, 0, family, TCP_TABLE_OWNER_PID_LISTENER, 0) }
        })?;
        all.extend(rows(&tcp, false, family == FAMILIES[1]));
        let udp = table(|buffer, size| {
            // SAFETY: as above.
            unsafe { GetExtendedUdpTable(buffer, size, 0, family, UDP_TABLE_OWNER_PID, 0) }
        })?;
        all.extend(rows(&udp, true, family == FAMILIES[1]));
    }
    Ok(all)
}

/// Asks for a table, with more room for as long as it says that it needs that.
fn table(ask: impl Fn(*mut c_void, &mut u32) -> u32) -> io::Result<Vec<u8>> {
    // Whole numbers, because the table has to begin at a multiple of 4.
    let mut buffer = vec![0u32; 4096];
    loop {
        let mut size = size_of_val(buffer.as_slice()) as u32;
        match ask(buffer.as_mut_ptr().cast(), &mut size) {
            0 => return Ok(buffer.iter().flat_map(|n| n.to_le_bytes()).collect()),
            // It may have grown again until the next question.
            ERROR_INSUFFICIENT_BUFFER if (size as usize) < MOST => {
                buffer = vec![0; size as usize / 4 + 1024];
            }
            error => return Err(io::Error::from_raw_os_error(error as i32)),
        }
    }
}

/// Reads a table without a pointer: how many rows there are, and then the
/// rows, as `MIB_TCPROW_OWNER_PID` and the three like it.
fn rows(table: &[u8], udp: bool, v6: bool) -> Vec<OpenPort> {
    // How long a row is, and where in it address, port and program are.
    let (length, address, port, pid) = match (udp, v6) {
        (false, false) => (24, 4, 8, 20),
        (false, true) => (56, 0, 20, 52),
        (true, false) => (12, 0, 4, 8),
        (true, true) => (28, 0, 20, 24),
    };
    let Some((count, rest)) = table.split_first_chunk::<4>() else {
        return Vec::new();
    };
    let one = |row: &[u8]| {
        let address = if v6 {
            IpAddr::from(<[u8; 16]>::try_from(row.get(address..address + 16)?).ok()?)
        } else {
            IpAddr::from(<[u8; 4]>::try_from(row.get(address..address + 4)?).ok()?)
        };
        Some(OpenPort {
            udp,
            address,
            // As it is sent, in the first two bytes.
            port: u16::from_be_bytes(row.get(port..port + 2)?.try_into().ok()?),
            pid: u32::from_le_bytes(row.get(pid..pid + 4)?.try_into().ok()?),
        })
    };
    rest.chunks_exact(length)
        .take(u32::from_le_bytes(*count) as usize)
        .filter_map(one)
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::net::{TcpListener, UdpSocket};

    #[test]
    fn it_sees_its_own_ports() {
        let tcp = TcpListener::bind("127.0.0.1:0").unwrap();
        let udp = UdpSocket::bind("[::1]:0").unwrap();
        let all = open_ports().unwrap();
        let me = std::process::id();
        for (udp, at) in [(false, tcp.local_addr()), (true, udp.local_addr())] {
            let at = at.unwrap();
            let mine = OpenPort {
                udp,
                address: at.ip(),
                port: at.port(),
                pid: me,
            };
            assert!(all.contains(&mine), "{mine:?} in {all:?}");
        }
    }

    #[test]
    fn a_damaged_table_ends() {
        assert!(rows(&[1, 0], false, false).is_empty());
        let mut odd = vec![0; 4 + 12 + 5];
        odd[0] = 200;
        assert_eq!(rows(&odd, true, false).len(), 1);
    }
}
