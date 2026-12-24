//! Bringing over a Nagios setup (phase 2, G1).
//!
//! [`checks`] says what one Nagios check becomes, [`plan`] what all of it
//! does, and [`import`] does it. [`compare`] lays Nagios's log beside
//! Sentinel's problems (G2). Nothing is kept between looking and doing:
//! the page sends the files both times, and the import only goes ahead when
//! it comes to exactly what the person looked at. Reading Nagios's own
//! format is in the crate `sentinel-nagios`. Developer notes:
//! `v2/docs/dev/nagios-import.md`.

pub mod checks;
pub mod compare;
pub mod import;
pub mod plan;

pub use import::{Import, ImportError};
pub use plan::{ImportRequest, PlanView};
