//! Getting the packages a change installs: from the tree's cache, or from
//! the repositories of its trust list, each verified before it is used.

use crate::{
    Error, Id, Result,
    archive::Archive,
    error::io_at,
    repository::{Metadata, Repository},
    tree::{Event, Remote, Tree},
};
use opki::{Domain, DomainTrust, KeyId, VerifyPolicy};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
};
use time::OffsetDateTime;

/// A package that was got, and is ready to install.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Obtained {
    pub id: Id,
    /// Where its archive is, in the tree's cache.
    pub path: PathBuf,
    /// Whether it was fetched from a repository now, and not there already.
    pub fetched: bool,
}

/// What gives a trust that has the certificates of more of some keys than the
/// one it is given, or `None`.
pub(crate) type Cover<'a> =
    dyn FnMut(&DomainTrust, &BTreeSet<KeyId>) -> Result<Option<DomainTrust>> + 'a;

/// Verify the archive at `path`: that it is a package its publisher made,
/// and whole. Its manifest verifies against the trust, and its payload
/// holds every file the manifest describes. The trust is first made to
/// cover the keys that signed it, with `cover`. With `expected`, it is also
/// that package and no other. Gives the package it is.
///
/// This is the one check of an archive: of one that is in the cache, of
/// one that was fetched to install or to keep, and of one that was given
/// as a file.
pub(crate) fn verify(
    path: &Path,
    expected: Option<&Id>,
    trust: &mut DomainTrust,
    policy: &VerifyPolicy,
    cover: &mut Cover<'_>,
) -> Result<Id> {
    let mut archive = Archive::open(File::open(path).map_err(io_at(path))?)?;
    let id = archive.manifest().header().id()?;
    if let Some(expected) = expected
        && id != *expected
    {
        return Err(Error::InvalidArchive(format!(
            "{} is a different package, expected {expected}",
            path.display()
        )));
    }
    let signers: BTreeSet<KeyId> = archive
        .manifest()
        .signatures()
        .map(crate::Signature::key_id)
        .collect();
    if let Some(more) = cover(trust, &signers)? {
        *trust = more;
    }
    archive.manifest().verify(trust, policy)?;
    archive.check_contents()?;
    Ok(id)
}

/// [`verify`], of an archive that is to be the package `id`.
fn check(
    path: &Path,
    id: &Id,
    trust: &mut DomainTrust,
    policy: &VerifyPolicy,
    cover: &mut Cover<'_>,
) -> Result<()> {
    verify(path, Some(id), trust, policy, cover).map(|_| ())
}

fn discard(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(io_at(path)(error)),
        _ => Ok(()),
    }
}

/// Get the packages `ids` into the tree's cache, each verified, and say
/// where each is, in the order asked.
///
/// A package is looked for in the cache first, as an archive for any
/// platform the tree takes packages of. One that is there and does not
/// verify is deleted, and looked for in the repositories like one that was
/// not there. Then in the repositories of the trust list that are used, in
/// the order they come: the first whose copy of metadata lists the package,
/// in a channel the tree takes from it, is where it is fetched from. What is
/// fetched and does not verify is deleted, and is an error.
///
/// The publisher's trust is the tree's snapshot, looked up again where it
/// has run out, and with the certificates of the keys that signed a package
/// looked up where it does not have them, as [`Tree::refresh`] does it.
/// Nothing else is refreshed: a package is found in the copies of metadata
/// the tree has.
///
/// # Errors
///
/// - [`Error::ReadOnly`] if the tree was opened to read.
/// - [`Error::NoTrust`] and [`Error::TrustLookup`]: see [`Tree::refresh`].
/// - [`Error::NoSuchPackage`] if a package is not in the cache and no
///   repository lists it.
/// - [`Error::InvalidArchive`], [`Error::NoSignature`],
///   [`Error::NoValidSignature`] and what checking an archive's contents
///   gives, for what was fetched.
/// - What [`Backends::source`](crate::tree::Backends::source) and reading a repository give.
pub fn obtain(
    tree: &Tree,
    remote: &dyn Remote,
    ids: &[Id],
    now: OffsetDateTime,
) -> Result<Vec<Obtained>> {
    obtain_with(tree, remote, ids, &BTreeMap::new(), now)
}

