use std::io;

use windows_sys::Win32::System::RemoteDesktop::{
    WTS_CURRENT_SERVER_HANDLE, WTS_SESSION_INFOW, WTSActive, WTSDisconnected, WTSEnumerateSessionsW,
    WTSFreeMemory,
};

/// How many people are signed in, at the screen or by Remote Desktop. Also
/// those who closed the window and did not sign out.
pub fn signed_in() -> io::Result<usize> {
    let mut list: *mut WTS_SESSION_INFOW = std::ptr::null_mut();
    let mut count = 0;
    // SAFETY: the two pointers are to local values that outlive the call.
    let ok = unsafe { WTSEnumerateSessionsW(WTS_CURRENT_SERVER_HANDLE, 0, 1, &mut list, &mut count) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    if list.is_null() {
        return Ok(0);
    }
    // SAFETY: the call worked, so there are `count` sessions one after the
    // other until they are freed below; `sessions` is not used after that.
    let sessions = unsafe { std::slice::from_raw_parts(list, count as usize) };
    // Session 0 is that of the services.
    let people = sessions
        .iter()
        .filter(|s| s.SessionId != 0 && [WTSActive, WTSDisconnected].contains(&s.State))
        .count();
    // SAFETY: the list is from `WTSEnumerateSessionsW`, and freed once.
    unsafe { WTSFreeMemory(list.cast()) };
    Ok(people)
}
