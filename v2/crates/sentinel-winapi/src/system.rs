use std::io;

use windows_sys::Wdk::System::SystemInformation::{
    NtQuerySystemInformation, SystemProcessorPerformanceInformation,
};
use windows_sys::Win32::Foundation::FILETIME;
use windows_sys::Win32::System::SystemInformation::{GetSystemFirmwareTable, RSMB};
use windows_sys::Win32::System::Threading::GetSystemTimes;
use windows_sys::Win32::System::WindowsProgramming::SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION;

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

/// The same for each core. Of a server with more than 64, those of the group of
/// 64 that this program runs in.
pub fn core_times() -> io::Result<Vec<CpuTimes>> {
    const MOST: usize = 64;
    const ONE: usize = size_of::<SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION>();
    let mut cores = [SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION::default(); MOST];
    let mut written = 0;
    // SAFETY: the buffer and `written` are local values that outlive the call,
    // and the size is the buffer's real one.
    let status = unsafe {
        NtQuerySystemInformation(
            SystemProcessorPerformanceInformation,
            cores.as_mut_ptr().cast(),
            (ONE * MOST) as u32,
            &mut written,
        )
    };
    if status < 0 {
        return Err(io::Error::other(format!("status {status:#010x}")));
    }
    let count = (written as usize / ONE).min(MOST);
    let steps = |t: i64| u64::try_from(t).unwrap_or(0);
    Ok(cores[..count]
        .iter()
        .map(|c| CpuTimes {
            idle: steps(c.IdleTime),
            // Kernel time has the idle time in it.
            total: steps(c.KernelTime).saturating_add(steps(c.UserTime)),
        })
        .collect())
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
