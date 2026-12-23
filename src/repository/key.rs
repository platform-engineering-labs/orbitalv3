//! The keys of a store's objects, and the names a repository gives its own.
//!
//! A key is checked once, when it is made, and a store is handed keys that
//! are sound: no store checks one again, and each takes the same keys. What
//! a listing is asked for is a prefix, which is not a key and is not taken
//! for one. And what a repository calls its objects is said here and
//! nowhere else.

use crate::{Error, Id, Platform, Result};
use std::{fmt, io, ops::Deref, str::FromStr};

/// The name of the file that marks a repository's root.
pub const MARKER: &str = ".ops";
/// The name of a platform's metadata.
pub const METADATA_FILE: &str = "metadata.db.zst";

fn unsound(what: &str, text: &str) -> Error {
    Error::Io(io::Error::new(
        io::ErrorKind::InvalidInput,
        format!("{text:?} is not {what} of a store"),
    ))
}

/// Whether `part` may be a part of a key.
fn part(part: &str) -> bool {
    !part.is_empty() && part != "." && part != ".."
}

/// The key of an object in a store: a path from the store's root, as parts
/// with `/` between them, none of them empty, `.` or `..`, and with no `\`
/// and no NUL in it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObjectKey(String);

impl ObjectKey {
    /// # Errors
    ///
    /// [`Error::Io`], as invalid input, for what is not a key.
    pub fn new(text: impl Into<String>) -> Result<ObjectKey> {
        let text = text.into();
        match !text.contains(['\\', '\0']) && text.split('/').all(part) {
            true => Ok(ObjectKey(text)),
            false => Err(unsound("a key", &text)),
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The prefix that is this key: what lists the object alone, and what
    /// else begins as it does.
    pub fn as_prefix(&self) -> Prefix {
        Prefix(self.0.clone())
    }

    /// The key of the file that marks a repository's root.
    pub fn marker() -> ObjectKey {
        ObjectKey(MARKER.to_string())
    }

    /// The key of a platform's metadata.
    pub fn metadata(platform: Platform) -> ObjectKey {
        ObjectKey(format!("{platform}/{METADATA_FILE}"))
    }

    /// The key of a package's archive, for a platform.
    pub fn archive(id: &Id, platform: Platform) -> ObjectKey {
        ObjectKey(format!(
            "{platform}/{}@{}-{}-{}.opkg",
            id.name.name,
            id.version,
            platform.os(),
            platform.arch()
        ))
    }

    /// Whether it is the key of an archive.
    pub fn is_archive(&self) -> bool {
        self.0.ends_with(".opkg")
    }
}

impl Deref for ObjectKey {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ObjectKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for ObjectKey {
    type Err = Error;

    fn from_str(text: &str) -> Result<ObjectKey> {
        ObjectKey::new(text)
    }
}

impl PartialEq<str> for ObjectKey {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}

impl PartialEq<String> for ObjectKey {
    fn eq(&self, other: &String) -> bool {
        self.0 == *other
    }
}

impl PartialEq<&str> for ObjectKey {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

/// What a listing is asked for: how the keys it gives begin. It is every
/// key, the keys under a directory, or the keys that begin as a name does.
/// It is not a key, and no object is read or written by one.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Prefix(String);

impl Prefix {
    /// Every key.
    pub fn all() -> Prefix {
        Prefix(String::new())
    }

    /// The keys of a platform: its metadata and its archives.
    pub fn platform(platform: Platform) -> Prefix {
        Prefix(format!("{platform}/"))
    }

    /// # Errors
    ///
    /// [`Error::Io`], as invalid input, for what no key begins with: one
    /// with `\` or NUL in it, or with a part that is empty, `.` or `..`,
    /// but for the last, which may be empty or the beginning of a name.
    pub fn new(text: impl Into<String>) -> Result<Prefix> {
        let text = text.into();
        let mut parts: Vec<&str> = text.split('/').collect();
        let last = parts.pop().unwrap_or_default();
        let sound = !text.contains(['\\', '\0']) && parts.into_iter().all(part) && last != "..";
        match sound {
            true => Ok(Prefix(text)),
            false => Err(unsound("a prefix of the keys", &text)),
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Deref for Prefix {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Prefix {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for Prefix {
    type Err = Error;

    fn from_str(text: &str) -> Result<Prefix> {
        Prefix::new(text)
    }
}
