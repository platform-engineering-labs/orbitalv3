//! Where a repository that was added by its short name is: found again by
//! its publisher's records each time the tree is opened and reaches it. And
//! the repositories that were given for what is opened, with where the
//! tree's cache says each was last reached.

use super::{config::Security, open::Access, open::Tree, progress::Event, trust::TrustEntry};
use crate::{
    Error, Result,
    repository::{Address, RepositoryName, find},
    tree::Remote,
};
use opki::{Domain, dns::Repo};
use std::{
    cell::RefCell, collections::BTreeMap, ffi::OsString, io::Write, path::PathBuf, str::FromStr,
};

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

/// The repositories that were given for what is opened, in the place of
/// the tree's trust list: see [`Tree::set_repositories`].
#[derive(Debug)]
pub(crate) struct Given {
    /// The entries, in the order they come. One that was given by its
    /// short name has where it was last reached.
    entries: RefCell<Vec<TrustEntry>>,
    /// Where the cache says each was last reached.
    reached: RefCell<BTreeMap<RepositoryName, Address>>,
}

impl Given {
    /// `entries`, each with what the cache of `tree` says of where it was
    /// last reached: that is where one that was given by its short name
    /// is, until it is found again.
    pub(crate) fn new(tree: &Tree, mut entries: Vec<TrustEntry>) -> Given {
        let mut reached = BTreeMap::new();
        for entry in &mut entries {
            let named = entry.repository();
            if let Some(address) = tree.last_reached(&named) {
                if entry.shorthand {
                    entry.address = address.clone();
                }
                reached.insert(named, address);
            }
        }
        Given {
            entries: RefCell::new(entries),
            reached: RefCell::new(reached),
        }
    }

    /// The entries, in the order they come.
    pub(crate) fn entries(&self) -> Vec<TrustEntry> {
        self.entries.borrow().clone()
    }
}

impl Tree {
    /// Where the tree's cache says the repository `repository` was last
    /// reached, when it was given for what was opened: see
    /// [`Tree::set_repositories`]. `None` where the cache says nothing of
    /// it, or what it says is not an address of that repository: it is
    /// cache, and is not held to be right.
    pub fn last_reached(&self, repository: &RepositoryName) -> Option<Address> {
        let text = std::fs::read_to_string(self.address_path(repository)).ok()?;
        let address = Address::from_str(text.trim()).ok()?;
        (address.repository() == *repository).then_some(address)
    }

    /// Forget which version of a repository's metadata the tree's copies
    /// are, for every platform it takes: a version is a store's to say, and
    /// means nothing at another place, so the metadata is then read whole.
    fn forget_versions(&self, named: &RepositoryName) -> Result<()> {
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
        Ok(())
    }

    /// Note that a repository that was given for what is opened is reached
    /// at `address`, where the cache does not say so already.
    ///
    /// - One that was given by its short name and is not where its entry
    ///   has it has moved, and is said to have, as [`Tree::located`] says
    ///   it.
    /// - A tree that was opened to be changed then keeps the address in its
    ///   cache, and forgets which version of the repository's metadata its
    ///   copies are: they may be of another place. Nothing is written to
    ///   the trust list. A tree that was opened to read keeps nothing.
    fn reached(&self, given: &Given, entry: &TrustEntry, address: &Address) -> Result<()> {
        let named = entry.repository();
        if given.reached.borrow().get(&named) == Some(address) {
            return Ok(());
        }
        if entry.shorthand && *address != entry.address {
            log::warn!("{named} is now at {address}, it was at {}", entry.address);
            self.report(&Event::Moved {
                repository: &named,
                from: &entry.address,
                to: address,
            });
        }
        if self.access() != Access::Writable {
            return Ok(());
        }
        self.forget_versions(&named)?;
        let path = self.address_path(&named);
        let dir = path.parent().unwrap_or(std::path::Path::new("."));
        crate::error::make_dirs(dir)?;
        let mut staged = tempfile::NamedTempFile::new_in(dir).map_err(crate::error::io_at(dir))?;
        staged
            .write_all(format!("{}\n", address.uri()).as_bytes())
            .map_err(crate::error::io_at(&path))?;
        // what is kept is read by whoever uses the tree
        crate::error::readable(staged.path())?;
        staged
            .persist(&path)
            .map_err(|error| crate::error::io_at(&path)(error.error))?;
        given
            .reached
            .borrow_mut()
            .insert(named.clone(), address.clone());
        for held in given.entries.borrow_mut().iter_mut() {
            if held.shorthand && held.repository() == named {
                held.address = address.clone();
            }
        }
        Ok(())
    }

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
    /// - **One that was given for what is opened,** and is not of the trust
    ///   list, is found the same way, and nothing of it is written to the
    ///   trust list: where it is reached is kept in the tree's cache, with
    ///   the copies of its metadata, by a tree that was opened to be
    ///   changed. That is where one that was given by its short name was
    ///   last found, for the next time. And where it is reached somewhere
    ///   other than the cache says, or the cache says nothing, the copies
    ///   of its metadata are read whole, whether it was given by its short
    ///   name or by its address.
    ///
    /// # Errors
    ///
    /// What [`Tree::resolve`] gives. The entry stays as it was.
    pub fn located(&self, remote: &dyn Remote, entry: &TrustEntry) -> Result<TrustEntry> {
        let looked_up = entry.shorthand && self.security() != Security::Offline;
        if !looked_up && self.given.is_none() {
            return Ok(entry.clone());
        }
        let named = entry.repository();
        let known = self.located.found.borrow().get(&named).cloned();
        let address = match known {
            Some(address) => address,
            None => {
                let address = match looked_up {
                    true => self.resolve(remote, &named)?,
                    false => entry.address.clone(),
                };
                match &self.given {
                    Some(given) => self.reached(given, entry, &address)?,
                    None if address != entry.address => {
                        self.moved(&named, &entry.address, &address)?
                    }
                    None => {}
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
        self.forget_versions(named)?;
        self.state()?.move_repository(named, to)
    }
}
