//! The network map: from devices and the cables between them to a drawing
//! in which nothing overlaps. No database, no network and no clock here;
//! the same network always gives the same drawing.
//!
//! Why nothing can overlap is told in `v2/docs/dev/network-map.md`.

pub mod bench;
pub mod check;
pub mod drawing;
pub mod hand;
pub mod keep;
mod layout;
pub mod network;
mod place;
mod plan;
mod route;
pub mod sites;
pub mod svg;

pub use check::check;
pub use drawing::Drawing;
pub use hand::Put;
pub use keep::Places;
pub use layout::{Laid, Options, draw, layout, layout_by_hand, plain, tidy, tiers};
pub use network::Network;
pub use plan::Ground;
