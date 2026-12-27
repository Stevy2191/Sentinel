use std::io;

use windows_sys::Win32::Foundation::FILETIME;
use windows_sys::Win32::System::SystemInformation::{GetSystemFirmwareTable, RSMB};
use windows_sys::Win32::System::Threading::GetSystemTimes;

/// Processor time of the whole system since it started, over all cores, in
/// steps of 100 nanoseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpuTimes {
    pub idle: u64,
    /// Everything, idle time too.
    pub total: u64,
}

/// Asks Windows how busy the processors were.
pub fn cpu_times() -> io::Result<CpuTimes> {
    let zero = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut idle, mut kernel, mut user) = (zero, zero, zero);
    // SAFETY: the three pointers are to local values that outlive the call.
    let ok = unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    let steps = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    Ok(CpuTimes {
        idle: steps(idle),
        // Kernel time has the idle time in it.
        total: steps(kernel).saturating_add(steps(user)),
    })
}

/// What the machine's firmware says about it (SMBIOS), as Windows hands it out.
pub fn firmware_table() -> io::Result<Vec<u8>> {
    // SAFETY: with no buffer and a size of 0 nothing is written; the call says
    // how large the table is.
    let size = unsafe { GetSystemFirmwareTable(RSMB, 0, std::ptr::null_mut(), 0) };
    if size == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut table = vec![0; size as usize];
    // SAFETY: the buffer is `size` bytes long and outlives the call, so nothing
    // is written beyond it.
    let written = unsafe { GetSystemFirmwareTable(RSMB, 0, table.as_mut_ptr(), size) };
    if written == 0 || written > size {
        return Err(io::Error::last_os_error());
    }
    table.truncate(written as usize);
    Ok(table)
}
