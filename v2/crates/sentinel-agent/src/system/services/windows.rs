//! Services of Windows.

use std::collections::HashMap;
use std::io;
use std::time::Instant;

use sentinel_winapi::{ServiceNow, Start, WindowsService};

use super::{FILES_EVERY, Service};

/// It was not started since Windows was.
const NEVER_STARTED: u32 = 1077;
/// So long after a start of Windows some may still have to start (ms).
const STARTING: u64 = 10 * 60 * 1000;

/// What Windows said the last time and seldom changes.
#[derive(Debug, Default)]
pub struct Source {
    asked: Option<Instant>,
    /// By name; `None` for one that may not be asked.
    starts: HashMap<String, Option<Start>>,
}

impl Source {
    pub fn read(&mut self, now: Instant) -> io::Result<Vec<Service>> {
        if self.asked.is_none_or(|at| now.duration_since(at) >= FILES_EVERY) {
            self.starts.clear();
            self.asked = Some(now);
        }
        let windows = sentinel_winapi::Services::connect()?;
        let young = sentinel_winapi::uptime_ms() < STARTING;
        let mut found = Vec::new();
        for service in windows.all()? {
            let start = self.starts.entry(service.name.clone());
            let start = *start.or_insert_with(|| windows.start_of(&service.name).ok());
            if let Some((state, trouble)) = start.and_then(|start| state(&service, start, young)) {
                found.push(Service {
                    name: service.title,
                    state,
                    trouble,
                });
            }
        }
        Ok(found)
    }
}

/// How one is and whether that is a problem; `None` when it says nothing.
fn state(service: &WindowsService, start: Start, young: bool) -> Option<(String, bool)> {
    let say = |word: &str, bad| Some((word.to_owned(), bad));
    if !start.automatic {
        return None;
    }
    match service.now {
        ServiceNow::Running => say("running", false),
        ServiceNow::Starting => say("starting", false),
        // Somebody does something with it right now.
        ServiceNow::Other => None,
        // It runs when something happens.
        ServiceNow::Stopped if start.triggers => None,
        ServiceNow::Stopped => match service.code {
            NEVER_STARTED if young => say("starting", false),
            // Updaters and the like: they look, and stop again.
            0 if start.delayed => say("ended", false),
            0 | NEVER_STARTED => say("stopped", true),
            code => say(&format!("failed, {}", why(code)), true),
        },
    }
}

fn why(code: u32) -> String {
    match code {
        1053 => "it took too long".to_owned(),
        1067 => "it crashed".to_owned(),
        1068 => "a service that it needs did not start".to_owned(),
        1069 => "its account could not sign in".to_owned(),
        code => format!("error {code}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_state_means() {
        let auto = Start {
            automatic: true,
            delayed: false,
            triggers: false,
        };
        let delayed = Start {
            delayed: true,
            ..auto
        };
        let triggers = Start {
            triggers: true,
            ..auto
        };
        let manual = Start {
            automatic: false,
            ..auto
        };
        let is = |now, code, start, young| {
            let service = WindowsService {
                name: "Spooler".to_owned(),
                title: "Print Spooler".to_owned(),
                now,
                pid: 0,
                code,
            };
            state(&service, start, young)
        };
        let said = |text: &str, bad| Some((text.to_owned(), bad));
        let stopped = ServiceNow::Stopped;
        assert_eq!(is(ServiceNow::Running, 0, auto, false), said("running", false));
        assert_eq!(is(stopped, 0, auto, false), said("stopped", true));
        assert_eq!(is(stopped, 1067, auto, false), said("failed, it crashed", true));
        assert_eq!(is(stopped, 5, auto, false), said("failed, error 5", true));
        assert_eq!(is(stopped, 0, delayed, false), said("ended", false));
        assert_eq!(is(stopped, NEVER_STARTED, delayed, true), said("starting", false));
        assert_eq!(is(stopped, NEVER_STARTED, delayed, false), said("stopped", true));
        assert_eq!(is(stopped, 0, triggers, false), None);
        assert_eq!(is(stopped, 5, manual, false), None);
    }
}
