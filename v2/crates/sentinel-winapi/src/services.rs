//! The services of Windows, as its service manager lists them. Anyone who is
//! signed in may ask.

use std::io;

use windows_sys::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_MORE_DATA};
use windows_sys::Win32::System::Services::{
    CloseServiceHandle, ENUM_SERVICE_STATUS_PROCESSW, EnumServicesStatusExW, OpenSCManagerW, OpenServiceW,
    QUERY_SERVICE_CONFIGW, QueryServiceConfig2W, QueryServiceConfigW, SC_ENUM_PROCESS_INFO, SC_HANDLE,
    SC_MANAGER_CONNECT, SC_MANAGER_ENUMERATE_SERVICE, SERVICE_AUTO_START,
    SERVICE_CONFIG_DELAYED_AUTO_START_INFO, SERVICE_CONFIG_TRIGGER_INFO, SERVICE_CONTINUE_PENDING,
    SERVICE_DELAYED_AUTO_START_INFO, SERVICE_QUERY_CONFIG, SERVICE_RUNNING, SERVICE_START_PENDING,
    SERVICE_STATE_ALL, SERVICE_STOPPED, SERVICE_TRIGGER_INFO, SERVICE_WIN32,
};

/// The types of those that each person who signs in has of their own.
const PERSONAL: u32 = 0x40 | 0x80;
/// What one call lists at most, says Windows.
const MOST: usize = 256 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceNow {
    Running,
    Starting,
    Stopped,
    /// Paused, or about to stop.
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowsService {
    /// `Spooler`.
    pub name: String,
    /// `Print Spooler`, in the language of Windows.
    pub title: String,
    pub now: ServiceNow,
    /// The number of its program; 0 when it does not run.
    pub pid: u32,
    /// Why it stopped: 0 is as it should be, 1077 is not started since Windows did.
    pub code: u32,
}

/// How Windows starts a service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Start {
    /// With Windows.
    pub automatic: bool,
    /// Some minutes later than the others.
    pub delayed: bool,
    /// Also, or only, when something happens; it may stop when that is over.
    pub triggers: bool,
}

/// A connection to the service manager.
#[derive(Debug)]
pub struct Services(Handle);

impl Services {
    pub fn connect() -> io::Result<Self> {
        let rights = SC_MANAGER_CONNECT | SC_MANAGER_ENUMERATE_SERVICE;
        // SAFETY: null means this computer, and its only list of services.
        let handle = unsafe { OpenSCManagerW(std::ptr::null(), std::ptr::null(), rights) };
        Handle::of(handle).map(Self)
    }

    /// All but drivers and those of a person.
    pub fn all(&self) -> io::Result<Vec<WindowsService>> {
        let mut found = Vec::new();
        let mut buffer = Buffer::new(MOST);
        // Where the next call goes on; 0 again after the last one.
        let mut resume = 0;
        loop {
            let (mut needed, mut count) = (0, 0);
            // SAFETY: the buffer is as long as is said; it and the three
            // numbers outlive the call. Null: of any group.
            let ok = unsafe {
                EnumServicesStatusExW(
                    self.0.0,
                    SC_ENUM_PROCESS_INFO,
                    SERVICE_WIN32,
                    SERVICE_STATE_ALL,
                    buffer.start(),
                    buffer.bytes(),
                    &mut needed,
                    &mut count,
                    &mut resume,
                    std::ptr::null(),
                )
            };
            let more = ok == 0;
            if more {
                let error = io::Error::last_os_error();
                if error.raw_os_error() != Some(ERROR_MORE_DATA as i32) || count == 0 {
                    return Err(error);
                }
            }
            let first = buffer.0.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>();
            // SAFETY: the call wrote `count` of them from the start, which is
            // aligned for them; the buffer does not change while `rows` is used.
            let rows = unsafe { std::slice::from_raw_parts(first, count as usize) };
            for row in rows {
                let status = &row.ServiceStatusProcess;
                if status.dwServiceType & PERSONAL != 0 {
                    continue;
                }
                found.push(WindowsService {
                    name: buffer.text(row.lpServiceName),
                    title: buffer.text(row.lpDisplayName),
                    now: match status.dwCurrentState {
                        SERVICE_RUNNING => ServiceNow::Running,
                        SERVICE_START_PENDING | SERVICE_CONTINUE_PENDING => ServiceNow::Starting,
                        SERVICE_STOPPED => ServiceNow::Stopped,
                        _ => ServiceNow::Other,
                    },
                    pid: status.dwProcessId,
                    code: status.dwWin32ExitCode,
                });
            }
            if !more {
                return Ok(found);
            }
        }
    }

