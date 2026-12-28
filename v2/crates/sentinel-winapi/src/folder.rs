use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;

use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, LocalFree};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo, SDDL_REVISION_1, SE_FILE_OBJECT,
    SetSecurityInfo,
};
use windows_sys::Win32::Security::{
    ACL, DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, IsWellKnownSid, OWNER_SECURITY_INFORMATION,
    PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES,
    WinBuiltinAdministratorsSid, WinLocalSystemSid,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateDirectoryW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
    READ_CONTROL, WRITE_DAC,
};

/// Makes a folder for only those that `who` names, in Windows' own words for
/// it (SDDL), which also name the owner. One that is there gets the same
/// rights, when it is a folder and belongs to the administrators or the
/// system: anyone may make one in `C:\ProgramData`, and put things in it.
pub fn private_folder(path: &Path, who: &str) -> io::Result<()> {
    let rights = Descriptor::parse(who)?;
    let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let new = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: rights.0,
        bInheritHandle: 0,
    };
    // SAFETY: `name` ends with a 0, and it, `new` and what `new` points to
    // outlive the call.
    if unsafe { CreateDirectoryW(name.as_ptr(), &new) } != 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    if error.raw_os_error() != Some(ERROR_ALREADY_EXISTS as i32) {
        return Err(error);
    }
    // From here on it is about what was opened, whatever the name leads to a
    // moment later. A link is opened itself, and not where it leads.
    let folder = OpenOptions::new()
        .access_mode(READ_CONTROL | WRITE_DAC | FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    if !folder.metadata()?.is_dir() {
        return Err(io::Error::other("it is not a folder"));
    }
    if !of_administrators(&folder)? {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "somebody who is not an administrator made it; look at it and delete it",
        ));
    }
    // SAFETY: the handle is open as long as `folder`, and the list belongs to
    // `rights`, which outlives the call. What is null is not to be changed.
    let error = unsafe {
        SetSecurityInfo(
            folder.as_raw_handle(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            rights.list()?,
            std::ptr::null(),
        )
    };
    worked(error)
}

fn of_administrators(folder: &File) -> io::Result<bool> {
    let mut owner: PSID = std::ptr::null_mut();
    let mut all = Descriptor(std::ptr::null_mut());
    // SAFETY: the handle is open as long as `folder`; the two pointers are to
    // local values that outlive the call; null is for what is not asked.
    let error = unsafe {
        GetSecurityInfo(
            folder.as_raw_handle(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut all.0,
        )
    };
    worked(error)?;
    if owner.is_null() {
        return Ok(false);
    }
    let is = |known| {
        // SAFETY: `owner` points into `all`, which is freed after this.
        unsafe { IsWellKnownSid(owner, known) != 0 }
    };
    Ok(is(WinBuiltinAdministratorsSid) || is(WinLocalSystemSid))
}

fn worked(error: u32) -> io::Result<()> {
    match error {
        0 => Ok(()),
        error => Err(io::Error::from_raw_os_error(error as i32)),
    }
}

/// One that Windows made, freed at the end.
pub(crate) struct Descriptor(PSECURITY_DESCRIPTOR);

impl Descriptor {
    pub(crate) fn parse(text: &str) -> io::Result<Self> {
        let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
        let mut made = Self(std::ptr::null_mut());
        // SAFETY: `text` ends with a 0, and both pointers are to local values
        // that outlive the call. Null: its size is not needed.
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                text.as_ptr(),
                SDDL_REVISION_1,
                &mut made.0,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(made)
    }

    pub(crate) fn raw(&self) -> PSECURITY_DESCRIPTOR {
        self.0
    }

    /// Who may do what. Lives as long as this.
    fn list(&self) -> io::Result<*const ACL> {
        let (mut there, mut usual) = (0, 0);
        let mut list: *mut ACL = std::ptr::null_mut();
        // SAFETY: the descriptor is one that Windows made, and the three
        // pointers are to local values that outlive the call.
        let ok = unsafe { GetSecurityDescriptorDacl(self.0, &mut there, &mut list, &mut usual) };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        // Without a list everyone may do everything.
        if there == 0 || list.is_null() {
            return Err(io::Error::other("no rights are named"));
        }
        Ok(list)
    }
}

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: Windows made it with `LocalAlloc`, and this is the only
        // place that frees it. Null does nothing.
        unsafe { LocalFree(self.0) };
    }
}