/// [`obtain`], with packages that were given as files: `files` says where
/// the archive of each is.
///
/// One of these is not looked for in the cache or in a repository. Its
/// archive is verified as one that was fetched is, and then copied into the
/// tree's cache, where it is kept as any package's is. One that does not
/// verify is an error, and the file that was given is left as it is.
///
/// Its publisher need have no repository in the trust list: the trust is
/// looked up, and kept, as for any publisher.
///
/// # Errors
///
/// As [`obtain`].
pub fn obtain_with(
    tree: &Tree,
    remote: &dyn Remote,
    ids: &[Id],
    files: &BTreeMap<Id, PathBuf>,
    now: OffsetDateTime,
) -> Result<Vec<Obtained>> {
    tree.writable()?;
    let mut state = tree.state()?;
    let entries = state.repositories()?;
    let policy = tree.verify_policy(now);
    let accepts = tree.config().platform.accepts();
    let mut trusts: BTreeMap<Domain, DomainTrust> = BTreeMap::new();
    let mut all = Vec::new();
    'ids: for id in ids {
        let publisher = &id.name.publisher;
        if !trusts.contains_key(publisher) {
            let trust = tree.trust_of(&mut state, remote, publisher, now)?;
            trusts.insert(publisher.clone(), trust);
        }
        let Some(trust) = trusts.get_mut(publisher) else {
            continue;
        };
        let dir = tree.archive_dir(publisher);
        let mut cover = |trust: &DomainTrust, signers: &BTreeSet<KeyId>| {
            tree.cover(&mut state, remote, trust, signers)
        };

        if let Some(given) = files.get(id) {
            // it is copied and the copy is verified, so that what is kept
            // is what was verified whatever becomes of the file meanwhile
            crate::error::make_dirs(&dir)?;
            let staged = tempfile::NamedTempFile::new_in(&dir).map_err(io_at(&dir))?;
            fs::copy(given, staged.path()).map_err(io_at(given))?;
            // the copy is not as the file was, but as what is kept is
            crate::error::readable(staged.path())?;
            let copy = staged.path();
            check(copy, id, trust, &policy, &mut cover).map_err(|error| match error {
                // what is said of it is said of the file that was given
                Error::InvalidArchive(said) => Error::InvalidArchive(
                    said.replace(&copy.display().to_string(), &given.display().to_string()),
                ),
                other => other,
            })?;
            let header = Archive::open(File::open(copy).map_err(io_at(given))?)?
                .manifest()
                .header()
                .clone();
            let path = dir.join(crate::archive::file_name(&header));
            staged
                .persist(&path)
                .map_err(|error| io_at(&path)(error.error))?;
            tree.report(&Event::Verified { id });
            log::debug!(
                "{id} was provided as {} and is now stored in the cache",
                given.display()
            );
            all.push(Obtained {
                id: id.clone(),
                path,
                fetched: false,
            });
            continue 'ids;
        }
        for &platform in &accepts {
            let path = dir.join(id.archive_name(platform));
            if !path.is_file() {
                continue;
            }
            let checked = check(&path, id, trust, &policy, &mut cover);
            if let Err(error) = &checked {
                log::warn!(
                    "deleting unusable cached archive {}: {error}",
                    path.display()
                );
            }
            if checked.is_ok() {
                log::debug!("found {id} in the cache at {}", path.display());
                tree.report(&Event::Cached { id });
                all.push(Obtained {
                    id: id.clone(),
                    path,
                    fetched: false,
                });
                continue 'ids;
            }
            discard(&path)?;
        }

        for entry in entries.iter().filter(|entry| entry.enabled) {
            if entry.address.publisher() != publisher {
                continue;
            }
            for &platform in &accepts {
                let kept = tree.metadata_path(&entry.repository(), platform);
                if !kept.is_file() {
                    continue;
                }
                let Some(listed) = Metadata::open_read_only(&kept)?.get(id)? else {
                    continue;
                };
                let taken = tree.channels_of(entry);
                if !listed.channels.iter().any(|held| taken.contains(held)) {
                    continue;
                }
                let source = remote.source(&tree.located(remote, entry)?)?;
                let counted = Counted {
                    source: &*source,
                    tree,
                    id,
                    size: listed.size,
                };
                let repository = Repository::new(&counted, entry.repository());
                tree.report(&Event::Fetching {
                    id,
                    fetched: 0,
                    size: listed.size,
                });
                let path = repository.fetch(&listed, &dir)?;
                if let Err(error) = check(&path, id, trust, &policy, &mut cover) {
                    discard(&path)?;
                    return Err(error);
                }
                tree.report(&Event::Verified { id });
                log::debug!("fetched {id} from {}", entry.repository());
                all.push(Obtained {
                    id: id.clone(),
                    path,
                    fetched: true,
                });
                continue 'ids;
            }
        }
        return Err(Error::NoSuchPackage(id.to_string()));
    }
    Ok(all)
}

