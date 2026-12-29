//! Reads the ports of a device: what they are, how they are, and their
//! counters. Everything here is what the device says; what it means is
//! decided elsewhere ([`super::ports`], [`super::traffic`]).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;
use std::time::Instant;

use regex::Regex;
use sentinel_snmp::{Device, Oid, SnmpError, Value};
use sentinel_store::interfaces::{Interface, Kind, Seen};

use super::traffic::{Count, Counts};

const IF_ENTRY: [u32; 9] = [1, 3, 6, 1, 2, 1, 2, 2, 1];
const IFX_ENTRY: [u32; 10] = [1, 3, 6, 1, 2, 1, 31, 1, 1, 1];
/// `dot3StatsDuplexStatus`, by the number of the port.
const DUPLEX: [u32; 11] = [1, 3, 6, 1, 2, 1, 10, 7, 2, 1, 19];
/// `dot1dBasePortIfIndex`: bridges number their ports in their own way.
const BRIDGE_PORT: [u32; 11] = [1, 3, 6, 1, 2, 1, 17, 1, 4, 1, 2];
/// `dot1qPvid`, by bridge port.
const PVID: [u32; 13] = [1, 3, 6, 1, 2, 1, 17, 7, 1, 4, 5, 1, 1];
/// `dot1qVlanCurrentEntry` (all and untagged ports), and what is set, for
/// devices without it.
const VLANS_NOW: ([u32; 12], [u32; 2]) = ([1, 3, 6, 1, 2, 1, 17, 7, 1, 4, 2, 1], [4, 5]);
const VLANS_SET: ([u32; 12], [u32; 2]) = ([1, 3, 6, 1, 2, 1, 17, 7, 1, 4, 3, 1], [2, 4]);
/// Cisco: `vmVlan` and `vlanTrunkPortEntry`, by the number of the port.
const CISCO: [u32; 7] = [1, 3, 6, 1, 4, 1, 9];
const CISCO_ACCESS: [u32; 14] = [1, 3, 6, 1, 4, 1, 9, 9, 68, 1, 2, 2, 1, 2];
const CISCO_TRUNK: [u32; 13] = [1, 3, 6, 1, 4, 1, 9, 9, 46, 1, 6, 1, 1];
/// Its columns: allowed VLANs from 0, 1024, 2048 and 3072 on.
const CISCO_ALLOWED: [(u32, u16); 4] = [(4, 0), (17, 1024), (18, 2048), (19, 3072)];

/// Where each counter is: the table, its 64-bit column, and the 32-bit one
/// for devices without. The order is that of [`super::traffic::COUNTED`].
const COLUMNS: [(Option<u32>, bool, u32); 12] = [
    (Some(6), false, 10),
    (Some(10), false, 16),
    (None, false, 14),
    (None, false, 20),
    (None, false, 13),
    (None, false, 19),
    (Some(7), false, 11),
    (Some(11), false, 17),
    (Some(8), true, 2),
    (Some(12), true, 4),
    (Some(9), true, 3),
    (Some(13), true, 5),
];

/// Longest list of VLANs that is kept.
const MAX_VLANS: usize = 2000;

/// Names of what no cable can be put into, though Linux says that it is
/// Ethernet: bridges, VLANs, radios, tunnels, and the inside of a stack.
static VIRTUAL: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^(?:lo\d*$|br|vlan|wlan|wifi|ath|ra\d|rai\d|veth|docker|tun|tap|imq|ifb|gre|erspan|ip6tnl|ip6gre|ip_vti|ip6_vti|sit|teql|bond|mld-|soc\d|miireg|pd\d|dummy|wg|switch\d|cpu|stackport|stacksub)|\.\d+$",
    )
    .ok()
});

/// What a port is, from what the device says about it.
fn kind(name: &str, long: &str, if_type: Option<i64>, connector: Option<i64>) -> Kind {
    let bundle = if_type == Some(161)
        // Cisco says of its bundles that they are virtual, as of its VLANs.
        || (if_type == Some(53) && long.to_lowercase().starts_with("port-channel"))
        || name.strip_prefix("bond").is_some_and(|n| n.parse::<u8>().is_ok());
    if bundle {
        return Kind::Bundle;
    }
    let named = VIRTUAL.as_ref().is_some_and(|r| r.is_match(name));
    let physical = match connector {
        _ if named => false,
        Some(c) => c == 1,
        None => matches!(if_type, Some(6 | 62 | 69 | 117)),
    };
    if physical { Kind::Physical } else { Kind::Virtual }
}

