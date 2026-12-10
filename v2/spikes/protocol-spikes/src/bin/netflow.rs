//! Spike: netflow_parser on hand-built NetFlow v5 and IPFIX packets.
//!
//! `cargo run --release -p protocol-spikes --bin netflow`
//! Checks decoding, IPFIX template handling (including data that arrives
//! before its template), garbage input, and throughput on one core.

use std::time::Instant;

use netflow_parser::{NetflowPacket, NetflowParser};

fn v5_packet(flows: u16) -> Vec<u8> {
    let mut p = Vec::new();
    p.extend_from_slice(&5u16.to_be_bytes()); // version
    p.extend_from_slice(&flows.to_be_bytes()); // count
    p.extend_from_slice(&1000u32.to_be_bytes()); // sys_uptime
    p.extend_from_slice(&1_765_000_000u32.to_be_bytes()); // unix_secs
    p.extend_from_slice(&0u32.to_be_bytes()); // unix_nsecs
    p.extend_from_slice(&1u32.to_be_bytes()); // flow_sequence
    p.extend_from_slice(&[0, 0]); // engine type/id
    p.extend_from_slice(&0u16.to_be_bytes()); // sampling
    for i in 0..flows {
        p.extend_from_slice(&[10, 20, 1, (i % 250) as u8]); // src 10.20.1.x
        p.extend_from_slice(&[10, 20, 9, 5]); // dst
        p.extend_from_slice(&[0, 0, 0, 0]); // next hop
        p.extend_from_slice(&1u16.to_be_bytes()); // input ifIndex
        p.extend_from_slice(&2u16.to_be_bytes()); // output ifIndex
        p.extend_from_slice(&10u32.to_be_bytes()); // packets
        p.extend_from_slice(&15_000u32.to_be_bytes()); // octets
        p.extend_from_slice(&900u32.to_be_bytes()); // first
        p.extend_from_slice(&1000u32.to_be_bytes()); // last
        p.extend_from_slice(&(50_000 + i).to_be_bytes()); // src port
        p.extend_from_slice(&443u16.to_be_bytes()); // dst port
        p.extend_from_slice(&[0, 0x18, 6, 0]); // pad, tcp flags, proto, tos
        p.extend_from_slice(&[0, 0, 0, 0, 24, 24, 0, 0]); // as, masks, pad
    }
    p
}

// IPFIX field (id, length) pairs: src/dst IPv4, octets, packets, proto, ports.
const FIELDS: [(u16, u16); 7] = [(8, 4), (12, 4), (1, 8), (2, 8), (4, 1), (7, 2), (11, 2)];

fn ipfix_message(sets: &[u8], seq: u32) -> Vec<u8> {
    let mut m = Vec::new();
    m.extend_from_slice(&10u16.to_be_bytes());
    m.extend_from_slice(&((16 + sets.len()) as u16).to_be_bytes());
    m.extend_from_slice(&1_765_000_000u32.to_be_bytes());
    m.extend_from_slice(&seq.to_be_bytes());
    m.extend_from_slice(&42u32.to_be_bytes()); // observation domain
    m.extend_from_slice(sets);
    m
}

fn ipfix_template() -> Vec<u8> {
    let mut s = Vec::new();
    s.extend_from_slice(&2u16.to_be_bytes()); // template set
    s.extend_from_slice(&((4 + 4 + FIELDS.len() * 4) as u16).to_be_bytes());
    s.extend_from_slice(&256u16.to_be_bytes()); // template id
    s.extend_from_slice(&(FIELDS.len() as u16).to_be_bytes());
    for (id, len) in FIELDS {
        s.extend_from_slice(&id.to_be_bytes());
        s.extend_from_slice(&len.to_be_bytes());
    }
    ipfix_message(&s, 1)
}

