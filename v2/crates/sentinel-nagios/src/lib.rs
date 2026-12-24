//! Reads a Nagios configuration: the files people write, with templates,
//! or `objects.cache`, where Nagios has already worked them out.
//!
//! Pure text in, plain data out. What becomes of it in Sentinel is the
//! server's business (`sentinel-server`, `nagios`). Developer notes:
//! `v2/docs/dev/nagios-import.md`.

mod command;
pub mod log;
mod objects;
mod options;
mod read;

pub use command::{Macros, Shell, expand, split};
pub use objects::{
    Config, Contact, ContactGroup, Host, HostGroup, HostLink, Service, ServiceLink, TimePeriod,
};
pub use options::{Opt, Parsed, parse as options};
pub use read::{Input, Warning};

/// Reads the files. Whatever cannot be read is left out with a warning; it
/// never fails as a whole.
pub fn load(files: &[Input<'_>]) -> Config {
    objects::build(read::read(files))
}
