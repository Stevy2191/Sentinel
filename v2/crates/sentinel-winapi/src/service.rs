//! Being a Windows service. `windows-service` does the work; it is used here
//! because its macro writes an `unsafe` function.

use std::ffi::OsString;
use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use windows_service::service::{
    ServiceAccess, ServiceAction, ServiceActionType, ServiceControl, ServiceControlAccept, ServiceExitCode,
    ServiceFailureActions, ServiceFailureResetPeriod, ServiceState, ServiceStatus, ServiceType,
};
use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
use windows_service::service_dispatcher;
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};

/// The service's work: goes on until it hears that it must stop, and whether
/// that is because Windows does. The number is
/// what Windows is told; anything but 0 is a failure, after which Windows
/// starts the service again when it is set to.
pub type Work = fn(Receiver<bool>) -> u32;

/// Has Windows start the service `name` again when it ends by itself: after
/// `first`, and after `later` when it goes on failing.
pub fn start_again(name: &str, first: Duration, later: Duration) -> windows_service::Result<()> {
    let services = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)?;
    // Starting is a right that setting such an action needs.
    let service = services.open_service(name, ServiceAccess::CHANGE_CONFIG | ServiceAccess::START)?;
    let after = |delay| ServiceAction {
        action_type: ServiceActionType::Restart,
        delay,
    };
    service.update_failure_actions(ServiceFailureActions {
        reset_period: ServiceFailureResetPeriod::After(Duration::from_secs(24 * 60 * 60)),
        reboot_msg: None,
        command: None,
        actions: Some(vec![after(first), after(first), after(later)]),
    })?;
    // Also when it says itself that it failed, and not only when it crashed.
    service.set_failure_actions_on_non_crash_failures(true)
}

static JOB: OnceLock<(&'static str, Work)> = OnceLock::new();

windows_service::define_windows_service!(entry, main);

/// Runs as the service `name` until Windows stops it. Fails when the program
/// was not started by Windows' service manager.
pub fn run(name: &'static str, work: Work) -> Result<(), String> {
    JOB.set((name, work)).map_err(|_| "already running".to_owned())?;
    service_dispatcher::start(name, entry).map_err(|e| e.to_string())
}

fn main(_: Vec<OsString>) {
    // Without a console or a log there is nobody to tell.
    let _ = serve();
}

fn serve() -> windows_service::Result<()> {
    let Some((name, work)) = JOB.get() else {
        return Ok(());
    };
    let (stop, stopped) = channel();
    let handle = service_control_handler::register(name, move |control| match control {
        ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
        ServiceControl::Stop | ServiceControl::Shutdown => {
            let _ = stop.send(control == ServiceControl::Shutdown);
            ServiceControlHandlerResult::NoError
        }
        _ => ServiceControlHandlerResult::NotImplemented,
    })?;
    let status = |state, accepts, code| ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state: state,
        controls_accepted: accepts,
        exit_code: code,
        checkpoint: 0,
        wait_hint: Duration::ZERO,
        process_id: None,
    };
    handle.set_service_status(status(
        ServiceState::Running,
        ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN,
        ServiceExitCode::NO_ERROR,
    ))?;
    let code = match work(stopped) {
        0 => ServiceExitCode::NO_ERROR,
        code => ServiceExitCode::ServiceSpecific(code),
    };
    handle.set_service_status(status(ServiceState::Stopped, ServiceControlAccept::empty(), code))
}
