//! Asks network devices over SNMP (v1, v2c and v3).
//!
//! This crate is the only one that talks to the SNMP library, and it only
//! reads: nothing here can change a device, and `tests/read_only.rs` keeps
//! it so. It also decides, for every caller, what one device may cost:
//! requests go out one at a time, retries are ours, a poll has a deadline and
//! a number of values it cannot pass.
//!
//! Developer notes: `v2/docs/dev/snmp.md`.

mod device;
mod error;
mod login;
mod value;

pub use async_snmp::Oid;
pub use device::{Device, Hello, Limits, Snmp, Table, Walk};
pub use error::SnmpError;
pub use login::{Auth, Login, Privacy};
pub use value::{Value, unseen};

/// `1.3.6.1.2.1.1`: the system group.
pub const SYSTEM: [u32; 7] = [1, 3, 6, 1, 2, 1, 1];
