//! Refreshing a tree: bringing its publishers' trust snapshots and the
//! copies of its repositories' metadata up to date.

use super::{config::Security, open::Tree, state::State, trust::TrustEntry};
use crate::{
    Error, Platform, Result,
    repository::{self, Repository, Source},
};
use opki::{Domain, DomainTrust, VerifyPolicy};
use std::collections::BTreeMap;
use time::{Duration, OffsetDateTime};

/// What is outside a tree, which a refresh reaches: the publishers' trust,
/// and the repositories. Whoever refreshes a tree says how each is reached.
pub trait Remote {
    /// The trust of a publisher, looked up now.
    fn trust(&mut self, publisher: &Domain) -> Result<DomainTrust>;

    /// The store that the repository of a trust list entry is in, to read.
    fn source(&mut self, entry: &TrustEntry) -> Result<Box<dyn Source + '_>>;
}

/// What refreshing one repository of the trust list gave.
#[derive(Debug)]
pub struct Refreshed {
    /// The repository, as `publisher/reponame`.
    pub repository: String,
    /// What it gave for each platform the tree takes packages of, in the
    /// order the tree takes them, or why it could not be refreshed.
    pub platforms: Result<Vec<(Platform, repository::Refreshed)>>,
}

/// The trust snapshot a tree has for a publisher.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub trust: DomainTrust,
    /// Whether it has run out: a refresh would fetch another.
    pub stale: bool,
}

impl Tree {
    /// The trust snapshot the tree has for a publisher, if it has one, and
    /// whether it has run out at `now`. Nothing is looked up.
    pub fn snapshot(&self, publisher: &Domain, now: OffsetDateTime) -> Result<Option<Snapshot>> {
        Ok(self.state()?.trust(publisher)?.map(|trust| Snapshot {
            stale: now > trust.expires_at,
            trust,
        }))
    }

    /// How headers are verified in this tree at `now`: against a snapshot
    /// that has not run out, or where the security is `offline`, against the
    /// one the tree has, however old it is.
    pub fn verify_policy(&self, now: OffsetDateTime) -> VerifyPolicy {
        let mut policy = VerifyPolicy::at(now);
        if self.config().security == Security::Offline {
            policy.max_trust_age = Some(Duration::MAX);
        }
        policy
    }

    /// The trust to verify a publisher's packages against, fetched again if
    /// the tree's has run out and its security is `default`.
    pub(crate) fn trust_of(
        &self,
        state: &mut State,
        remote: &mut dyn Remote,
        publisher: &Domain,
        now: OffsetDateTime,
    ) -> Result<DomainTrust> {
        let held = state.trust(publisher)?;
        if self.config().security == Security::Offline {
            return held.ok_or_else(|| Error::NoTrust(publisher.to_string()));
        }
        if let Some(held) = held
            && now <= held.expires_at
        {
            return Ok(held);
        }
        let fetched = remote
            .trust(publisher)
            .map_err(|error| Error::TrustLookup(publisher.to_string(), error.to_string()))?;
        if fetched.domain != *publisher {
            return Err(Error::TrustLookup(
                publisher.to_string(),
                format!("what was found is the trust of {}", fetched.domain),
            ));
        }
        state.set_trust(&fetched)?;
        Ok(fetched)
    }

    fn refresh_one(
        &self,
        remote: &mut dyn Remote,
        entry: &TrustEntry,
        trust: &DomainTrust,
        policy: &VerifyPolicy,
    ) -> Result<Vec<(Platform, repository::Refreshed)>> {
        let (publisher, name) = (entry.address.publisher(), entry.address.name());
        let source = remote.source(entry)?;
        let repository = Repository::new(&*source, publisher.clone(), name.clone());
        let mut platforms = Vec::new();
        for platform in self.config().platform.accepts() {
            let kept = self.metadata_path(publisher, name, platform);
            platforms.push((
                platform,
                repository.refresh(platform, &kept, trust, policy)?,
            ));
        }
        Ok(platforms)
    }

    /// Refresh the tree: for each repository of the trust list that is
    /// used, in the order they come, bring the publisher's trust snapshot
    /// and the copies of the repository's metadata up to date.
    ///
    /// - **The trust.** Where the security is `default`, a snapshot that has
    ///   run out at `now`, or that the tree does not have, is looked up
    ///   again and kept. Where it is `offline`, nothing is looked up, and
    ///   the snapshot the tree has is used however old it is.
    /// - **The metadata,** for each platform the tree takes packages of, as
    ///   [`Repository::refresh`] does it, into the tree's cache.
    ///
    /// A repository that cannot be refreshed does not stop the others: what
    /// each gave, or why it failed, is returned, in the order of the trust
    /// list. A publisher whose trust could not be had is tried again for the
    /// next of its repositories.
    ///
    /// A refresh is not a transaction, and can be done while one is open.
    ///
    /// # Errors
    ///
    /// [`Error::ReadOnly`] if the tree was opened to read, and what reading
    /// the trust list gives. For one repository:
    ///
    /// - [`Error::NoTrust`] where the security is `offline` and the tree has
    ///   no snapshot of the publisher.
    /// - [`Error::TrustLookup`] where the trust could not be looked up.
    /// - What [`Remote::source`] and [`Repository::refresh`] give.
    pub fn refresh(
        &mut self,
        remote: &mut dyn Remote,
        now: OffsetDateTime,
    ) -> Result<Vec<Refreshed>> {
        self.writable()?;
        let mut state = self.state()?;
        let policy = self.verify_policy(now);
        let mut trusts: BTreeMap<Domain, DomainTrust> = BTreeMap::new();
        let mut all = Vec::new();
        for entry in state.repositories()? {
            if !entry.enabled {
                continue;
            }
            let publisher = entry.address.publisher();
            let trust = match trusts.get(publisher) {
                Some(trust) => Ok(trust.clone()),
                None => self.trust_of(&mut state, remote, publisher, now),
            };
            let platforms = trust.and_then(|trust| {
                trusts.insert(publisher.clone(), trust.clone());
                self.refresh_one(remote, &entry, &trust, &policy)
            });
            all.push(Refreshed {
                repository: entry.repository(),
                platforms,
            });
        }
        Ok(all)
    }
}
