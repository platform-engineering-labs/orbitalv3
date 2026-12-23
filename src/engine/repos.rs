//! A repository of a tree's trust list, by its name: what it has, and
//! changing it. Publishing reads the trust list and changes nothing of the
//! tree, so it is done on a tree that was opened to read.

use crate::{
    Error, Id, Name, Platform, Result,
    repository::{Changed, Channel, Entry, Metadata, Published, Refresh, Repository, platforms},
    tree::{Remote, Tree, TrustEntry, covering, looked_up},
};
use opki::{Domain, DomainTrust, VerifyPolicy};
use std::path::{Path, PathBuf};
use time::OffsetDateTime;

/// The trust list entry of the repository `named`, as `publisher/reponame`.
///
/// # Errors
///
/// [`Error::NoSuchRepository`] where the trust list has none of the name,
/// and [`Error::InvalidRepository`] for what is not a publisher and a
/// repository's name.
pub fn repository_named(tree: &Tree, named: &str) -> Result<TrustEntry> {
    let bad = || {
        Error::InvalidRepository(format!(
            "{named:?} is not a repository's name: it is publisher/reponame"
        ))
    };
    let (publisher, name) = named.split_once('/').ok_or_else(bad)?;
    let publisher: Domain = publisher.parse().map_err(|_| bad())?;
    let name: Name = name.parse().map_err(|_| bad())?;
    let entries = tree.state()?.repositories()?;
    entries
        .into_iter()
        .find(|entry| entry.address.publisher() == &publisher && entry.address.name() == &name)
        .ok_or_else(|| Error::NoSuchRepository(named.to_string()))
}

/// A package a repository lists, for a platform.
#[derive(Clone, Debug)]
pub struct Listed {
    pub platform: Platform,
    pub entry: Entry,
}

/// A publisher's trust, to read a repository with and not to keep: the
/// tree's snapshot where it has not run out, or is all there may be, and
/// otherwise looked up.
pub(crate) fn trust_to_read(
    tree: &Tree,
    remote: &dyn Remote,
    publisher: &Domain,
    now: OffsetDateTime,
) -> Result<DomainTrust> {
    let held = tree.state()?.trust(publisher)?;
    let offline = tree.config().security == crate::tree::Security::Offline;
    match held {
        Some(held) if offline || now <= held.expires_at => Ok(held),
        None if offline => Err(Error::NoTrust(publisher.to_string())),
        held => looked_up(remote, publisher, held.as_ref()),
    }
}

/// Copies of a repository's metadata as it is now, for `of`, fetched into
/// `dir` and verified: each platform that has any, and where its copy is.
pub(crate) fn fresh(
    tree: &Tree,
    remote: &dyn Remote,
    entry: &TrustEntry,
    of: &[Platform],
    dir: &Path,
    trust: &mut DomainTrust,
    policy: &VerifyPolicy,
) -> Result<Vec<(Platform, PathBuf)>> {
    let offline = tree.config().security == crate::tree::Security::Offline;
    let source = remote.source(entry)?;
    let (publisher, name) = (entry.address.publisher(), entry.address.name());
    let repository = Repository::new(&*source, publisher.clone(), name.clone());
    let mut copies = Vec::new();
    for platform in of {
        let kept = dir.join(format!("{publisher}-{name}-{platform}.db"));
        let mut covered = None;
        let refreshed =
            repository.refresh_covering(*platform, &kept, trust, policy, &mut |signers| {
                covered = match offline {
                    true => None,
                    false => covering(remote, trust, signers)?,
                };
                Ok(covered.clone())
            })?;
        if let Some(more) = covered {
            *trust = more;
        }
        for unverified in &refreshed.unverified {
            log::warn!(
                "{}/{name} lists {}, which does not verify: {}",
                publisher,
                unverified.id,
                unverified.why
            );
        }
        if refreshed.state != Refresh::Absent {
            copies.push((*platform, kept));
        }
    }
    Ok(copies)
}

