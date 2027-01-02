//! Refreshing a tree: bringing its publishers' trust snapshots and the
//! copies of its repositories' metadata up to date.

use super::{config::Security, open::Tree, progress::Event, state::State, trust::TrustEntry};
use crate::{
    Error, Platform, Result,
    repository::{self, Operations, Repository, RepositoryName},
};
use opki::{Domain, DomainTrust, KeyId, VerifyPolicy, dns::Repo};
use ostore::{Source, Store};
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use time::{Duration, OffsetDateTime};

/// What looks up a publisher's trust. A publisher's roots are found by its
/// name. The certificate of a key that signs, and of the key that issued
/// that one, are found by the key, which a signature names.
pub trait TrustLookup {
    /// The trust of a publisher, looked up now: its roots, and everything
    /// `held`, the snapshot there is of it, has, looked up again. What is
    /// no longer published is not in what is given.
    fn trust(&self, publisher: &Domain, held: Option<&DomainTrust>) -> Result<DomainTrust>;

    /// The certificates from the key `signer` of a publisher up to its
    /// root, looked up now.
    ///
    /// # Errors
    ///
    /// opki's `certificate-not-found` where the publisher has no
    /// certificate for the key: that is not a failure to look it up.
    fn chain(&self, publisher: &Domain, signer: &KeyId) -> Result<DomainTrust>;

    /// The records a publisher has of where its repositories are, looked
    /// up now: one for each repository, with its name and its URI. A
    /// publisher that has none gives none. This is how a repository that
    /// was added by its short name, `publisher/reponame`, is found.
    ///
    /// What does not say how gives [`Error::InvalidRequest`]: it looks up
    /// trust and nothing else, and a repository is not found by its short
    /// name through it.
    fn repositories(&self, publisher: &Domain) -> Result<Vec<Repo>> {
        Err(Error::InvalidRequest(
            format!("the repositories of {publisher}"),
            "what looks up trust for this tree does not look up where a publisher's \
             repositories are: a repository is found by its short name through one that does, \
             or is given by its address",
        ))
    }
}

/// What opens the stores that repositories are in.
pub trait Backends {
    /// The store that the repository of a trust list entry is in, to read.
    fn source(&self, entry: &TrustEntry) -> Result<Box<dyn Source + '_>>;

    /// The store that the repository of a trust list entry is published
    /// to, to change: where the entry says it publishes, or where it is.
    fn store(&self, entry: &TrustEntry) -> Result<Box<dyn Store + '_>>;

    /// What changes the repository of a trust list entry and keeps it in
    /// order, as operations. Unless it is said otherwise, that is the
    /// repository in the store it is published to. A repository that is not
    /// in a store, as one behind a server is not, says its own here, and
    /// has no store to give.
    fn operations(&self, entry: &TrustEntry) -> Result<Box<dyn Operations + '_>> {
        let store = self.store(entry)?;
        let name = entry.repository();
        Ok(Box::new(Repository::new(store, name)))
    }
}

/// What fetches a file that is in no repository, by where it is.
pub trait Fetcher {
    /// Write the file at a URL to `to`: a package that was given by where
    /// it is.
    fn fetch(&self, url: &str, to: &mut dyn std::io::Write) -> Result<()>;
}

/// What reaches outside a tree: all three of what looks up trust, what
/// opens the stores of repositories, and what fetches a file by its URL.
/// Whatever is all three is this, and [`Provided`] makes one of three that
/// are apart, so that a program can give its own of one and keep the
/// standard ones of the rest.
pub trait Remote: TrustLookup + Backends + Fetcher {}

impl<T: TrustLookup + Backends + Fetcher + ?Sized> Remote for T {}

// What is held by a pointer is what it points at: so that one of these is
// given as it is, borrowed, boxed or shared.

impl<T: TrustLookup + ?Sized> TrustLookup for &T {
    fn trust(&self, publisher: &Domain, held: Option<&DomainTrust>) -> Result<DomainTrust> {
        (**self).trust(publisher, held)
    }

    fn chain(&self, publisher: &Domain, signer: &KeyId) -> Result<DomainTrust> {
        (**self).chain(publisher, signer)
    }

