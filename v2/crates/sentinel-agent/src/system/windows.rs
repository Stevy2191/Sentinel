//! How a Windows system is. For now its CPU; the Windows part of D1 adds the
//! rest.

use super::{Snapshot, System, Times};

pub fn read(system: &mut System, out: &mut Snapshot) {
    out.cpu = system
        .try_read("the CPU's use", sentinel_winapi::cpu_times())
        .map(|times| Times {
            idle: times.idle,
            total: times.total,
            iowait: None,
            steal: None,
        });
}
