//! A tree's trust list, and the trust snapshots of its publishers. Both are
//! in the tree's database.
//!
//! The trust list is the repositories a tree takes packages from. An entry
//! names a credential and does not hold one, so the list is no secret.

use super::state::{State, db, invalid};
use crate::{
    Error, Name, Result,
    repository::{Address, Channel, RepositoryName},
};
use opki::{Domain, DomainTrust};
use rusqlite::{OptionalExtension, Transaction as Tx, params};
use std::collections::BTreeSet;

/// A repository in a tree's trust list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrustEntry {
    /// Where the repository is, which says whose it is and its name. Of
    /// one that was added by its short name, it is where the repository
    /// was last found.
    pub address: Address,
    /// Whether it was added by its short name, `publisher/reponame`: where
    /// it is is then looked up again each time the tree reaches it, and
    /// `address` is only the last place it was found.
    pub shorthand: bool,
    /// Where to publish to, if that is somewhere else.
    pub publish: Option<Address>,
    /// The channels the tree takes packages from: at least one.
    pub channels: BTreeSet<Channel>,
    /// Which repository comes first: a lower number does.
    pub priority: u32,
    /// How many versions of a package a publish keeps. 0 keeps them all.
    pub prune: u32,
    /// Whether the tree uses it.
    pub enabled: bool,
    /// The name of the credential to fetch with. Without one, what the
    /// machine has is used.
    pub fetch_credential: Option<String>,
    /// The name of the credential to publish with.
    pub publish_credential: Option<String>,
}

impl TrustEntry {
    /// An entry for the repository at `address`, with the channels
    /// `channels`: used, with priority 0, keeping every version, and with
    /// what the machine has for credentials.
    pub fn new(address: Address, channels: BTreeSet<Channel>) -> TrustEntry {
        TrustEntry {
            address,
            shorthand: false,
            publish: None,
            channels,
            priority: 0,
            prune: 0,
            enabled: true,
            fetch_credential: None,
            publish_credential: None,
        }
    }

    /// An entry for the repository that was added by its short name and
    /// found at `address`: as [`TrustEntry::new`], and found again each
    /// time the tree reaches it.
    pub fn named(address: Address, channels: BTreeSet<Channel>) -> TrustEntry {
        TrustEntry {
            shorthand: true,
            ..TrustEntry::new(address, channels)
        }
    }

    /// Which repository it is the entry of.
    pub fn repository(&self) -> RepositoryName {
        self.address.repository()
    }

    /// # Errors
    ///
    /// - [`Error::InvalidChannel`] if it has no channel.
    /// - [`Error::InvalidRepository`] if where it publishes to is another
    ///   repository, or a credential's name is empty.
    pub fn validate(&self) -> Result<()> {
        held_to(
            &self.repository(),
            &self.channels,
            self.publish.as_ref(),
            [&self.fetch_credential, &self.publish_credential],
        )
    }
}

/// What an entry of `repository` is held to, whether or not where the
/// repository is is known yet: see [`TrustEntry::validate`].
pub(crate) fn held_to(
    repository: &RepositoryName,
    channels: &BTreeSet<Channel>,
    publish: Option<&Address>,
    credentials: [&Option<String>; 2],
) -> Result<()> {
    let bad = |why: &str| Error::InvalidRepository(format!("{repository}: {why}"));
    if channels.is_empty() {
        return Err(Error::InvalidChannel(format!(
            "{repository} has no channels: at least one is required"
        )));
    }
    if publish.is_some_and(|publish| publish.repository() != *repository) {
        return Err(bad("its publish address is for a different repository"));
    }
    for credential in credentials {
        if credential.as_deref() == Some("") {
            return Err(bad("a credential name must not be empty"));
        }
    }
    Ok(())
}

/// Put repositories in the order they come: by priority, a lower number
/// first, and then by publisher and name.
pub(crate) fn in_order(entries: &mut [TrustEntry]) {
    entries.sort_by(|a, b| {
        let key = |entry: &TrustEntry| {
            (
                entry.priority,
                entry.address.publisher().to_string(),
                entry.address.name().to_string(),
            )
        };
        key(a).cmp(&key(b))
    });
}

