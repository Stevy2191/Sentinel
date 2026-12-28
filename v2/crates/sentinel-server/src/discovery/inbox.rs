//! From a found device to a host: for people who press Add (`api::found`)
//! and for rules that add by themselves ([`super::auto`]).

use std::collections::{BTreeMap, BTreeSet};

use sentinel_store::StoreError;
use sentinel_store::discovery::{self as store, Found, Row, Which};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgConnection;
use utoipa::ToSchema;

use super::{TOP, policy};
use crate::api::devices::first_label;
use crate::hosts::{CheckMode, HostInput, HostKind, MAX_ADDRESSES};
use crate::services::ServiceInput;

/// A check that a found device gets when it is added.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct FoundCheck {
    /// Its name. The last part can be text from the device.
    pub name: String,
    /// What runs it, such as `icmp` or `snmp`.
    pub kind: String,
    /// Its settings.
    #[schema(value_type = Object)]
    pub params: Value,
}

/// What to do otherwise than proposed.
#[derive(Debug, Clone, Copy, Default)]
pub struct Wish<'a> {
    /// Another name.
    pub name: Option<&'a str>,
    /// Another type.
    pub kind: Option<HostKind>,
    /// Only the checks with these names.
    pub checks: Option<&'a [String]>,
}

/// Where it goes: its folder may be gone since.
pub fn folder_of(r: &Row) -> i64 {
    r.found.folder_id.unwrap_or(TOP)
}

/// The checks it is proposed for.
pub fn checks_of(r: &Row) -> Vec<FoundCheck> {
    serde_json::from_value(r.found.checks.clone()).unwrap_or_default()
}

/// What it is called by default.
pub fn name_of(f: &Found) -> String {
    let said = [f.dns.as_deref(), f.facts.get("name").map(String::as_str)];
    said.into_iter()
        .flatten()
        .find_map(first_label)
        .or_else(|| f.netbios.clone())
        .unwrap_or_else(|| f.is.address.clone())
}

/// A found device as a host, with its checks. `shared` are addresses that
/// others have too, such as those of containers inside.
pub fn as_host(
    r: &Row,
    wish: Wish<'_>,
    shared: &BTreeSet<String>,
) -> Result<(HostInput, Vec<ServiceInput>), String> {
    let mut checks = checks_of(r);
    if let Some(only) = wish.checks {
        checks.retain(|c| only.contains(&c.name));
    }
    let services = checks
        .into_iter()
        .map(|c| serde_json::from_value(json!({"name": c.name, "kind": c.kind, "params": c.params})))
        .collect::<Result<Vec<ServiceInput>, _>>()
        .map_err(|e| e.to_string())?;
    let f = &r.found;
    // What does not answer to a ping is up as long as its port answers.
    let port = f
        .services
        .iter()
        .filter(|s| *s != policy::SNMP)
        .find_map(|s| policy::find(s));
    let port = port.filter(|_| f.via.iter().any(|v| v == "ports"));
    let kind = match f.kind.as_str() {
        "network" => HostKind::Network,
        "ups" => HostKind::Ups,
        "printer" => HostKind::Printer,
        _ => HostKind::Device,
    };
    let host = HostInput {
        name: wish.name.map(str::to_owned).unwrap_or_else(|| name_of(&r.found)),
        kind: Some(wish.kind.unwrap_or(kind)),
        dns_name: f.dns.clone(),
        address: Some(f.is.address.clone()),
        addresses: f
            .is
            .addresses
            .iter()
            .filter(|a| !shared.contains(*a))
            .take(MAX_ADDRESSES)
            .cloned()
            .collect(),
        check_mode: if port.is_some() {
            CheckMode::Tcp
        } else {
            CheckMode::Icmp
        },
        check_port: port.map(|l| l.port),
        ..HostInput::default()
    };
    Ok((host, services))
}

/// Addresses that more than one device has.
pub async fn shared(conn: &mut PgConnection) -> Result<BTreeSet<String>, StoreError> {
    let mut times: BTreeMap<String, usize> = BTreeMap::new();
    let all = store::found(conn, &Which::default()).await?;
    let hosts = store::host_addresses(conn).await?;
    let of_found = all.into_iter().flat_map(|r| {
        let is = r.found.is;
        is.addresses.into_iter().chain([is.address])
    });
    for a in of_found.chain(hosts.into_keys()) {
        *times.entry(a).or_default() += 1;
    }
    Ok(times
        .into_iter()
        .filter(|(_, n)| *n > 1)
        .map(|(a, _)| a)
        .collect())
}