fn cut(text: String, most: usize) -> String {
    if text.chars().count() <= most {
        text
    } else {
        text.chars().take(most).collect()
    }
}

/// All zeros is how devices say that there is none.
fn mac(v: &Value) -> Option<String> {
    let b = v.bytes().filter(|b| b.len() == 6 && b.iter().any(|x| *x != 0))?;
    let hex: Vec<String> = b.iter().map(|x| format!("{x:02x}")).collect();
    Some(hex.join(":"))
}

fn admin(v: Option<i64>) -> &'static str {
    match v {
        Some(1) => "up",
        Some(2) => "down",
        Some(3) => "testing",
        _ => "unknown",
    }
}

fn oper(v: Option<i64>) -> &'static str {
    match v {
        Some(1) => "up",
        Some(2) => "down",
        Some(3) => "testing",
        Some(5) => "dormant",
        Some(6) => "not_present",
        Some(7) => "lower_layer_down",
        _ => "unknown",
    }
}

/// `ifSpeed` ends at 4.3 Gb/s, `ifHighSpeed` counts in millions.
fn speed(low: Option<i64>, high: Option<i64>) -> Option<i64> {
    let high = high.filter(|h| *h > 0).and_then(|h| h.checked_mul(1_000_000));
    match low.filter(|l| *l > 0) {
        Some(l) if l < i64::from(u32::MAX) && high.is_none_or(|h| h <= l) => Some(l),
        low => high.or(low.filter(|l| *l < i64::from(u32::MAX))),
    }
}

type Rows = BTreeMap<u32, BTreeMap<u32, Value>>;

async fn table(device: &mut Device, entry: &[u32], columns: &[u32]) -> Result<(Rows, bool), SnmpError> {
    let t = device.table(&Oid::from_slice(entry), columns).await?;
    let rows = t.rows.into_iter().filter_map(|(index, row)| match index[..] {
        [n] => Some((n, row)),
        _ => None,
    });
    Ok((rows.collect(), t.complete))
}

/// A port as the device describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Port {
    /// What it is and how it is.
    pub seen: Seen,
    /// It has an `ifName`; otherwise it is called by its `ifDescr`.
    pub named: bool,
}

/// The ports of a device, without their counters. `false`: something may be
/// missing, so no port is gone.
pub async fn ports(
    device: &mut Device,
    object_id: Option<&Oid>,
) -> Result<(BTreeMap<u32, Port>, bool), SnmpError> {
    let (rows, whole) = table(device, &IF_ENTRY, &[2, 3, 5, 6, 7, 8]).await?;
    let (more, whole_more) = table(device, &IFX_ENTRY, &[1, 15, 17, 18]).await?;
    let mut complete = whole && whole_more;
    let mut out = BTreeMap::new();
    let none = BTreeMap::new();
    for (n, row) in &rows {
        let x = more.get(n).unwrap_or(&none);
        let text = |v: Option<&Value>| v.and_then(Value::text).unwrap_or_default();
        let int = |v: Option<&Value>| v.and_then(Value::int);
        // The end of a list that was cut off.
        if !complete && !row.contains_key(&8) {
            continue;
        }
        let (name, long) = (text(x.get(&1)), text(row.get(&2)));
        let called = if name.is_empty() { &long } else { &name };
        let named = !name.is_empty();
        let seen = Seen {
            kind: kind(called, &long, int(row.get(&3)), int(x.get(&17))),
            name: cut(called.clone(), 200),
            long_name: cut(long, 255),
            description: cut(text(x.get(&18)), 255),
            mac: row.get(&6).and_then(mac),
            if_index: i64::from(*n),
            if_type: int(row.get(&3)).and_then(|t| t.try_into().ok()),
            speed_bps: speed(int(row.get(&5)), int(x.get(&15))),
            admin_status: admin(int(row.get(&7))).to_owned(),
            oper_status: oper(int(row.get(&8))).to_owned(),
            ..Seen::default()
        };
        out.insert(*n, Port { seen, named });
    }
    // What a device has beyond that is good to know, and not worth losing
    // the ports for.
    let extra = async {
        let (duplex, a) = column(device, &DUPLEX).await?;
        for (n, v) in duplex {
            if let Some(p) = out.get_mut(&n) {
                p.seen.duplex = match v.int() {
                    Some(2) => Some("half".to_owned()),
                    Some(3) => Some("full".to_owned()),
                    _ => None,
                };
            }
        }
        let cisco = object_id.is_some_and(|o| o.starts_with(&Oid::from_slice(&CISCO)));
        let b = vlans(device, cisco, &mut out).await?;
        Ok::<_, SnmpError>(a && b)
    };
    complete &= match extra.await {
        Ok(whole) => whole,
        Err(e) => {
            tracing::debug!(error = %e, "duplex or VLANs of a device were not read");
            false
        }
    };
    Ok((out, complete))
}

