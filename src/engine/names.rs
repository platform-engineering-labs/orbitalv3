//! Whose a package is, when it is asked for by its name alone.
//!
//! A package is named with its publisher. A name without one is resolved
//! before anything is solved: the packages of that name are looked for, and
//! where there is more than one, somebody chooses.

use super::change::Catalog;
use crate::{
    Error, PackageName, Reference, Request, Result,
    solve::{Dependents, Installed, Job},
    tree::Tree,
};
use std::collections::BTreeSet;

/// Who chooses when a name without a publisher is the name of more than one
/// package. A program asks its user; a library cannot.
pub trait Chooser {
    /// The package that is meant by `name`, among `candidates`, which are
    /// in order and more than one. `None` chooses none.
    fn choose(
        &mut self,
        name: &Reference,
        candidates: &[PackageName],
    ) -> Result<Option<PackageName>>;
}

fn settle(
    request: &Reference,
    found: BTreeSet<PackageName>,
    chooser: Option<&mut dyn Chooser>,
    none: Error,
) -> Result<PackageName> {
    let candidates: Vec<PackageName> = found.into_iter().collect();
    let listed = || {
        let names: Vec<String> = candidates.iter().map(ToString::to_string).collect();
        names.join(", ")
    };
    match candidates.as_slice() {
        [] => Err(none),
        [only] => Ok(only.clone()),
        _ => match chooser {
            None => Err(Error::Ambiguous(request.to_string(), listed())),
            Some(chooser) => match chooser.choose(request, &candidates)? {
                Some(chosen) if candidates.contains(&chosen) => Ok(chosen),
                _ => Err(Error::Ambiguous(request.to_string(), listed())),
            },
        },
    }
}

/// The package a request to install names.
///
/// One that says its publisher names that package, whether or not there is
/// one. One that does not is looked for among what there is to install and
/// what is installed:
///
/// - where one package has the name, it is that one, and nobody is asked;
/// - where more than one has it, `chooser` chooses. Without one, or where it
///   chooses none or one that was not offered, it is [`Error::Ambiguous`],
///   which lists them;
/// - where none has it, it is [`Error::NoSuchPackage`].
///
/// Nothing is refreshed, and what is chosen is not kept: once the package
/// is installed, a request to remove or update the name finds it.
pub fn resolve(
    tree: &Tree,
    request: &Reference,
    chooser: Option<&mut dyn Chooser>,
) -> Result<PackageName> {
    // one that says its publisher needs nothing read
    if let Some(name) = request.package_name() {
        return Ok(name);
    }
    resolve_in(&Catalog::of(tree)?, request, chooser)
}

/// [`resolve`], in a catalog that was read already.
pub fn resolve_in(
    catalog: &Catalog,
    request: &Reference,
    chooser: Option<&mut dyn Chooser>,
) -> Result<PackageName> {
    if let Some(name) = request.package_name() {
        return Ok(name);
    }
    let short = &request.name;
    let mut found: BTreeSet<PackageName> = catalog
        .pool()
        .names()
        .filter(|name| name.name == *short)
        .cloned()
        .collect();
    for package in catalog.installed() {
        if package.header.name == *short {
            found.insert(package.header.package_name());
        }
    }
    let none = Error::NoSuchPackage(request.to_string());
    settle(request, found, chooser, none)
}

/// The package a request to remove or to update names: as [`resolve`], but
/// looked for among what is installed alone, and [`Error::NotInstalled`]
/// where nothing of the name is.
///
pub fn resolve_installed(
    tree: &Tree,
    request: &Reference,
    chooser: Option<&mut dyn Chooser>,
) -> Result<PackageName> {
    Held::of(tree).resolve(request, chooser)
}

/// What is installed in a tree, read the first time a name has to be looked
/// for among it and not again: so that a change that names several packages
/// reads the tree once.
pub(crate) struct Held<'a> {
    tree: &'a Tree,
    installed: Option<Vec<Installed>>,
}

impl<'a> Held<'a> {
    pub(crate) fn of(tree: &'a Tree) -> Held<'a> {
        Held {
            tree,
            installed: None,
        }
    }

    /// The installed package a name names: see [`resolve_installed`].
    pub(crate) fn resolve(
        &mut self,
        request: &Reference,
        chooser: Option<&mut dyn Chooser>,
    ) -> Result<PackageName> {
        // one that says its publisher needs nothing read
        if let Some(name) = request.package_name() {
            return Ok(name);
        }
        let installed = match &self.installed {
            Some(installed) => installed,
            None => self.installed.insert(self.tree.state()?.installed()?),
        };
        let found: BTreeSet<PackageName> = installed
            .iter()
            .filter(|package| package.header.name == request.name)
            .map(|package| package.header.package_name())
            .collect();
        let none = Error::NotInstalled(request.to_string());
        settle(request, found, chooser, none)
    }
}

/// The chooser, to ask once more.
fn again<'a>(chooser: &'a mut Option<&mut dyn Chooser>) -> Option<&'a mut dyn Chooser> {
    match chooser {
        Some(chooser) => Some(&mut **chooser),
        None => None,
    }
}

/// The jobs that install what `requests` ask for, in order.
pub fn install_jobs(
    tree: &Tree,
    requests: &[Request],
    chooser: Option<&mut dyn Chooser>,
) -> Result<Vec<Job>> {
    install_jobs_in(&Catalog::of(tree)?, requests, chooser)
}

/// [`install_jobs`], in a catalog that was read already: every name is
/// resolved in the one.
pub fn install_jobs_in(
    catalog: &Catalog,
    requests: &[Request],
    mut chooser: Option<&mut dyn Chooser>,
) -> Result<Vec<Job>> {
    let mut jobs = Vec::new();
    for request in requests {
        let name = resolve_in(catalog, &request.reference, again(&mut chooser))?;
        jobs.push(Job::Install(request.requirement(name)));
    }
    Ok(jobs)
}

/// The jobs that remove the packages `names` name, in order.
pub fn remove_jobs(
    tree: &Tree,
    names: &[Reference],
    dependents: Dependents,
    mut chooser: Option<&mut dyn Chooser>,
) -> Result<Vec<Job>> {
    let mut jobs = Vec::new();
    let mut held = Held::of(tree);
    for name in names {
        let name = held.resolve(name, again(&mut chooser))?;
        jobs.push(Job::Remove { name, dependents });
    }
    Ok(jobs)
}

/// The jobs that update the packages `names` name, in order. With none,
/// the one job that updates every installed package.
pub fn update_jobs(
    tree: &Tree,
    names: &[Reference],
    mut chooser: Option<&mut dyn Chooser>,
) -> Result<Vec<Job>> {
    if names.is_empty() {
        return Ok(vec![Job::Upgrade]);
    }
    let mut jobs = Vec::new();
    let mut held = Held::of(tree);
    for name in names {
        let name = held.resolve(name, again(&mut chooser))?;
        jobs.push(Job::Update(name));
    }
    Ok(jobs)
}
