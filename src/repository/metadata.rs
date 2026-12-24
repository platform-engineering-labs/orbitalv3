//! The metadata of a repository: which packages it has for one platform, and
//! which of them are in which channel.
//!
//! The metadata is a SQLite database. It is not signed and is not trusted:
//! every row is checked as it is read, and a header from it is to be verified
//! with the signatures beside it, by [`Header::verify`], before anything acts
//! on it.

use super::address::RepositoryName;
use crate::{
    Action, Error, Header, Id, Name, PackageName, Platform, Result, Signature, Version,
    error::io_at, json,
};
use opki::Domain;
use rusqlite::{Connection, OpenFlags, OptionalExtension, Transaction, params};
use std::{collections::BTreeMap, fmt, path::Path, str::FromStr};

/// What says a SQLite database is a repository's metadata.
pub const APPLICATION_ID: i64 = 1_330_790_989;
/// The version of the metadata's tables that this implementation reads and
/// writes.
pub const METADATA_VERSION: i64 = 1;
/// The statements that make the metadata's tables.
pub const SCHEMA: &str = include_str!("../../sql/metadata.sql");

/// A name for some of the packages of a repository: `stable`, `dev`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Channel(String);

impl Channel {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for Channel {
    type Err = Error;

    /// A channel's name follows the rules of a package's name.
    fn from_str(text: &str) -> Result<Channel> {
        match text.parse::<Name>() {
            Ok(_) => Ok(Channel(text.to_string())),
            Err(Error::InvalidName(_, why)) => {
                Err(Error::InvalidChannel(format!("{text:?} {why}")))
            }
            Err(other) => Err(other),
        }
    }
}

impl fmt::Display for Channel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A package as a repository's metadata has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Its header, which keeps every rule a header has to.
    pub(crate) header: Header,
    /// The package's `Signature` actions, in the order of its manifest. There
    /// is at least one.
    pub signatures: Vec<Signature>,
    /// The size of the package's archive, in bytes.
    pub size: u64,
    /// The channels the package is in, in order. There is at least one.
    pub channels: Vec<Channel>,
}

impl AsRef<str> for Channel {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl std::borrow::Borrow<str> for Channel {
    fn borrow(&self) -> &str {
        &self.0
    }
}
impl Entry {
    /// A package a repository lists.
    ///
    /// # Errors
    ///
    /// Whatever rule the header breaks, [`Error::NoSignature`] without a
    /// signature, and [`Error::InvalidChannel`] without a channel.
    pub fn new(
        header: Header,
        signatures: Vec<Signature>,
        size: u64,
        channels: Vec<Channel>,
    ) -> Result<Entry> {
        header.validate()?;
        header.id()?;
        if signatures.is_empty() {
            return Err(Error::NoSignature);
        }
        if channels.is_empty() {
            return Err(Error::InvalidChannel(
                "a package must be published to at least one channel".to_string(),
            ));
        }
        // in order and each once, as a repository lists them
        let mut channels = channels;
        channels.sort();
        channels.dedup();
        Ok(Entry {
            header,
            signatures,
            size,
            channels,
        })
    }

    /// Its header.
    pub fn header(&self) -> &Header {
        &self.header
    }

    /// Which build it is.
    pub fn id(&self) -> Id {
        self.header
            .id()
            .expect("a package a repository lists has a build time")
    }

    /// The platform it is for.
    pub fn platform(&self) -> Platform {
        self.header.platform()
    }
}

/// What pruning did to a platform's metadata.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pruned {
    /// How many places in channels were taken away. A package that is taken
    /// from one channel and is still in another is not removed, and the
    /// metadata is changed all the same.
    pub taken: usize,
    /// The packages that are then in no channel, which were removed, in
    /// order.
    pub removed: Vec<Id>,
}

/// The metadata of one platform of a repository.
pub struct Metadata {
    conn: Connection,
    publisher: Domain,
    name: Name,
    platform: Platform,
}

impl fmt::Debug for Metadata {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Metadata({}/{} {})",
            self.publisher, self.name, self.platform
        )
    }
}

