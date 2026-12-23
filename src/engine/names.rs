//! Whose a package is, when it is asked for by its name alone.
//!
//! A package is named with its publisher. A name without one is resolved
//! before anything is solved: the packages of that name are looked for, and
//! where there is more than one, somebody chooses.

use super::change::pool;
use crate::{Error, PackageName, Request, Result, solve::Job, tree::Tree};
use std::collections::BTreeSet;

/// Who chooses when a name without a publisher is the name of more than one
/// package. A program asks its user; a library cannot.
pub trait Chooser {
    /// The package that is meant by `request`, among `candidates`, which
    /// are in order and more than one. `None` chooses none.
    fn choose(
        &mut self,
        request: &Request,
        candidates: &[PackageName],
    ) -> Result<Option<PackageName>>;
}

fn settle(
    request: &Request,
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
    request: &Request,
    chooser: Option<&mut dyn Chooser>,
) -> Result<PackageName> {
    if let Some(name) = request.reference.package_name() {
        return Ok(name);
    }
    let short = &request.reference.name;
    let mut found: BTreeSet<PackageName> = pool(tree)?
        .names()
        .filter(|name| name.name == *short)
        .cloned()
        .collect();
    for package in tree.state()?.installed()? {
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
/// # Errors
///
/// Also [`Error::InvalidRequest`] for a request with a version: what is
/// installed of a name is removed or updated, whatever version it is.
pub fn resolve_installed(
    tree: &Tree,
    request: &Request,
    chooser: Option<&mut dyn Chooser>,
) -> Result<PackageName> {
    if request.version.is_some() {
        return Err(Error::InvalidRequest(
            request.to_string(),
            "what is installed of a name is removed or updated, and no version is said",
        ));
    }
    if let Some(name) = request.reference.package_name() {
        return Ok(name);
    }
    let short = &request.reference.name;
    let found: BTreeSet<PackageName> = tree
        .state()?
        .installed()?
        .iter()
        .filter(|package| package.header.name == *short)
        .map(|package| package.header.package_name())
        .collect();
    let none = Error::NotInstalled(request.to_string());
    settle(request, found, chooser, none)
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
    mut chooser: Option<&mut dyn Chooser>,
) -> Result<Vec<Job>> {
    let mut jobs = Vec::new();
    for request in requests {
        let name = resolve(tree, request, again(&mut chooser))?;
        jobs.push(Job::Install(request.requirement(name)));
    }
    Ok(jobs)
}

/// The jobs that remove what `requests` name, in order: with `dependents`,
/// what needs each too.
pub fn remove_jobs(
    tree: &Tree,
    requests: &[Request],
    dependents: bool,
    mut chooser: Option<&mut dyn Chooser>,
) -> Result<Vec<Job>> {
    let mut jobs = Vec::new();
    for request in requests {
        let name = resolve_installed(tree, request, again(&mut chooser))?;
        jobs.push(Job::Remove { name, dependents });
    }
    Ok(jobs)
}

/// The jobs that update what `requests` name, in order. With none, the one
/// job that updates every installed package.
pub fn update_jobs(
    tree: &Tree,
    requests: &[Request],
    mut chooser: Option<&mut dyn Chooser>,
) -> Result<Vec<Job>> {
    if requests.is_empty() {
        return Ok(vec![Job::Upgrade]);
    }
    let mut jobs = Vec::new();
    for request in requests {
        let name = resolve_installed(tree, request, again(&mut chooser))?;
        jobs.push(Job::Update(name));
    }
    Ok(jobs)
}