fn exists(tx: &Tx<'_>, publisher: &Domain, name: &Name) -> Result<bool> {
    tx.query_row(
        "SELECT 1 FROM repository WHERE publisher = ?1 AND name = ?2",
        params![publisher.as_str(), name.as_str()],
        |_| Ok(()),
    )
    .optional()
    .map(|found| found.is_some())
    .map_err(db)
}

fn write(tx: &Tx<'_>, entry: &TrustEntry) -> Result<()> {
    let (publisher, name) = (entry.address.publisher(), entry.address.name());
    tx.execute(
        "DELETE FROM repository WHERE publisher = ?1 AND name = ?2",
        params![publisher.as_str(), name.as_str()],
    )
    .map_err(db)?;
    tx.execute(
        "INSERT INTO repository (publisher, name, address, shorthand, publish, priority, \
         prune, enabled, fetch_credential, publish_credential) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            publisher.as_str(),
            name.as_str(),
            entry.address.uri(),
            entry.shorthand,
            entry.publish.as_ref().map(Address::uri),
            entry.priority,
            entry.prune,
            entry.enabled,
            entry.fetch_credential,
            entry.publish_credential
        ],
    )
    .map_err(db)?;
    for channel in &entry.channels {
        tx.execute(
            "INSERT INTO repository_channel (publisher, name, channel) VALUES (?1, ?2, ?3)",
            params![publisher.as_str(), name.as_str(), channel.as_str()],
        )
        .map_err(db)?;
    }
    Ok(())
}

/// What making the trust list be what was said did to a repository.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TrustChange {
    /// It was not in the list, and is.
    Added,
    /// It was in the list, and its entry is another.
    Changed,
    /// It was in the list, and is not.
    Removed,
}

impl TrustChange {
    pub fn as_str(self) -> &'static str {
        match self {
            TrustChange::Added => "added",
            TrustChange::Changed => "changed",
            TrustChange::Removed => "removed",
        }
    }
}

impl std::fmt::Display for TrustChange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A repository of the trust list that was touched, and what was done to
/// it. They are in order: by the repository, and then by what was done.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RepositoryChange {
    pub repository: RepositoryName,
    pub done: TrustChange,
}

impl State {
    /// Add a repository to the trust list.
    ///
    /// # Errors
    ///
    /// - What [`TrustEntry::validate`] gives.
    /// - [`Error::RepositoryExists`] if the repository is in the list: to
    ///   take another channel of it, its entry is changed.
    /// - [`Error::UnfinishedTransaction`] while a transaction is open.
    pub fn add_repository(&mut self, entry: &TrustEntry) -> Result<()> {
        entry.validate()?;
        self.settled()?;
        let tx = self.conn.transaction().map_err(db)?;
        if exists(&tx, entry.address.publisher(), entry.address.name())? {
            return Err(Error::RepositoryExists(format!(
                "repository {} is already in the tree",
                entry.repository()
            )));
        }
        write(&tx, entry)?;
        tx.commit().map_err(db)
    }

    /// Put `entry` in the place of the entry the trust list has for its
    /// repository.
    ///
    /// # Errors
    ///
    /// As [`State::add_repository`], but [`Error::NoSuchRepository`] if the
    /// repository is not in the list.
    pub fn update_repository(&mut self, entry: &TrustEntry) -> Result<()> {
        entry.validate()?;
        self.settled()?;
        let tx = self.conn.transaction().map_err(db)?;
        if !exists(&tx, entry.address.publisher(), entry.address.name())? {
            return Err(Error::NoSuchRepository(entry.repository().to_string()));
        }
        write(&tx, entry)?;
        tx.commit().map_err(db)
    }

