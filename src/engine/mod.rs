//! The engine: what makes the layers beneath it one thing.
//!
//! So far this is getting the packages a change installs, and proposing a
//! change and applying it. The rules are in
//! `Design.md`, under The engine.

#[cfg(unix)]
mod change;
mod obtain;

#[cfg(unix)]
pub use change::{Fetch, Proposal, apply, pool, propose, propose_reversal, retry};
#[cfg(unix)]
pub use obtain::Archives;
pub use obtain::{Obtained, obtain};
