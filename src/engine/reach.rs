//! What reaches outside a tree, where none was given: made the first time
//! something has to reach outside, and not before.

use crate::{
    Result,
    repository::Operations,
    tree::{Backends, Fetcher, Remote, TrustEntry, TrustLookup},
};
use opki::{Domain, DomainTrust, KeyId};
use ostore::{Source, Store};
use std::cell::OnceCell;

/// What reaches outside a tree, made when it is first used and not when it
/// is handed over: so what turns out to need nothing from outside, such as
/// removing a package, is done with none.
pub(crate) struct Lazy<'a>(pub(crate) &'a OnceCell<Box<dyn Remote>>);

impl TrustLookup for Lazy<'_> {
    fn trust(&self, publisher: &Domain, held: Option<&DomainTrust>) -> Result<DomainTrust> {
        reach(self.0)?.trust(publisher, held)
    }

    fn chain(&self, publisher: &Domain, signer: &KeyId) -> Result<DomainTrust> {
        reach(self.0)?.chain(publisher, signer)
    }

    fn repositories(&self, publisher: &Domain) -> Result<Vec<opki::dns::Repo>> {
        reach(self.0)?.repositories(publisher)
    }
}

impl Backends for Lazy<'_> {
    fn source(&self, entry: &TrustEntry) -> Result<Box<dyn Source + '_>> {
        reach(self.0)?.source(entry)
    }

    fn store(&self, entry: &TrustEntry) -> Result<Box<dyn Store + '_>> {
        reach(self.0)?.store(entry)
    }

    fn operations(&self, entry: &TrustEntry) -> Result<Box<dyn Operations + '_>> {
        reach(self.0)?.operations(entry)
    }
}

impl Fetcher for Lazy<'_> {
    fn fetch(&self, url: &str, to: &mut dyn std::io::Write) -> Result<()> {
        reach(self.0)?.fetch(url, to)
    }
}

/// What reaches outside a tree: what was given, or the standard one, made
/// now if nothing has had to reach outside before.
fn reach(remote: &OnceCell<Box<dyn Remote>>) -> Result<&dyn Remote> {
    if remote.get().is_none() {
        // nothing else is setting it: an Orbital is not shared
        let _ = remote.set(standard()?);
    }
    match remote.get() {
        Some(remote) => Ok(&**remote),
        None => standard().map(|_| unreachable!()),
    }
}

/// The standard way to reach outside a tree: DNS, and a repository where
/// its address says.
#[cfg(feature = "dns")]
fn standard() -> Result<Box<dyn Remote>> {
    log::debug!("initializing network access: DNS and repository storage");
    Ok(Box::new(super::online::Online::new()?))
}

#[cfg(not(feature = "dns"))]
fn standard() -> Result<Box<dyn Remote>> {
    Err(crate::Error::InvalidRequest(
        "network access".to_string(),
        "no remote was provided when the tree was opened, and this build lacks the `dns` \
         feature that supplies the default one",
    ))
}