    /// Make the trust list be `entries`, whole or not at all: what is
    /// missing is added, what differs is changed, and what is not among
    /// them is taken out, with the trust snapshot of a publisher whose last
    /// repository goes. Says what was done to each repository that was
    /// touched, in the order of their names: `added`, `changed` or
    /// `removed`.
    ///
    /// Every entry is looked at before anything is changed, and the change
    /// is one transaction of the database: where it is refused, the list
    /// and the snapshots are as they were.
    ///
    /// # Errors
    ///
    /// - What [`TrustEntry::validate`] gives, for any entry.
    /// - [`Error::InvalidRepository`] if a repository is among them twice.
    /// - [`Error::UnfinishedTransaction`] while a transaction is open.
    pub fn set_repositories(&mut self, entries: &[TrustEntry]) -> Result<Vec<RepositoryChange>> {
        let mut wanted: std::collections::BTreeMap<RepositoryName, &TrustEntry> =
            Default::default();
        for entry in entries {
            entry.validate()?;
            if wanted.insert(entry.repository(), entry).is_some() {
                return Err(Error::InvalidRepository(format!(
                    "{} is listed more than once",
                    entry.repository()
                )));
            }
        }
        self.settled()?;
        let held = self.repositories()?;
        let mut done = Vec::new();
        let tx = self.conn.transaction().map_err(db)?;
        for entry in &held {
            if wanted.contains_key(&entry.repository()) {
                continue;
            }
            tx.execute(
                "DELETE FROM repository WHERE publisher = ?1 AND name = ?2",
                params![
                    entry.address.publisher().as_str(),
                    entry.address.name().as_str()
                ],
            )
            .map_err(db)?;
            done.push(RepositoryChange {
                repository: entry.repository(),
                done: TrustChange::Removed,
            });
        }
        for (name, entry) in &wanted {
            match held.iter().find(|was| &was.repository() == name) {
                Some(was) if was == *entry => continue,
                Some(_) => done.push(RepositoryChange {
                    repository: name.clone(),
                    done: TrustChange::Changed,
                }),
                None => done.push(RepositoryChange {
                    repository: name.clone(),
                    done: TrustChange::Added,
                }),
            }
            write(&tx, entry)?;
        }
        tx.execute(
            "DELETE FROM trust WHERE NOT EXISTS \
             (SELECT 1 FROM repository WHERE repository.publisher = trust.publisher)",
            [],
        )
        .map_err(db)?;
        tx.commit().map_err(db)?;
        done.sort();
        Ok(done)
    }

    /// Keep where a repository that was added by its short name is now,
    /// in the place of where it was last found. Nothing else of its entry
    /// changes. It is not a change that anybody asked for, so it is made
    /// while a transaction is open too, as a refresh is.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidRepository`] if the address is of another
    /// repository.
    pub(crate) fn move_repository(
        &mut self,
        repository: &RepositoryName,
        address: &Address,
    ) -> Result<()> {
        if address.repository() != *repository {
            return Err(Error::InvalidRepository(format!(
                "{address} is not the address of {repository}"
            )));
        }
        self.conn
            .execute(
                "UPDATE repository SET address = ?3 \
                 WHERE publisher = ?1 AND name = ?2 AND shorthand",
                params![
                    repository.publisher.as_str(),
                    repository.name.as_str(),
                    address.uri()
                ],
            )
            .map_err(db)?;
        Ok(())
    }

    /// Take a repository out of the trust list, and return its entry. The
    /// publisher's trust snapshot goes with the publisher's last
    /// repository.
    ///
    /// # Errors
    ///
    /// [`Error::NoSuchRepository`], and [`Error::UnfinishedTransaction`]
    /// while a transaction is open.
    pub fn remove_repository(&mut self, repository: &RepositoryName) -> Result<TrustEntry> {
        self.settled()?;
        let entry = self
            .repository(repository)?
            .ok_or_else(|| Error::NoSuchRepository(repository.to_string()))?;
        let (publisher, name) = (&repository.publisher, &repository.name);
        let tx = self.conn.transaction().map_err(db)?;
        tx.execute(
            "DELETE FROM repository WHERE publisher = ?1 AND name = ?2",
            params![publisher.as_str(), name.as_str()],
        )
        .map_err(db)?;
        tx.execute(
            "DELETE FROM trust WHERE publisher = ?1 \
             AND NOT EXISTS (SELECT 1 FROM repository WHERE publisher = ?1)",
            params![publisher.as_str()],
        )
        .map_err(db)?;
        tx.commit().map_err(db)?;
        Ok(entry)
    }