    fn repositories(&self, publisher: &Domain) -> Result<Vec<Repo>> {
        (**self).repositories(publisher)
    }
}

impl<T: Backends + ?Sized> Backends for &T {
    fn source(&self, entry: &TrustEntry) -> Result<Box<dyn Source + '_>> {
        (**self).source(entry)
    }

    fn store(&self, entry: &TrustEntry) -> Result<Box<dyn Store + '_>> {
        (**self).store(entry)
    }

    fn operations(&self, entry: &TrustEntry) -> Result<Box<dyn Operations + '_>> {
        (**self).operations(entry)
    }
}

impl<T: Fetcher + ?Sized> Fetcher for &T {
    fn fetch(&self, url: &str, to: &mut dyn std::io::Write) -> Result<()> {
        (**self).fetch(url, to)
    }
}

impl<T: TrustLookup + ?Sized> TrustLookup for Box<T> {
    fn trust(&self, publisher: &Domain, held: Option<&DomainTrust>) -> Result<DomainTrust> {
        (**self).trust(publisher, held)
    }

    fn chain(&self, publisher: &Domain, signer: &KeyId) -> Result<DomainTrust> {
        (**self).chain(publisher, signer)
    }

    fn repositories(&self, publisher: &Domain) -> Result<Vec<Repo>> {
        (**self).repositories(publisher)
    }
}

impl<T: Backends + ?Sized> Backends for Box<T> {
    fn source(&self, entry: &TrustEntry) -> Result<Box<dyn Source + '_>> {
        (**self).source(entry)
    }

    fn store(&self, entry: &TrustEntry) -> Result<Box<dyn Store + '_>> {
        (**self).store(entry)
    }

    fn operations(&self, entry: &TrustEntry) -> Result<Box<dyn Operations + '_>> {
        (**self).operations(entry)
    }
}

impl<T: Fetcher + ?Sized> Fetcher for Box<T> {
    fn fetch(&self, url: &str, to: &mut dyn std::io::Write) -> Result<()> {
        (**self).fetch(url, to)
    }
}

impl<T: TrustLookup + ?Sized> TrustLookup for std::rc::Rc<T> {
    fn trust(&self, publisher: &Domain, held: Option<&DomainTrust>) -> Result<DomainTrust> {
        (**self).trust(publisher, held)
    }

    fn chain(&self, publisher: &Domain, signer: &KeyId) -> Result<DomainTrust> {
        (**self).chain(publisher, signer)
    }

    fn repositories(&self, publisher: &Domain) -> Result<Vec<Repo>> {
        (**self).repositories(publisher)
    }
}

impl<T: Backends + ?Sized> Backends for std::rc::Rc<T> {
    fn source(&self, entry: &TrustEntry) -> Result<Box<dyn Source + '_>> {
        (**self).source(entry)
    }

    fn store(&self, entry: &TrustEntry) -> Result<Box<dyn Store + '_>> {
        (**self).store(entry)
    }

    fn operations(&self, entry: &TrustEntry) -> Result<Box<dyn Operations + '_>> {
        (**self).operations(entry)
    }
}

impl<T: Fetcher + ?Sized> Fetcher for std::rc::Rc<T> {
    fn fetch(&self, url: &str, to: &mut dyn std::io::Write) -> Result<()> {
        (**self).fetch(url, to)
    }
}

impl<T: TrustLookup + ?Sized> TrustLookup for std::sync::Arc<T> {
    fn trust(&self, publisher: &Domain, held: Option<&DomainTrust>) -> Result<DomainTrust> {
        (**self).trust(publisher, held)
    }

    fn chain(&self, publisher: &Domain, signer: &KeyId) -> Result<DomainTrust> {
        (**self).chain(publisher, signer)
    }

    fn repositories(&self, publisher: &Domain) -> Result<Vec<Repo>> {
        (**self).repositories(publisher)
    }
}

