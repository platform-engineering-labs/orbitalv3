//! Saying what is being done to a tree, while it is done.
//!
//! Whoever opened a tree may give it something that listens. What refreshes
//! the tree, gets packages for it and does a transaction on it says each
//! thing as it happens. What listens only hears: it cannot stop what is
//! being done, and nothing depends on it.

use super::{refresh::RepositoryRefresh, state::Operation};
use crate::{
    Id,
    repository::{Address, RepositoryName},
};
use std::cell::RefCell;

/// Something that happened. More kinds may be added.
#[derive(Debug)]
#[non_exhaustive]
pub enum Event<'a> {
    /// A repository of the trust list is about to be refreshed.
    Refreshing {
        /// Which repository.
        repository: &'a RepositoryName,
    },
    /// A repository was refreshed, or could not be.
    Refreshed(&'a RepositoryRefresh),
    /// A repository that was added by its short name is not where it was
    /// last found: its publisher moved it, and the tree follows.
    Moved {
        /// Which repository.
        repository: &'a RepositoryName,
        /// Where it was last found.
        from: &'a Address,
        /// Where it is now.
        to: &'a Address,
    },
    /// A package that is to be installed was in the cache, and verified.
    Cached { id: &'a Id },
    /// A package is being fetched. It is said first with nothing fetched,
    /// then as its bytes come, and last with all of them.
    Fetching {
        id: &'a Id,
        /// How many bytes have come.
        fetched: u64,
        /// The size of its archive, in bytes.
        size: u64,
    },
    /// A package that was fetched verified.
    Verified { id: &'a Id },
    /// An operation of a transaction is about to be done.
    Doing {
        operation: &'a Operation,
        /// Its place among the transaction's operations, from 1.
        place: usize,
        /// How many operations the transaction has.
        of: usize,
    },
    /// An operation of a transaction was done, and recorded.
    Done {
        operation: &'a Operation,
        place: usize,
        of: usize,
    },
}

/// What listens to what is being done to a tree.
pub trait Progress {
    fn event(&mut self, event: &Event<'_>);
}

/// What listens to a tree, if anything does.
#[derive(Default)]
pub(crate) struct Listener(RefCell<Option<Box<dyn Progress>>>);

impl std::fmt::Debug for Listener {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match *self.0.borrow() {
            Some(_) => "Listener(some)",
            None => "Listener(none)",
        })
    }
}

impl Listener {
    pub(crate) fn set(&mut self, progress: Option<Box<dyn Progress>>) {
        *self.0.get_mut() = progress;
    }

    pub(crate) fn report(&self, event: &Event<'_>) {
        if let Some(progress) = self.0.borrow_mut().as_mut() {
            progress.event(event);
        }
    }
}
