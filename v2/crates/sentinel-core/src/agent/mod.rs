//! How an agent and the server speak (P5-A3).
//!
//! [`frame`] is the envelope: who sends, a number that only goes up, the
//! content and a signature. [`messages`] is what is inside. The agent asks and
//! the server answers; the server never calls. Developer notes:
//! `v2/docs/dev/agent.md`.

pub mod catalog;
pub mod files;
pub mod frame;
pub mod logs;
pub mod messages;
pub mod programs;
pub mod release;
pub mod scripts;
pub mod token;

pub use frame::{FrameError, Header, KeyPair, PublicKey, Unverified, Verified, open_answer, seal};
pub use messages::{Answer, Ask, Message};
pub use token::InstallToken;
