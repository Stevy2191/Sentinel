use std::io;

use windows::Win32::Foundation::VARIANT_FALSE;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::System::UpdateAgent::{
    AutomaticUpdates, IAutomaticUpdates2, IUpdate, IUpdateSearcher, IUpdateSession, UpdateSession,
    uoInstallation,
};
use windows::Win32::System::Variant::VARIANT;
use windows::core::BSTR;
use windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, KEY_READ, RegCloseKey, RegOpenKeyExW};

/// So many entries of the history are read, the newest first.
const PAST: i32 = 60;

/// An update that Windows would install.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaitingUpdate {
    pub title: String,
    /// The numbers of its articles, without `KB`.
    pub articles: Vec<String>,
    /// The ids of its categories: names are in the language of the system.
    pub categories: Vec<String>,
    /// `Critical`, `Important` and so on, or nothing.
    pub severity: String,
}

/// An update that was installed, or not.
#[derive(Debug, Clone, PartialEq)]
pub struct PastUpdate {
    pub title: String,
    /// Days since the end of 1899, in UTC.
    pub at: f64,
    /// 2 is done, 3 done with errors, 4 failed, 5 stopped.
    pub result: i32,
    pub error: i32,
}

/// What Windows Update knows, without asking anybody.
#[derive(Debug, Clone, PartialEq)]
pub struct Updates {
    pub waiting: Vec<WaitingUpdate>,
    pub past: Vec<PastUpdate>,
    /// When it last asked for new ones; days as above.
    pub looked: Option<f64>,
}

/// Calls one method of Windows Update.
macro_rules! ask {
    ($call:expr) => {{
        // SAFETY: these interfaces are counted references that live until they
        // are dropped, COM is started for this thread before the first one is
        // made, and all that they are given are values that outlive the call.
        unsafe { $call }
    }};
}

/// Takes seconds, sometimes a minute. For a program that ends afterward: COM
/// stays on for the thread, and Windows Update takes memory.
pub fn updates() -> io::Result<Updates> {
    ask!(CoInitializeEx(None, COINIT_MULTITHREADED)).ok()?;
    let session: IUpdateSession = ask!(CoCreateInstance(&UpdateSession, None, CLSCTX_INPROC_SERVER))?;
    let searcher = ask!(session.CreateUpdateSearcher())?;
    ask!(searcher.SetOnline(VARIANT_FALSE))?;
    let wanted = BSTR::from("IsInstalled=0 and IsHidden=0 and BrowseOnly=0");
    let found = ask!(searcher.Search(&wanted))?;
    let list = ask!(found.Updates())?;
    let mut waiting = Vec::new();
    for n in 0..ask!(list.Count())? {
        waiting.push(one(&ask!(list.get_Item(n))?)?);
    }
    Ok(Updates {
        waiting,
        past: past(&searcher)?,
        // Without it the others are still true.
        looked: looked().ok().flatten(),
    })
}

fn one(update: &IUpdate) -> windows::core::Result<WaitingUpdate> {
    let ids = ask!(update.KBArticleIDs())?;
    let mut articles = Vec::new();
    for n in 0..ask!(ids.Count())? {
        articles.push(ask!(ids.get_Item(n))?.to_string());
    }
    let all = ask!(update.Categories())?;
    let mut categories = Vec::new();
    for n in 0..ask!(all.Count())? {
        let category = ask!(all.get_Item(n))?;
        categories.push(ask!(category.CategoryID())?.to_string());
    }
    Ok(WaitingUpdate {
        title: ask!(update.Title())?.to_string(),
        articles,
        categories,
        severity: ask!(update.MsrcSeverity()).unwrap_or_default().to_string(),
    })
}

fn past(searcher: &IUpdateSearcher) -> windows::core::Result<Vec<PastUpdate>> {
    let count = ask!(searcher.GetTotalHistoryCount())?.min(PAST);
    let mut past = Vec::new();
    // It refuses to be asked for none.
    if count < 1 {
        return Ok(past);
    }
    let list = ask!(searcher.QueryHistory(0, count))?;
    for n in 0..ask!(list.Count())? {
        let entry = ask!(list.get_Item(n))?;
        if ask!(entry.Operation())? == uoInstallation {
            past.push(PastUpdate {
                title: ask!(entry.Title())?.to_string(),
                at: ask!(entry.Date())?,
                result: ask!(entry.ResultCode())?.0,
                error: ask!(entry.HResult())?,
            });
        }
    }
    Ok(past)
}

fn looked() -> windows::core::Result<Option<f64>> {
    let all: IAutomaticUpdates2 = ask!(CoCreateInstance(&AutomaticUpdates, None, CLSCTX_INPROC_SERVER))?;
    let results = ask!(all.Results())?;
    let at: VARIANT = ask!(results.LastSearchSuccessDate())?;
    // It is empty when Windows never asked.
    Ok(f64::try_from(&at).ok().filter(|days| *days > 1.0))
}

/// Whether what was installed waits for a restart of the system.
pub fn restart_waits() -> bool {
    [
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired",
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\RebootPending",
    ]
    .into_iter()
    .any(is_there)
}

/// A key that may not be read is there too.
fn is_there(key: &str) -> bool {
    let name: Vec<u16> = key.encode_utf16().chain([0]).collect();
    let mut opened = std::ptr::null_mut();
    // SAFETY: the name ends with a zero, and both it and `opened` outlive the call.
    let error = unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, name.as_ptr(), 0, KEY_READ, &mut opened) };
    if error == 0 {
        // SAFETY: it was opened above and is closed once.
        unsafe { RegCloseKey(opened) };
    }
    error != ERROR_FILE_NOT_FOUND
}