/// The ports of a device by number, with their names only, for one that is no
/// host yet: their ids are their numbers.
pub async fn names(device: &mut Device) -> Result<BTreeMap<u32, Interface>, SnmpError> {
    let (long, _) = table(device, &IF_ENTRY, &[2]).await?;
    let (short, _) = table(device, &IFX_ENTRY, &[1]).await?;
    let text = |all: &BTreeMap<u32, BTreeMap<u32, Value>>, n: u32, c: u32| {
        all.get(&n).and_then(|r| r.get(&c)?.text()).unwrap_or_default()
    };
    let one = |n: u32| {
        let (name, long) = (text(&short, n, 1), text(&long, n, 2));
        let seen = Seen {
            name: cut(if name.is_empty() { long.clone() } else { name }, 200),
            long_name: cut(long, 255),
            if_index: i64::from(n),
            ..Seen::default()
        };
        Interface {
            id: i64::from(n),
            seen,
            ..Interface::default()
        }
    };
    let numbers: BTreeSet<u32> = long.keys().chain(short.keys()).copied().collect();
    Ok(numbers.into_iter().map(|n| (n, one(n))).collect())
}

/// One column of a table that is indexed by one number.
async fn column(device: &mut Device, below: &[u32]) -> Result<(BTreeMap<u32, Value>, bool), SnmpError> {
    let below = Oid::from_slice(below);
    let walk = device.walk(&below).await?;
    let all = walk.values.into_iter().filter_map(|(oid, v)| {
        let index = oid.strip_prefix(&below)?;
        match index.arcs() {
            [n] => Some((*n, v)),
            _ => None,
        }
    });
    Ok((all.collect(), walk.complete))
}

/// The numbers whose bits are set, the first one being `from`.
fn bits(b: &[u8], from: u32) -> impl Iterator<Item = u32> {
    let all = b.iter().zip(0_u32..).flat_map(|(byte, at)| {
        let byte = *byte;
        (0..8_u32)
            .filter(move |bit| byte & (0x80 >> bit) != 0)
            .map(move |bit| at * 8 + bit)
    });
    all.map(move |n| n + from)
}

/// `10,20-30`.
fn ranges(all: &BTreeSet<u16>) -> String {
    let mut out = String::new();
    let mut rest = all.iter().copied().peekable();
    while let Some(first) = rest.next() {
        let mut last = first;
        while rest.peek().is_some_and(|n| *n == last + 1) {
            last = rest.next().unwrap_or(last);
        }
        let part = if first == last {
            first.to_string()
        } else {
            format!("{first}-{last}")
        };
        if out.len() + part.len() + 3 > MAX_VLANS {
            out.push_str(",…");
            break;
        }
        if !out.is_empty() {
            out.push(',');
        }
        out.push_str(&part);
    }
    out
}

fn vlan(v: i64) -> Option<u16> {
    u16::try_from(v).ok().filter(|v| (1..=4094).contains(v))
}

