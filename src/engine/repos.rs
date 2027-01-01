//! A repository of a tree's trust list: what it has, and changing it.

use super::reach::Lazy;
use crate::{
    Error, Id, Platform, Result,
    repository::{
        Changed, Channel, Check, Entry, Metadata, Operations, Published, Refresh, Repository,
        RepositoryName, platforms,
    },
    tree::{Backends, Remote, Tree, TrustEntry, covering, looked_up},
};
use opki::{Domain, DomainTrust, VerifyPolicy};
use std::{
    cell::OnceCell,
    path::{Path, PathBuf},
};
use time::OffsetDateTime;

/// A package a repository lists, for a platform.
#[derive(Clone, Debug, PartialEq, Eq)]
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
    let offline = tree.security() == crate::tree::Security::Offline;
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
    let offline = tree.security() == crate::tree::Security::Offline;
    let source = remote.source(&tree.located(remote, entry)?)?;
    let (publisher, name) = (entry.address.publisher(), entry.address.name());
    let repository = Repository::new(&*source, entry.repository());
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
                "{}/{name} lists {}, which failed verification: {}",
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

/// Which of what a repository has is listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    /// What the tree takes from it: the packages its copies of metadata
    /// list, for the platforms the tree takes, in the channels of the
    /// entry, or in those every repository is read in where they were said:
    /// see [`Tree::channels_of`]. Nothing is fetched.
    Subscribed,
    /// Everything it has: its metadata is fetched for every platform, as it
    /// is now, and every package in any channel is listed. The tree's
    /// copies are left as they are.
    All,
}

/// A repository of a tree's trust list: what it has, and changing it.
///
/// It is read where its entry says it is, and changed where the entry says
/// it is published to, which is the same place unless the entry says
/// another. One that was added by its short name is where its publisher's
/// records say, looked up when its store is first opened: see
/// [`Tree::located`]. The tree is read and never changed, so this is had of a tree
/// that was opened to read.
pub struct TrustedRepository<'a> {
    tree: &'a Tree,
    /// What reaches outside the tree, which is not made until it is needed:
    /// what the tree takes from a repository is read without it.
    remote: Lazy<'a>,
    entry: TrustEntry,
    now: OffsetDateTime,
    /// The platforms what changes it is done to, where they were said.
    platforms: Option<Vec<Platform>>,
}

impl std::fmt::Debug for TrustedRepository<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TrustedRepository")
            .field("entry", &self.entry)
            .field("platforms", &self.platforms)
            .finish_non_exhaustive()
    }
}

