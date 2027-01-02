//! Where a repository that was added by its short name is: found again by
//! its publisher's records each time the tree is opened and reaches it.

use super::{config::Security, open::Access, open::Tree, progress::Event, trust::TrustEntry};
use crate::{
    Error, Result,
    repository::{Address, RepositoryName, find},
    tree::Remote,
};
use opki::{Domain, dns::Repo};
use std::{cell::RefCell, collections::BTreeMap, ffi::OsString, path::PathBuf};

/// The records a publisher has of where its repositories are, looked up
/// now through what reaches outside a tree.
///
/// # Errors
///
/// [`Error::TrustLookup`] where they could not be looked up, and
/// [`Error::InvalidRequest`] where what reaches outside does not look them
/// up.
pub fn repository_records(remote: &dyn Remote, publisher: &Domain) -> Result<Vec<Repo>> {
    let found = remote
        .repositories(publisher)
        .map_err(|error| match error {
            // nothing was looked up: there is nothing to look up with
            error @ Error::InvalidRequest(..) => error,
            error => Error::TrustLookup(
                publisher.to_string(),
                format!("its repository records could not be looked up: {error}"),
            ),
        })?;
    log::debug!("fetched the repository records of {publisher}");
    Ok(found)
}

impl Tree {
    /// Give the tree records that were looked up before there was a tree,
    /// as [`repository_records`] looks them up, so that it does not look
    /// them up again while it is open.
    pub fn set_repository_records(&self, records: BTreeMap<Domain, Vec<Repo>>) {
        self.located.records.borrow_mut().extend(records);
    }
}

/// What was found while a tree is open: a publisher's records are looked
/// up once, and a repository is found once.
#[derive(Debug, Default)]
pub(crate) struct Located {
    records: RefCell<BTreeMap<Domain, Vec<Repo>>>,
    found: RefCell<BTreeMap<RepositoryName, Address>>,
}

impl Tree {
    /// Where the repository `repository` is, by the records its publisher
    /// has, looked up now: once for a publisher while the tree is open.
    /// Nothing of the tree is read or changed, and its security is not
    /// asked: this is what adds a repository by its short name.
    ///
    /// # Errors
    ///
    /// - [`Error::TrustLookup`] where the records could not be looked up.
    /// - [`Error::InvalidRequest`] where what reaches outside the tree
    ///   does not look them up.
    /// - [`Error::NoSuchRepository`] where the publisher has no record of
    ///   that name, and [`Error::InvalidRepository`] where its record is
    ///   no address, or is the address of another repository.
    pub fn resolve(&self, remote: &dyn Remote, repository: &RepositoryName) -> Result<Address> {
        let publisher = &repository.publisher;
        let mut records = self.located.records.borrow_mut();
        if !records.contains_key(publisher) {
            records.insert(publisher.clone(), repository_records(remote, publisher)?);
        }
        find(
            repository,
            records.get(publisher).map_or(&[], Vec::as_slice),
        )
    }

    /// The entry of a repository with where the repository is now, to open
    /// its store by.
    ///
    /// - **One that was added by its address** is where its entry says, and
    ///   nothing is looked up.
    /// - **One that was added by its short name** is where its publisher's
    ///   records say, looked up as [`Tree::resolve`] does it, once while
    ///   the tree is open. Where the security is `offline` nothing is
    ///   looked up, and it is where it was last found, which is what its
    ///   entry has.
    /// - **One that has moved,** which is where the entry does not say, is
    ///   said to have: [`Event::Moved`], and a warning in the log. A tree
    ///   that was opened to change it then keeps the new address in the
    ///   entry and forgets which version of the repository's metadata its
    ///   copies are, so that the metadata is read whole from the new place.
    ///   A tree that was opened to read keeps nothing, and the next that
    ///   is opened to change it does.
    ///
    /// # Errors
    ///
    /// What [`Tree::resolve`] gives. The entry stays as it was.
    pub fn located(&self, remote: &dyn Remote, entry: &TrustEntry) -> Result<TrustEntry> {
        if !entry.shorthand || self.security() == Security::Offline {
            return Ok(entry.clone());
        }
        let named = entry.repository();
        let known = self.located.found.borrow().get(&named).cloned();
        let address = match known {
            Some(address) => address,
            None => {
                let address = self.resolve(remote, &named)?;
                if address != entry.address {
                    self.moved(&named, &entry.address, &address)?;
                }
                self.located
                    .found
                    .borrow_mut()
                    .insert(named, address.clone());
                address
            }
        };
        Ok(TrustEntry {
            address,
            ..entry.clone()
        })
    }

    /// Say that a repository has moved, and keep where it is now.
    fn moved(&self, named: &RepositoryName, from: &Address, to: &Address) -> Result<()> {
        log::warn!("{named} is now at {to}, it was at {from}");
        self.report(&Event::Moved {
            repository: named,
            from,
            to,
        });
        if self.access() != Access::Writable {
            return Ok(());
        }
        // what the copies of its metadata are versions of is the old
        // place's to say: without it they are read whole
        for platform in self.config().platform.accepts() {
            let mut tag = OsString::from(self.metadata_path(named, platform));
            tag.push(".tag");
            let tag = PathBuf::from(tag);
            match std::fs::remove_file(&tag) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    return Err(crate::error::io_at(&tag)(error));
                }
                _ => {}
            }
        }
        self.state()?.move_repository(named, to)
    }
}
