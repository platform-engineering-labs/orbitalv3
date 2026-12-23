//! Reading a tree: what is installed, what there is to install, and how the
//! two stand to each other.

use super::change::pool;
use crate::{
    Error, Header, Id, Manifest, PackageName, Result,
    solve::{Installed, Pool},
    tree::Tree,
};
use std::collections::BTreeSet;

/// How a name stands in a tree: what is installed of it, and what there is
/// to install.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageStatus {
    pub name: PackageName,
    /// The package of the name that is installed, if one is.
    pub installed: Option<Installed>,
    /// The packages of the name that there are to install, the best first:
    /// one of a repository that comes first in the trust list, and of those
    /// of one repository a newer version.
    pub candidates: Vec<Header>,
    /// The package an update would try to put in the place of the one that
    /// is installed: the best candidate, where it is another version and
    /// the installed one is not frozen. Whether what it needs can be had is
    /// what proposing the update says.
    pub update: Option<Id>,
}

fn status_in(
    name: &PackageName,
    installed: &[Installed],
    pool: &Pool,
) -> Result<Option<PackageStatus>> {
    let held = installed
        .iter()
        .find(|package| package.header.package_name() == *name);
    let candidates: Vec<Header> = pool.candidates(name).into_iter().cloned().collect();
    if held.is_none() && candidates.is_empty() {
        return Ok(None);
    }
    let update = match (held, candidates.first()) {
        (Some(held), Some(best)) if !held.frozen && best.version != held.header.version => {
            Some(best.id()?)
        }
        _ => None,
    };
    Ok(Some(PackageStatus {
        name: name.clone(),
        installed: held.cloned(),
        candidates,
        update,
    }))
}

/// How the name `name` stands in the tree. Nothing is refreshed: what there
/// is to install is what the last refresh brought.
///
/// # Errors
///
/// [`Error::NoSuchPackage`] if no package of the name is installed and no
/// repository of the trust list has one.
pub fn status(tree: &Tree, name: &PackageName) -> Result<PackageStatus> {
    let installed = tree.state()?.installed()?;
    status_in(name, &installed, &pool(tree)?)?.ok_or_else(|| Error::NoSuchPackage(name.to_string()))
}

/// How every name stands that is installed or that there is a package to
/// install of, in the order of the names.
pub fn available(tree: &Tree) -> Result<Vec<PackageStatus>> {
    let installed = tree.state()?.installed()?;
    let pool = pool(tree)?;
    let mut names: BTreeSet<PackageName> = pool.names().cloned().collect();
    names.extend(
        installed
            .iter()
            .map(|package| package.header.package_name()),
    );
    let mut all = Vec::new();
    for name in &names {
        all.extend(status_in(name, &installed, &pool)?);
    }
    Ok(all)
}

/// The header of the package of a name: the one that is installed, or where
/// none is, the best there is to install.
///
/// # Errors
///
/// [`Error::NoSuchPackage`], as [`status`] gives it.
pub fn info(tree: &Tree, name: &PackageName) -> Result<Header> {
    let found = status(tree, name)?;
    match (found.installed, found.candidates.into_iter().next()) {
        (Some(installed), _) => Ok(installed.header),
        (None, Some(best)) => Ok(best),
        (None, None) => Err(Error::NoSuchPackage(name.to_string())),
    }
}

/// The manifest of the package of a name that is installed: what it has in
/// the tree.
///
/// # Errors
///
/// [`Error::NotInstalled`] if no package of the name is installed.
pub fn contents(tree: &Tree, name: &PackageName) -> Result<Manifest> {
    let record = tree.state()?.get(name)?;
    record
        .map(|record| record.manifest)
        .ok_or_else(|| Error::NotInstalled(name.to_string()))
}