/// An error of the database: a file that is not one is not metadata, and
/// anything else is the database's.
fn db(error: rusqlite::Error) -> Error {
    use rusqlite::ErrorCode::{DatabaseCorrupt, NotADatabase};
    match &error {
        rusqlite::Error::SqliteFailure(failure, _)
            if matches!(failure.code, DatabaseCorrupt | NotADatabase) =>
        {
            Error::InvalidMetadata(error.to_string())
        }
        _ => Error::Database(error.to_string()),
    }
}

fn invalid(why: impl fmt::Display) -> Error {
    Error::InvalidMetadata(why.to_string())
}

impl Metadata {
    /// Make the metadata of `platform` for the repository `publisher/name`,
    /// with no packages, in a new file at `path`.
    ///
    /// # Errors
    ///
    /// [`Error::Io`] if there is a file at `path` already.
    pub fn create(
        path: &Path,
        repository: &RepositoryName,
        platform: Platform,
    ) -> Result<Metadata> {
        let RepositoryName { publisher, name } = repository;
        if path.symlink_metadata().is_ok() {
            return Err(io_at(path)(std::io::ErrorKind::AlreadyExists.into()));
        }
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let mut conn = Connection::open_with_flags(path, flags).map_err(db)?;
        // one file, with nothing beside it once it is closed
        conn.pragma_update(None, "journal_mode", "DELETE")
            .map_err(db)?;
        let tx = conn.transaction().map_err(db)?;
        tx.pragma_update(None, "application_id", APPLICATION_ID)
            .map_err(db)?;
        tx.pragma_update(None, "user_version", METADATA_VERSION)
            .map_err(db)?;
        tx.execute_batch(SCHEMA).map_err(db)?;
        tx.execute(
            "INSERT INTO repository (publisher, name, os, arch) VALUES (?1, ?2, ?3, ?4)",
            params![
                publisher.to_string(),
                name.as_str(),
                platform.os().as_str(),
                platform.arch().as_str()
            ],
        )
        .map_err(db)?;
        tx.commit().map_err(db)?;
        Metadata::checked(conn)
    }

    /// Open the metadata at `path`, to change it.
    pub fn open(path: &Path) -> Result<Metadata> {
        Metadata::open_with(path, OpenFlags::SQLITE_OPEN_READ_WRITE)
    }

    /// Open the metadata at `path`, to read it and nothing else. This is how
    /// metadata that was fetched is opened.
    pub fn open_read_only(path: &Path) -> Result<Metadata> {
        Metadata::open_with(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
    }

    fn open_with(path: &Path, flags: OpenFlags) -> Result<Metadata> {
        // SQLite would say only that it cannot open the file
        std::fs::metadata(path).map_err(io_at(path))?;
        let conn = Connection::open_with_flags(path, flags | OpenFlags::SQLITE_OPEN_NO_MUTEX)
            .map_err(db)?;
        Metadata::checked(conn)
    }

    /// Check that a database is metadata, of a version that is read here, and
    /// read whose it is.
    fn checked(conn: Connection) -> Result<Metadata> {
        let pragma = |name: &str| -> Result<i64> {
            conn.pragma_query_value(None, name, |row| row.get(0))
                .map_err(db)
        };
        if pragma("application_id")? != APPLICATION_ID {
            return Err(invalid("the file is not repository metadata"));
        }
        let version = pragma("user_version")?;
        if version != METADATA_VERSION {
            return Err(Error::UnsupportedVersion(
                u64::try_from(version).unwrap_or(u64::MAX),
            ));
        }
        conn.pragma_update(None, "foreign_keys", true).map_err(db)?;
        // The tables are what the rules say, or a statement on them fails.
        for probe in [
            "SELECT publisher, name, os, arch FROM repository LIMIT 0",
            "SELECT id, name, version, header, signatures, size FROM package LIMIT 0",
            "SELECT channel, package FROM channel LIMIT 0",
            "SELECT name, version FROM yanked LIMIT 0",
        ] {
            conn.prepare(probe)
                .map_err(|error| invalid(format!("unexpected database schema: {error}")))?;
        }
        let rows: Vec<(String, String, String, String)> = {
            let mut statement = conn
                .prepare("SELECT publisher, name, os, arch FROM repository")
                .map_err(db)?;
            let rows = statement
                .query_map([], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                })
                .map_err(db)?;
            rows.collect::<rusqlite::Result<_>>().map_err(db)?
        };
        let [(publisher, name, os, arch)] = rows.as_slice() else {
            return Err(invalid("the repository table must have exactly one row"));
        };
        let bad = |error: Error| invalid(format!("the repository table: {error}"));
        Ok(Metadata {
            publisher: publisher
                .parse::<Domain>()
                .map_err(Error::from)
                .map_err(bad)?,
            name: name.parse().map_err(bad)?,
            platform: format!("{os}-{arch}").parse().map_err(bad)?,
            conn,
        })
    }

