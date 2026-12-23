//! The engine: what makes the layers beneath it one thing.
//!
//! So far this is getting the packages a change installs. The rules are in
//! `Design.md`, under The engine.

mod obtain;

#[cfg(unix)]
pub use obtain::Archives;
pub use obtain::{Obtained, obtain};
