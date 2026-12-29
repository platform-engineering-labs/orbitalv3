//! What is outside a tree, as it really is: a publisher's trust in DNS, and
//! the repositories where their addresses say.

use crate::{
    Error, Result,
    repository::{FsStore, HttpAuth, HttpSource, Source, Store},
    tree::{Backends, Fetcher, TrustEntry, TrustLookup},
};
use opki::{
    Domain, DomainTrust, KeyId,
    dns::{self, Lookup, Resolver},
};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};
use time::OffsetDateTime;
use tokio::runtime::Runtime;

/// What is outside a tree, reached over the network.
///
/// A publisher's trust is read from DNS through `L`, which answers only
/// with what it has validated: [`Resolver`], unless another is given. A
/// repository is reached where its address says, with what the machine has
/// for credentials and no more.
///
/// It blocks, on a tokio runtime of its own, and so does each store in a
/// bucket it opens, on its own. **It is not to be called on a thread that is
/// running asynchronous tasks:** tokio panics where one runtime is driven
/// from inside another. A program that is asynchronous calls it, and
/// anything that reaches outside a tree, from a thread for what blocks:
/// tokio's `spawn_blocking`. It is of one thread, as [`Orbital`] is.
///
/// [`Orbital`]: super::Orbital
pub struct Online<L = Resolver> {
    lookup: L,
    runtime: Runtime,
    /// The clients that were made, each by where it reaches and whose
    /// credentials it has: one is made once and used for whatever is asked
    /// of that place after.
    clients: RefCell<BTreeMap<String, Client>>,
}

/// A client that was made: a web server is only read.
#[derive(Clone)]
enum Client {
    Read(Rc<dyn Source>),
    Write(Rc<dyn Store>),
}

/// Whose credentials a client has. Until credentials are designed there is
/// one answer: what the machine has.
const AMBIENT: &str = "ambient";

impl<L> std::fmt::Debug for Online<L> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Online")
            .field("clients", &self.clients.borrow().len())
            .finish_non_exhaustive()
    }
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
        Ok(Online {
            lookup,
            runtime,
            clients: RefCell::default(),
        })
    }
}

impl<L: Lookup> Online<L> {
    /// With `lookup` to read DNS through.
    pub fn with_lookup(lookup: L) -> Result<Online<L>> {
        Ok(Online {
            lookup,
            runtime: runtime()?,
            clients: RefCell::default(),
        })
    }
}

impl<L> Online<L> {
    /// What DNS is read through.
    pub fn lookup(&self) -> &L {
        &self.lookup
    }
}

/// A URL as the store it is in and the key it has there: what is before
/// its last `/`, and what is after.
fn parted(url: &str) -> Result<(&str, &str)> {
    match url.rsplit_once('/') {
        Some((base, key)) if !key.is_empty() && base.contains("://") => Ok((base, key)),
        _ => Err(Error::InvalidRequest(
            url.to_string(),
            "a package URL must include the path to a file",
        )),
    }
}

impl<L: Lookup> TrustLookup for Online<L> {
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
}

impl<L> Online<L> {
    /// How many clients have been made: one for each place that was
    /// reached, with each set of credentials.
    pub fn clients(&self) -> usize {
        self.clients.borrow().len()
    }

    /// The client for what is at `uri`, made if there is none yet.
    fn client(&self, uri: &str) -> Result<Client> {
        let key = format!("{uri} {AMBIENT}");
        if let Some(client) = self.clients.borrow().get(&key) {
            return Ok(client.clone());
        }
        let bad = |why: &str| Error::InvalidRepository(format!("{uri} {why}"));
        let client = match uri.split_once("://").map(|(scheme, _)| scheme) {
            Some("file") => {
                let rest = uri.strip_prefix("file://").unwrap_or(uri);
                let path = rest.strip_prefix("localhost").unwrap_or(rest);
                Client::Write(Rc::new(FsStore::new(path)))
            }
            Some("https" | "http") => Client::Read(Rc::new(HttpSource::new(uri, HttpAuth::None)?)),
            #[cfg(feature = "s3")]
            Some("s3") => Client::Write(Rc::new(crate::repository::S3Store::new(
                uri,
                crate::repository::S3Credentials::Ambient,
            )?)),
            #[cfg(not(feature = "s3"))]
            Some("s3") => {
                return Err(bad(
                    "is an S3 address, but this build lacks the `s3` feature",
                ));
            }
            #[cfg(feature = "gcs")]
            Some("gs") => Client::Write(Rc::new(crate::repository::GcsStore::new(
                uri,
                crate::repository::GcsCredentials::Ambient,
            )?)),
            #[cfg(not(feature = "gcs"))]
            Some("gs") => {
                return Err(bad(
                    "is a Google Cloud Storage address, but this build lacks the `gcs` feature",
                ));
            }
            #[cfg(feature = "azure")]
            Some("az") => Client::Write(Rc::new(crate::repository::AzureStore::new(
                uri,
                crate::repository::AzureCredentials::Ambient,
            )?)),
            #[cfg(not(feature = "azure"))]
            Some("az") => {
                return Err(bad(
                    "is an Azure Blob Storage address, but this build lacks the `azure` feature",
                ));
            }
            _ => return Err(bad("has an unsupported URL scheme")),
        };
        self.clients.borrow_mut().insert(key, client.clone());
        Ok(client)
    }
}

impl<L: Lookup> Backends for Online<L> {
    fn source(&self, entry: &TrustEntry) -> Result<Box<dyn Source + '_>> {
        Ok(match self.client(entry.address.uri())? {
            Client::Read(source) => Box::new(source),
            Client::Write(store) => Box::new(store),
        })
    }

    fn store(&self, entry: &TrustEntry) -> Result<Box<dyn Store + '_>> {
        let address = entry.publish.as_ref().unwrap_or(&entry.address);
        match self.client(address.uri())? {
            Client::Write(store) => Ok(Box::new(store)),
            Client::Read(_) => Err(Error::InvalidRepository(format!(
                "{address} is an HTTP(S) address, which is read-only: set a separate publish \
                 address for the repository"
            ))),
        }
    }
}

impl<L: Lookup> Fetcher for Online<L> {
    fn fetch(&self, url: &str, to: &mut dyn std::io::Write) -> Result<()> {
        let (base, key) = parted(url)?;
        let key = &crate::repository::ObjectKey::new(key)?;
        let found = match url.split_once("://").map(|(scheme, _)| scheme) {
            Some("https" | "http" | "s3" | "gs" | "az") => match self.client(base)? {
                Client::Read(source) => source.read(key, to)?,
                Client::Write(store) => store.read(key, to)?,
            },
            _ => {
                return Err(Error::InvalidRequest(
                    url.to_string(),
                    "unsupported URL scheme: packages can be fetched from https, http, s3, gs and az URLs",
                ));
            }
        };
        match found {
            true => Ok(()),
            false => Err(Error::NoSuchPackage(url.to_string())),
        }
    }
}