    /// The entry of a repository, if it is in the trust list.
    pub fn repository(&self, repository: &RepositoryName) -> Result<Option<TrustEntry>> {
        Ok(self.entries(Some(repository))?.into_iter().next())
    }

    /// The trust list, in the order the repositories come: by priority, a
    /// lower number first, and then by publisher and name.
    pub fn repositories(&self) -> Result<Vec<TrustEntry>> {
        self.entries(None)
    }

    /// The entries of the trust list, or the one of a repository, read by
    /// its publisher and name, which the list is kept by.
    fn entries(&self, only: Option<&RepositoryName>) -> Result<Vec<TrustEntry>> {
        let (publisher, name) = match only {
            Some(only) => (only.publisher.to_string(), only.name.to_string()),
            None => (String::new(), String::new()),
        };
        let all = only.is_none();
        let mut channels = self
            .conn
            .prepare("SELECT channel FROM repository_channel WHERE publisher = ?1 AND name = ?2")
            .map_err(db)?;
        let mut statement = self
            .conn
            .prepare(
                "SELECT publisher, name, address, shorthand, publish, priority, prune, \
                 enabled, fetch_credential, publish_credential FROM repository \
                 WHERE ?1 OR (publisher = ?2 AND name = ?3)",
            )
            .map_err(db)?;
        let mut rows = statement.query(params![all, publisher, name]).map_err(db)?;
        let mut entries = Vec::new();
        while let Some(row) = rows.next().map_err(db)? {
            let publisher: String = row.get(0).map_err(db)?;
            let name: String = row.get(1).map_err(db)?;
            let bad = |why: String| invalid(format!("repository {publisher}/{name}: {why}"));
            let address: Address = row
                .get::<_, String>(2)
                .map_err(db)?
                .parse()
                .map_err(|e: Error| bad(e.to_string()))?;
            if address.publisher().as_str() != publisher || address.name().as_str() != name {
                return Err(bad(
                    "its address belongs to a different repository".to_string()
                ));
            }
            let publish = row
                .get::<_, Option<String>>(4)
                .map_err(db)?
                .map(|uri| uri.parse().map_err(|e: Error| bad(e.to_string())))
                .transpose()?;
            let mut held = BTreeSet::new();
            let found = channels
                .query_map(params![publisher, name], |row| row.get::<_, String>(0))
                .map_err(db)?;
            for channel in found {
                held.insert(
                    channel
                        .map_err(db)?
                        .parse()
                        .map_err(|e: Error| bad(e.to_string()))?,
                );
            }
            entries.push(TrustEntry {
                address,
                shorthand: row.get(3).map_err(db)?,
                publish,
                channels: held,
                priority: row.get(5).map_err(db)?,
                prune: row.get(6).map_err(db)?,
                enabled: row.get(7).map_err(db)?,
                fetch_credential: row.get(8).map_err(db)?,
                publish_credential: row.get(9).map_err(db)?,
            });
        }
        in_order(&mut entries);
        Ok(entries)
    }

    /// Keep a publisher's trust snapshot, in the place of the one the tree
    /// has for it.
    pub fn set_trust(&mut self, trust: &DomainTrust) -> Result<()> {
        self.conn
            .execute(
                "INSERT INTO trust (publisher, snapshot) VALUES (?1, ?2) \
                 ON CONFLICT (publisher) DO UPDATE SET snapshot = excluded.snapshot",
                params![trust.domain.as_str(), trust.to_json()],
            )
            .map_err(db)?;
        Ok(())
    }

    /// The trust snapshot the tree has for a publisher, if it has one.
    pub fn trust(&self, publisher: &Domain) -> Result<Option<DomainTrust>> {
        let text: Option<String> = self
            .conn
            .query_row(
                "SELECT snapshot FROM trust WHERE publisher = ?1",
                params![publisher.as_str()],
                |row| row.get(0),
            )
            .optional()
            .map_err(db)?;
        let Some(text) = text else { return Ok(None) };
        let trust = DomainTrust::from_json(&text)
            .map_err(|error| invalid(format!("trust data for {publisher}: {error}")))?;
        if trust.domain != *publisher {
            return Err(invalid(format!(
                "trust data for {publisher} belongs to a different publisher"
            )));
        }
        Ok(Some(trust))
    }
}
