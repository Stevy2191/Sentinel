//! With answers that are made up after the documentation of Proxmox
//! (`made-up`). What is asked over the network is tested in
//! `sentinel-server/tests/virt.rs`.

use serde_json::json;

use super::*;

fn answer(text: &str) -> Value {
    let all: Value = serde_json::from_str(text).unwrap_or_default();
    all.get("data").cloned().unwrap_or_default()
}

fn rows(text: &str) -> Rows {
    answer(text).as_array().cloned().unwrap_or_default()
}

fn at() -> Address {
    Address::parse("https://pve-01.example.org", 8006).unwrap_or_else(|e| panic!("{e}"))
}

fn resources() -> Rows {
    rows(include_str!("../../made-up/resources.json"))
}

fn status() -> Rows {
    rows(include_str!("../../made-up/status.json"))
}

fn now(resources: &Rows) -> Now {
    read(
        &at(),
        resources,
        &status(),
        &rows(include_str!("../../made-up/ha.json")),
    )
}

#[test]
fn a_cluster_is_read() {
    let now = now(&resources());
    assert_eq!(
        (now.name.as_str(), now.quorum, now.single()),
        ("lab", Some(true), false)
    );
    let nodes: Vec<(&str, String)> = now
        .nodes
        .iter()
        .map(|n| {
            (
                n.name.as_str(),
                n.address.map(|a| a.to_string()).unwrap_or_default(),
            )
        })
        .collect();
    assert_eq!(
        nodes,
        [
            ("pve-01", "10.20.0.11".to_owned()),
            ("pve-02", "10.20.0.12".to_owned())
        ]
    );
    assert_eq!(now.nodes[0].cpu, Some(12.0));
    // The template is no machine.
    let ids: Vec<u32> = now.machines.iter().map(|m| m.id).collect();
    assert_eq!(ids, [101, 102, 103, 104, 201]);
    let [dc, files, _, old, dns] = &now.machines[..] else {
        panic!("{now:?}")
    };
    assert_eq!(dc.tags, ["windows", "prod"]);
    assert_eq!((dc.ha.as_deref(), files.ha.as_deref()), (None, Some("started")));
    // Proxmox says 0 for the disk of a VM, which is not true.
    assert!(dc.disk.is_none() && dc.disk_size.is_some());
    assert!(dns.container && dns.disk.is_some());
    assert_eq!((old.status, old.cpu, old.uptime), (Status::Stopped, None, None));
}

#[test]
fn shared_storage_is_told_once() {
    let mut all = resources();
    let now_ = now(&all);
    let names: Vec<(&str, Option<&str>)> = now_
        .storages
        .iter()
        .map(|s| (s.name.as_str(), s.node.as_deref()))
        .collect();
    assert_eq!(
        names,
        [
            ("backup-nas", None),
            ("local", Some("pve-01")),
            ("local", Some("pve-02")),
            ("local-zfs", Some("pve-01")),
            ("local-zfs", Some("pve-02")),
        ]
    );
    assert_eq!(now_.storages[0].kind, "NFS");
    // One node that does not reach it is enough.
    for r in &mut all {
        if text(r, "id") == Some("storage/pve-02/backup-nas") {
            r["status"] = json!("unknown");
        }
    }
    assert!(!now(&all).storages[0].active);
}

#[test]
fn a_node_that_is_gone_says_nothing() {
    let mut all = resources();
    for r in &mut all {
        if text(r, "id") == Some("node/pve-02") {
            r["status"] = json!("offline");
        }
    }
    let now = now(&all);
    assert!(!now.nodes[1].online && now.nodes[1].memory.is_none());
    let print = now.machines.iter().find(|m| m.id == 103);
    assert_eq!(print.map(|m| m.status), Some(Status::Unknown));
    assert!(now.storages.iter().all(|s| s.node.as_deref() != Some("pve-02")));
}

#[test]
fn a_node_alone_is_no_cluster() {
    let mut all = resources();
    all.retain(|r| text(r, "node") == Some("pve-01"));
    let mut status = status();
    status.retain(|r| text(r, "name") == Some("pve-01"));
    let now = read(&at(), &all, &status, &Rows::new());
    assert!(now.single());
    assert_eq!(now.name, "pve-01");
}

#[test]
fn nonsense_is_left_out() {
    let odd = vec![
        json!({"type": "qemu"}),
        json!({"type": "qemu", "vmid": -3, "node": "pve-01"}),
        json!({"type": "qemu", "vmid": "abc", "node": "pve-01"}),
        json!({"type": "node"}),
        json!({"type": "storage", "storage": 7}),
        json!("text"),
        json!({"type": "node", "node": "a\nb", "status": "online", "mem": "x", "maxmem": -1}),
    ];
    let now = read(&at(), &odd, &Rows::new(), &Rows::new());
    assert!(now.machines.is_empty() && now.storages.is_empty());
    assert_eq!((now.nodes.len(), now.nodes[0].name.as_str()), (1, "a b"));
    assert!(now.nodes[0].memory.is_none());
}

#[test]
fn who_a_machine_is() {
    let config = answer(include_str!("../../made-up/config-101.json"));
    let who = identity(&config);
    assert_eq!(who.uuid.as_deref(), Some("4c4c4544-0042-3010-8051-b4c04f4d3332"));
    assert_eq!(who.macs, ["bc:24:11:00:01:01"]);
    assert!(has_agent(&config));
    assert!(!has_agent(&json!({"agent": "0"})) && !has_agent(&json!({})));
    assert!(has_agent(&json!({"agent": 1})) && has_agent(&json!({"agent": "1,type=virtio"})));
    let said = answer(include_str!("../../made-up/agent-101.json"));
    let ips = |v: Vec<IpAddr>| v.iter().map(ToString::to_string).collect::<Vec<_>>();
    assert_eq!(ips(addresses(&said, &who.macs)), ["10.20.1.10"]);
    // The bridge that Docker made inside is no address of the machine.
    let said = answer(include_str!("../../made-up/agent-102.json"));
    assert_eq!(
        ips(addresses(&said, &["bc:24:11:00:01:02".to_owned()])),
        ["10.20.1.20"]
    );

    let config = answer(include_str!("../../made-up/config-201.json"));
    let who = identity(&config);
    assert_eq!(
        (who.uuid, who.macs.as_slice()),
        (None, &["bc:24:11:00:02:01".to_owned()][..])
    );
    assert_eq!(ips(given(&config)), ["10.20.1.53"]);
    let said = answer(include_str!("../../made-up/interfaces-201.json"));
    assert_eq!(ips(addresses(&said, &who.macs)), ["10.20.1.53"]);
}

#[test]
fn the_log_says_how_a_backup_went() {
    let lines = rows(include_str!("../../made-up/log.json"));
    let said: Vec<(u32, bool)> = lines.iter().filter_map(|l| backup_line(text(l, "t")?)).collect();
    assert_eq!(said, [(101, true), (102, false)]);
}

#[test]
fn who_switched_it_off() {
    let task = |kind: &str, status: &str| json!({"type": kind, "status": status, "user": "noc@pve"});
    let noc = Some("noc@pve".to_owned());
    assert_eq!(who_stopped(&task("qmshutdown", "OK")), noc);
    assert_eq!(who_stopped(&task("vzstop", "OK")), noc);
    // It did not work, or it was something else.
    assert_eq!(who_stopped(&task("qmshutdown", "VM quit/powerdown failed")), None);
    assert_eq!(who_stopped(&task("qmstart", "OK")), None);
}