    /// The publisher whose repository this is.
    pub fn publisher(&self) -> &Domain {
        &self.publisher
    }

    /// Which repository it is the metadata of.
    pub fn repository(&self) -> RepositoryName {
        RepositoryName::new(self.publisher.clone(), self.name.clone())
    }

    /// The repository's name, without its publisher.
    pub fn name(&self) -> &Name {
        &self.name
    }

    /// The platform this file is the metadata of.
    pub fn platform(&self) -> Platform {
        self.platform
    }

    fn id(&self, name: &str, version: &str) -> Result<Id> {
        Metadata::id_of(&self.publisher, name, version)
    }

    fn id_of(publisher: &Domain, name: &str, version: &str) -> Result<Id> {
        let bad = |error: Error| invalid(format!("{name}@{version}: {error}"));
        Ok(Id {
            name: PackageName {
                publisher: publisher.clone(),
                name: name.parse().map_err(bad)?,
            },
            version: version.parse().map_err(bad)?,
        })
    }

    /// The row of a package, if the file has it.
    fn row_of(tx: &Transaction<'_>, publisher: &Domain, id: &Id) -> Result<i64> {
        let found = if id.name.publisher == *publisher {
            tx.query_row(
                "SELECT id FROM package WHERE name = ?1 AND version = ?2",
                params![id.name.name.as_str(), id.version.to_string()],
                |row| row.get(0),
            )
            .optional()
            .map_err(db)?
        } else {
            None
        };
        found.ok_or_else(|| Error::NoSuchPackage(id.to_string()))
    }

    /// Remove the packages that are in no channel, and say which they were,
    /// in order.
    fn remove_unlisted(tx: &Transaction<'_>, publisher: &Domain) -> Result<Vec<Id>> {
        let gone: Vec<(String, String)> = {
            let mut statement = tx
                .prepare(
                    "DELETE FROM package WHERE id NOT IN (SELECT package FROM channel) \
                     RETURNING name, version",
                )
                .map_err(db)?;
            let rows = statement
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                .map_err(db)?;
            rows.collect::<rusqlite::Result<_>>().map_err(db)?
        };
        let mut removed = gone
            .iter()
            .map(|(name, version)| Metadata::id_of(publisher, name, version))
            .collect::<Result<Vec<Id>>>()?;
        removed.sort_by(|a, b| {
            (a.name.name.as_str(), &a.version).cmp(&(b.name.name.as_str(), &b.version))
        });
        Ok(removed)
    }