fn ipfix_data(records: u16) -> Vec<u8> {
    let rec_len: usize = FIELDS.iter().map(|f| f.1 as usize).sum();
    let mut s = Vec::new();
    s.extend_from_slice(&256u16.to_be_bytes());
    s.extend_from_slice(&((4 + rec_len * records as usize) as u16).to_be_bytes());
    for i in 0..records {
        s.extend_from_slice(&[10, 20, 2, (i % 250) as u8]);
        s.extend_from_slice(&[203, 0, 113, 7]);
        s.extend_from_slice(&9_000u64.to_be_bytes());
        s.extend_from_slice(&6u64.to_be_bytes());
        s.push(17);
        s.extend_from_slice(&(40_000 + i).to_be_bytes());
        s.extend_from_slice(&53u16.to_be_bytes());
    }
    ipfix_message(&s, 2)
}

fn count_flows(packets: &[NetflowPacket]) -> usize {
    packets
        .iter()
        .map(|p| match p {
            NetflowPacket::V5(v5) => v5.flowsets.len(),
            NetflowPacket::IPFix(ix) => format!("{ix:?}").matches("SourceIpv4address").count(),
            _ => 0,
        })
        .sum()
}

fn main() {
    // v5 decode
    let v5 = v5_packet(30);
    let r = NetflowParser::default().parse_bytes(&v5);
    match r.packets.first() {
        Some(NetflowPacket::V5(p)) => {
            let f = &p.flowsets[0];
            println!(
                "v5: {} flows, first {}:{} -> {}:{} {} bytes, error={:?}",
                p.flowsets.len(),
                f.src_addr,
                f.src_port,
                f.dst_addr,
                f.dst_port,
                f.d_octets,
                r.error
            );
        }
        other => println!("v5: unexpected {other:?} error={:?}", r.error),
    }

    // IPFIX: template then data
    let mut parser = NetflowParser::default();
    let t = parser.parse_bytes(&ipfix_template());
    let d = parser.parse_bytes(&ipfix_data(20));
    println!(
        "ipfix template-then-data: {} records decoded, errors {:?} / {:?}",
        count_flows(&d.packets),
        t.error,
        d.error
    );

    // IPFIX: data before template (exporter restart). Default parser vs
    // one with pending-flow caching.
    let mut cold = NetflowParser::default();
    let d = cold.parse_bytes(&ipfix_data(20));
    println!(
        "ipfix data-before-template (default): {} records, error={:?}",
        count_flows(&d.packets),
        d.error.map(|e| e.to_string())
    );

    // Garbage must not panic.
    let mut junk = NetflowParser::default();
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut errors = 0;
    for _ in 0..20_000 {
        let len = (seed % 1400) as usize;
        let mut buf = Vec::with_capacity(len);
        for _ in 0..len {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            buf.push(seed as u8);
        }
        // Make some look like real headers so the deeper paths are hit.
        if buf.len() > 2 {
            buf[0] = 0;
            buf[1] = [5u8, 9, 10][(seed % 3) as usize];
        }
        if junk.parse_bytes(&buf).error.is_some() {
            errors += 1;
        }
    }
    println!("garbage: 20000 random packets, no panic, {errors} reported errors");

    // Throughput on one core.
    let mut parser = NetflowParser::default();
    let n = 200_000;
    let start = Instant::now();
    let mut flows = 0usize;
    for _ in 0..n {
        let r = parser.parse_bytes(&v5);
        if let Some(NetflowPacket::V5(p)) = r.packets.first() {
            flows += p.flowsets.len();
        }
    }
    let secs = start.elapsed().as_secs_f64();
    println!(
        "v5 throughput: {flows} flows in {secs:.2}s = {:.0} flows/s on one core",
        flows as f64 / secs
    );

    let mut parser = NetflowParser::default();
    let _ = parser.parse_bytes(&ipfix_template());
    let data = ipfix_data(40);
    let start = Instant::now();
    let mut recs = 0usize;
    for _ in 0..n {
        recs += parser.parse_bytes(&data).packets.len() * 40;
    }
    let secs = start.elapsed().as_secs_f64();
    println!(
        "ipfix throughput: {recs} records in {secs:.2}s = {:.0} records/s on one core",
        recs as f64 / secs
    );
}
