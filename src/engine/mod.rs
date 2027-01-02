//! The engine: what makes the layers beneath it one thing.
//!
//! What a program uses is here, at the top:
//!
//! - **[`Orbital`]**, which is Orbital on one tree, and [`Open`], which is how
//!   one is opened: begun with [`Orbital::at`], [`Orbital::current`] or
//!   [`Orbital::of_program`].
//! - **What is asked of it:** [`InstallTarget`], [`Dependents`], [`Treefile`],
//!   [`Query`], and for a repository of the trust list, [`View`].
//! - **What it gives:** [`Proposal`], [`Applied`], [`PackageChange`],
//!   [`Marked`], [`Fetch`], [`PackageStatus`], [`Releases`] with each
//!   [`Release`] and its [`Standing`], [`TrustedRepository`], [`Listed`],
//!   and from a refresh, [`RefreshReport`].
//! - **What a program gives it:** [`Remote`], which reaches outside a tree,
//!   of which [`Online`] is the standard one; [`Chooser`], which chooses
//!   when a name is more than one package; and [`Progress`], which hears
//!   each [`Event`] as it happens.
//!
//! What those are made of is in [`foundation`]: the steps themselves, for a
//! program that puts them together another way. The rules are in
//! `Design.md`, under The engine.

#[cfg(unix)]
mod change;
mod configure;
mod fetch;
mod files;
pub mod intent;
#[cfg(unix)]
mod names;
mod obtain;
#[cfg(feature = "dns")]
mod online;
#[cfg(unix)]
mod orbital;
mod query;
mod reach;
#[cfg(unix)]
mod read;
mod releases;
mod repos;
pub mod template;
pub mod treefile;

pub use crate::solve::Dependents;
#[cfg(unix)]
pub use change::{Applied, Fetch, Marked, Proposal};
pub use configure::Written;
pub use files::InstallTarget;
pub use intent::{Asked, Change, Intent, Outcome, TreefileAt, work_out};
#[cfg(unix)]
pub use names::Chooser;
#[cfg(feature = "dns")]
pub use online::Online;
#[cfg(unix)]
pub use orbital::{Open, Orbital, recorded_properties};
pub use query::Query;
#[cfg(unix)]
pub use read::PackageStatus;
pub use releases::{PackageChange, Release, Releases, Standing};
pub use repos::{Listed, TrustedRepository, View};
pub use treefile::{
    Evaluated, HISTORY, NamedRepository, Property, PropertyKind, RepositoryRecords, TreeTemplate,
    Treefile, amending_module, asking_module, module_uri, unknown_property,
};

// what looking at a tree finds, and what putting it right did
#[cfg(unix)]
pub use crate::tree::{Fault, Issue, Repaired, Unrepaired};
// what a tree is told, and the namespace of what a Treefile is applied with
pub use crate::tree::{PROPERTIES, Setting, TREE};
// what a program gives the engine, and what it hears, which are a tree's
pub use crate::tree::{
    Backends, Event, Fetcher, Progress, Provided, RefreshReport, Remote, RepositoryRefresh,
    TrustLookup,
};

/// What [`Orbital`] is made of: each step on its own, on a tree that is
/// open, for a program that puts them together another way. Nothing here is
/// needed to use [`Orbital`], and what is here is held to the same rules.
///
/// - **Changing packages:** [`pool`](foundation::pool),
///   [`propose`](foundation::propose) and its kin, [`apply`](foundation::apply)
///   and [`retry`](foundation::retry); and beneath them
///   [`obtain`](foundation::obtain), which gets the packages a change
///   installs.
/// - **Names:** [`resolve`](foundation::resolve) and the jobs a request
///   becomes.
/// - **Reading:** [`status`](foundation::status) and its kin.
/// - **Without installing:** [`fetch`](foundation::fetch) and
///   [`verify_archive`](foundation::verify_archive), and [`bring`](foundation::bring)
///   for a package that is given as a file.
/// - **The process:** how the program is run again under `sudo`.
pub mod foundation {
    #[cfg(unix)]
    pub use super::change::{
        Catalog, apply, pool, propose, propose_exactly, propose_from, propose_reversal,
        propose_with, retry,
    };
    pub use super::fetch::{fetch, verify_archive};
    pub use super::files::{Brought, bring, bring_file, is_file};
    #[cfg(unix)]
    pub use super::names::{
        install_jobs, install_jobs_in, remove_jobs, resolve, resolve_in, resolve_installed,
        update_jobs,
    };
    #[cfg(unix)]
    pub use super::obtain::Archives;
    pub use super::obtain::{Obtained, obtain, obtain_with};
    #[cfg(unix)]
    pub use super::orbital::{NO_BANNER, SUDO_PLACES, find_sudo, on_behalf, sudo_command};
    #[cfg(unix)]
    pub use super::read::{
        available, contents, info, installed_matching, owner_of, releases, search, status,
    };
}
