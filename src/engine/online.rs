//! What is outside a tree, as it really is: a publisher's trust in DNS, and
//! the repositories where their addresses say.

use crate::{
    Error, Result,
    repository::{FsStore, HttpAuth, HttpSource, Kind, Source},
    tree::{Remote, TrustEntry},
};
use opki::{
    Domain, DomainTrust, KeyId,
    dns::{self, Lookup, Resolver},
};
use time::OffsetDateTime;
use tokio::runtime::Runtime;

/// What is outside a tree, reached over the network.
///
/// A publisher's trust is read from DNS through `L`, which answers only
/// with what it has validated: [`Resolver`], unless another is given. A
/// repository is reached where its address says, with what the machine has
/// for credentials and no more.
pub struct Online<L = Resolver> {
    lookup: L,
    runtime: Runtime,
}

fn runtime() -> Result<Runtime> {
    Ok(tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?)
}

impl Online<Resolver> {
    /// With the resolvers of the machine, and the public ones where those
    /// do not validate.
    ///
    /// # Errors
    ///
    /// What opki's resolver gives where it cannot be made.
    pub fn new() -> Result<Online<Resolver>> {
        let runtime = runtime()?;
        // the resolver is made where it will run
        let lookup = {
            let _inside = runtime.enter();
            Resolver::new()?
        };
        Ok(Online { lookup, runtime })
    }
}

impl<L: Lookup> Online<L> {
    /// With `lookup` to read DNS through.
    pub fn with_lookup(lookup: L) -> Result<Online<L>> {
        Ok(Online {
            lookup,
            runtime: runtime()?,
        })
    }
}

impl<L> Online<L> {
    /// What DNS is read through.
    pub fn lookup(&self) -> &L {
        &self.lookup
    }
}

impl<L: Lookup> Remote for Online<L> {
    fn trust(&self, publisher: &Domain, held: Option<&DomainTrust>) -> Result<DomainTrust> {
        let now = OffsetDateTime::now_utc();
        Ok(self.runtime.block_on(async {
            match held {
                Some(held) => dns::refresh(&self.lookup, held, now).await,
                None => dns::resolve_roots(&self.lookup, publisher, now).await,
            }
        })?)
    }

    fn chain(&self, publisher: &Domain, signer: &KeyId) -> Result<DomainTrust> {
        let now = OffsetDateTime::now_utc();
        Ok(self
            .runtime
            .block_on(dns::resolve_chain(&self.lookup, publisher, signer, now))?)
    }

    fn source(&self, entry: &TrustEntry) -> Result<Box<dyn Source + '_>> {
        let address = &entry.address;
        match address.kind() {
            Kind::File => {
                let path = address.path().ok_or_else(|| {
                    Error::InvalidRepository(format!("{address} names no directory"))
                })?;
                Ok(Box::new(FsStore::new(path)))
            }
            Kind::Https => Ok(Box::new(HttpSource::new(address.uri(), HttpAuth::None)?)),
            #[cfg(feature = "s3")]
            Kind::S3 => Ok(Box::new(crate::repository::S3Store::new(
                address.uri(),
                crate::repository::S3Credentials::Ambient,
            )?)),
            #[cfg(not(feature = "s3"))]
            Kind::S3 => Err(Error::InvalidRepository(format!(
                "{address} is in a bucket, and this was built without `s3`"
            ))),
        }
    }
}
