//! What packages are called.

use crate::{Error, Result, Version};
use opki::Domain;
use std::{fmt, str::FromStr};

/// The longest a name may be, in characters.
const MAX_NAME: usize = 64;

/// A package's name without its publisher: `formae`.
///
/// One to 64 characters from `a-z`, `0-9`, `-`, `_`, `.` and `+`, starting with
/// a letter or a digit and not ending with `-`, `_` or `.`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Name(String);

impl Name {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for Name {
    type Err = Error;

    fn from_str(text: &str) -> Result<Name> {
        let bad = |why| Error::InvalidName(text.to_string(), why);
        let bytes = text.as_bytes();
        match bytes.first() {
            None => return Err(bad("must not be empty")),
            Some(first) if !(first.is_ascii_lowercase() || first.is_ascii_digit()) => {
                return Err(bad("must start with a lowercase letter or a digit"));
            }
            Some(_) => {}
        }
        if bytes.len() > MAX_NAME {
            return Err(bad("must not be longer than 64 characters"));
        }
        let allowed = |b: &u8| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_' | b'.' | b'+')
        };
        if !bytes.iter().all(allowed) {
            return Err(bad(
                "may contain only lowercase letters, digits, '-', '_', '.' and '+'",
            ));
        }
        if let Some(b'-' | b'_' | b'.') = bytes.last() {
            return Err(bad("must not end with '-', '_' or '.'"));
        }
        Ok(Name(text.to_string()))
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A package's full name: `platform.engineering/formae`.
///
/// The publisher is the domain whose keys sign the package, so two publishers
/// can each have a package of the same name.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PackageName {
    pub publisher: Domain,
    pub name: Name,
}

impl PackageName {
    pub fn new(publisher: Domain, name: Name) -> PackageName {
        PackageName { publisher, name }
    }
}

impl FromStr for PackageName {
    type Err = Error;

    fn from_str(text: &str) -> Result<PackageName> {
        let Some((publisher, name)) = text.split_once('/') else {
            return Err(Error::InvalidName(
                text.to_string(),
                "must be publisher/name",
            ));
        };
        Ok(PackageName {
            publisher: publisher.parse()?,
            name: name.parse()?,
        })
    }
}

impl fmt::Display for PackageName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.publisher, self.name)
    }
}

/// What a person types to name a package: `formae`, or
/// `platform.engineering/formae`.
///
/// Without a publisher it does not yet name a package: the publisher has to be
/// found first.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Reference {
    pub publisher: Option<Domain>,
    pub name: Name,
}

impl Reference {
    /// The package this names, if it says whose it is.
    pub fn package_name(&self) -> Option<PackageName> {
        self.publisher
            .clone()
            .map(|publisher| PackageName::new(publisher, self.name.clone()))
    }
}

impl From<PackageName> for Reference {
    fn from(name: PackageName) -> Reference {
        Reference {
            publisher: Some(name.publisher),
            name: name.name,
        }
    }
}

impl FromStr for Reference {
    type Err = Error;

    fn from_str(text: &str) -> Result<Reference> {
        match text.split_once('/') {
            Some(_) => text.parse::<PackageName>().map(Reference::from),
            None => Ok(Reference {
                publisher: None,
                name: text.parse()?,
            }),
        }
    }
}

impl fmt::Display for Reference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.publisher {
            Some(publisher) => write!(f, "{publisher}/{}", self.name),
            None => write!(f, "{}", self.name),
        }
    }
}

/// One build of one package: `platform.engineering/formae@1.2.3_20261221T093000Z`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Id {
    pub(crate) name: PackageName,
    /// A version with a build time.
    pub(crate) version: Version,
}

impl Id {
    /// The package it is a build of.
    pub fn name(&self) -> &PackageName {
        &self.name
    }

    /// Its version, which has a build time.
    pub fn version(&self) -> &Version {
        &self.version
    }

    /// When the build was made.
    pub fn build_time(&self) -> crate::BuildTime {
        self.version
            .build_time
            .expect("an id is made of a version with a build time")
    }

    /// The name of the build's archive for `platform`:
    /// `formae@1.2.3_20261221T093000Z-darwin-arm64.opkg`. It is what the
    /// archive is called wherever it is kept: in a repository, in a tree's
    /// cache and where it is built.
    pub fn archive_name(&self, platform: crate::Platform) -> String {
        archive_name(&self.name.name, &self.version, platform)
    }

    /// The package and the version it is made of.
    pub fn into_parts(self) -> (PackageName, Version) {
        (self.name, self.version)
    }

    /// # Errors
    ///
    /// If the version has no build time: it would name every build of a release.
    pub fn new(name: PackageName, version: Version) -> Result<Id> {
        if version.build_time.is_none() {
            return Err(Error::InvalidName(
                format!("{name}@{version}"),
                "a package id requires a version with a build time",
            ));
        }
        Ok(Id { name, version })
    }
}

/// The name of the archive of a version of a package for a platform. This is
/// the one place it is spelled.
pub(crate) fn archive_name(name: &Name, version: &Version, platform: crate::Platform) -> String {
    format!("{name}@{version}-{platform}.opkg")
}

impl FromStr for Id {
    type Err = Error;

    fn from_str(text: &str) -> Result<Id> {
        let Some((name, version)) = text.split_once('@') else {
            return Err(Error::InvalidName(
                text.to_string(),
                "must be publisher/name@version",
            ));
        };
        Id::new(name.parse()?, version.parse()?)
    }
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}@{}", self.name, self.version)
    }
}

impl AsRef<str> for Name {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl std::borrow::Borrow<str> for Name {
    fn borrow(&self) -> &str {
        &self.0
    }
}