impl<T: Backends + ?Sized> Backends for std::sync::Arc<T> {
    fn source(&self, entry: &TrustEntry) -> Result<Box<dyn Source + '_>> {
        (**self).source(entry)
    }

    fn store(&self, entry: &TrustEntry) -> Result<Box<dyn Store + '_>> {
        (**self).store(entry)
    }

    fn operations(&self, entry: &TrustEntry) -> Result<Box<dyn Operations + '_>> {
        (**self).operations(entry)
    }
}

impl<T: Fetcher + ?Sized> Fetcher for std::sync::Arc<T> {
    fn fetch(&self, url: &str, to: &mut dyn std::io::Write) -> Result<()> {
        (**self).fetch(url, to)
    }
}

/// What reaches outside a tree, put together from three that are apart.
#[derive(Clone, Debug)]
pub struct Provided<T, B, F> {
    /// What looks up a publisher's trust.
    pub trust: T,
    /// What opens the stores that repositories are in.
    pub backends: B,
    /// What fetches a file by its URL.
    pub fetcher: F,
}

impl<T: TrustLookup, B, F> TrustLookup for Provided<T, B, F> {
    fn trust(&self, publisher: &Domain, held: Option<&DomainTrust>) -> Result<DomainTrust> {
        self.trust.trust(publisher, held)
    }

    fn chain(&self, publisher: &Domain, signer: &KeyId) -> Result<DomainTrust> {
        self.trust.chain(publisher, signer)
    }

    fn repositories(&self, publisher: &Domain) -> Result<Vec<Repo>> {
        self.trust.repositories(publisher)
    }
}

impl<T, B: Backends, F> Backends for Provided<T, B, F> {
    fn source(&self, entry: &TrustEntry) -> Result<Box<dyn Source + '_>> {
        self.backends.source(entry)
    }

    fn store(&self, entry: &TrustEntry) -> Result<Box<dyn Store + '_>> {
        self.backends.store(entry)
    }

    fn operations(&self, entry: &TrustEntry) -> Result<Box<dyn Operations + '_>> {
        self.backends.operations(entry)
    }
}

impl<T, B, F: Fetcher> Fetcher for Provided<T, B, F> {
    fn fetch(&self, url: &str, to: &mut dyn std::io::Write) -> Result<()> {
        self.fetcher.fetch(url, to)
    }
}

/// A trust that has the certificates of more of `signers` than `trust` has,
/// looked up, or `None` where there is nothing to add: `trust` has them
/// all, or the publisher has none for those it lacks. Nothing is kept.
pub(crate) fn covering(
    remote: &dyn Remote,
    trust: &DomainTrust,
    signers: &BTreeSet<KeyId>,
) -> Result<Option<DomainTrust>> {
    let publisher = &trust.domain;
    let failed = |why: String| Error::TrustLookup(publisher.to_string(), why);
    let mut more = trust.clone();
    let mut added = false;
    for signer in signers {
        if has_chain(&more, signer) {
            continue;
        }
        match remote.chain(publisher, signer) {
            Ok(chain) => {
                log::debug!("fetched the certificate chain for key {signer} of {publisher}");
                more.merge(chain)
                    .map_err(|error| failed(error.to_string()))?;
                added = true;
            }
            // the publisher has no such key: what it signed does not verify
            Err(Error::Opki(opki::Error::CertificateNotFound { .. })) => {
                log::debug!("{publisher} has no certificate for key {signer}");
            }
            Err(error) => return Err(failed(error.to_string())),
        }
    }
    Ok(added.then_some(more))
}

/// A publisher's trust, looked up now and not kept: all of what `held` has
/// looked up again, or the roots alone.
pub(crate) fn looked_up(
    remote: &dyn Remote,
    publisher: &Domain,
    held: Option<&DomainTrust>,
) -> Result<DomainTrust> {
    let fetched = remote
        .trust(publisher, held)
        .map_err(|error| Error::TrustLookup(publisher.to_string(), error.to_string()))?;
    if fetched.domain != *publisher {
        return Err(Error::TrustLookup(
            publisher.to_string(),
            format!("received trust data for {} instead", fetched.domain),
        ));
    }
    log::debug!("fetched trust data for {publisher}");
    Ok(fetched)
}

