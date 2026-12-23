//! The engine: what makes the layers beneath it one thing.
//!
//! So far this is getting the packages a change installs, proposing a change
//! and applying it, and reading how a tree stands. The rules are in
//! `Design.md`, under The engine.

#[cfg(unix)]
mod change;
mod obtain;
#[cfg(unix)]
mod read;

#[cfg(unix)]
pub use change::{Fetch, Proposal, apply, pool, propose, propose_reversal, retry};
#[cfg(unix)]
pub use obtain::Archives;
pub use obtain::{Obtained, obtain};
#[cfg(unix)]
pub use read::{PackageStatus, available, contents, info, status};