    /// Add a package, in one or more channels. Returns whether the file did
    /// not have it.
    ///
    /// A package the file has, with the same header, is put in the channels
    /// it is not in yet, and nothing else of it changes.
    ///
    /// # Errors
    ///
    /// - [`Error::NotOfRepository`] for a package of another publisher or
    ///   for another platform.
    /// - [`Error::NoSignature`] without signatures.
    /// - [`Error::InvalidChannel`] without channels.
    /// - [`Error::Conflict`] if the file has another package under the name
    ///   and version.
    /// - [`Error::Yanked`] if a package of the name and version was yanked.
    pub fn add(
        &mut self,
        header: &Header,
        signatures: &[Signature],
        size: u64,
        channels: &[Channel],
    ) -> Result<bool> {
        header.validate()?;
        let id = header.id()?;
        if header.publisher != self.publisher {
            return Err(Error::NotOfRepository(format!(
                "{id} is not published by {}, the publisher of this repository",
                self.publisher
            )));
        }
        if header.platform() != self.platform {
            return Err(Error::NotOfRepository(format!(
                "{id} is for platform {}, but this metadata is for platform {}",
                header.platform(),
                self.platform
            )));
        }
        if signatures.is_empty() {
            return Err(Error::NoSignature);
        }
        if channels.is_empty() {
            return Err(Error::InvalidChannel(
                "a package must be published to at least one channel".to_string(),
            ));
        }
        let size = i64::try_from(size)
            .map_err(|_| Error::InvalidManifest("the archive is too large".to_string()))?;
        let text = header.to_json()?;
        let (name, version) = (header.name.as_str(), header.version.to_string());

        let tx = self.conn.transaction().map_err(db)?;
        let yanked: bool = tx
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM yanked WHERE name = ?1 AND version = ?2)",
                params![name, version],
                |row| row.get(0),
            )
            .map_err(db)?;
        if yanked {
            return Err(Error::Yanked(id.to_string()));
        }
        let held: Option<(i64, String)> = tx
            .query_row(
                "SELECT id, header FROM package WHERE name = ?1 AND version = ?2",
                params![name, version],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(db)?;
        let (row, new) = match held {
            Some((row, held)) if held == text => (row, false),
            Some(_) => return Err(Error::Conflict(id.to_string())),
            None => {
                let actions: Vec<String> = signatures.iter().map(Signature::to_json).collect();
                tx.execute(
                    "INSERT INTO package (name, version, header, signatures, size) \
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![
                        name,
                        version,
                        text,
                        format!("[{}]", actions.join(",")),
                        size
                    ],
                )
                .map_err(db)?;
                (tx.last_insert_rowid(), true)
            }
        };
        for channel in channels {
            tx.execute(
                "INSERT OR IGNORE INTO channel (channel, package) VALUES (?1, ?2)",
                params![channel.as_str(), row],
            )
            .map_err(db)?;
        }
        tx.commit().map_err(db)?;
        Ok(new)
    }

    /// Put a package in a channel. Returns whether it was not in it.
    ///
    /// # Errors
    ///
    /// [`Error::NoSuchPackage`] if the file does not have the package.
    pub fn add_to_channel(&mut self, id: &Id, channel: &Channel) -> Result<bool> {
        let tx = self.conn.transaction().map_err(db)?;
        let row = Metadata::row_of(&tx, &self.publisher, id)?;
        let added = tx
            .execute(
                "INSERT OR IGNORE INTO channel (channel, package) VALUES (?1, ?2)",
                params![channel.as_str(), row],
            )
            .map_err(db)?;
        tx.commit().map_err(db)?;
        Ok(added == 1)
    }

    /// Take a package from a channel. One taken from its last channel is
    /// removed. Returns whether it was in the channel, as how many places
    /// were taken away, and the packages that were removed: this one, or
    /// none.
    ///
    /// # Errors
    ///
    /// [`Error::NoSuchPackage`] if the file does not have the package.
    pub fn remove_from_channel(&mut self, id: &Id, channel: &Channel) -> Result<Pruned> {
        let tx = self.conn.transaction().map_err(db)?;
        let row = Metadata::row_of(&tx, &self.publisher, id)?;
        let taken = tx
            .execute(
                "DELETE FROM channel WHERE channel = ?1 AND package = ?2",
                params![channel.as_str(), row],
            )
            .map_err(db)?;
        let removed = Metadata::remove_unlisted(&tx, &self.publisher)?;
        tx.commit().map_err(db)?;
        Ok(Pruned { taken, removed })
    }

    /// Take a package from every channel, which removes it, and record that
    /// it was yanked: its name and version are not published again. Returns
    /// the packages that were removed: this one.
    ///
    /// # Errors
    ///
    /// [`Error::NoSuchPackage`] if the file does not have the package.
    pub fn yank(&mut self, id: &Id) -> Result<Vec<Id>> {
        let tx = self.conn.transaction().map_err(db)?;
        let row = Metadata::row_of(&tx, &self.publisher, id)?;
        tx.execute("DELETE FROM channel WHERE package = ?1", params![row])
            .map_err(db)?;
        tx.execute(
            "INSERT INTO yanked (name, version) VALUES (?1, ?2)",
            params![id.name.name.as_str(), id.version.to_string()],
        )
        .map_err(db)?;
        let removed = Metadata::remove_unlisted(&tx, &self.publisher)?;
        tx.commit().map_err(db)?;
        Ok(removed)
    }

    /// In each channel, keep the newest `count` versions of each name, and
    /// take the rest from it. Says how many places in channels were taken
    /// away, and the packages that are then in no channel, which are
    /// removed. A count of 0 keeps everything.
    pub fn prune(&mut self, count: u32) -> Result<Pruned> {
        if count == 0 {
            return Ok(Pruned::default());
        }
        let mut taken = 0;
        let tx = self.conn.transaction().map_err(db)?;
        let members: Vec<(String, String, String, i64)> = {
            let mut statement = tx
                .prepare(
                    "SELECT c.channel, p.name, p.version, p.id FROM channel c \
                     JOIN package p ON p.id = c.package",
                )
                .map_err(db)?;
            let rows = statement
                .query_map([], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                })
                .map_err(db)?;
            rows.collect::<rusqlite::Result<_>>().map_err(db)?
        };
        let mut by_name: BTreeMap<(String, String), Vec<(Version, i64)>> = BTreeMap::new();
        for (channel, name, version, row) in members {
            let version = Metadata::id_of(&self.publisher, &name, &version)?.version;
            by_name
                .entry((channel, name))
                .or_default()
                .push((version, row));
        }
        for ((channel, _), mut versions) in by_name {
            versions.sort_by(|a, b| b.0.cmp(&a.0));
            for (_, row) in versions.into_iter().skip(count as usize) {
                taken += tx
                    .execute(
                        "DELETE FROM channel WHERE channel = ?1 AND package = ?2",
                        params![channel, row],
                    )
                    .map_err(db)?;
            }
        }
        let removed = Metadata::remove_unlisted(&tx, &self.publisher)?;
        tx.commit().map_err(db)?;
        Ok(Pruned { taken, removed })
    }

    /// Take a package out with no record that it was there: out of a copy
    /// that a reader keeps, when its header does not verify, and out of a
    /// repository's metadata, when its archive is gone.
    pub(crate) fn forget(&mut self, id: &Id) -> Result<()> {
        let tx = self.conn.transaction().map_err(db)?;
        let row = Metadata::row_of(&tx, &self.publisher, id)?;
        tx.execute("DELETE FROM channel WHERE package = ?1", params![row])
            .map_err(db)?;
        tx.execute("DELETE FROM package WHERE id = ?1", params![row])
            .map_err(db)?;
        tx.commit().map_err(db)
    }

    /// Every package, checked, in order: by name, as text, and then from the
    /// oldest version to the newest.
    pub(crate) fn all(&self) -> Result<Vec<Entry>> {
        self.read(None)
    }

    /// The packages the file has, in order, or with `only`, the one of that
    /// name and version: read by the index there is of them, and no other
    /// row looked at.
    fn read(&self, only: Option<(&str, &str)>) -> Result<Vec<Entry>> {
        let (which, of_which, wanted): (&str, &str, Vec<&str>) = match only {
            Some((name, version)) => (
                " WHERE name = ?1 AND version = ?2",
                " WHERE package IN (SELECT id FROM package WHERE name = ?1 AND version = ?2)",
                vec![name, version],
            ),
            None => ("", "", Vec::new()),
        };
        let mut channels: BTreeMap<i64, Vec<Channel>> = BTreeMap::new();
        {
            let mut statement = self
                .conn
                .prepare(&format!("SELECT package, channel FROM channel{of_which}"))
                .map_err(db)?;
            let rows = statement
                .query_map(rusqlite::params_from_iter(&wanted), |row| {
                    Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
                })
                .map_err(db)?;
            for row in rows {
                let (package, channel) = row.map_err(db)?;
                let channel = channel.parse().map_err(invalid)?;
                channels.entry(package).or_default().push(channel);
            }
        }
        let mut statement = self
            .conn
            .prepare(&format!(
                "SELECT id, name, version, header, signatures, size FROM package{which}"
            ))
            .map_err(db)?;
        let rows = statement
            .query_map(rusqlite::params_from_iter(&wanted), |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, i64>(5)?,
                ))
            })
            .map_err(db)?;
        let mut entries = Vec::new();
        for row in rows {
            let (row, name, version, header, signatures, size) = row.map_err(db)?;
            let bad = |why: String| invalid(format!("{name}@{version}: {why}"));
            let id = self.id(&name, &version)?;
            let header = Header::from_json(header.as_bytes()).map_err(|e| bad(e.to_string()))?;
            if header.publisher != self.publisher || header.platform() != self.platform {
                return Err(bad(
                    "the header is for a different publisher or platform".to_string()
                ));
            }
            if header.name != id.name.name || header.version != id.version {
                return Err(bad("the header is for a different package".to_string()));
            }
            let signatures = match json::parse(signatures.as_bytes()) {
                Ok(json::Value::Array(actions)) if !actions.is_empty() => actions
                    .into_iter()
                    .map(|action| match Action::from_value(action) {
                        Ok(Action::Signature(signature)) => Ok(signature),
                        Ok(_) => Err(bad(
                            "the signatures contain an action that is not a signature".to_string(),
                        )),
                        Err(error) => Err(bad(error.to_string())),
                    })
                    .collect::<Result<Vec<Signature>>>()?,
                Ok(_) => return Err(bad("the signatures must be a non-empty list".into())),
                Err(error) => return Err(bad(error.to_string())),
            };
            let size = u64::try_from(size).map_err(|_| bad("the size is negative".into()))?;
            let mut channels = channels
                .remove(&row)
                .ok_or_else(|| bad("the package is not in any channel".to_string()))?;
            channels.sort();
            entries.push(Entry {
                header,
                signatures,
                size,
                channels,
            });
        }
        entries.sort_by(|a, b| {
            (a.header.name.as_str(), &a.header.version)
                .cmp(&(b.header.name.as_str(), &b.header.version))
        });
        Ok(entries)
    }

    /// The packages that are in any of `channels`, each with every channel
    /// it is in, in order: by name, as text, and then from the oldest
    /// version to the newest.
    ///
    /// # Errors
    ///
    /// - [`Error::InvalidChannel`] without channels.
    /// - [`Error::InvalidMetadata`] if a row of the file breaks a rule.
    pub fn entries(&self, channels: &[Channel]) -> Result<Vec<Entry>> {
        if channels.is_empty() {
            return Err(Error::InvalidChannel(
                "at least one channel is required to read a repository".to_string(),
            ));
        }
        let mut entries = self.all()?;
        entries.retain(|entry| entry.channels.iter().any(|held| channels.contains(held)));
        Ok(entries)
    }

    /// The package `id`, if the file has it.
    pub fn get(&self, id: &Id) -> Result<Option<Entry>> {
        if id.name.publisher != self.publisher {
            return Ok(None);
        }
        let (name, version) = (id.name.name.as_str(), id.version.to_string());
        Ok(self.read(Some((name, &version)))?.pop())
    }

    /// The packages that were yanked, in order: by name, as text, and then
    /// from the oldest version to the newest.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidMetadata`] if a row breaks a rule, or the file has a
    /// package that it says was yanked.
    pub fn yanked(&self) -> Result<Vec<Id>> {
        let rows: Vec<(String, String, bool)> = {
            let mut statement = self
                .conn
                .prepare(
                    "SELECT y.name, y.version, EXISTS (SELECT 1 FROM package p \
                     WHERE p.name = y.name AND p.version = y.version) FROM yanked y",
                )
                .map_err(db)?;
            let rows = statement
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
                .map_err(db)?;
            rows.collect::<rusqlite::Result<_>>().map_err(db)?
        };
        let mut yanked = Vec::new();
        for (name, version, held) in rows {
            let id = self.id(&name, &version)?;
            if held || id.version.build_time.is_none() {
                return Err(invalid(format!(
                    "{name}@{version}: a yanked package must be a single build that the metadata no longer lists"
                )));
            }
            yanked.push(id);
        }
        yanked.sort_by(|a, b| {
            (a.name.name.as_str(), &a.version).cmp(&(b.name.name.as_str(), &b.version))
        });
        Ok(yanked)
    }

    /// The id of every package, in order, without a look at the rest of its
    /// row.
    pub fn ids(&self) -> Result<Vec<Id>> {
        let rows: Vec<(String, String)> = {
            let mut statement = self
                .conn
                .prepare("SELECT name, version FROM package")
                .map_err(db)?;
            let rows = statement
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                .map_err(db)?;
            rows.collect::<rusqlite::Result<_>>().map_err(db)?
        };
        let mut ids = rows
            .iter()
            .map(|(name, version)| self.id(name, version))
            .collect::<Result<Vec<Id>>>()?;
        ids.sort_by(|a, b| {
            (a.name.name.as_str(), &a.version).cmp(&(b.name.name.as_str(), &b.version))
        });
        Ok(ids)
    }

    /// Check every row, as reading does.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidMetadata`] if a row breaks a rule.
    pub fn check(&self) -> Result<()> {
        self.all()?;
        self.yanked()?;
        Ok(())
    }

    /// The channels that have a package, in order.
    pub fn channels(&self) -> Result<Vec<Channel>> {
        let mut statement = self
            .conn
            .prepare("SELECT DISTINCT channel FROM channel")
            .map_err(db)?;
        let rows = statement
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(db)?;
        let mut channels = Vec::new();
        for row in rows {
            channels.push(row.map_err(db)?.parse().map_err(invalid)?);
        }
        channels.sort();
        Ok(channels)
    }

    /// How many packages the file has.
    pub fn len(&self) -> Result<u64> {
        let count: i64 = self
            .conn
            .query_row("SELECT count(*) FROM package", [], |row| row.get(0))
            .map_err(db)?;
        Ok(u64::try_from(count).unwrap_or(0))
    }

    pub fn is_empty(&self) -> Result<bool> {
        Ok(self.len()? == 0)
    }
}

