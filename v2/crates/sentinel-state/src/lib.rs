//! Sentinel's state engine: turns check results into states and problems.
//!
//! Pure and I/O-free: no clock, no database, no network. Callers pass the
//! time, the stored status and the new result; the engine returns the new
//! status and what happened (events). The ingest pipeline (D3) stores the
//! status in its own table (never in the configuration row, #33) and turns
//! events into problems.
//!
//! - [`state`]: service states OK, WARNING, CRITICAL, UNKNOWN, PENDING;
//!   host states UP, DOWN, UNREACHABLE; severities.
//! - [`threshold`]: values to states with upper and lower levels,
//!   absolute, percent or rate, "for N minutes", recovery levels
//!   (hysteresis) and a human check output.
//! - [`expr`]: trigger expressions over metrics (`avg(cpu_util, 15m) > 90`)
//!   and their evaluation against samples (live and the expression tester).
//! - [`machine`]: soft and hard states with `max_attempts`, flapping,
//!   stale detection, suppression (downtime) and problem open/close.
//!
//! Developer notes: `v2/docs/dev/state-engine.md`.

pub mod expr;
pub mod machine;
pub mod state;
pub mod threshold;

pub use machine::{Config, Event, FlapConfig, Input, Status, Timestamp, step};
pub use state::{HostState, ServiceState, Severity, SeverityMap, StateType};
pub use threshold::{Levels, Measure, Thresholds};