/// Fills in the VLANs. Whether everything was read.
async fn vlans(device: &mut Device, cisco: bool, ports: &mut BTreeMap<u32, Port>) -> Result<bool, SnmpError> {
    let (own, mut whole) = column(device, &PVID).await?;
    let mut tagged: BTreeMap<u32, BTreeSet<u16>> = BTreeMap::new();
    if own.is_empty() {
        if !cisco {
            return Ok(whole);
        }
        let (access, a) = column(device, &CISCO_ACCESS).await?;
        let (trunks, b) = table(device, &CISCO_TRUNK, &[4, 5, 14, 17, 18, 19]).await?;
        for (n, v) in access {
            if let (Some(s), Some(v)) = (ports.get_mut(&n), v.int().and_then(vlan)) {
                s.seen.vlan = Some(i32::from(v));
            }
        }
        for (n, row) in trunks {
            let Some(Port { seen: s, .. }) = ports.get_mut(&n) else {
                continue;
            };
            if row.get(&14).and_then(Value::int) != Some(1) {
                continue;
            }
            let own = row.get(&5).and_then(Value::int).and_then(vlan);
            s.vlan = own.map(i32::from);
            let allowed = CISCO_ALLOWED.iter().flat_map(|(column, from)| {
                let b = row.get(column).and_then(Value::bytes).unwrap_or_default();
                bits(b, u32::from(*from))
            });
            let mut all: BTreeSet<u16> = allowed.filter_map(|v| vlan(i64::from(v))).collect();
            if let Some(v) = own {
                all.remove(&v);
            }
            s.tagged_vlans = ranges(&all);
        }
        return Ok(whole && a && b);
    }
    let (numbers, a) = column(device, &BRIDGE_PORT).await?;
    whole &= a;
    let port_of = |bridge: u32| match numbers.get(&bridge) {
        Some(v) => v.int().and_then(|n| u32::try_from(n).ok()),
        None => numbers.is_empty().then_some(bridge),
    };
    for (bridge, v) in own {
        if let (Some(s), Some(v)) = (
            port_of(bridge).and_then(|n| ports.get_mut(&n)),
            v.int().and_then(vlan),
        ) {
            s.seen.vlan = Some(i32::from(v));
        }
    }
    for (entry, columns) in [VLANS_NOW, VLANS_SET] {
        let t = device.table(&Oid::from_slice(&entry), &columns).await?;
        whole &= t.complete;
        for (index, row) in &t.rows {
            let Some(v) = index.last().and_then(|v| vlan(i64::from(*v))) else {
                continue;
            };
            let of = |n: usize| row.get(&columns[n]).and_then(Value::bytes).unwrap_or_default();
            let plain: BTreeSet<u32> = bits(of(1), 1).collect();
            for bridge in bits(of(0), 1).filter(|b| !plain.contains(b)) {
                if let Some(n) = port_of(bridge) {
                    tagged.entry(n).or_default().insert(v);
                }
            }
        }
        if !t.rows.is_empty() {
            break;
        }
    }
    for (n, all) in &tagged {
        if let Some(s) = ports.get_mut(n) {
            s.seen.tagged_vlans = ranges(all);
        }
    }
    Ok(whole)
}

/// The 64-bit counter, or the 32-bit one where there is none. Some devices
/// have the wide ones only for show: they stay at zero.
fn choose(wide: Option<&Value>, narrow: Option<&Value>) -> Option<Count> {
    let wide = wide.and_then(Value::counter);
    let narrow = narrow.and_then(Value::counter);
    match (wide, narrow) {
        (Some(0), Some(n)) if n > 0 => Some(Count {
            value: n,
            wide: false,
        }),
        (Some(value), _) => Some(Count { value, wide: true }),
        (None, Some(value)) => Some(Count { value, wide: false }),
        (None, None) => None,
    }
}

/// A port that was read by itself.
#[derive(Debug, Clone)]
pub struct Quick {
    /// When.
    pub at: Instant,
    /// Its name; `None` when there is no such port any more.
    pub name: Option<String>,
    /// How it is.
    pub admin_status: String,
    /// How it is.
    pub oper_status: String,
    /// Bits per second.
    pub speed_bps: Option<i64>,
    /// `sysUpTime` when it went up or down last.
    pub last_change: Option<u32>,
    /// All its counters.
    pub counts: Counts,
}