    /// How the service `name` is started.
    pub fn start_of(&self, name: &str) -> io::Result<Start> {
        let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
        // SAFETY: the connection is open, and `name` ends with a 0 and
        // outlives the call.
        let service = unsafe { OpenServiceW(self.0.0, name.as_ptr(), SERVICE_QUERY_CONFIG) };
        let service = Handle::of(service)?;
        let config = Buffer::asked(|buffer, size, needed| {
            // SAFETY: the service is open, and the buffer has `size` bytes.
            unsafe { QueryServiceConfigW(service.0, buffer.cast(), size, needed) }
        })?;
        // SAFETY: the call wrote one of these at the start, aligned for it.
        let config = unsafe { &*config.0.as_ptr().cast::<QUERY_SERVICE_CONFIGW>() };
        let automatic = config.dwStartType == SERVICE_AUTO_START;
        if !automatic {
            return Ok(Start {
                automatic,
                delayed: false,
                triggers: false,
            });
        }
        let more = |what| {
            Buffer::asked(|buffer, size, needed| {
                // SAFETY: as above.
                unsafe { QueryServiceConfig2W(service.0, what, buffer, size, needed) }
            })
        };
        // Without an answer it is taken for one that has neither.
        let delayed = more(SERVICE_CONFIG_DELAYED_AUTO_START_INFO).is_ok_and(|info| {
            // SAFETY: this is what that question writes, aligned for it.
            let info = unsafe { &*info.0.as_ptr().cast::<SERVICE_DELAYED_AUTO_START_INFO>() };
            info.fDelayedAutostart != 0
        });
        let triggers = more(SERVICE_CONFIG_TRIGGER_INFO).is_ok_and(|info| {
            // SAFETY: as above.
            let info = unsafe { &*info.0.as_ptr().cast::<SERVICE_TRIGGER_INFO>() };
            info.cTriggers > 0
        });
        Ok(Start {
            automatic,
            delayed,
            triggers,
        })
    }
}

/// Closed at the end.
#[derive(Debug)]
struct Handle(SC_HANDLE);

impl Handle {
    fn of(handle: SC_HANDLE) -> io::Result<Self> {
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(handle))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: it was opened by the service manager, and is closed once.
        unsafe { CloseServiceHandle(self.0) };
    }
}

/// Room for an answer: a structure, and behind it the texts that it points to.
/// Numbers of 8 bytes, so that it is aligned for each of them, and all 0.
struct Buffer(Vec<u64>);

impl Buffer {
    fn new(bytes: usize) -> Self {
        Self(vec![0; bytes.div_ceil(8)])
    }

    fn start(&mut self) -> *mut u8 {
        self.0.as_mut_ptr().cast()
    }

    fn bytes(&self) -> u32 {
        (self.0.len() * 8) as u32
    }

    /// The answer to a question that says how much room it needs.
    fn asked(ask: impl Fn(*mut u8, u32, *mut u32) -> i32) -> io::Result<Self> {
        // Most need less. More than any of the structures here.
        let mut buffer = Self::new(1024);
        for _ in 0..3 {
            let mut needed = 0;
            let size = buffer.bytes();
            if ask(buffer.start(), size, &mut needed) != 0 {
                return Ok(buffer);
            }
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(ERROR_INSUFFICIENT_BUFFER as i32) {
                return Err(error);
            }
            buffer = Self::new((needed as usize).clamp(1024, MOST));
        }
        Err(io::Error::other("the answer grows and grows"))
    }

    /// The text that a pointer into this buffer leads to; empty for any other.
    fn text(&self, at: *const u16) -> String {
        let bytes = self.0.len() * 8;
        let from = (at as usize).wrapping_sub(self.0.as_ptr() as usize);
        if from >= bytes || !from.is_multiple_of(2) {
            return String::new();
        }
        let start = self.0.as_ptr().cast::<u16>();
        // SAFETY: the same memory and length, all of it written, read as
        // smaller numbers while `self` is borrowed.
        let all = unsafe { std::slice::from_raw_parts(start, bytes / 2) };
        let text = all[from / 2..].split(|c| *c == 0).next();
        String::from_utf16_lossy(text.unwrap_or_default())
    }
}
