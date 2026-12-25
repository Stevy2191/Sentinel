//! The MIB library of Sentinel 2 (phase 3, G1): files that give SNMP values
//! their names, types and descriptions. A few from the IETF ship; people add
//! those of their vendors. Nothing here reads a disk or a device. What a file
//! says is untrusted. Developer notes: `v2/docs/dev/mibs.md`.

mod read;
mod tree;
mod unpack;

pub use read::{Mibs, Module, Problem, ReadError, Text, modules_in, shipped, text};
pub use tree::{Entry, Kind, Name};
pub use unpack::{Limits, Unpacked, unpack};