/// What a repository of the trust list has.
///
/// - **Without `all`,** what the tree takes from it: the packages its copies
///   of metadata list, for the platforms the tree takes, in the channels of
///   the entry. Nothing is fetched.
/// - **With `all`,** everything it has: its metadata is fetched for every
///   platform, as it is now, and every package in any channel is listed.
///   The tree's copies are left as they are.
///
/// They are in the order of the platforms, and then as the metadata lists
/// them.
///
/// # Errors
///
/// With `all`, what looking up the publisher's trust and reading the
/// repository give.
pub fn repository_contents(
    tree: &Tree,
    remote: &dyn Remote,
    entry: &TrustEntry,
    all: bool,
    now: OffsetDateTime,
) -> Result<Vec<Listed>> {
    let (publisher, name) = (entry.address.publisher(), entry.address.name());
    let mut listed = Vec::new();
    if !all {
        let channels: Vec<Channel> = entry.channels.iter().cloned().collect();
        for platform in tree.config().platform.accepts() {
            let kept = tree.metadata_path(publisher, name, platform);
            if !kept.is_file() {
                continue;
            }
            for entry in Metadata::open_read_only(&kept)?.entries(&channels)? {
                listed.push(Listed { platform, entry });
            }
        }
        return Ok(listed);
    }
    let dir = tempfile::tempdir()?;
    let mut trust = trust_to_read(tree, remote, publisher, now)?;
    let policy = tree.verify_policy(now);
    let copies = fresh(
        tree,
        remote,
        entry,
        &platforms(),
        dir.path(),
        &mut trust,
        &policy,
    )?;
    for (platform, kept) in copies {
        let metadata = Metadata::open_read_only(&kept)?;
        let channels = metadata.channels()?;
        for entry in metadata.entries(&channels)? {
            listed.push(Listed { platform, entry });
        }
    }
    Ok(listed)
}

/// Make the repository of a trust list entry, where it is published to.
///
/// # Errors
///
/// What [`Remote::store`] and [`Repository::init`] give.
pub fn init_repository(remote: &dyn Remote, entry: &TrustEntry) -> Result<()> {
    let store = remote.store(entry)?;
    let (publisher, name) = (entry.address.publisher(), entry.address.name());
    Repository::new(&*store, publisher.clone(), name.clone()).init()?;
    log::info!("made the repository {}", entry.repository());
    Ok(())
}

/// Empty the repository of a trust list entry, where it is published to:
/// everything in it is deleted. A store that has no repository is left as
/// it is.
///
/// # Errors
///
/// What [`Remote::store`] and [`Repository::reset`] give.
pub fn reset_repository(remote: &dyn Remote, entry: &TrustEntry) -> Result<()> {
    let store = remote.store(entry)?;
    let (publisher, name) = (entry.address.publisher(), entry.address.name());
    Repository::new(&*store, publisher.clone(), name.clone()).reset()?;
    log::info!("emptied the repository {}", entry.repository());
    Ok(())
}

/// Publish archives to the repository of a trust list entry, in `channels`,
/// and prune it to as many versions as the entry says.
///
/// # Errors
///
/// What [`Remote::store`] and [`Repository::publish`] give.
pub fn publish(
    remote: &dyn Remote,
    entry: &TrustEntry,
    archives: &[PathBuf],
    channels: &[Channel],
) -> Result<Vec<Published>> {
    let store = remote.store(entry)?;
    let (publisher, name) = (entry.address.publisher(), entry.address.name());
    let published = Repository::new(&*store, publisher.clone(), name.clone()).publish(
        archives,
        channels,
        entry.prune,
    )?;
    for platform in &published {
        log::info!(
            "published to {} for {}: {} added, {} there already, {} pruned",
            entry.repository(),
            platform.platform,
            platform.added.len(),
            platform.had.len(),
            platform.removed.len()
        );
    }
    Ok(published)
}

/// Yank a package from the repository of a trust list entry, for every
/// platform that has it.
///
/// # Errors
///
/// What [`Remote::store`] and [`Repository::yank`] give.
pub fn yank(remote: &dyn Remote, entry: &TrustEntry, id: &Id) -> Result<Vec<Changed>> {
    let store = remote.store(entry)?;
    let (publisher, name) = (entry.address.publisher(), entry.address.name());
    let changed = Repository::new(&*store, publisher.clone(), name.clone()).yank(id, None)?;
    log::info!("yanked {id} from {}", entry.repository());
    Ok(changed)
}

/// Put a package of the repository of a trust list entry in a channel, or
/// with `add` false take it from one, for every platform that has it.
///
/// # Errors
///
/// What [`Remote::store`], [`Repository::add_to_channel`] and
/// [`Repository::remove_from_channel`] give.
pub fn set_channel(
    remote: &dyn Remote,
    entry: &TrustEntry,
    id: &Id,
    channel: &Channel,
    add: bool,
) -> Result<Vec<Changed>> {
    let store = remote.store(entry)?;
    let (publisher, name) = (entry.address.publisher(), entry.address.name());
    let repository = Repository::new(&*store, publisher.clone(), name.clone());
    let changed = match add {
        true => repository.add_to_channel(id, channel, None)?,
        false => repository.remove_from_channel(id, channel, None)?,
    };
    log::info!(
        "{id} is {} the channel {channel} of {}",
        if add { "in" } else { "out of" },
        entry.repository()
    );
    Ok(changed)
}
