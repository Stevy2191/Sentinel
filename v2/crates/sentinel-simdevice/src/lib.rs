//! Simulated SNMP devices, for tests, load runs and trying things out, and
//! the scrubbing of recordings from real ones. Never part of a release.
//! Developer notes: `v2/docs/dev/simulated-devices.md`.

pub mod device;
pub mod made;
pub mod nonsense;
pub mod scrub;
pub mod serve;
pub mod snmprec;

pub use async_snmp::{ErrorStatus, Value};
pub use device::{Cell, Device, Quirks, Tree};
pub use serve::{Access, Serving, User, serve};
