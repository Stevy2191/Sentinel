use std::io;

use windows_sys::Win32::System::ProcessStatus::{
    ENUM_PAGE_FILE_INFORMATION, K32EnumPageFilesW, K32GetPerformanceInfo, PERFORMANCE_INFORMATION,
};
use windows_sys::Win32::System::SystemInformation::{GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows_sys::core::{BOOL, PCWSTR};

/// Memory of the whole system, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Memory {
    pub total: u64,
    /// What programs can still get, with what Windows only keeps to be faster.
    pub available: u64,
}

/// Asks Windows for the memory.
pub fn memory() -> io::Result<Memory> {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: `status` is a local value that outlives the call, and says its
    // own real size.
    let ok = unsafe { GlobalMemoryStatusEx(&mut status) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(Memory {
        total: status.ullTotalPhys,
        available: status.ullAvailPhys,
    })
}

/// How many programs run.
pub fn processes() -> io::Result<u32> {
    Ok(performance()?.ProcessCount)
}

/// The page files together: how many bytes they have, and how many are used.
/// Both 0 when Windows has none.
pub fn page_files() -> io::Result<(u64, u64)> {
    let page = performance()?.PageSize as u64;
    let mut pages = (0u64, 0u64);
    // SAFETY: `add` is only called during this call, and gets back the pointer
    // to `pages`, which outlives it.
    let ok = unsafe { K32EnumPageFilesW(Some(add), (&raw mut pages).cast()) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((pages.0.saturating_mul(page), pages.1.saturating_mul(page)))
}

/// Windows calls this once for each page file.
///
/// # Safety
///
/// Only for `K32EnumPageFilesW` with a pointer to a pair of numbers.
unsafe extern "system" fn add(
    pages: *mut core::ffi::c_void,
    file: *mut ENUM_PAGE_FILE_INFORMATION,
    _: PCWSTR,
) -> BOOL {
    // SAFETY: the pointer is the one that `page_files` gave, to a value that
    // nothing else uses meanwhile.
    let pages = unsafe { pages.cast::<(u64, u64)>().as_mut() };
    // SAFETY: Windows gives a pointer to a filled value, or null.
    let file = unsafe { file.as_ref() };
    if let (Some(pages), Some(file)) = (pages, file) {
        pages.0 = pages.0.saturating_add(file.TotalSize as u64);
        pages.1 = pages.1.saturating_add(file.TotalInUse as u64);
    }
    1
}

fn performance() -> io::Result<PERFORMANCE_INFORMATION> {
    let size = size_of::<PERFORMANCE_INFORMATION>() as u32;
    let mut info = PERFORMANCE_INFORMATION {
        cb: size,
        ..Default::default()
    };
    // SAFETY: `info` is a local value that outlives the call, and `size` is its
    // real size.
    let ok = unsafe { K32GetPerformanceInfo(&mut info, size) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(info)
}

/// Milliseconds since Windows started.
pub fn uptime_ms() -> u64 {
    // SAFETY: takes nothing and cannot fail.
    unsafe { GetTickCount64() }
}
