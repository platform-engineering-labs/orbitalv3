//! A tree's database, `state.db`: what is installed.
//!
//! It has a row for each installed package, with its whole manifest, and a
//! row for each path a package has in the tree. Everybody may read it: it
//! holds no secret.

use super::{id::TransactionId, open::Access};
use crate::{
    Action, Error, Manifest, PackageName, Result, TreePath, error::io_at, solve::Installed,
};
use rusqlite::{Connection, OpenFlags, OptionalExtension, Transaction, params};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt, fs,
    path::Path,
};

/// What says a SQLite database is a tree's.
pub const STATE_APPLICATION_ID: i64 = 1_330_795_348;
/// The version of the database's tables that this implementation reads and
/// writes.
pub const STATE_VERSION: i64 = 1;
/// The statements that make the database's tables.
pub const STATE_SCHEMA: &str = include_str!("../../sql/state.sql");

/// What a package has at a path.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Dir,
    File,
    SymLink,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Dir => "dir",
            Kind::File => "file",
            Kind::SymLink => "symlink",
        }
    }

    fn of(action: &Action) -> Option<(&TreePath, Kind)> {
        match action {
            Action::Dir(dir) => Some((&dir.path, Kind::Dir)),
            Action::File(file) => Some((&file.path, Kind::File)),
            Action::SymLink(link) => Some((&link.path, Kind::SymLink)),
            Action::Signature(_) => None,
        }
    }
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// An installed package as the database has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub manifest: Manifest,
    /// Whether it was asked for, as opposed to brought in by something that
    /// needs it.
    pub requested: bool,
    /// A frozen package stays as it is.
    pub frozen: bool,
    /// The transaction that installed it.
    pub installed_by: TransactionId,
}

/// A path that two packages cannot both have.
///
/// Two packages may have the same directory. Anything else that two have at
/// one path is a clash, and so is a file or a symlink of one where the other
/// has something beneath it, which needs a directory there.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Clash {
    /// The path, as text.
    pub path: String,
    /// The two packages and what each has there, in the order of their
    /// names. `None` is a directory that a package has only because it has
    /// something beneath it.
    pub first: (PackageName, Option<Kind>),
    pub second: (PackageName, Option<Kind>),
}

impl fmt::Display for Clash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let has = |(name, kind): &(PackageName, Option<Kind>)| match kind {
            Some(kind) => format!("{name} has a {kind}"),
            None => format!("{name} has what is beneath it"),
        };
        write!(
            f,
            "{}: {}, and {}",
            self.path,
            has(&self.first),
            has(&self.second)
        )
    }
}

/// A tree's database.
pub struct State {
    conn: Connection,
}

fn db(error: rusqlite::Error) -> Error {
    use rusqlite::ErrorCode::{DatabaseCorrupt, NotADatabase};
    match &error {
        rusqlite::Error::SqliteFailure(failure, _)
            if matches!(failure.code, DatabaseCorrupt | NotADatabase) =>
        {
            Error::InvalidTree(format!("the tree's database is not one: {error}"))
        }
        _ => Error::Database(error.to_string()),
    }
}

fn invalid(why: impl fmt::Display) -> Error {
    Error::InvalidTree(format!("the tree's database: {why}"))
}

/// The paths a package has, each with what it has there, and the paths it
/// has only because it has something beneath them, which are directories.
fn paths(manifest: &Manifest) -> BTreeMap<String, Option<Kind>> {
    let mut paths: BTreeMap<String, Option<Kind>> = BTreeMap::new();
    for (path, kind) in manifest.contents().filter_map(Kind::of) {
        for above in path.ancestors() {
            paths.entry(above.to_string()).or_insert(None);
        }
        paths.insert(path.as_str().to_string(), Some(kind));
    }
    paths
}

/// Whether two packages can both have what they have at one path: only two
/// directories can.
fn together(one: Option<Kind>, other: Option<Kind>) -> bool {
    matches!(one, None | Some(Kind::Dir)) && matches!(other, None | Some(Kind::Dir))
}

