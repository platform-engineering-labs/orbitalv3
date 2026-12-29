//! Where a repository is, and how one is named.
//!
//! A repository is added to a tree in one of two ways: by where it is, a
//! URI, or by its shorthand, `publisher/reponame`, which the publisher's
//! records in DNS resolve to a URI. The records are looked up with opki and
//! given to [`find`]; nothing here reaches the network.

use crate::{Error, Name, Result};
use opki::{Domain, dns::Repo};
use std::{fmt, path::PathBuf, str::FromStr};

/// What kind of store a repository is in, which its URI's scheme says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// A directory: `file:///srv/repos/a.example/main`.
    File,
    /// Read over HTTPS: `https://hub.example/repos/a.example/main`.
    Https,
    /// A bucket: `s3://bucket/repos/a.example/main`.
    S3,
    /// A bucket of Google Cloud Storage: `gs://bucket/repos/a.example/main`.
    Gcs,
    /// A container of Azure Blob Storage, after the storage account it is
    /// in: `az://account/container/repos/a.example/main`.
    Azure,
}

/// Which repository: whose it is, and its name. It is written
/// `publisher/reponame`, and that is how a repository is named wherever one
/// is: in an address, in the trust list, and in what is said of it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RepositoryName {
    pub publisher: Domain,
    pub name: Name,
}

impl RepositoryName {
    pub fn new(publisher: Domain, name: Name) -> RepositoryName {
        RepositoryName { publisher, name }
    }
}

impl fmt::Display for RepositoryName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.publisher, self.name)
    }
}

impl FromStr for RepositoryName {
    type Err = Error;

    /// # Errors
    ///
    /// [`Error::InvalidRepository`] for what is not a publisher and a
    /// repository's name with `/` between.
    fn from_str(text: &str) -> Result<RepositoryName> {
        let bad = || {
            Error::InvalidRepository(format!(
                "{text:?} is not a repository name: expected publisher/reponame"
            ))
        };
        let (publisher, name) = text.split_once('/').ok_or_else(bad)?;
        Ok(RepositoryName {
            publisher: publisher.parse().map_err(|_| bad())?,
            name: name.parse().map_err(|_| bad())?,
        })
    }
}

/// Where a repository is: a URI whose path ends in the repository's
/// publisher and name.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Address {
    kind: Kind,
    uri: String,
    publisher: Domain,
    name: Name,
}

impl Address {
    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// The URI, without a `/` at its end. It is the root of the repository:
    /// what a store of its kind is made with.
    pub fn uri(&self) -> &str {
        &self.uri
    }

    /// The publisher whose repository it is.
    pub fn publisher(&self) -> &Domain {
        &self.publisher
    }

    /// The repository's name, without its publisher.
    pub fn name(&self) -> &Name {
        &self.name
    }

    /// Which repository it is the address of.
    pub fn repository(&self) -> RepositoryName {
        RepositoryName::new(self.publisher.clone(), self.name.clone())
    }

    /// The directory of a repository that is in one.
    pub fn path(&self) -> Option<PathBuf> {
        let rest = self.uri.strip_prefix("file://")?;
        Some(PathBuf::from(
            rest.strip_prefix("localhost").unwrap_or(rest),
        ))
    }
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.uri)
    }
}

impl FromStr for Address {
    type Err = Error;