impl<'a> TrustedRepository<'a> {
    /// The repository `name` of the tree's trust list.
    ///
    /// # Errors
    ///
    /// [`Error::NoSuchRepository`] where the trust list has none of the
    /// name.
    pub(crate) fn of(
        tree: &'a Tree,
        remote: &'a OnceCell<Box<dyn Remote>>,
        name: &RepositoryName,
        now: OffsetDateTime,
    ) -> Result<TrustedRepository<'a>> {
        let entry = tree
            .state()?
            .repository(name)?
            .ok_or_else(|| Error::NoSuchRepository(name.to_string()))?;
        Ok(TrustedRepository {
            tree,
            remote: Lazy(remote),
            entry,
            now,
            platforms: None,
        })
    }

    /// The same repository, with what changes it done to `platforms` only,
    /// and not to every platform that has what the change is about: yanking,
    /// the channels of a package, pruning and repairing.
    pub fn on(mut self, platforms: &[Platform]) -> TrustedRepository<'a> {
        self.platforms = Some(platforms.to_vec());
        self
    }

    /// The same repository, pruned to `count` versions and not to as many
    /// as its entry says, when it is published to and when it is pruned.
    /// 0 is to prune nothing.
    pub fn pruning(mut self, count: u32) -> TrustedRepository<'a> {
        self.entry.prune = count;
        self
    }

    /// The platforms what changes it is done to: none is every platform.
    fn platforms(&self) -> Option<&[Platform]> {
        self.platforms.as_deref()
    }

    /// Which repository it is.
    pub fn name(&self) -> RepositoryName {
        self.entry.repository()
    }

    /// Its entry in the trust list, as it was when this was had.
    pub fn entry(&self) -> &TrustEntry {
        &self.entry
    }

    /// What changes the repository, where it is published to: where its
    /// entry says it is published, or else where it is, which of one that
    /// was added by its short name is where it is found now.
    fn published(&self) -> Result<Box<dyn Operations + '_>> {
        if self.entry.publish.is_some() {
            return self.remote.operations(&self.entry);
        }
        let entry = self.tree.located(&self.remote, &self.entry)?;
        // what is given lives as long as what reaches outside the tree
        self.remote.operations(&entry)
    }

    /// What it has. They are in the order of the platforms, and then as
    /// the metadata lists them.
    ///
    /// # Errors
    ///
    /// For [`View::All`], what looking up the publisher's trust and reading
    /// the repository give.
    pub fn contents(&self, view: View) -> Result<Vec<Listed>> {
        let (tree, entry) = (self.tree, &self.entry);
        let publisher = entry.address.publisher();
        let mut listed = Vec::new();
        if view == View::Subscribed {
            let channels: Vec<Channel> = tree.channels_of(entry).iter().cloned().collect();
            for platform in tree.config().platform.accepts() {
                let kept = tree.metadata_path(&entry.repository(), platform);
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
        let remote = &self.remote;
        let mut trust = trust_to_read(tree, remote, publisher, self.now)?;
        let policy = tree.verify_policy(self.now);
        let every = platforms();
        let copies = fresh(tree, remote, entry, &every, dir.path(), &mut trust, &policy)?;
        for (platform, kept) in copies {
            let metadata = Metadata::open_read_only(&kept)?;
            // every package is in a channel, so all of them is every channel's
            for entry in metadata.all()? {
                listed.push(Listed { platform, entry });
            }
        }
        Ok(listed)
    }

    /// Make it, in a store that has nothing in it: see
    /// [`Repository::init`].
    pub fn init(&self) -> Result<()> {
        self.published()?.init()?;
        log::info!("created repository {}", self.name());
        Ok(())
    }

    /// Empty it: everything in it is deleted. See [`Repository::reset`].
    pub fn reset(&self) -> Result<()> {
        self.published()?.reset()?;
        log::info!("emptied repository {}", self.name());
        Ok(())
    }

    /// Publish archives to it, in `channels`, and prune it to as many
    /// versions as its entry says: see [`Repository::publish`].
    pub fn publish(&self, archives: &[PathBuf], channels: &[Channel]) -> Result<Vec<Published>> {
        let published = self
            .published()?
            .publish(archives, channels, self.entry.prune)?;
        for platform in &published {
            log::info!(
                "published to {} for {}: {} added, {} already present, {} pruned",
                self.name(),
                platform.platform,
                platform.added.len(),
                platform.had.len(),
                platform.removed.len()
            );
        }
        Ok(published)
    }

    /// Yank a package from it, for every platform that has it, or for the
    /// platforms [`TrustedRepository::on`] said.
    pub fn yank(&self, id: &Id) -> Result<Vec<Changed>> {
        let changed = self.published()?.yank(id, self.platforms())?;
        log::info!("yanked {id} from {}", self.name());
        Ok(changed)
    }

    /// Put a package of it in a channel, for every platform that has it.
    pub fn add_to_channel(&self, id: &Id, channel: &Channel) -> Result<Vec<Changed>> {
        let changed = self
            .published()?
            .add_to_channel(id, channel, self.platforms())?;
        log::info!("added {id} to channel {channel} of {}", self.name());
        Ok(changed)
    }

    /// Take a package of it from a channel, for every platform that has
    /// it. One that is taken from its last channel is removed.
    pub fn remove_from_channel(&self, id: &Id, channel: &Channel) -> Result<Vec<Changed>> {
        let changed = self
            .published()?
            .remove_from_channel(id, channel, self.platforms())?;
        log::info!("removed {id} from channel {channel} of {}", self.name());
        Ok(changed)
    }

    /// Prune every platform of it to as many versions as its entry says.
    pub fn prune(&self) -> Result<Vec<Changed>> {
        self.published()?.prune(self.entry.prune, self.platforms())
    }

    /// Compare a platform's archives with its metadata, and change nothing:
    /// see [`Repository::check`].
    pub fn check(&self, platform: Platform) -> Result<Check> {
        self.published()?.check(platform)
    }

    /// Make its metadata say what there is: see [`Repository::repair`].
    pub fn repair(&self) -> Result<Vec<Changed>> {
        self.published()?.repair(self.platforms())
    }

    /// Delete the archives of a platform that nothing lists and that were
    /// last written before `before`: see [`Repository::gc`].
    pub fn gc(
        &self,
        platform: Platform,
        before: std::time::SystemTime,
    ) -> Result<Vec<ostore::ObjectKey>> {
        self.published()?.gc(platform, before)
    }
}
