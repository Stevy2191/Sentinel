use std::io;

use windows_sys::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GetIfTable2, MIB_IF_ROW2, MIB_IF_TABLE2,
};

/// `IF_TYPE_SOFTWARE_LOOPBACK` and `IF_TYPE_TUNNEL`.
const NOT_CARDS: [u32; 2] = [24, 131];
/// `IfOperStatusUp`.
const UP: i32 = 1;

/// A network card and what went through it since Windows started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkCard {
    /// As under Network Connections: `Ethernet`.
    pub name: String,
    /// Not made by software on this server, such as a virtual switch.
    pub hardware: bool,
    pub in_bytes: u64,
    pub out_bytes: u64,
    /// In and out together.
    pub errors: u64,
    pub dropped: u64,
}

/// The cards that are connected. Filters, tunnels and the like are left out.
pub fn network_cards() -> io::Result<Vec<NetworkCard>> {
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    // SAFETY: the pointer is to a local value that outlives the call.
    let error = unsafe { GetIfTable2(&mut table) };
    if error != 0 {
        return Err(io::Error::from_raw_os_error(error as i32));
    }
    if table.is_null() {
        return Err(io::Error::other("Windows gave no table"));
    }
    // SAFETY: the call worked, so the table is there until it is freed below.
    let count = unsafe { (*table).NumEntries } as usize;
    // SAFETY: only makes the address of the first row, reads nothing.
    let first = unsafe { &raw const (*table).Table }.cast::<MIB_IF_ROW2>();
    // SAFETY: the table has `count` rows one after the other, and nobody
    // changes them until it is freed below; `rows` is not used after that.
    let rows = unsafe { std::slice::from_raw_parts(first, count) };
    let cards = rows.iter().filter_map(card).collect();
    // SAFETY: the table is from `GetIfTable2`, and freed once.
    unsafe { FreeMibTable(table.cast()) };
    Ok(cards)
}

fn card(row: &MIB_IF_ROW2) -> Option<NetworkCard> {
    // Bit 0: hardware. Bit 1: a filter, which counts what another one counts.
    let flags = row.InterfaceAndOperStatusFlags._bitfield;
    if flags & 0b10 != 0 || row.OperStatus != UP || NOT_CARDS.contains(&row.Type) {
        return None;
    }
    let name = row.Alias.split(|c| *c == 0).next().unwrap_or_default();
    Some(NetworkCard {
        name: String::from_utf16_lossy(name),
        hardware: flags & 1 != 0,
        in_bytes: row.InOctets,
        out_bytes: row.OutOctets,
        errors: row.InErrors.saturating_add(row.OutErrors),
        dropped: row.InDiscards.saturating_add(row.OutDiscards),
    })
}