    fn from_str(text: &str) -> Result<Address> {
        let (scheme, rest) = text
            .split_once("://")
            .ok_or_else(|| Error::InvalidRepository(format!("{text:?} is not a URI")))?;
        let (authority, path) = match rest.find('/') {
            Some(at) => rest.split_at(at),
            None => (rest, ""),
        };
        // what is said of a URI is said without the user in it, which may
        // be a secret
        let shown = match authority.rsplit_once('@') {
            Some((_, host)) => format!("{scheme}://{host}{path}"),
            None => text.to_string(),
        };
        let bad = |why: &str| Error::InvalidRepository(format!("{shown:?} {why}"));
        if authority.contains('@') {
            return Err(bad(
                "contains user information: credentials cannot be given in a URI",
            ));
        }
        if rest.contains(['?', '#']) {
            return Err(bad("must not contain a query or fragment"));
        }
        if text.chars().any(|c| c.is_control() || c == ' ') {
            return Err(bad("must not contain spaces or control characters"));
        }
        let host = match authority.strip_prefix('[') {
            Some(v6) => v6.split(']').next().unwrap_or_default(),
            None => authority
                .rsplit_once(':')
                .map_or(authority, |(host, _)| host),
        };
        let kind = match scheme {
            "file" if matches!(authority, "" | "localhost") => Kind::File,
            "file" => return Err(bad("refers to another host: a file URI must be local")),
            "https" | "s3" | "gs" | "az" if authority.is_empty() => return Err(bad("has no host")),
            "https" => Kind::Https,
            "http" if matches!(host, "localhost" | "127.0.0.1" | "::1") => Kind::Https,
            "http" => {
                return Err(bad("must use https: http is allowed only for localhost"));
            }
            "s3" => Kind::S3,
            "gs" => Kind::Gcs,
            // the storage account is where a bucket is, and the container
            // comes before the publisher and the name
            "az" if rest[authority.len()..]
                .split('/')
                .filter(|part| !part.is_empty())
                .count()
                < 3 =>
            {
                return Err(bad(
                    "has no container: an address is az://account/container/…/publisher/reponame",
                ));
            }
            "az" => Kind::Azure,
            "ops" => {
                return Err(bad(
                    "is a repository server URI, which is not supported yet",
                ));
            }
            _ => return Err(bad("is not a file, https, s3, gs or az URI")),
        };
        let uri = text.trim_end_matches('/');
        let mut parts = uri[scheme.len() + 3 + authority.len()..].rsplit('/');
        let (name, publisher) = (parts.next(), parts.next());
        let ends = || bad("does not end in publisher/reponame");
        let name: Name = name.unwrap_or_default().parse().map_err(|_| ends())?;
        let publisher: Domain = publisher.unwrap_or_default().parse().map_err(|_| ends())?;
        Ok(Address {
            kind,
            uri: uri.to_string(),
            publisher,
            name,
        })
    }
}

/// How a repository is named when it is added to a tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Named {
    /// `publisher/reponame`, which the publisher's records resolve.
    Shorthand(RepositoryName),
    /// Where it is.
    Address(Address),
}

impl fmt::Display for Named {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Named::Shorthand(name) => name.fmt(f),
            Named::Address(address) => address.fmt(f),
        }
    }
}

impl From<RepositoryName> for Named {
    fn from(name: RepositoryName) -> Named {
        Named::Shorthand(name)
    }
}

impl From<Address> for Named {
    fn from(address: Address) -> Named {
        Named::Address(address)
    }
}

impl FromStr for Named {
    type Err = Error;

    /// What has `://` in it is a URI, and anything else a shorthand.
    fn from_str(text: &str) -> Result<Named> {
        if text.contains("://") {
            return Ok(Named::Address(text.parse()?));
        }
        let bad = || {
            Error::InvalidRepository(format!(
                "{text:?} is neither a URI nor a repository name of the form publisher/reponame"
            ))
        };
        let (publisher, name) = text.split_once('/').ok_or_else(bad)?;
        Ok(Named::Shorthand(RepositoryName {
            publisher: publisher.parse().map_err(|_| bad())?,
            name: name.parse().map_err(|_| bad())?,
        }))
    }
}

/// Where the repository `publisher/name` is, by the records the publisher
/// has in DNS, which opki looks up.
///
/// # Errors
///
/// - [`Error::NoSuchRepository`] if no record has the name.
/// - [`Error::InvalidRepository`] if the record's URI is not where a
///   repository can be, or does not end in the publisher and the name: a
///   publisher's records say where its own repositories are, and no
///   others.
pub fn find(repository: &RepositoryName, records: &[Repo]) -> Result<Address> {
    let RepositoryName { publisher, name } = repository;
    let record = records
        .iter()
        .find(|record| record.name == name.as_str())
        .ok_or_else(|| Error::NoSuchRepository(format!("{publisher}/{name}")))?;
    let address: Address = record.uri.parse()?;
    if address.publisher() != publisher || address.name() != name {
        return Err(Error::InvalidRepository(format!(
            "the DNS record for {publisher}/{name} points to {address}, which is the \
             repository {}/{}",
            address.publisher(),
            address.name()
        )));
    }
    Ok(address)
}
