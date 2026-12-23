//! The engine: what makes the layers beneath it one thing.
//!
//! This is getting the packages a change installs, proposing a change and
//! applying it, reading how a tree stands, finding whose a name is that was
//! given without its publisher, Orbital on a tree, and Treefiles. The rules are in
//! `Design.md`, under The engine.

#[cfg(unix)]
mod change;
mod fetch;
mod files;
#[cfg(unix)]
mod names;
mod obtain;
#[cfg(feature = "dns")]
mod online;
#[cfg(unix)]
mod orbital;
#[cfg(unix)]
mod read;
mod repos;
pub mod treefile;

#[cfg(unix)]
pub use change::{
    Fetch, Proposal, apply, pool, propose, propose_exactly, propose_reversal, propose_with, retry,
};
pub use fetch::{fetch, validate};
pub use files::{Brought, bring, is_file};
#[cfg(unix)]
pub use names::{Chooser, install_jobs, remove_jobs, resolve, resolve_installed, update_jobs};
#[cfg(unix)]
pub use obtain::Archives;
pub use obtain::{Obtained, obtain, obtain_with};
#[cfg(feature = "dns")]
pub use online::Online;
#[cfg(unix)]
pub use orbital::{NO_BANNER, Open, Orbital, SUDO_PLACES, Which, find_sudo, sudo_command};
#[cfg(unix)]
pub use read::{PackageStatus, available, contents, info, status};
pub use repos::{
    Listed, init_repository, publish, repository_contents, repository_named, reset_repository,
    set_channel, yank,
};
pub use treefile::Treefile;
