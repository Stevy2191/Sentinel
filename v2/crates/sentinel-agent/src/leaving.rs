//! Whether the whole system stops, or only the agent: asked when the agent is
//! told to stop, so that Sentinel can say that a host went away on purpose.

/// systemd knows. Whatever goes wrong, the answer is no.
#[cfg(unix)]
pub fn system_stops() -> bool {
    let state = crate::dbus::Systemd::connect().and_then(|mut s| s.system_state());
    state.is_ok_and(|state| state == "stopping")
}