/// Whether a trust has the certificates from a key that signs up to a root.
fn has_chain(trust: &DomainTrust, signer: &KeyId) -> bool {
    let Some(signer) = trust.cert(signer) else {
        return false;
    };
    let Some(issuer) = trust.cert(&signer.issuer_key_id()) else {
        return false;
    };
    trust.cert(&issuer.issuer_key_id()).is_some()
}

/// What refreshing one repository of the trust list gave.
#[derive(Debug)]
pub struct RepositoryRefresh {
    /// Which repository.
    pub repository: RepositoryName,
    /// What it gave for each platform the tree takes packages of, in the
    /// order the tree takes them, or why it could not be refreshed.
    pub platforms: Result<Vec<(Platform, repository::PlatformRefresh)>>,
}

/// What refreshing a tree gave: what each repository of the trust list that
/// is used gave, in the order they come. A repository that could not be
/// refreshed does not stop the others, so a refresh that returns may not be
/// whole: [`RefreshReport::is_complete`] says whether it is.
///
/// It is read as a slice of what each repository gave.
#[derive(Debug)]
pub struct RefreshReport {
    repositories: Vec<RepositoryRefresh>,
}

impl RefreshReport {
    /// What each repository gave, in the order they come.
    pub fn repositories(&self) -> &[RepositoryRefresh] {
        &self.repositories
    }

    /// The repositories that could not be refreshed, each with why, in the
    /// order they come.
    pub fn failures(&self) -> impl Iterator<Item = (&RepositoryName, &Error)> {
        self.repositories
            .iter()
            .filter_map(|one| match &one.platforms {
                Ok(_) => None,
                Err(error) => Some((&one.repository, error)),
            })
    }

    /// The packages that repositories list and that did not verify, each
    /// with the repository that lists it. They are left out of what the
    /// tree has to install.
    pub fn unverified(&self) -> impl Iterator<Item = (&RepositoryName, &repository::Unverified)> {
        self.repositories.iter().flat_map(|one| {
            let platforms = one.platforms.as_deref().unwrap_or_default();
            platforms.iter().flat_map(move |(_, refreshed)| {
                refreshed
                    .unverified
                    .iter()
                    .map(move |unverified| (&one.repository, unverified))
            })
        })
    }

    /// Whether every repository was refreshed.
    pub fn is_complete(&self) -> bool {
        self.failures().next().is_none()
    }
}

impl std::ops::Deref for RefreshReport {
    type Target = [RepositoryRefresh];

