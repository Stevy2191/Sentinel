use std::collections::HashMap;
use std::io;
use std::ops::RangeInclusive;

use sentinel_winapi::{ServiceNow, Services};

use super::Open;

/// Those that Windows gives out for the moment, unless someone changed that.
const MOMENT: RangeInclusive<u16> = 49_152..=65_535;
/// The number of Windows itself, which shares files and answers for IIS.
const KERNEL: u32 = 4;

#[derive(Debug, Default)]
pub struct Source;

impl Source {
    #[allow(clippy::unused_self, reason = "the one of Linux remembers something")]
    pub fn read(
        &mut self,
        _container: impl Fn(&str) -> Option<String>,
    ) -> io::Result<(Vec<Open>, RangeInclusive<u16>)> {
        let ports = sentinel_winapi::open_ports()?;
        // The name of a service says more than `svchost`, but several can
        // share one program.
        let mut services: HashMap<u32, Vec<String>> = HashMap::new();
        for s in Services::connect().and_then(|s| s.all()).unwrap_or_default() {
            if s.now == ServiceNow::Running {
                services.entry(s.pid).or_default().push(s.title);
            }
        }
        let programs = sentinel_winapi::programs().unwrap_or_default();
        let programs: HashMap<u32, String> = programs.into_iter().map(|p| (p.pid, p.name)).collect();
        let name = |pid: u32| match services.get(&pid).map(Vec::as_slice) {
            _ if pid == KERNEL => Some("Windows".to_owned()),
            Some([one]) => Some(one.clone()),
            _ => programs
                .get(&pid)
                .map(|n| n.strip_suffix(".exe").unwrap_or(n).to_owned()),
        };
        let open = ports.into_iter().map(|p| Open {
            udp: p.udp,
            address: p.address,
            port: p.port,
            program: name(p.pid),
        });
        Ok((open.collect(), MOMENT))
    }
}
