//! Simulated devices (SNMP, and the command line over SSH), for tests, load
//! runs and trying things out, and
//! the scrubbing of recordings from real ones. Never part of a release.
//! Developer notes: `v2/docs/dev/simulated-devices.md`.

pub mod campus;
pub mod device;
pub mod directory;
pub mod made;
pub mod nonsense;
pub mod scrub;
pub mod serve;
pub mod snmprec;
pub mod ssh;

pub use async_snmp::{ErrorStatus, Value};
pub use device::{Cell, Device, Quirks, Tree};
pub use directory::{ServingDirectory, serve_directory, serve_directory_at};
pub use serve::{Access, Serving, User, serve};
pub use ssh::{Cli, ServingSsh, host_key, serve_ssh, serve_ssh_at};