/// How many bytes come between one saying of how a fetch stands and the
/// next.
const SAID_EVERY: u64 = 64 * 1024;

/// A repository's store, with what is read of a package said as it comes.
pub(crate) struct Counted<'a> {
    pub(crate) source: &'a dyn ostore::Source,
    pub(crate) tree: &'a Tree,
    pub(crate) id: &'a Id,
    pub(crate) size: u64,
}

impl ostore::Source for Counted<'_> {
    fn read(&self, key: &ostore::ObjectKey, to: &mut dyn Write) -> ostore::Result<bool> {
        let mut counting = Counting {
            to,
            of: self,
            fetched: 0,
            said: 0,
        };
        self.source.read(key, &mut counting)
    }

    fn read_from(
        &self,
        key: &ostore::ObjectKey,
        offset: u64,
        to: &mut dyn Write,
    ) -> ostore::Result<bool> {
        let mut counting = Counting {
            to,
            of: self,
            fetched: offset,
            said: offset,
        };
        self.source.read_from(key, offset, &mut counting)
    }

    fn read_versioned(
        &self,
        key: &ostore::ObjectKey,
        known: Option<&ostore::Tag>,
        to: &mut dyn Write,
    ) -> ostore::Result<ostore::Got> {
        self.source.read_versioned(key, known, to)
    }

    fn size(&self, key: &ostore::ObjectKey) -> ostore::Result<ostore::Size> {
        self.source.size(key)
    }

    fn media_type(&self, key: &ostore::ObjectKey) -> ostore::Result<Option<String>> {
        self.source.media_type(key)
    }

    fn metadata(
        &self,
        key: &ostore::ObjectKey,
    ) -> ostore::Result<Option<std::collections::BTreeMap<String, String>>> {
        self.source.metadata(key)
    }
}

struct Counting<'a> {
    to: &'a mut dyn Write,
    of: &'a Counted<'a>,
    fetched: u64,
    said: u64,
}

impl Write for Counting<'_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let written = self.to.write(bytes)?;
        self.fetched += written as u64;
        let all = self.fetched == self.of.size && self.said != self.fetched;
        if self.fetched - self.said >= SAID_EVERY || all {
            self.said = self.fetched;
            self.of.tree.report(&Event::Fetching {
                id: self.of.id,
                fetched: self.fetched,
                size: self.of.size,
            });
        }
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.to.flush()
    }
}

/// The packages that were got, as what a transaction installs from.
#[cfg(unix)]
#[derive(Clone, Debug, Default)]
pub struct Archives {
    paths: BTreeMap<Id, PathBuf>,
}

#[cfg(unix)]
impl Archives {
    pub fn new(obtained: &[Obtained]) -> Archives {
        Archives {
            paths: obtained
                .iter()
                .map(|one| (one.id.clone(), one.path.clone()))
                .collect(),
        }
    }
}

#[cfg(unix)]
impl crate::tree::Packages for Archives {
    fn package(
        &mut self,
        id: &Id,
    ) -> Result<(crate::Manifest, Box<dyn crate::tree::Contents + '_>)> {
        let path = self
            .paths
            .get(id)
            .ok_or_else(|| Error::NoSuchPackage(id.to_string()))?;
        let archive = Archive::open(File::open(path).map_err(io_at(path))?)?;
        Ok((archive.manifest().clone(), Box::new(archive)))
    }
}
