use std::fs::OpenOptions;
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;

use windows_sys::Win32::Foundation::{ERROR_MORE_DATA, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    FindFirstVolumeW, FindNextVolumeW, FindVolumeClose, GetDiskFreeSpaceExW, GetDriveTypeW,
    GetVolumePathNamesForVolumeNameW,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Ioctl::{DISK_PERFORMANCE, IOCTL_DISK_PERFORMANCE};

/// `DRIVE_FIXED`: not a stick, a CD or a share.
const FIXED: u32 = 3;
/// A volume's name is `\\?\Volume{...}\`, 49 letters.
const NAME: usize = 64;
/// More than this many disks is nothing for one server.
const MOST: u32 = 64;

/// A file system of this server's own disks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Volume {
    /// `C:\`, or the folder it is mounted in.
    pub path: String,
    pub total: u64,
    pub free: u64,
}

/// The file systems that have a place, such as a drive letter. One that cannot
/// say how full it is, such as a locked one, is left out.
pub fn volumes() -> io::Result<Vec<Volume>> {
    let mut name = [0u16; NAME];
    // SAFETY: the buffer is a local value that outlives the call, and its real
    // size is given.
    let search = unsafe { FindFirstVolumeW(name.as_mut_ptr(), NAME as u32) };
    if search == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    let mut found = Vec::new();
    loop {
        found.extend(volume(&name));
        // SAFETY: the handle is the one from above and still open; the buffer
        // as there.
        let more = unsafe { FindNextVolumeW(search, name.as_mut_ptr(), NAME as u32) };
        if more == 0 {
            break;
        }
    }
    // SAFETY: the handle is open, and not used after this.
    unsafe { FindVolumeClose(search) };
    Ok(found)
}

/// `name` ends with a 0.
fn volume(name: &[u16; NAME]) -> Option<Volume> {
    if name.last() != Some(&0) {
        return None;
    }
    // A drive letter is the shortest.
    let path = places(name).ok()?.into_iter().min_by_key(String::len)?;
    let wide: Vec<u16> = path.encode_utf16().chain([0]).collect();
    // SAFETY: `wide` ends with a 0 and outlives the call.
    let kind = unsafe { GetDriveTypeW(wide.as_ptr()) };
    if kind != FIXED {
        return None;
    }
    let (mut own, mut total, mut free) = (0, 0, 0);
    // SAFETY: `wide` as above, and the three pointers are to local values that
    // outlive the call.
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut own, &mut total, &mut free) };
    (ok != 0).then_some(Volume { path, total, free })
}

/// Where a volume is: drive letters and folders.
fn places(name: &[u16; NAME]) -> io::Result<Vec<String>> {
    let mut buffer = vec![0u16; 300];
    loop {
        let mut need = 0;
        let size = buffer.len() as u32;
        // SAFETY: `name` ends with a 0 (`volume` looked); the buffer has `size`
        // letters, and both outlive the call.
        let ok =
            unsafe { GetVolumePathNamesForVolumeNameW(name.as_ptr(), buffer.as_mut_ptr(), size, &mut need) };
        if ok != 0 {
            break;
        }
        let e = io::Error::last_os_error();
        if e.raw_os_error() != Some(ERROR_MORE_DATA as i32) || need <= size {
            return Err(e);
        }
        buffer = vec![0; need as usize];
    }
    Ok(buffer
        .split(|c| *c == 0)
        .take_while(|p| !p.is_empty())
        .map(String::from_utf16_lossy)
        .collect())
}

/// What a disk did since Windows started counting. Times are in steps of 100
/// nanoseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskCounters {
    pub read_bytes: i64,
    pub written_bytes: i64,
    pub read_time: i64,
    pub write_time: i64,
    /// Without anything to do.
    pub idle_time: i64,
    /// When this was asked.
    pub at: i64,
    pub reads: u32,
    pub writes: u32,
}

/// The disks by their number, as Disk Management shows it.
pub fn disks() -> Vec<(u32, DiskCounters)> {
    (0..MOST).filter_map(|n| Some((n, counters(n).ok()?))).collect()
}

fn counters(disk: u32) -> io::Result<DiskCounters> {
    // No access to what is on it: only to ask about it, which anyone may.
    let file = OpenOptions::new()
        .access_mode(0)
        .open(format!(r"\\.\PhysicalDrive{disk}"))?;
    let mut said = DISK_PERFORMANCE::default();
    let mut written = 0;
    let size = size_of::<DISK_PERFORMANCE>() as u32;
    let handle: HANDLE = file.as_raw_handle();
    // SAFETY: the handle is open as long as `file`; nothing goes in; `said` and
    // `written` are local values that outlive the call, and `size` is the real
    // size. Without an overlapped structure the call ends when it is done.
    let ok = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_DISK_PERFORMANCE,
            std::ptr::null(),
            0,
            (&raw mut said).cast(),
            size,
            &mut written,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(DiskCounters {
        read_bytes: said.BytesRead,
        written_bytes: said.BytesWritten,
        read_time: said.ReadTime,
        write_time: said.WriteTime,
        idle_time: said.IdleTime,
        at: said.QueryTime,
        reads: said.ReadCount,
        writes: said.WriteCount,
    })
}