impl State {
    /// Open the database at `path`, to read it or to change it. One that is
    /// to be changed is made if it is not there.
    ///
    /// # Errors
    ///
    /// - [`Error::Io`] if it is to be read and is not there.
    /// - [`Error::InvalidTree`] if the file is not a tree's database.
    pub fn open(path: &Path, access: Access) -> Result<State> {
        let flags = match (access, path.is_file()) {
            (Access::ReadOnly, _) => {
                fs::metadata(path).map_err(io_at(path))?;
                OpenFlags::SQLITE_OPEN_READ_ONLY
            }
            (Access::Writable, true) => OpenFlags::SQLITE_OPEN_READ_WRITE,
            (Access::Writable, false) => return State::create(path),
        };
        let conn = Connection::open_with_flags(path, flags | OpenFlags::SQLITE_OPEN_NO_MUTEX)
            .map_err(db)?;
        State::checked(conn)
    }

    fn create(path: &Path) -> Result<State> {
        let dir = path.parent().unwrap_or(Path::new("."));
        // made under another name and put in place whole, and for everybody
        // to read, whatever the mask of the process is
        let staged = tempfile::NamedTempFile::new_in(dir).map_err(io_at(dir))?;
        {
            let mut conn = Connection::open(staged.path()).map_err(db)?;
            // A journal beside the file, and not a log that readers write
            // to: what only reads cannot write in a tree it does not own.
            conn.pragma_update(None, "journal_mode", "DELETE")
                .map_err(db)?;
            let tx = conn.transaction().map_err(db)?;
            tx.pragma_update(None, "application_id", STATE_APPLICATION_ID)
                .map_err(db)?;
            tx.pragma_update(None, "user_version", STATE_VERSION)
                .map_err(db)?;
            tx.execute_batch(STATE_SCHEMA).map_err(db)?;
            tx.commit().map_err(db)?;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(staged.path(), fs::Permissions::from_mode(0o644))
                .map_err(io_at(path))?;
        }
        staged
            .persist(path)
            .map_err(|error| io_at(path)(error.error))?;
        State::open(path, Access::Writable)
    }

    fn checked(conn: Connection) -> Result<State> {
        let pragma = |name: &str| -> Result<i64> {
            conn.pragma_query_value(None, name, |row| row.get(0))
                .map_err(db)
        };
        if pragma("application_id")? != STATE_APPLICATION_ID {
            return Err(invalid("the file is not a tree's database"));
        }
        let version = pragma("user_version")?;
        if version != STATE_VERSION {
            return Err(Error::UnsupportedVersion(
                u64::try_from(version).unwrap_or(u64::MAX),
            ));
        }
        conn.pragma_update(None, "foreign_keys", true).map_err(db)?;
        for probe in [
            "SELECT id, publisher, name, version, header, manifest, requested, frozen, \
             installed_by FROM package LIMIT 0",
            "SELECT path, package, kind FROM object LIMIT 0",
        ] {
            conn.prepare(probe)
                .map_err(|error| invalid(format!("the tables are not a tree's: {error}")))?;
        }
        Ok(State { conn })
    }

