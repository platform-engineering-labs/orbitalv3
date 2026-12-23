//! Getting the packages a change installs: from the tree's cache, or from
//! the repositories of its trust list, each verified before it is used.

use crate::{
    Error, Id, Result,
    archive::Archive,
    error::io_at,
    repository::{Metadata, Repository},
    tree::{Remote, Tree},
};
use opki::{Domain, DomainTrust, KeyId, VerifyPolicy};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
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
type Cover<'a> = dyn FnMut(&DomainTrust, &BTreeSet<KeyId>) -> Result<Option<DomainTrust>> + 'a;

/// Whether the archive at `path` is the package `id`, made by its publisher
/// and whole: its manifest verifies against the trust, and its payload holds
/// every file the manifest describes. The trust is first made to cover the
/// keys that signed it, with `cover`.
fn check(
    path: &Path,
    id: &Id,
    trust: &mut DomainTrust,
    policy: &VerifyPolicy,
    cover: &mut Cover<'_>,
) -> Result<()> {
    let mut archive = Archive::open(File::open(path).map_err(io_at(path))?)?;
    if archive.manifest().header().id()? != *id {
        return Err(Error::InvalidArchive(format!(
            "{} is not the package {id}",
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
    archive.check_contents()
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
/// - What [`Remote::source`] and reading a repository give.
pub fn obtain(
    tree: &Tree,
    remote: &dyn Remote,
    ids: &[Id],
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

        for platform in accepts {
            let path = dir.join(format!("{}@{}-{platform}.opkg", id.name.name, id.version));
            if !path.is_file() {
                continue;
            }
            if check(&path, id, trust, &policy, &mut cover).is_ok() {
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
            for platform in accepts {
                let kept = tree.metadata_path(publisher, entry.address.name(), platform);
                if !kept.is_file() {
                    continue;
                }
                let Some(listed) = Metadata::open_read_only(&kept)?.get(id)? else {
                    continue;
                };
                if !listed
                    .channels
                    .iter()
                    .any(|held| entry.channels.contains(held))
                {
                    continue;
                }
                let source = remote.source(entry)?;
                let repository =
                    Repository::new(&*source, publisher.clone(), entry.address.name().clone());
                let path = repository.fetch(&listed, &dir)?;
                if let Err(error) = check(&path, id, trust, &policy, &mut cover) {
                    discard(&path)?;
                    return Err(error);
                }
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
