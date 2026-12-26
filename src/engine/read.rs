//! Reading a tree: what is installed, what there is to install, and how the
//! two stand to each other.

use super::{change::pool, query::Query, releases::Releases};
use crate::{
    Error, Header, Id, Manifest, PackageName, Result, TreePath,
    error::io_at,
    solve::{Installed, Pool},
    tree::{Kind, Tree},
};
use std::{collections::BTreeSet, path::Path};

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
    // the best of the first repository that has the name, where it is newer
    // than what is installed: an update does not move a package back, and a
    // later repository does not pass the first
    let update = match held {
        Some(held) if !held.frozen => {
            let version = &held.header.version;
            match candidates.first() {
                Some(best) if best.version > *version => Some(best.id()?),
                _ => None,
            }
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

/// The releases of a name, among what is installed and what a pool has.
fn releases_in(name: &PackageName, installed: &[Installed], pool: &Pool) -> Result<Releases> {
    let held = installed
        .iter()
        .find(|package| package.header.package_name() == *name);
    let candidates: Vec<Header> = pool.candidates(name).into_iter().cloned().collect();
    Releases::of(name.clone(), held, &candidates)
}

/// The releases of the name `name` in the tree: see [`Releases::of`], which
/// this gives what is installed of the name and what there is to install of
/// it. Nothing is refreshed.
///
/// # Errors
///
/// [`Error::NoSuchPackage`], as [`status`] gives it.
pub fn releases(tree: &Tree, name: &PackageName) -> Result<Releases> {
    let installed = tree.state()?.installed()?;
    let found = releases_in(name, &installed, &pool(tree)?)?;
    match found.is_empty() {
        true => Err(Error::NoSuchPackage(name.to_string())),
        false => Ok(found),
    }
}

/// The installed packages whose headers are what `query` asks for, in the
/// order of the names.
pub fn installed_matching(tree: &Tree, query: &Query) -> Result<Vec<Installed>> {
    let mut installed = tree.state()?.installed()?;
    installed.retain(|package| query.matches(&package.header));
    Ok(installed)
}

/// The releases of every name that is installed or that there is a package
/// to install of, and is what `query` asks for, in the order of the names.
///
/// A name is what the header that describes it says: that of the preferred
/// build of its newest release. So a name is found by what it is now, and
/// not by what an older release of it was.
pub fn search(tree: &Tree, query: &Query) -> Result<Vec<Releases>> {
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
        let found = releases_in(name, &installed, &pool)?;
        if found
            .newest()
            .is_some_and(|release| query.matches(release.preferred()))
        {
            all.push(found);
        }
    }
    Ok(all)
}

/// The path within the tree of what is at `path`, where that is in the tree
/// and is a path a package may have something at.
fn within(root: &Path, path: &Path) -> Option<TreePath> {
    path.strip_prefix(root).ok()?.to_str()?.parse().ok()
}

/// The installed package that has the file at `path`, or `None` where the
/// path is not in the tree or no package has a file there.
///
/// The path is looked for with its symlinks followed, so that a program
/// that is run by a symlink to it is found as the file it is. Where no
/// package has that, it is looked for as it was given, with the symlinks of
/// the directory it is in followed and not its own: a symlink that a
/// package installed is that package's. A directory is not a file, and is
/// no package's here.
///
/// # Errors
///
/// [`Error::Io`] where the path cannot be followed: nothing is there.
pub fn owner_of(tree: &Tree, path: &Path) -> Result<Option<PackageName>> {
    let root = std::fs::canonicalize(tree.root()).map_err(io_at(tree.root()))?;
    let real = std::fs::canonicalize(path).map_err(io_at(path))?;
    // as it was given, in the directory it is really in
    let given = match (path.parent(), path.file_name()) {
        (Some(dir), Some(name)) => {
            let dir = match dir.as_os_str().is_empty() {
                true => Path::new("."),
                false => dir,
            };
            std::fs::canonicalize(dir).ok().map(|dir| dir.join(name))
        }
        _ => None,
    };
    let state = tree.state()?;
    for place in std::iter::once(real).chain(given) {
        let Some(at) = within(&root, &place) else {
            continue;
        };
        let owners = state.owners(&at)?;
        if let Some((name, _)) = owners.into_iter().find(|(_, kind)| *kind != Kind::Dir) {
            return Ok(Some(name));
        }
    }
    Ok(None)
}
