//! Fetching a package to a directory without installing it, for any
//! platform, and checking an archive that is in no tree.

use super::{
    obtain::Counted,
    repos::{fresh, trust_to_read},
};
use crate::{
    Error, Id, Platform, Requirement, Result,
    archive::Archive,
    error::io_at,
    repository::{Entry, Metadata, Repository},
    solve::{Pool, meets},
    tree::{Event, Remote, Security, Tree, TrustEntry, covering, looked_up},
};
use opki::{DomainTrust, KeyId, VerifyPolicy};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    path::{Path, PathBuf},
};
use time::OffsetDateTime;

/// Whether the archive at `path` verifies against `trust`, once that has
/// the certificates of the keys that signed it, and is whole.
fn verified(
    remote: Option<&dyn Remote>,
    path: &Path,
    trust: &mut DomainTrust,
    policy: &VerifyPolicy,
) -> Result<Id> {
    let mut archive = Archive::open(File::open(path).map_err(io_at(path))?)?;
    let signers: BTreeSet<KeyId> = archive
        .manifest()
        .signatures()
        .map(crate::Signature::key_id)
        .collect();
    if let Some(remote) = remote
        && let Some(more) = covering(remote, trust, &signers)?
    {
        *trust = more;
    }
    archive.manifest().verify(trust, policy)?;
    archive.check_contents()?;
    archive.manifest().header().id()
}

/// Check an archive that is in no tree: that its publisher made it, and
/// that it is whole. The publisher's trust is looked up now, and is not
/// kept anywhere. Returns the package it is.
///
/// # Errors
///
/// [`Error::Io`] and [`Error::InvalidArchive`] for what cannot be read as a
/// package; [`Error::TrustLookup`]; [`Error::NoSignature`] and
/// [`Error::NoValidSignature`]; and what checking its contents gives.
pub fn validate(remote: &dyn Remote, path: &Path, now: OffsetDateTime) -> Result<Id> {
    let publisher = Archive::open(File::open(path).map_err(io_at(path))?)?
        .manifest()
        .header()
        .publisher
        .clone();
    let mut trust = looked_up(remote, &publisher, None)?;
    verified(Some(remote), path, &mut trust, &VerifyPolicy::at(now))
}

/// Fetch the package that meets each of `requirements`, for `platform`,
/// into `dir`, and say where each archive is, in order. Nothing is
/// installed, and what a package needs is not fetched with it.
///
/// - **What there is** is what the repositories of the trust list that are
///   used list now, for the platforms a machine of `platform` takes, in the
///   channels the tree takes from each. Their metadata is fetched for this,
///   and the tree's copies are left as they are: so a package can be fetched
///   for a platform the tree is not for.
/// - **Which package** is the best that has the requirement's name and
///   meets it: of the repository that comes first, and of those the newest.
/// - **It is verified** as a package that is installed is, against the
///   publisher's trust: the tree's snapshot, or one looked up where that
///   has run out. Nothing of the tree is changed, so the tree may be one
///   that was opened to read.
///
/// # Errors
///
/// [`Error::NoSuchPackage`] where nothing meets a requirement, what
/// reading a repository gives, and what verifying a package gives: what
/// was fetched and does not verify is deleted.
pub fn fetch(
    tree: &Tree,
    remote: &dyn Remote,
    requirements: &[Requirement],
    platform: Platform,
    dir: &Path,
    now: OffsetDateTime,
) -> Result<Vec<PathBuf>> {
    let mut entries = tree.state()?.repositories()?;
    entries.retain(|entry| entry.enabled);
    let offline = tree.config().security == Security::Offline;
    let policy = tree.verify_policy(now);
    let scratch = tempfile::tempdir()?;
    let mut trusts: BTreeMap<opki::Domain, DomainTrust> = BTreeMap::new();
    let mut pool = Pool::new(platform)?;
    // where each package is listed: the first repository that has it
    let mut listed: BTreeMap<Id, (&TrustEntry, Entry)> = BTreeMap::new();
    for (place, entry) in entries.iter().enumerate() {
        let publisher = entry.address.publisher();
        if !trusts.contains_key(publisher) {
            let trust = trust_to_read(tree, remote, publisher, now)?;
            trusts.insert(publisher.clone(), trust);
        }
        let Some(trust) = trusts.get_mut(publisher) else {
            continue;
        };
        let of = platform.accepts();
        let channels: Vec<_> = entry.channels.iter().cloned().collect();
        for (_, kept) in fresh(tree, remote, entry, &of, scratch.path(), trust, &policy)? {
            for found in Metadata::open_read_only(&kept)?.entries(&channels)? {
                let id = found.header.id()?;
                if pool.add(found.header.clone(), place as u32)? {
                    listed.insert(id, (entry, found));
                }
            }
        }
    }
    // which package each is, and where its archive would go: said for all
    // of them before any is written
    let mut chosen: Vec<(Id, &TrustEntry, &Entry, PathBuf)> = Vec::new();
    for requirement in requirements {
        let best = pool
            .candidates(&requirement.name)
            .into_iter()
            .find(|header| meets(header, requirement))
            .ok_or_else(|| Error::NoSuchPackage(requirement.name.to_string()))?;
        let id = best.id()?;
        let (entry, found) = listed
            .get(&id)
            .ok_or_else(|| Error::NoSuchPackage(id.to_string()))?;
        let path = dir.join(crate::archive::file_name(&found.header));
        // an archive's name does not say whose it is
        if let Some((other, ..)) = chosen
            .iter()
            .find(|(other, .., at)| *at == path && *other != id)
        {
            return Err(Error::InvalidRequest(
                format!("{id} and {other}"),
                "their archives have one name, and would be one file: fetch them to two directories",
            ));
        }
        if path.is_file() {
            let there = File::open(&path)
                .ok()
                .and_then(|file| Archive::open(file).ok())
                .and_then(|archive| archive.manifest().header().id().ok());
            if there.as_ref() != Some(&id) {
                return Err(Error::InvalidRequest(
                    path.display().to_string(),
                    "it is there already, and is not the package that would be fetched to it",
                ));
            }
        }
        chosen.push((id, entry, found, path));
    }
    std::fs::create_dir_all(dir).map_err(io_at(dir))?;
    let mut fetched = Vec::new();
    for (id, entry, found, _) in chosen {
        let Some(trust) = trusts.get_mut(entry.address.publisher()) else {
            continue;
        };
        let source = remote.source(entry)?;
        let id = &id;
        let counted = Counted {
            source: &*source,
            tree,
            id,
            size: found.size,
        };
        let repository = Repository::new(
            &counted,
            entry.address.publisher().clone(),
            entry.address.name().clone(),
        );
        tree.report(&Event::Fetching {
            id,
            fetched: 0,
            size: found.size,
        });
        let path = repository.fetch(found, dir)?;
        let reach = (!offline).then_some(remote);
        if let Err(error) = verified(reach, &path, trust, &policy) {
            let _ = std::fs::remove_file(&path);
            return Err(error);
        }
        tree.report(&Event::Verified { id });
        log::info!(
            "fetched {id} from {} to {}",
            entry.repository(),
            path.display()
        );
        fetched.push(path);
    }
    Ok(fetched)
}
