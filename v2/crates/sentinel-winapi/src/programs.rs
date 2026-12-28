use std::io;

use windows_sys::Wdk::System::SystemInformation::{NtQuerySystemInformation, SystemProcessInformation};

/// A program that runs, and what it has used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    pub pid: u32,
    /// When it started, in steps of 100 nanoseconds.
    pub started: u64,
    /// `sqlservr.exe`.
    pub name: String,
    /// Processor time since then, in the same steps.
    pub cpu: u64,
    /// Bytes that no other program shares.
    pub memory: u64,
}

const TOO_SMALL: i32 = 0xC000_0004_u32 as i32;
const MOST: usize = 64 * 1024 * 1024;

/// All programs that run. Windows tells this about those of others too.
pub fn programs() -> io::Result<Vec<Program>> {
    // Whole numbers, because the list has to begin at a multiple of 8.
    let mut buffer = vec![0u64; 64 * 1024];
    loop {
        let size = size_of_val(buffer.as_slice());
        let mut written = 0;
        // SAFETY: the buffer and `written` are local values that outlive the
        // call, and the size is the buffer's real one.
        let status = unsafe {
            NtQuerySystemInformation(
                SystemProcessInformation,
                buffer.as_mut_ptr().cast(),
                size as u32,
                &mut written,
            )
        };
        if status == TOO_SMALL && size < MOST {
            buffer = vec![0; buffer.len() * 2];
            continue;
        }
        if status < 0 {
            return Err(io::Error::other(format!("status {status:#010x}")));
        }
        let start = buffer.as_ptr() as u64;
        let bytes: Vec<u8> = buffer.iter().flat_map(|n| n.to_le_bytes()).collect();
        return Ok(read(&bytes, start));
    }
}

/// Reads the list without a pointer: each entry says how far the next one is,
/// and where in the list its name is. The places are those of a 64-bit
/// `SYSTEM_PROCESS_INFORMATION`.
fn read(bytes: &[u8], start: u64) -> Vec<Program> {
    let mut all = Vec::new();
    let mut at = 0;
    while let Some((program, next)) = one(bytes, at, start) {
        // Number 0 is the time when nothing ran.
        if program.pid != 0 {
            all.push(program);
        }
        if next == 0 {
            break;
        }
        at += next;
    }
    all
}

fn one(bytes: &[u8], at: usize, start: u64) -> Option<(Program, usize)> {
    let entry = bytes.get(at..)?;
    let n64 = |place: usize| Some(u64::from_le_bytes(entry.get(place..place + 8)?.try_into().ok()?));
    let n32 = |place: usize| Some(u32::from_le_bytes(entry.get(place..place + 4)?.try_into().ok()?));
    let length = usize::from(u16::from_le_bytes(entry.get(56..58)?.try_into().ok()?));
    let name = usize::try_from(n64(64)?.wrapping_sub(start)).ok();
    let name = name.and_then(|from| bytes.get(from..from.checked_add(length)?));
    let (letters, _) = name.unwrap_or_default().as_chunks::<2>();
    let letters: Vec<u16> = letters.iter().map(|c| u16::from_le_bytes(*c)).collect();
    let program = Program {
        pid: n64(80)? as u32,
        started: n64(32)?,
        name: String::from_utf16_lossy(&letters),
        cpu: n64(40)?.saturating_add(n64(48)?),
        memory: n64(8)?,
    };
    Some((program, n32(0)? as usize))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn it_sees_itself() {
        let all = programs().unwrap();
        let me = all.iter().find(|p| p.pid == std::process::id()).unwrap();
        assert!(me.name.ends_with(".exe"), "{me:?}");
        assert!(me.memory > 100_000 && me.started > 0, "{me:?}");
        assert!(all.len() > 5 && all.iter().all(|p| p.pid != 0));
    }

    #[test]
    fn a_damaged_list_ends() {
        assert!(read(&[1, 2, 3], 0).is_empty());
        let mut odd = vec![0; 100];
        // The next one is far away, and so is the name.
        odd[0] = 200;
        odd[56] = 50;
        odd[64] = 255;
        odd[80] = 9;
        assert_eq!(read(&odd, 0).len(), 1);
    }
}