#[cfg(test)]
mod tests {
    //! Metadata that was not written by these rules is refused. The files
    //! are made here with SQLite itself, since nothing above writes one.

    use super::*;
    use pelz::Code;

    const HEADER: &str = r#"{"v":1,"name":"app","version":"1.0.0_20261221T093000Z","publisher":"a.example","arch":"arm64","os":"linux","summary":"","description":"","requirements":[],"metadata":{}}"#;

    fn signatures() -> String {
        let part = r#"{"digest":"sha512:cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e","sig":"AAAA"}"#;
        format!(
            r#"[{{"type":"Signature","v":1,"alg":"ed25519","key_id":"{}","signed_at":"2026-12-21T09:30:00Z","header":{part},"manifest":{part}}}]"#,
            "a".repeat(64)
        )
    }

    /// A sound file with one package in `stable`, and then `change` run on it.
    fn file(change: &str) -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("metadata.db");
        let conn = Connection::open(&path).unwrap();
        conn.pragma_update(None, "application_id", APPLICATION_ID)
            .unwrap();
        conn.pragma_update(None, "user_version", METADATA_VERSION)
            .unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        conn.execute(
            "INSERT INTO repository VALUES ('a.example', 'main', 'linux', 'arm64')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO package VALUES (1, 'app', '1.0.0_20261221T093000Z', ?1, ?2, 100)",
            params![HEADER, signatures()],
        )
        .unwrap();
        conn.execute("INSERT INTO channel VALUES ('stable', 1)", [])
            .unwrap();
        conn.execute_batch(change).unwrap();
        (dir, path)
    }

    /// What reading `stable` from a file that was changed gives.
    fn read(change: &str) -> &'static str {
        let (_dir, path) = file(change);
        let stable = ["stable".parse().unwrap()];
        match Metadata::open_read_only(&path).and_then(|metadata| metadata.entries(&stable)) {
            Ok(entries) => {
                assert_eq!(entries.len(), 1);
                "ok"
            }
            Err(error) => error.code(),
        }
    }

    #[test]
    fn a_sound_file_is_read() {
        assert_eq!(read(""), "ok");
    }

    #[test]
    fn a_file_that_is_not_metadata_is_refused() {
        assert_eq!(read("PRAGMA application_id = 7"), "invalid-metadata");
        assert_eq!(read("PRAGMA user_version = 2"), "unsupported-version");
        assert_eq!(read("DROP TABLE channel"), "invalid-metadata");
        assert_eq!(
            read("ALTER TABLE package DROP COLUMN size"),
            "invalid-metadata"
        );

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("metadata.db");
        std::fs::write(&path, "not a database, and long enough to be read as one").unwrap();
        let error = Metadata::open_read_only(&path).unwrap_err();
        assert_eq!(error.code(), "invalid-metadata");
        let error = Metadata::open_read_only(&dir.path().join("missing")).unwrap_err();
        assert_eq!(error.code(), "io");
    }

    #[test]
    fn a_repository_row_that_breaks_a_rule_is_refused() {
        for change in [
            "DELETE FROM repository",
            "INSERT INTO repository VALUES ('b.example', 'other', 'linux', 'arm64')",
            "UPDATE repository SET publisher = 'Not A Domain'",
            "UPDATE repository SET name = 'Main'",
            "UPDATE repository SET arch = 'x8664', os = 'darwin'",
        ] {
            assert_eq!(read(change), "invalid-metadata", "{change}");
        }
    }

    #[test]
    fn a_package_row_that_breaks_a_rule_is_refused() {
        for change in [
            // a header that is not one, or is not this row's
            "UPDATE package SET header = '{}'",
            "UPDATE package SET name = 'lib'",
            "UPDATE package SET version = '2.0.0_20261221T093000Z'",
            "UPDATE package SET version = '1.0.0'",
            "UPDATE package SET header = replace(header, 'a.example', 'b.example')",
            "UPDATE package SET header = replace(header, '\"arch\":\"arm64\"', '\"arch\":\"x8664\"')",
            // signatures that are not one or more
            "UPDATE package SET signatures = '[]'",
            "UPDATE package SET signatures = '{}'",
            "UPDATE package SET signatures = '[{\"type\":\"Dir\",\"path\":\"a\",\"owner\":\"root\",\"group\":\"root\",\"mode\":\"0755\"}]'",
            "UPDATE package SET size = -1",
            // channels
            "DELETE FROM channel",
            "UPDATE channel SET channel = 'Stable'",
            "INSERT INTO channel VALUES ('', 1)",
        ] {
            assert_eq!(read(change), "invalid-metadata", "{change}");
        }
    }

    #[test]
    fn a_yanked_row_that_breaks_a_rule_is_refused() {
        let yanked = |change: &str| {
            let (_dir, path) = file(change);
            match Metadata::open_read_only(&path).and_then(|metadata| metadata.yanked()) {
                Ok(ids) => ids.len().to_string(),
                Err(error) => error.code().to_string(),
            }
        };
        assert_eq!(yanked(""), "0");
        assert_eq!(
            yanked("INSERT INTO yanked VALUES ('lib', '1.0.0_20261221T093000Z')"),
            "1"
        );
        for change in [
            // the file has it
            "INSERT INTO yanked VALUES ('app', '1.0.0_20261221T093000Z')",
            "INSERT INTO yanked VALUES ('Lib', '1.0.0_20261221T093000Z')",
            "INSERT INTO yanked VALUES ('lib', '1.0.0')",
            "INSERT INTO yanked VALUES ('lib', 'one')",
        ] {
            assert_eq!(yanked(change), "invalid-metadata", "{change}");
        }
    }

    #[test]
    fn metadata_that_is_read_only_is_not_changed() {
        let (_dir, path) = file("");
        let mut metadata = Metadata::open_read_only(&path).unwrap();
        let id: Id = "a.example/app@1.0.0_20261221T093000Z".parse().unwrap();
        assert_eq!(metadata.yank(&id).unwrap_err().code(), "database");
        assert_eq!(metadata.len().unwrap(), 1);
    }

    #[test]
    fn metadata_is_not_made_over_a_file() {
        let (_dir, path) = file("");
        let error = Metadata::create(
            &path,
            &"a.example/main".parse().unwrap(),
            "linux-arm64".parse().unwrap(),
        )
        .unwrap_err();
        assert_eq!(error.code(), "io");
    }
}