/// Reads some ports by themselves, with all counters: their numbers, and
/// whether they have an `ifName`.
pub async fn quick(device: &mut Device, numbers: &[(u32, bool)]) -> Result<BTreeMap<u32, Quick>, SnmpError> {
    let of = |x: bool, column: u32, n: u32| {
        let entry = Oid::from_slice(if x { &IFX_ENTRY[..] } else { &IF_ENTRY[..] });
        entry.child(column).child(n)
    };
    // All of a port at once, so that its values are from one moment.
    let mut out = BTreeMap::new();
    for (n, named) in numbers.iter().copied() {
        let mut ask = vec![
            of(named, if named { 1 } else { 2 }, n),
            of(false, 7, n),
            of(false, 8, n),
            of(false, 5, n),
            of(true, 15, n),
            // Both widths of the traffic, for `choose`.
            of(false, 10, n),
            of(false, 16, n),
            of(false, 9, n),
        ];
        ask.extend(COLUMNS.iter().map(|(wide, x, narrow)| match wide {
            Some(c) => of(true, *c, n),
            None => of(*x, *narrow, n),
        }));
        let at = Instant::now();
        let mut got = device.get(&ask).await?;
        let missing: Vec<Oid> = COLUMNS[6..]
            .iter()
            .filter(|(wide, ..)| wide.is_some_and(|c| !got.contains_key(&of(true, c, n))))
            .map(|(_, x, narrow)| of(*x, *narrow, n))
            .collect();
        if !missing.is_empty() && got.contains_key(&ask[0]) {
            got.extend(device.get(&missing).await?);
        }
        let int = |o: &Oid| got.get(o).and_then(Value::int);
        let mut counts: Counts = [None; COLUMNS.len()];
        for (count, (wide, x, narrow)) in counts.iter_mut().zip(COLUMNS) {
            *count = choose(
                wide.and_then(|c| got.get(&of(true, c, n))),
                got.get(&of(x, narrow, n)),
            );
        }
        let q = Quick {
            at,
            name: got.get(&ask[0]).and_then(Value::text),
            admin_status: admin(int(&ask[1])).to_owned(),
            oper_status: oper(int(&ask[2])).to_owned(),
            speed_bps: speed(int(&ask[3]), int(&ask[4])),
            last_change: int(&ask[7]).and_then(|v| u32::try_from(v).ok()),
            counts,
        };
        out.insert(n, q);
    }
    Ok(out)
}

/// What goes through a port, and nothing else.
#[derive(Debug, Clone)]
pub struct Through {
    /// When.
    pub at: Instant,
    /// What it is called: `ifName` and `ifDescr`, those there are.
    pub names: Vec<String>,
    /// Traffic and errors.
    pub counts: Counts,
}

/// Reads traffic and errors of some ports, with as few questions as possible.
pub async fn traffic(device: &mut Device, numbers: &[u32]) -> Result<BTreeMap<u32, Through>, SnmpError> {
    let ifx = |column: u32, n: u32| Oid::from_slice(&IFX_ENTRY).child(column).child(n);
    let plain = |column: u32, n: u32| Oid::from_slice(&IF_ENTRY).child(column).child(n);
    let mut out = BTreeMap::new();
    for &n in numbers {
        let mut ask = vec![ifx(1, n), plain(2, n)];
        for (wide, _, narrow) in &COLUMNS[..4] {
            ask.extend(wide.map(|c| ifx(c, n)));
            ask.push(plain(*narrow, n));
        }
        let at = Instant::now();
        let got = device.get(&ask).await?;
        let mut counts: Counts = [None; COLUMNS.len()];
        for (count, (wide, _, narrow)) in counts.iter_mut().zip(COLUMNS).take(4) {
            *count = choose(wide.and_then(|c| got.get(&ifx(c, n))), got.get(&plain(narrow, n)));
        }
        let names = ask[..2].iter().filter_map(|o| got.get(o)?.text()).collect();
        out.insert(n, Through { at, names, counts });
    }
    Ok(out)
}

