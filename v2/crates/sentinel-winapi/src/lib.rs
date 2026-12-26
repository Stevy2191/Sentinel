//! Windows calls that have no safe wrapper, for the agent.
//!
//! This is the only crate of Sentinel that may use `unsafe` (see
//! `docs/dev/agent.md`). Nothing but such calls goes in here: each function
//! is a thin, safe cover over one or two of them, and what the values mean is
//! decided by the caller. On other systems the crate is empty.

#[cfg(windows)]
mod process;
#[cfg(windows)]
pub use process::{OwnUsage, own_usage};

#[cfg(windows)]
mod system;
#[cfg(windows)]
pub use system::{CpuTimes, cpu_times, firmware_table};

#[cfg(windows)]
pub mod service;
