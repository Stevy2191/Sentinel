use std::io;
use std::time::Duration;

use windows_sys::Win32::Foundation::FILETIME;
use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

/// What this process has used itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OwnUsage {
    /// Processor time since the process started, over all cores.
    pub cpu: Duration,
    /// Memory in use now (the working set, as Task Manager's details show it).
    pub memory_bytes: u64,
}

/// Asks Windows what this process uses.
pub fn own_usage() -> io::Result<OwnUsage> {
    // SAFETY: takes nothing and cannot fail. The handle it returns is a
    // constant that means "this process" and is never closed.
    let process = unsafe { GetCurrentProcess() };

    let zero = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
    // SAFETY: the handle is valid (above), and the four pointers are to local
    // values that outlive the call.
    let ok = unsafe { GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }

    let size = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    let mut memory = PROCESS_MEMORY_COUNTERS {
        cb: size,
        ..Default::default()
    };
    // SAFETY: the handle is valid, `memory` is a local value that outlives the
    // call, and `size` is its real size, so Windows writes nothing beyond it.
    let ok = unsafe { K32GetProcessMemoryInfo(process, &mut memory, size) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }

    Ok(OwnUsage {
        cpu: duration(kernel) + duration(user),
        memory_bytes: memory.WorkingSetSize as u64,
    })
}

/// A length of time as Windows counts it, in steps of 100 nanoseconds.
fn duration(time: FILETIME) -> Duration {
    let steps = (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
    Duration::from_micros(steps / 10)
}