/// Traffic, errors and discards of all ports, column by column, with the
/// moment each reading began.
pub async fn counters(device: &mut Device) -> Result<(Instant, BTreeMap<u32, Counts>), SnmpError> {
    let at = Instant::now();
    let (wide, _) = table(device, &IFX_ENTRY, &[6, 10]).await?;
    let (narrow, _) = table(device, &IF_ENTRY, &[10, 16, 14, 20, 13, 19]).await?;
    let mut out: BTreeMap<u32, Counts> = BTreeMap::new();
    let none = BTreeMap::new();
    for (n, row) in &narrow {
        let x = wide.get(n).unwrap_or(&none);
        let mut counts: Counts = [None; COLUMNS.len()];
        for (count, (c, _, low)) in counts.iter_mut().zip(COLUMNS).take(6) {
            *count = choose(c.and_then(|c| x.get(&c)), row.get(&low));
        }
        out.insert(*n, counts);
    }
    for (n, x) in &wide {
        out.entry(*n).or_insert_with(|| {
            let mut counts: Counts = [None; COLUMNS.len()];
            counts[0] = choose(x.get(&6), None);
            counts[1] = choose(x.get(&10), None);
            counts
        });
    }
    Ok((at, out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_are_told_apart() {
        for (name, long, ty, connector, want) in [
            ("0/1", "Slot: 0 Port: 1", 6, None, Kind::Physical),
            ("Gi1/0/1", "GigabitEthernet1/0/1", 6, Some(1), Kind::Physical),
            ("Po1", "Port-channel1", 53, Some(2), Kind::Bundle),
            ("lag 1", "lag 1", 161, None, Kind::Bundle),
            ("bond0", "bond0", 6, None, Kind::Bundle),
            ("Vl10", "Vlan10", 53, Some(2), Kind::Virtual),
            ("br0", "br0", 6, Some(1), Kind::Virtual),
            ("eth0.50", "eth0.50", 6, Some(1), Kind::Virtual),
            ("StackPort1", "StackPort1", 53, Some(2), Kind::Virtual),
            ("eth0", "eth0", 6, Some(1), Kind::Physical),
            ("wan1", "", 6, None, Kind::Physical),
            ("vpn", "", 131, None, Kind::Virtual),
        ] {
            assert_eq!(kind(name, long, Some(ty), connector), want, "{name}");
        }
    }

    #[test]
    fn speeds_come_from_two_places() {
        let gig = 1_000_000_000;
        assert_eq!(speed(Some(gig), Some(1000)), Some(gig));
        // Too fast for the old one.
        assert_eq!(speed(Some(4_294_967_295), Some(10_000)), Some(10 * gig));
        assert_eq!(speed(Some(gig), Some(2500)), Some(2_500_000_000));
        assert_eq!(speed(Some(1_544_000), Some(1)), Some(1_544_000));
        assert_eq!(speed(Some(0), Some(0)), None);
        assert_eq!(speed(Some(4_294_967_295), None), None);
        assert_eq!(speed(None, Some(100)), Some(100_000_000));
    }

    #[test]
    fn vlans_are_kept_short() {
        let of = |all: &[u16]| ranges(&all.iter().copied().collect());
        assert_eq!(of(&[]), "");
        assert_eq!(of(&[10, 20, 21, 22, 40]), "10,20-22,40");
        assert_eq!(ranges(&(1..=4094).collect()), "1-4094");
        let long = ranges(&(1..=4094).step_by(2).collect());
        assert!(long.chars().count() <= MAX_VLANS && long.ends_with(",…"));
        assert_eq!(bits(&[0x80, 0x01], 1).collect::<Vec<_>>(), [1, 16]);
    }

    #[test]
    fn counters_for_show_are_not_used() {
        let (zero, n, w) = (Value::Counter64(0), Value::Counter32(5), Value::Counter64(9));
        let narrow = Some(Count {
            value: 5,
            wide: false,
        });
        assert_eq!(choose(Some(&zero), Some(&n)), narrow);
        assert_eq!(choose(None, Some(&n)), narrow);
        assert_eq!(choose(Some(&w), Some(&n)).map(|c| c.wide), Some(true));
        assert_eq!(choose(None, None), None);
    }

    #[test]
    fn a_mac_of_zeros_is_none() {
        assert_eq!(mac(&Value::Bytes(vec![0; 6])), None);
        assert_eq!(
            mac(&Value::Bytes(vec![2, 0, 0, 0, 0, 10])).as_deref(),
            Some("02:00:00:00:00:0a")
        );
        assert_eq!(mac(&Value::Bytes(vec![1, 2])), None);
    }
}
