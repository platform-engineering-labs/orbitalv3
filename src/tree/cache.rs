//! A tree's cache: the copies of its repositories' metadata, and the
//! archives of packages that were fetched.
//!
//! Nothing in it is deleted without being asked. Cleaning it keeps what the
//! tree can still use, and clearing it keeps nothing.

use super::{
    open::Tree,
    state::{Change, Status},
};
use crate::repository::RepositoryName;
use crate::{Header, Id, Name, Platform, Result, archive, error::io_at};
use opki::Domain;
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

/// The directory of a cache that the copies of metadata are in.
pub const METADATA_DIR: &str = "metadata";
/// The file, beside the copies of a repository's metadata, that says where
/// a repository that was given for what is opened was last reached.
pub const ADDRESS_FILE: &str = "address";
/// The directory of a cache that archives are in.
pub const PACKAGES_DIR: &str = "packages";

/// What cleaning or clearing a cache deleted.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cleaned {
    /// The files that were deleted, as paths in the cache, in order.
    pub removed: Vec<String>,
    /// How many bytes they were.
    pub bytes: u64,
}

fn metadata_key(publisher: &Domain, repository: &Name, platform: Platform) -> String {
    format!("{METADATA_DIR}/{publisher}/{repository}/{platform}.db")
}

/// Where a repository that was given for what is opened was last reached.
fn address_key(publisher: &Domain, repository: &Name) -> String {
    format!("{METADATA_DIR}/{publisher}/{repository}/{ADDRESS_FILE}")
}

fn archive_key(publisher: &Domain, file: &str) -> String {
    format!("{PACKAGES_DIR}/{publisher}/{file}")
}

/// Delete what is in `dir`, apart from the files whose paths in the cache
/// are in `kept`, and then every directory that is left empty. Whether
/// `dir` itself is left empty is returned.
fn sweep(dir: &Path, within: &str, kept: &BTreeSet<String>, cleaned: &mut Cleaned) -> Result<bool> {
    let mut empty = true;
    for entry in fs::read_dir(dir).map_err(io_at(dir))? {
        let entry = entry.map_err(io_at(dir))?;
        let place = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let key = match within {
            "" => name,
            within => format!("{within}/{name}"),
        };
        // a symlink is deleted, and not followed
        let found = fs::symlink_metadata(&place).map_err(io_at(&place))?;
        if found.is_dir() {
            if sweep(&place, &key, kept, cleaned)? {
                fs::remove_dir(&place).map_err(io_at(&place))?;
            } else {
                empty = false;
            }
        } else if kept.contains(&key) {
            empty = false;
        } else {
            fs::remove_file(&place).map_err(io_at(&place))?;
            cleaned.bytes += found.len();
            cleaned.removed.push(key);
        }
    }
    Ok(empty)
}

impl Tree {
    /// Where the copy of a repository's metadata for `platform` is kept.
    /// Which version it is, is kept beside it: see
    /// [`Repository::refresh`](crate::repository::Repository::refresh).
    pub fn metadata_path(&self, repository: &RepositoryName, platform: Platform) -> PathBuf {
        self.cache_dir().join(metadata_key(
            &repository.publisher,
            &repository.name,
            platform,
        ))
    }

    /// Where the cache says where a repository that was given for what is
    /// opened was last reached: see [`Tree::set_repositories`].
    pub fn address_path(&self, repository: &RepositoryName) -> PathBuf {
        self.cache_dir()
            .join(address_key(&repository.publisher, &repository.name))
    }

    /// The directory the archives of a publisher's packages are fetched
    /// into.
    pub fn archive_dir(&self, publisher: &Domain) -> PathBuf {
        self.cache_dir().join(PACKAGES_DIR).join(publisher.as_str())
    }

    /// Where the archive of the package with `header` is, if it was fetched.
    pub fn archive_path(&self, header: &Header) -> PathBuf {
        self.archive_dir(&header.publisher)
            .join(archive::file_name(header))
    }

    /// The files of the cache that cleaning keeps, as paths in the cache.
    fn kept(&self) -> Result<BTreeSet<String>> {
        let state = self.state()?;
        let accepts = self.config().platform.accepts();
        let mut kept = BTreeSet::new();
        // the trust list's, and those that were given for what is opened:
        // what is the other's is not this one's to delete
        let mut entries = state.repositories()?;
        if let Some(given) = &self.given {
            for entry in given.entries() {
                kept.insert(address_key(entry.address.publisher(), entry.address.name()));
                entries.push(entry);
            }
        }
        for entry in entries {
            for &platform in &accepts {
                let key = metadata_key(entry.address.publisher(), entry.address.name(), platform);
                kept.insert(format!("{key}.tag"));
                kept.insert(key);
            }
        }
        for package in state.installed()? {
            let file = archive::file_name(&package.header);
            kept.insert(archive_key(&package.header.publisher, &file));
        }
        // An operation says which package and not which platform it is for,
        // so an archive of it for any platform the tree takes is kept.
        let mut keep = |id: &Id| {
            for &platform in &accepts {
                let file = id.archive_name(platform);
                kept.insert(archive_key(&id.name.publisher, &file));
            }
        };
        let transactions = state.transactions()?;
        let last = transactions
            .len()
            .saturating_sub(usize::from(self.config().history));
        for (index, (id, status)) in transactions.iter().enumerate() {
            let open = *status == Status::Open;
            if !open && index < last {
                continue;
            }
            let Some(transaction) = state.transaction(id)? else {
                continue;
            };
            for operation in &transaction.operations {
                // what it removed, to install again if it is reversed, and
                // what one that is not finished has still to install
                if operation.change == Change::Remove || open {
                    keep(&operation.package);
                }
            }
        }
        Ok(kept)
    }

    /// Delete from the cache what the tree has no more use for. What is
    /// kept:
    ///
    /// - the copies of metadata of the repositories in the trust list, for
    ///   the platforms the tree takes packages of; and of those that were
    ///   given for what is opened, with where each was last reached;
    /// - the archives of the packages that are installed;
    /// - the archives of the packages that the last transactions removed,
    ///   as many transactions as the tree's `history` says, so that they
    ///   can be reversed;
    /// - the archives of every package of a transaction that is open.
    ///
    /// Everything else in the cache is deleted, whatever it is.
    ///
    /// # Errors
    ///
    /// [`Error::ReadOnly`](crate::Error::ReadOnly) if the tree was opened to
    /// read.
    pub fn cache_clean(&mut self) -> Result<Cleaned> {
        self.writable()?;
        let kept = self.kept()?;
        self.sweep(&kept)
    }

    /// Delete everything in the cache.
    ///
    /// # Errors
    ///
    /// [`Error::ReadOnly`](crate::Error::ReadOnly) if the tree was opened to
    /// read.
    pub fn cache_clear(&mut self) -> Result<Cleaned> {
        self.writable()?;
        self.sweep(&BTreeSet::new())
    }

    fn sweep(&self, kept: &BTreeSet<String>) -> Result<Cleaned> {
        let mut cleaned = Cleaned::default();
        let dir = self.cache_dir();
        if dir.is_dir() {
            sweep(&dir, "", kept, &mut cleaned)?;
        }
        cleaned.removed.sort();
        Ok(cleaned)
    }
}
