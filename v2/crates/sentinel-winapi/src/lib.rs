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
pub use system::{CpuTimes, core_times, cpu_times, firmware_table};

#[cfg(windows)]
mod programs;
#[cfg(windows)]
pub use programs::{Program, programs};

#[cfg(windows)]
mod memory;
#[cfg(windows)]
pub use memory::{Memory, memory, page_files, processes, uptime_ms};

#[cfg(windows)]
mod disks;
#[cfg(windows)]
pub use disks::{DiskCounters, Volume, disks, volumes};

#[cfg(windows)]
mod folder;
#[cfg(windows)]
pub use folder::private_folder;

#[cfg(windows)]
mod network;
#[cfg(windows)]
pub use network::{NetworkCard, network_cards};

#[cfg(windows)]
mod ports;
#[cfg(windows)]
pub use ports::{OpenPort, open_ports};

#[cfg(windows)]
pub mod service;

#[cfg(windows)]
mod services;
#[cfg(windows)]
pub use services::{ServiceNow, Services, Start, WindowsService};

#[cfg(windows)]
mod updates;
#[cfg(windows)]
pub use updates::{PastUpdate, Updates, WaitingUpdate, restart_waits, updates};