    fn deref(&self) -> &[RepositoryRefresh] {
        &self.repositories
    }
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
        if self.security() == Security::Offline {
            policy.max_trust_age = Some(Duration::MAX);
        }
        policy
    }

    /// The trust to verify a publisher's packages against, fetched again if
    /// the tree's has run out and its security is `default`.
    pub(crate) fn trust_of(
        &self,
        state: &mut State,
        remote: &dyn Remote,
        publisher: &Domain,
        now: OffsetDateTime,
    ) -> Result<DomainTrust> {
        let held = state.trust(publisher)?;
        if self.security() == Security::Offline {
            return held.ok_or_else(|| Error::NoTrust(publisher.to_string()));
        }
        if let Some(held) = &held
            && now <= held.expires_at
        {
            return Ok(held.clone());
        }
        let fetched = looked_up(remote, publisher, held.as_ref())?;
        state.set_trust(&fetched)?;
        Ok(fetched)
    }

    /// A trust that has the certificates of more of `signers` than `trust`
    /// has, looked up and kept, or `None` where there is nothing to add:
    /// `trust` has them all, the publisher has none for those it lacks, or
    /// the tree's security is `offline`, which looks nothing up.
    pub(crate) fn cover(
        &self,
        state: &mut State,
        remote: &dyn Remote,
        trust: &DomainTrust,
        signers: &BTreeSet<KeyId>,
    ) -> Result<Option<DomainTrust>> {
        if self.security() == Security::Offline {
            return Ok(None);
        }
        let more = covering(remote, trust, signers)?;
        if let Some(more) = &more {
            state.set_trust(more)?;
        }
        Ok(more)
    }

    /// Refresh the copies of one repository's metadata. `trust` is left as
    /// what they were verified against.
    fn refresh_one(
        &self,
        state: &mut State,
        remote: &dyn Remote,
        entry: &TrustEntry,
        trust: &mut DomainTrust,
        policy: &VerifyPolicy,
    ) -> Result<Vec<(Platform, repository::PlatformRefresh)>> {
        let named = entry.repository();
        let source = remote.source(entry)?;
        let repository = Repository::new(&*source, named.clone());
        let mut platforms = Vec::new();
        for platform in self.config().platform.accepts() {
            let kept = self.metadata_path(&named, platform);
            let mut covered = None;
            let refreshed =
                repository.refresh_covering(platform, &kept, trust, policy, &mut |signers| {
                    covered = self.cover(state, remote, trust, signers)?;
                    Ok(covered.clone())
                })?;
            if let Some(more) = covered {
                *trust = more;
            }
            platforms.push((platform, refreshed));
        }
        Ok(platforms)
    }

    /// Refresh the tree: for each repository of the trust list that is
    /// used, or of those that were given for what is opened where they
    /// were ([`Tree::set_repositories`]), in the order they come, bring the publisher's trust snapshot
    /// and the copies of the repository's metadata up to date.
    ///
    /// - **The trust.** Where the security is `default`, a snapshot that has
    ///   run out at `now`, or that the tree does not have, is looked up
    ///   again and kept. Where it is `offline`, nothing is looked up, and
    ///   the snapshot the tree has is used however old it is.
    /// - **Where it is.** A repository that was added by its short name is
    ///   found again by its publisher's records, as [`Tree::located`] does
    ///   it, and one that has moved is read whole from where it is now.
    /// - **The signers.** Before what a repository lists is verified, the
    ///   certificates of the keys that signed it, which the snapshot does
    ///   not have, are looked up and kept with it.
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
    /// - [`Error::TrustLookup`] where the trust could not be looked up, or
    ///   the records of where a repository is.
    /// - [`Error::NoSuchRepository`] and [`Error::InvalidRepository`] where
    ///   the publisher's records no longer say where a repository that was
    ///   added by its short name is.
    /// - What [`Backends::source`](crate::tree::Backends::source) and [`Repository::refresh`] give.
    pub fn refresh(&mut self, remote: &dyn Remote, now: OffsetDateTime) -> Result<RefreshReport> {
        self.writable()?;
        let mut state = self.state()?;
        let policy = self.verify_policy(now);
        let mut trusts: BTreeMap<Domain, DomainTrust> = BTreeMap::new();
        let mut all = Vec::new();
        for entry in self.repositories()? {
            if !entry.enabled {
                continue;
            }
            let publisher = entry.address.publisher();
            let repository = entry.repository();
            self.report(&Event::Refreshing {
                repository: &repository,
            });
            let trust = match trusts.remove(publisher) {
                Some(trust) => Ok(trust),
                None => self.trust_of(&mut state, remote, publisher, now),
            };
            let platforms = trust.and_then(|mut trust| {
                // where it is now, before anything is read from there
                let refreshed = self.located(remote, &entry).and_then(|entry| {
                    self.refresh_one(&mut state, remote, &entry, &mut trust, &policy)
                });
                trusts.insert(publisher.clone(), trust);
                refreshed
            });
            let refreshed = RepositoryRefresh {
                repository,
                platforms,
            };
            match &refreshed.platforms {
                Ok(platforms) => {
                    for (platform, one) in platforms {
                        log::debug!(
                            "refreshed {} for {platform}: {:?}, {} unverified packages skipped",
                            refreshed.repository,
                            one.state,
                            one.unverified.len()
                        );
                        for unverified in &one.unverified {
                            log::warn!(
                                "{} lists {}, which failed verification: {}",
                                refreshed.repository,
                                unverified.id,
                                unverified.why
                            );
                        }
                    }
                }
                Err(error) => log::warn!("failed to refresh {}: {error}", refreshed.repository),
            }
            self.report(&Event::Refreshed(&refreshed));
            all.push(refreshed);
        }
        Ok(RefreshReport { repositories: all })
    }
}