    /// What is installed, as the solver takes it, in the order of the names:
    /// each package's header, and whether it is frozen and was asked for.
    /// Only the headers are read.
    pub fn installed(&self) -> Result<Vec<Installed>> {
        let mut statement = self
            .conn
            .prepare("SELECT publisher, name, header, requested, frozen FROM package")
            .map_err(db)?;
        let rows = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, bool>(3)?,
                    row.get::<_, bool>(4)?,
                ))
            })
            .map_err(db)?;
        let mut installed = Vec::new();
        for row in rows {
            let (publisher, name, header, requested, frozen) = row.map_err(db)?;
            let bad = |why: String| invalid(format!("{publisher}/{name}: {why}"));
            let header =
                crate::Header::from_json(header.as_bytes()).map_err(|e| bad(e.to_string()))?;
            if header.publisher.as_str() != publisher || header.name.as_str() != name {
                return Err(bad("the header is of another package".to_string()));
            }
            installed.push(Installed {
                header,
                frozen,
                requested,
            });
        }
        installed.sort_by_key(|package| package.header.package_name());
        Ok(installed)
    }

    /// The record of an installed package, if it is installed.
    pub fn get(&self, name: &PackageName) -> Result<Option<Record>> {
        let row: Option<(String, bool, bool, String)> = self
            .conn
            .query_row(
                "SELECT manifest, requested, frozen, installed_by FROM package \
                 WHERE publisher = ?1 AND name = ?2",
                params![name.publisher.as_str(), name.name.as_str()],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()
            .map_err(db)?;
        let Some((manifest, requested, frozen, installed_by)) = row else {
            return Ok(None);
        };
        let bad = |why: String| invalid(format!("{name}: {why}"));
        let manifest = Manifest::from_json(manifest.as_bytes()).map_err(|e| bad(e.to_string()))?;
        if manifest.header().package_name() != *name {
            return Err(bad("the manifest is of another package".to_string()));
        }
        Ok(Some(Record {
            manifest,
            requested,
            frozen,
            installed_by: installed_by
                .parse()
                .map_err(|e: Error| bad(e.to_string()))?,
        }))
    }

    fn row_of(tx: &Transaction<'_>, name: &PackageName) -> Result<Option<i64>> {
        tx.query_row(
            "SELECT id FROM package WHERE publisher = ?1 AND name = ?2",
            params![name.publisher.as_str(), name.name.as_str()],
            |row| row.get(0),
        )
        .optional()
        .map_err(db)
    }

    /// Record that a package is installed: its manifest, whether it was
    /// asked for, and the transaction that installed it. It is written whole
    /// or not at all. A package that is recorded already, of any version, is
    /// replaced, and stays frozen if it was.
    pub fn record(
        &mut self,
        manifest: &Manifest,
        requested: bool,
        by: &TransactionId,
    ) -> Result<()> {
        let header = manifest.header();
        let name = header.package_name();
        let tx = self.conn.transaction().map_err(db)?;
        let frozen = match State::row_of(&tx, &name)? {
            Some(row) => {
                let frozen: bool = tx
                    .query_row(
                        "SELECT frozen FROM package WHERE id = ?1",
                        params![row],
                        |row| row.get(0),
                    )
                    .map_err(db)?;
                tx.execute("DELETE FROM package WHERE id = ?1", params![row])
                    .map_err(db)?;
                frozen
            }
            None => false,
        };
        tx.execute(
            "INSERT INTO package (publisher, name, version, header, manifest, requested, \
             frozen, installed_by) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                name.publisher.as_str(),
                name.name.as_str(),
                header.version.to_string(),
                header.to_json()?,
                manifest.to_json(),
                requested,
                frozen,
                by.to_string()
            ],
        )
        .map_err(db)?;
        let row = tx.last_insert_rowid();
        {
            let mut insert = tx
                .prepare("INSERT INTO object (path, package, kind) VALUES (?1, ?2, ?3)")
                .map_err(db)?;
            for (path, kind) in manifest.contents().filter_map(Kind::of) {
                insert
                    .execute(params![path.as_str(), row, kind.as_str()])
                    .map_err(db)?;
            }
        }
        tx.commit().map_err(db)
    }

    /// Take a package out of what is installed, with every path it has, and
    /// return what was recorded of it.
    ///
    /// # Errors
    ///
    /// [`Error::NotInstalled`] if it is not recorded.
    pub fn forget(&mut self, name: &PackageName) -> Result<Record> {
        let record = self
            .get(name)?
            .ok_or_else(|| Error::NotInstalled(name.to_string()))?;
        self.conn
            .execute(
                "DELETE FROM package WHERE publisher = ?1 AND name = ?2",
                params![name.publisher.as_str(), name.name.as_str()],
            )
            .map_err(db)?;
        Ok(record)
    }

    fn flag(&mut self, column: &str, name: &PackageName, value: bool) -> Result<bool> {
        let tx = self.conn.transaction().map_err(db)?;
        let row = State::row_of(&tx, name)?.ok_or_else(|| Error::NotInstalled(name.to_string()))?;
        let changed = tx
            .execute(
                &format!("UPDATE package SET {column} = ?1 WHERE id = ?2 AND {column} != ?1"),
                params![value, row],
            )
            .map_err(db)?;
        tx.commit().map_err(db)?;
        Ok(changed == 1)
    }

    /// Freeze an installed package, or thaw it. Returns whether that changed
    /// anything.
    ///
    /// # Errors
    ///
    /// [`Error::NotInstalled`] if it is not installed: only what is
    /// installed is frozen.
    pub fn set_frozen(&mut self, name: &PackageName, frozen: bool) -> Result<bool> {
        self.flag("frozen", name, frozen)
    }

    /// Say whether an installed package was asked for. Returns whether that
    /// changed anything.
    pub fn set_requested(&mut self, name: &PackageName, requested: bool) -> Result<bool> {
        self.flag("requested", name, requested)
    }

    /// The packages that have something at a path, each with what it has, in
    /// the order of the names.
    pub fn owners(&self, path: &TreePath) -> Result<Vec<(PackageName, Kind)>> {
        let mut statement = self
            .conn
            .prepare(
                "SELECT p.publisher, p.name, o.kind FROM object o \
                 JOIN package p ON p.id = o.package WHERE o.path = ?1",
            )
            .map_err(db)?;
        let rows = statement
            .query_map(params![path.as_str()], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })
            .map_err(db)?;
        let mut owners = Vec::new();
        for row in rows {
            let (publisher, name, kind) = row.map_err(db)?;
            owners.push((package_name(&publisher, &name)?, kind_of(&kind)?));
        }
        owners.sort();
        Ok(owners)
    }

    /// The paths that the packages `incoming` cannot have, were they
    /// installed and the packages `leaving` removed: where two of them clash,
    /// or one clashes with a package that is installed and stays. In order.
    ///
    /// A package of `incoming` takes the place of one that is installed
    /// under its name, which is not looked at.
    pub fn clashes(&self, incoming: &[&Manifest], leaving: &[PackageName]) -> Result<Vec<Clash>> {
        let mut clashes = BTreeSet::new();
        let mut clash =
            |path: &str, one: (&PackageName, Option<Kind>), other: (&PackageName, Option<Kind>)| {
                let (first, second) = match one.0 <= other.0 {
                    true => (one, other),
                    false => (other, one),
                };
                clashes.insert(Clash {
                    path: path.to_string(),
                    first: (first.0.clone(), first.1),
                    second: (second.0.clone(), second.1),
                });
            };

        let coming: Vec<(PackageName, BTreeMap<String, Option<Kind>>)> = incoming
            .iter()
            .map(|manifest| (manifest.header().package_name(), paths(manifest)))
            .collect();
        // among those that are coming
        for (index, (name, has)) in coming.iter().enumerate() {
            for (other, theirs) in &coming[index + 1..] {
                for (path, kind) in has {
                    if let Some(their) = theirs.get(path)
                        && !together(*kind, *their)
                    {
                        clash(path, (name, *kind), (other, *their));
                    }
                }
            }
        }
        // with what is installed and stays
        let gone: BTreeSet<&PackageName> = leaving
            .iter()
            .chain(coming.iter().map(|(name, _)| name))
            .collect();
        let mut at = self
            .conn
            .prepare(
                "SELECT p.publisher, p.name, o.kind FROM object o \
                 JOIN package p ON p.id = o.package WHERE o.path = ?1",
            )
            .map_err(db)?;
        // what is installed beneath a path, which needs a directory there
        let mut beneath = self
            .conn
            .prepare(
                "SELECT p.publisher, p.name FROM object o JOIN package p ON p.id = o.package \
                 WHERE o.path >= ?1 AND o.path < ?2 LIMIT 64",
            )
            .map_err(db)?;
        for (name, has) in &coming {
            for (path, kind) in has {
                let rows = at
                    .query_map(params![path], |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                        ))
                    })
                    .map_err(db)?;
                for row in rows {
                    let (publisher, package, held) = row.map_err(db)?;
                    let other = package_name(&publisher, &package)?;
                    let held = Some(kind_of(&held)?);
                    if !gone.contains(&other) && !together(*kind, held) {
                        clash(path, (name, *kind), (&other, held));
                    }
                }
                if matches!(kind, Some(Kind::File | Kind::SymLink)) {
                    // every path that starts with this one and a `/`
                    let rows = beneath
                        .query_map(params![format!("{path}/"), format!("{path}0")], |row| {
                            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                        })
                        .map_err(db)?;
                    for row in rows {
                        let (publisher, package) = row.map_err(db)?;
                        let other = package_name(&publisher, &package)?;
                        if !gone.contains(&other) {
                            clash(path, (name, *kind), (&other, None));
                        }
                    }
                }
            }
        }
        drop((at, beneath));
        Ok(clashes.into_iter().collect())
    }
}

fn package_name(publisher: &str, name: &str) -> Result<PackageName> {
    format!("{publisher}/{name}")
        .parse()
        .map_err(|error: Error| invalid(format!("{publisher}/{name}: {error}")))
}

fn kind_of(text: &str) -> Result<Kind> {
    match text {
        "dir" => Ok(Kind::Dir),
        "file" => Ok(Kind::File),
        "symlink" => Ok(Kind::SymLink),
        other => Err(invalid(format!(
            "{other:?} is not what a package has at a path"
        ))),
    }
}
