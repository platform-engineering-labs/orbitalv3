//! A tree's database, `state.db`: what is installed.
//!
//! It has a row for each installed package, with its whole manifest, and a
//! row for each path a package has in the tree. Everybody may read it: it
//! holds no secret.

use super::{id::TransactionId, open::Access};
use crate::{
    Action, Error, Id, Manifest, PackageName, Requirement, Result, TreePath,
    error::io_at,
    solve::{Installed, Job, Policy},
};
use opki::Digest;
use rusqlite::{Connection, OpenFlags, OptionalExtension, Transaction as Tx, params};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt, fs,
    path::Path,
};

/// What says a SQLite database is a tree's.
pub const STATE_APPLICATION_ID: i64 = 1_330_795_348;
/// The version of the database's tables that this implementation reads and
/// writes.
pub const STATE_VERSION: i64 = 4;
/// The versions before, which are read as they are, and made this one when
/// they are opened to be changed: the first has no `config` table, and
/// neither has the tables of a tree's intent.
const STATE_VERSION_1: i64 = 1;
const STATE_VERSION_2: i64 = 2;
const STATE_VERSION_3: i64 = 3;
/// The statements that make a database of version 1 one of version 2.
pub const STATE_UPGRADE_1: &str = include_str!("../../sql/state-1-to-2.sql");
/// The statements that make a database of version 2 one of version 3.
pub const STATE_UPGRADE_2: &str = include_str!("../../sql/state-2-to-3.sql");
/// The statements that make a database of version 3 one of version 4.
pub const STATE_UPGRADE_3: &str = include_str!("../../sql/state-3-to-4.sql");
/// The namespace of `config` that holds the values a Treefile was applied
/// with.
pub const PROPERTIES: &str = "properties";
/// The namespace of `config` that holds what the tree itself is: the
/// platform it is for, how it verifies, and how much it keeps to reverse.
pub const TREE: &str = "tree";

/// Something a tree was told, as its `config` table has it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Setting {
    pub name: String,
    /// What the value is written as: for a property, `String`, `Int`,
    /// `Float`, `Boolean` or `unknown`.
    pub kind: String,
    pub value: String,
}
/// A file that was written when a tree was configured, as its `rendered`
/// table has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rendered {
    /// Where it is in the tree.
    pub path: TreePath,
    /// The package whose template wrote it.
    pub package: PackageName,
    /// The name of the template.
    pub name: String,
    /// The digest of what was written.
    pub digest: Digest,
}

/// One thing a tree's intent says, as its `intent` table has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IntentRow {
    /// `setting`, `repository`, `package` or `property`.
    pub kind: String,
    pub name: String,
    /// What a property's value is written as, and nothing for the rest.
    pub written: String,
    pub value: String,
}

/// A Treefile a tree's intent is from, as its `intent_layer` table has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IntentLayer {
    /// `exact`, for one the intent was made anew from, or `layer`, for one
    /// that was laid over it.
    pub mode: String,
    /// Where the Treefile was, as it was named.
    pub origin: String,
    /// When it was applied, as RFC 3339 says a time.
    pub applied: String,
    /// The Treefile as it was written.
    pub source: String,
    /// Whether it can be evaluated again from `source` and `files` alone.
    pub replayable: bool,
    /// The files it named and did not import, each where it was beside the
    /// Treefile and its text, in the order of where they were.
    pub files: Vec<(String, String)>,
}

/// A tree's intent as its database has it: what is said, each kind in its
/// order, and the Treefiles it is from, in the order they were applied.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecordedIntent {
    pub rows: Vec<IntentRow>,
    pub layers: Vec<IntentLayer>,
}

/// The statements that make the database's tables.
pub const STATE_SCHEMA: &str = include_str!("../../sql/state.sql");

/// What a package has at a path.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Dir,
    File,
    SymLink,
    /// A file that a template wrote when the tree was configured.
    Template,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Dir => "dir",
            Kind::File => "file",
            Kind::SymLink => "symlink",
            Kind::Template => "template",
        }
    }

    fn of(action: &Action) -> Option<(&TreePath, Kind)> {
        match action {
            Action::Dir(dir) => Some((&dir.path, Kind::Dir)),
            Action::File(file) => Some((&file.path, Kind::File)),
            Action::SymLink(link) => Some((&link.path, Kind::SymLink)),
            // The path a template writes is the package's from when it is
            // installed, written or not: so that no other package has it,
            // and whose it is is known.
            Action::Template(template) => Some((&template.path, Kind::Template)),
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
            Some(kind) => format!("{name} installs a {kind}"),
            None => format!("{name} installs files inside it"),
        };
        write!(
            f,
            "{}: {}, {}",
            self.path,
            has(&self.first),
            has(&self.second)
        )
    }
}

/// A tree's database.
#[derive(Debug)]
pub struct State {
    pub(super) conn: Connection,
    /// The version of the database's tables.
    version: i64,
}

pub(super) fn db(error: rusqlite::Error) -> Error {
    use rusqlite::ErrorCode::{DatabaseCorrupt, NotADatabase};
    match &error {
        rusqlite::Error::SqliteFailure(failure, _)
            if matches!(failure.code, DatabaseCorrupt | NotADatabase) =>
        {
            Error::InvalidTree(format!(
                "the tree database is corrupt or not a database: {error}"
            ))
        }
        _ => Error::Database(error.to_string()),
    }
}

pub(super) fn invalid(why: impl fmt::Display) -> Error {
    Error::InvalidTree(format!("tree database: {why}"))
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
            (Access::Writable, false) => return State::create(path, &[]),
        };
        let mut conn = Connection::open_with_flags(path, flags | OpenFlags::SQLITE_OPEN_NO_MUTEX)
            .map_err(db)?;
        // One of the version before is made this one where it may be
        // written. Where it is only read it is read as it is: whoever reads
        // a tree need not be who may change it.
        if access == Access::Writable {
            State::upgrade(&mut conn)?;
        }
        State::checked(conn)
    }

    /// Make a database of the version before one of this version. One that
    /// is no tree's, or of any other version, is left as it is, and is said
    /// when it is checked.
    fn upgrade(conn: &mut Connection) -> Result<()> {
        let pragma = |conn: &Connection, name: &str| -> Result<i64> {
            conn.pragma_query_value(None, name, |row| row.get(0))
                .map_err(db)
        };
        let before = [STATE_VERSION_1, STATE_VERSION_2, STATE_VERSION_3];
        if pragma(conn, "application_id")? != STATE_APPLICATION_ID
            || !before.contains(&pragma(conn, "user_version")?)
        {
            return Ok(());
        }
        let tx = conn.transaction().map_err(db)?;
        // looked at again, now that nobody else is writing: and made each
        // version after its own in turn
        if pragma(&tx, "user_version")? == STATE_VERSION_1 {
            tx.execute_batch(STATE_UPGRADE_1).map_err(db)?;
            tx.pragma_update(None, "user_version", STATE_VERSION_2)
                .map_err(db)?;
        }
        if pragma(&tx, "user_version")? == STATE_VERSION_2 {
            tx.execute_batch(STATE_UPGRADE_2).map_err(db)?;
            tx.pragma_update(None, "user_version", STATE_VERSION_3)
                .map_err(db)?;
        }
        if pragma(&tx, "user_version")? == STATE_VERSION_3 {
            tx.execute_batch(STATE_UPGRADE_3).map_err(db)?;
            tx.pragma_update(None, "user_version", STATE_VERSION)
                .map_err(db)?;
        }
        tx.commit().map_err(db)
    }

    /// Make the database at `path`, with `settings` in it from the start,
    /// each with its namespace: it is put in place whole, so that there is
    /// never one without them.
    ///
    /// # Errors
    ///
    /// [`Error::Io`] where it cannot be made.
    pub fn make(path: &Path, settings: &[(&str, Setting)]) -> Result<State> {
        State::create(path, settings)
    }

    fn create(path: &Path, settings: &[(&str, Setting)]) -> Result<State> {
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
            for (namespace, setting) in settings {
                tx.execute(
                    "INSERT INTO config (namespace, name, type, value) VALUES (?1, ?2, ?3, ?4)",
                    [*namespace, &setting.name, &setting.kind, &setting.value],
                )
                .map_err(db)?;
            }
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
            return Err(invalid("the file is not a tree database"));
        }
        let version = pragma("user_version")?;
        if !(STATE_VERSION_1..=STATE_VERSION).contains(&version) {
            return Err(Error::UnsupportedVersion(
                u64::try_from(version).unwrap_or(u64::MAX),
            ));
        }
        conn.pragma_update(None, "foreign_keys", true).map_err(db)?;
        for probe in [
            "SELECT id, publisher, name, version, header, manifest, requested, frozen, \
             installed_by FROM package LIMIT 0",
            "SELECT path, package, kind FROM object LIMIT 0",
            "SELECT id, policy, reverses, status FROM tx LIMIT 0",
            "SELECT publisher, name, address, shorthand, publish, priority, prune, enabled, \
             fetch_credential, publish_credential FROM repository LIMIT 0",
            "SELECT publisher, name, channel FROM repository_channel LIMIT 0",
            "SELECT publisher, snapshot FROM trust LIMIT 0",
            "SELECT tx, seq, kind, target, dependents FROM tx_job LIMIT 0",
            "SELECT tx, seq, change, package, requested, frozen, done FROM tx_operation LIMIT 0",
        ]
        .into_iter()
        .chain(
            (version >= STATE_VERSION_2)
                .then_some("SELECT namespace, name, type, value FROM config LIMIT 0"),
        )
        .chain(
            (version >= STATE_VERSION_3)
                .then_some(
                    [
                        "SELECT kind, seq, name, type, value FROM intent LIMIT 0",
                        "SELECT seq, mode, origin, applied, source, replayable FROM intent_layer LIMIT 0",
                    ],
                )
                .into_iter()
                .flatten(),
        )
        .chain(
            (version >= STATE_VERSION)
                .then_some([
                    "SELECT path, package, name, digest FROM rendered LIMIT 0",
                    "SELECT layer, path, text FROM intent_layer_file LIMIT 0",
                ])
                .into_iter()
                .flatten(),
        ) {
            conn.prepare(probe).map_err(|error| {
                invalid(format!(
                    "the tables do not match the expected schema: {error}"
                ))
            })?;
        }
        Ok(State { conn, version })
    }

    /// What the tree was told in `namespace`, in the order of the names. A
    /// database of the version before has none.
    pub fn config(&self, namespace: &str) -> Result<Vec<Setting>> {
        if self.version == STATE_VERSION_1 {
            return Ok(Vec::new());
        }
        let mut read = self
            .conn
            .prepare("SELECT name, type, value FROM config WHERE namespace = ?1 ORDER BY name")
            .map_err(db)?;
        let rows = read
            .query_map([namespace], |row| {
                Ok(Setting {
                    name: row.get(0)?,
                    kind: row.get(1)?,
                    value: row.get(2)?,
                })
            })
            .map_err(db)?;
        rows.collect::<rusqlite::Result<Vec<_>>>().map_err(db)
    }

    /// What was written when the tree was configured, in the order of the
    /// paths. A database of a version before has none.
    pub fn rendered(&self) -> Result<Vec<Rendered>> {
        if self.version < STATE_VERSION {
            return Ok(Vec::new());
        }
        let mut read = self
            .conn
            .prepare(
                "SELECT r.path, p.publisher, p.name, r.name, r.digest FROM rendered r \
                 JOIN package p ON p.id = r.package ORDER BY r.path",
            )
            .map_err(db)?;
        let rows = read
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                ))
            })
            .map_err(db)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(db)?;
        let mut all = Vec::new();
        for (path, publisher, package, name, digest) in rows {
            let bad = |why: String| invalid(format!("what was written at {path}: {why}"));
            all.push(Rendered {
                package: format!("{publisher}/{package}")
                    .parse()
                    .map_err(|e: Error| bad(e.to_string()))?,
                name,
                digest: digest
                    .parse()
                    .map_err(|e: opki::Error| bad(e.to_string()))?,
                path: path.parse().map_err(|e: Error| bad(e.to_string()))?,
            });
        }
        Ok(all)
    }

    /// Make what is recorded as written for a package be `written`, each a
    /// path, the name of its template and the digest of what was written:
    /// what was recorded for it and is not among them is gone.
    ///
    /// # Errors
    ///
    /// [`Error::NotInstalled`] where the package is not installed, and
    /// [`Error::InvalidTree`] where a path is one another package wrote.
    pub fn set_rendered(
        &mut self,
        package: &PackageName,
        written: &[(TreePath, String, Digest)],
    ) -> Result<()> {
        self.changeable()?;
        let tx = self.conn.transaction().map_err(db)?;
        let Some(id) = State::row_of(&tx, package)? else {
            return Err(Error::NotInstalled(package.to_string()));
        };
        tx.execute("DELETE FROM rendered WHERE package = ?1", [id])
            .map_err(db)?;
        for (path, name, digest) in written {
            let taken: Option<i64> = tx
                .query_row(
                    "SELECT package FROM rendered WHERE path = ?1",
                    [path.as_str()],
                    |row| row.get(0),
                )
                .optional()
                .map_err(db)?;
            if taken.is_some() {
                return Err(invalid(format!(
                    "{path} was written by another package's template"
                )));
            }
            tx.execute(
                "INSERT INTO rendered (path, package, name, digest) VALUES (?1, ?2, ?3, ?4)",
                params![path.as_str(), id, name, digest.to_string()],
            )
            .map_err(db)?;
        }
        tx.commit().map_err(db)
    }

    /// The tree's intent, if it has one: it has none where no Treefile it
    /// is from is recorded. A database of a version before has none.
    pub fn intent(&self) -> Result<Option<RecordedIntent>> {
        if self.version < STATE_VERSION_3 {
            return Ok(None);
        }
        let mut read = self
            .conn
            .prepare(
                "SELECT mode, origin, applied, source, replayable FROM intent_layer ORDER BY seq",
            )
            .map_err(db)?;
        let mut layers = read
            .query_map([], |row| {
                Ok(IntentLayer {
                    mode: row.get(0)?,
                    origin: row.get(1)?,
                    applied: row.get(2)?,
                    source: row.get(3)?,
                    replayable: row.get::<_, i64>(4)? != 0,
                    files: Vec::new(),
                })
            })
            .map_err(db)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(db)?;
        if layers.is_empty() {
            return Ok(None);
        }
        if self.version >= STATE_VERSION {
            let mut read = self
                .conn
                .prepare("SELECT layer, path, text FROM intent_layer_file ORDER BY layer, path")
                .map_err(db)?;
            let rows = read
                .query_map([], |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                    ))
                })
                .map_err(db)?;
            for row in rows {
                let (layer, path, text) = row.map_err(db)?;
                if let Some(layer) = usize::try_from(layer - 1)
                    .ok()
                    .and_then(|at| layers.get_mut(at))
                {
                    layer.files.push((path, text));
                }
            }
        }
        let mut read = self
            .conn
            .prepare("SELECT kind, name, type, value FROM intent ORDER BY kind, seq")
            .map_err(db)?;
        let rows = read
            .query_map([], |row| {
                Ok(IntentRow {
                    kind: row.get(0)?,
                    name: row.get(1)?,
                    written: row.get(2)?,
                    value: row.get(3)?,
                })
            })
            .map_err(db)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(db)?;
        Ok(Some(RecordedIntent { rows, layers }))
    }

    /// Make the tree's intent be `intent`, whole or not at all, in the
    /// place of the one it had: and with none, leave it with none.
    ///
    pub fn set_intent(&mut self, intent: Option<&RecordedIntent>) -> Result<()> {
        self.changeable()?;
        let tx = self.conn.transaction().map_err(db)?;
        tx.execute("DELETE FROM intent", []).map_err(db)?;
        tx.execute("DELETE FROM intent_layer", []).map_err(db)?;
        if let Some(intent) = intent {
            for (seq, row) in intent.rows.iter().enumerate() {
                tx.execute(
                    "INSERT INTO intent (kind, seq, name, type, value) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![row.kind, seq as i64, row.name, row.written, row.value],
                )
                .map_err(db)?;
            }
            for (seq, layer) in intent.layers.iter().enumerate() {
                tx.execute(
                    "INSERT INTO intent_layer (seq, mode, origin, applied, source, replayable) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        seq as i64 + 1,
                        layer.mode,
                        layer.origin,
                        layer.applied,
                        layer.source,
                        i64::from(layer.replayable)
                    ],
                )
                .map_err(db)?;
                for (path, text) in &layer.files {
                    tx.execute(
                        "INSERT INTO intent_layer_file (layer, path, text) VALUES (?1, ?2, ?3)",
                        params![seq as i64 + 1, path, text],
                    )
                    .map_err(db)?;
                }
            }
        }
        tx.commit().map_err(db)
    }

    /// Everything the tree was told, each with its namespace, in the order
    /// of the namespaces and then of the names.
    pub fn settings(&self) -> Result<Vec<(String, Setting)>> {
        if self.version == STATE_VERSION_1 {
            return Ok(Vec::new());
        }
        let mut read = self
            .conn
            .prepare("SELECT namespace, name, type, value FROM config ORDER BY namespace, name")
            .map_err(db)?;
        let rows = read
            .query_map([], |row| {
                Ok((
                    row.get(0)?,
                    Setting {
                        name: row.get(1)?,
                        kind: row.get(2)?,
                        value: row.get(3)?,
                    },
                ))
            })
            .map_err(db)?;
        rows.collect::<rusqlite::Result<Vec<_>>>().map_err(db)
    }

    /// Tell the tree `setting` in `namespace`, in place of what it had
    /// there of that name. The rest of the namespace is as it was.
    pub fn set(&mut self, namespace: &str, setting: &Setting) -> Result<()> {
        self.changeable()?;
        self.conn
            .execute(
                "INSERT INTO config (namespace, name, type, value) VALUES (?1, ?2, ?3, ?4) \
                 ON CONFLICT (namespace, name) DO UPDATE SET type = excluded.type, value = excluded.value",
                [namespace, &setting.name, &setting.kind, &setting.value],
            )
            .map_err(db)?;
        Ok(())
    }

    /// Take out what the tree was told in `namespace` by `name`: whether
    /// there was anything.
    pub fn unset(&mut self, namespace: &str, name: &str) -> Result<bool> {
        self.changeable()?;
        let gone = self
            .conn
            .execute(
                "DELETE FROM config WHERE namespace = ?1 AND name = ?2",
                [namespace, name],
            )
            .map_err(db)?;
        Ok(gone > 0)
    }

    /// A database of the version before has no `config` to write to, and
    /// is one only where it was opened to be read.
    fn changeable(&self) -> Result<()> {
        match self.version < STATE_VERSION {
            true => Err(invalid(
                "the database is of an older version, and was not opened to be changed",
            )),
            false => Ok(()),
        }
    }

    /// Make what the tree was told in `namespace` be `settings`, and
    /// nothing else: what it had there and is not among them is gone.
    pub fn set_config(&mut self, namespace: &str, settings: &[Setting]) -> Result<()> {
        self.changeable()?;
        let tx = self.conn.transaction().map_err(db)?;
        tx.execute("DELETE FROM config WHERE namespace = ?1", [namespace])
            .map_err(db)?;
        for setting in settings {
            tx.execute(
                "INSERT INTO config (namespace, name, type, value) VALUES (?1, ?2, ?3, ?4)",
                [namespace, &setting.name, &setting.kind, &setting.value],
            )
            .map_err(db)?;
        }
        tx.commit().map_err(db)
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
                return Err(bad("the header belongs to a different package".to_string()));
            }
            installed
                .push(Installed::new(header, frozen, requested).map_err(|e| bad(e.to_string()))?);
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
            return Err(bad(
                "the manifest belongs to a different package".to_string()
            ));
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

    fn row_of(tx: &Tx<'_>, name: &PackageName) -> Result<Option<i64>> {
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
        let tx = self.conn.transaction().map_err(db)?;
        State::record_in(&tx, manifest, requested, false, by)?;
        tx.commit().map_err(db)
    }

    fn record_in(
        tx: &Tx<'_>,
        manifest: &Manifest,
        requested: bool,
        frozen: bool,
        by: &TransactionId,
    ) -> Result<()> {
        let header = manifest.header();
        let name = header.package_name();
        let mut written: Vec<(String, String)> = Vec::new();
        let was = match State::row_of(tx, &name)? {
            Some(row) => {
                let frozen: bool = tx
                    .query_row(
                        "SELECT frozen FROM package WHERE id = ?1",
                        params![row],
                        |row| row.get(0),
                    )
                    .map_err(db)?;
                // What its templates wrote is recorded of the package, and
                // the record goes with the row: so it is read first, and what
                // the one that is recorded has a template for still is
                // recorded of it again. What was written is there until it is
                // written again, and is known to be the package's meanwhile.
                {
                    let mut read = tx
                        .prepare("SELECT path, digest FROM rendered WHERE package = ?1")
                        .map_err(db)?;
                    let rows = read
                        .query_map(params![row], |row| {
                            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                        })
                        .map_err(db)?;
                    for row in rows {
                        written.push(row.map_err(db)?);
                    }
                }
                tx.execute("DELETE FROM package WHERE id = ?1", params![row])
                    .map_err(db)?;
                frozen
            }
            None => false,
        };
        let frozen = frozen || was;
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
        for (path, digest) in written {
            let template = manifest.contents().find_map(|action| match action {
                Action::Template(template) if template.path.as_str() == path => Some(template),
                _ => None,
            });
            if let Some(template) = template {
                tx.execute(
                    "INSERT INTO rendered (path, package, name, digest) VALUES (?1, ?2, ?3, ?4)",
                    params![path, row, template.name, digest],
                )
                .map_err(db)?;
            }
        }
        Ok(())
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
        self.settled()?;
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
    /// - [`Error::NotInstalled`] if it is not installed: only what is
    ///   installed is frozen.
    /// - [`Error::UnfinishedTransaction`] while a transaction is open.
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

    /// Whether a package that is installed, apart from those of `apart`,
    /// has something at `path` or beneath it.
    pub fn needs(&self, path: &str, apart: &[PackageName]) -> Result<bool> {
        let mut statement = self
            .conn
            .prepare(
                "SELECT p.publisher, p.name FROM object o JOIN package p ON p.id = o.package \
                 WHERE o.path = ?1 OR (o.path >= ?2 AND o.path < ?3)",
            )
            .map_err(db)?;
        let rows = statement
            .query_map(
                params![path, format!("{path}/"), format!("{path}0")],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
            )
            .map_err(db)?;
        for row in rows {
            let (publisher, name) = row.map_err(db)?;
            if !apart.contains(&package_name(&publisher, &name)?) {
                return Ok(true);
            }
        }
        Ok(false)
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
                "SELECT DISTINCT p.publisher, p.name FROM object o \
                 JOIN package p ON p.id = o.package WHERE o.path >= ?1 AND o.path < ?2",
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
                if matches!(kind, Some(Kind::File | Kind::SymLink | Kind::Template)) {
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
        // And with what the templates of what is installed wrote. Most of
        // it is at a path its package has, which was looked at: but a tree
        // has templates of its own, and where one of those wrote is in no
        // package. What was written is a file, so nothing is with it at
        // its path, above it or beneath it.
        for was in self.rendered()? {
            if gone.contains(&was.package) {
                continue;
            }
            let written = was.path.as_str();
            for (name, has) in &coming {
                for (path, kind) in has {
                    let beneath = path.starts_with(&format!("{written}/"));
                    let above = written.starts_with(&format!("{path}/"))
                        && matches!(kind, Some(Kind::File | Kind::SymLink | Kind::Template));
                    if path == written || beneath || above {
                        clash(path, (name, *kind), (&was.package, Some(Kind::Template)));
                    }
                }
            }
        }
        Ok(clashes.into_iter().collect())
    }
}

/// How a transaction stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// It has operations that are not done, or was not closed.
    Open,
    /// Every operation was done.
    Done,
    /// It was closed as it stood.
    Abandoned,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Open => "open",
            Status::Done => "done",
            Status::Abandoned => "abandoned",
        }
    }
}

/// What an operation does to a package.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Install,
    Remove,
}

impl Change {
    pub fn as_str(self) -> &'static str {
        match self {
            Change::Install => "install",
            Change::Remove => "remove",
        }
    }
}

/// One thing a transaction does, to one package.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Operation {
    pub change: Change,
    pub package: Id,
    /// For a package that is installed, whether it is recorded as asked for.
    /// For one that is removed, whether it was.
    pub requested: bool,
    /// For a package that is installed, whether it is frozen once it is.
    /// For one that is removed, whether it was.
    pub frozen: bool,
    pub done: bool,
}

impl Operation {
    /// Installing `package`, recorded as asked for or not.
    pub fn install(package: Id, requested: bool) -> Operation {
        Operation {
            change: Change::Install,
            package,
            requested,
            frozen: false,
            done: false,
        }
    }

    /// Removing `package`. What it was, asked for and frozen, is filled in
    /// from what is installed when the transaction begins.
    pub fn remove(package: Id) -> Operation {
        Operation {
            change: Change::Remove,
            package,
            requested: false,
            frozen: false,
            done: false,
        }
    }
}

/// A transaction: what was asked for, and what is done to fulfil it. When it
/// began is in its id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transaction {
    pub id: TransactionId,
    pub jobs: Vec<Job>,
    pub policy: Policy,
    /// The transaction this one reverses, if it reverses one.
    pub reverses: Option<TransactionId>,
    pub status: Status,
    pub operations: Vec<Operation>,
}

impl State {
    /// The transaction that is open, if one is.
    pub fn unfinished(&self) -> Result<Option<TransactionId>> {
        let id: Option<String> = self
            .conn
            .query_row("SELECT id FROM tx WHERE status = 'open'", [], |row| {
                row.get(0)
            })
            .optional()
            .map_err(db)?;
        id.map(|id| id.parse().map_err(|e: Error| invalid(e)))
            .transpose()
    }

    /// That no transaction is open.
    pub(super) fn settled(&self) -> Result<()> {
        match self.unfinished()? {
            Some(id) => Err(Error::UnfinishedTransaction(id.to_string())),
            None => Ok(()),
        }
    }

    /// Begin a transaction: record what was asked for and every operation
    /// that will fulfil it, in order, none of them done. An operation that
    /// removes is given what the package is now, asked for and frozen.
    ///
    /// # Errors
    ///
    /// - [`Error::UnfinishedTransaction`] while another is open.
    /// - [`Error::NoSuchTransaction`] if the one it reverses is not there.
    /// - [`Error::NotInstalled`] for an operation that removes a package
    ///   which is not installed in that version.
    /// - [`Error::InvalidTransaction`] if the id is used already, or an
    ///   operation installs a package of a name that is installed and none
    ///   removes the one that is.
    pub fn begin(
        &mut self,
        id: &TransactionId,
        jobs: &[Job],
        policy: Policy,
        reverses: Option<&TransactionId>,
        operations: &[Operation],
    ) -> Result<()> {
        self.settled()?;
        let text = id.to_string();
        let tx = self.conn.transaction().map_err(db)?;
        let exists = |id: &str| -> Result<bool> {
            tx.query_row("SELECT 1 FROM tx WHERE id = ?1", params![id], |_| Ok(()))
                .optional()
                .map(|found| found.is_some())
                .map_err(db)
        };
        if exists(&text)? {
            return Err(Error::InvalidTransaction(
                text,
                "a transaction with this id already exists".to_string(),
            ));
        }
        // What is installed in place of another version says that it takes
        // that one out, so that the record has what there was before.
        for operation in operations {
            if operation.change != Change::Install {
                continue;
            }
            let name = &operation.package.name;
            let held: Option<String> = tx
                .query_row(
                    "SELECT version FROM package WHERE publisher = ?1 AND name = ?2",
                    params![name.publisher.as_str(), name.name.as_str()],
                    |row| row.get(0),
                )
                .optional()
                .map_err(db)?;
            let Some(held) = held else { continue };
            let removed = operations.iter().any(|other| {
                other.change == Change::Remove
                    && other.package.name == *name
                    && other.package.version.to_string() == held
            });
            if !removed {
                return Err(Error::InvalidTransaction(
                    text,
                    format!(
                        "it installs {} without removing {name}@{held}, which is installed",
                        operation.package
                    ),
                ));
            }
        }
        let reverses = reverses.map(ToString::to_string);
        if let Some(reversed) = &reverses
            && !exists(reversed)?
        {
            return Err(Error::NoSuchTransaction(reversed.clone()));
        }
        tx.execute(
            "INSERT INTO tx (id, policy, reverses, status) VALUES (?1, ?2, ?3, 'open')",
            params![text, policy.as_str(), reverses],
        )
        .map_err(db)?;
        for (seq, job) in jobs.iter().enumerate() {
            let (kind, target, dependents) = match job {
                Job::Install(requirement) => ("install", Some(requirement.to_json()?), false),
                Job::Remove { name, dependents } => (
                    "remove",
                    Some(name.to_string()),
                    *dependents == crate::solve::Dependents::Remove,
                ),
                Job::Update(name) => ("update", Some(name.to_string()), false),
                Job::Upgrade => ("upgrade", None, false),
            };
            tx.execute(
                "INSERT INTO tx_job (tx, seq, kind, target, dependents) \
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![text, seq as i64, kind, target, dependents],
            )
            .map_err(db)?;
        }
        for (seq, operation) in operations.iter().enumerate() {
            let (requested, frozen) = match operation.change {
                Change::Install => (operation.requested, operation.frozen),
                Change::Remove => {
                    let name = &operation.package.name;
                    tx.query_row(
                        "SELECT requested, frozen FROM package \
                         WHERE publisher = ?1 AND name = ?2 AND version = ?3",
                        params![
                            name.publisher.as_str(),
                            name.name.as_str(),
                            operation.package.version.to_string()
                        ],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )
                    .optional()
                    .map_err(db)?
                    .ok_or_else(|| Error::NotInstalled(operation.package.to_string()))?
                }
            };
            tx.execute(
                "INSERT INTO tx_operation (tx, seq, change, package, requested, frozen, done) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0)",
                params![
                    text,
                    seq as i64,
                    operation.change.as_str(),
                    operation.package.to_string(),
                    requested,
                    frozen
                ],
            )
            .map_err(db)?;
        }
        tx.commit().map_err(db)
    }

    /// The ids of the transactions and how each stands, oldest first.
    pub fn transactions(&self) -> Result<Vec<(TransactionId, Status)>> {
        let mut statement = self.conn.prepare("SELECT id, status FROM tx").map_err(db)?;
        let rows = statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(db)?;
        let mut all = Vec::new();
        for row in rows {
            let (id, status) = row.map_err(db)?;
            let id: TransactionId = id.parse().map_err(|e: Error| invalid(e))?;
            all.push((id, status_of(&status)?));
        }
        all.sort_by_key(|(id, _)| id.to_string());
        Ok(all)
    }

    /// A transaction, if there is one of the id.
    pub fn transaction(&self, id: &TransactionId) -> Result<Option<Transaction>> {
        let text = id.to_string();
        let bad = |why: String| invalid(format!("transaction {text}: {why}"));
        let row: Option<(String, Option<String>, String)> = self
            .conn
            .query_row(
                "SELECT policy, reverses, status FROM tx WHERE id = ?1",
                params![text],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .map_err(db)?;
        let Some((policy, reverses, status)) = row else {
            return Ok(None);
        };
        let policy = match policy.as_str() {
            "updated" => Policy::Updated,
            "installed" => Policy::Installed,
            other => return Err(bad(format!("unknown policy {other:?}"))),
        };
        let reverses = reverses
            .map(|id| id.parse().map_err(|e: Error| bad(e.to_string())))
            .transpose()?;

        let mut statement = self
            .conn
            .prepare("SELECT kind, target, dependents FROM tx_job WHERE tx = ?1 ORDER BY seq")
            .map_err(db)?;
        let rows = statement
            .query_map(params![text], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, bool>(2)?,
                ))
            })
            .map_err(db)?;
        let mut jobs = Vec::new();
        for row in rows {
            let (kind, target, dependents) = row.map_err(db)?;
            let target = target.unwrap_or_default();
            let name =
                || -> Result<PackageName> { target.parse().map_err(|e: Error| bad(e.to_string())) };
            jobs.push(match kind.as_str() {
                "install" => Job::Install(
                    Requirement::from_json(target.as_bytes()).map_err(|e| bad(e.to_string()))?,
                ),
                "remove" => Job::Remove {
                    name: name()?,
                    dependents: match dependents {
                        true => crate::solve::Dependents::Remove,
                        false => crate::solve::Dependents::Keep,
                    },
                },
                "update" => Job::Update(name()?),
                "upgrade" => Job::Upgrade,
                other => return Err(bad(format!("unknown job kind {other:?}"))),
            });
        }

        let mut statement = self
            .conn
            .prepare(
                "SELECT change, package, requested, frozen, done FROM tx_operation \
                 WHERE tx = ?1 ORDER BY seq",
            )
            .map_err(db)?;
        let rows = statement
            .query_map(params![text], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, bool>(2)?,
                    row.get::<_, bool>(3)?,
                    row.get::<_, bool>(4)?,
                ))
            })
            .map_err(db)?;
        let mut operations = Vec::new();
        for row in rows {
            let (change, package, requested, frozen, done) = row.map_err(db)?;
            operations.push(Operation {
                change: match change.as_str() {
                    "install" => Change::Install,
                    "remove" => Change::Remove,
                    other => return Err(bad(format!("unknown operation {other:?}"))),
                },
                package: package.parse().map_err(|e: Error| bad(e.to_string()))?,
                requested,
                frozen,
                done,
            });
        }
        Ok(Some(Transaction {
            id: *id,
            jobs,
            policy,
            reverses,
            status: status_of(&status)?,
            operations,
        }))
    }

    /// The transaction `id`, which has to be open.
    fn open_one(&self, id: &TransactionId) -> Result<Transaction> {
        let transaction = self
            .transaction(id)?
            .ok_or_else(|| Error::NoSuchTransaction(id.to_string()))?;
        match transaction.status {
            Status::Open => Ok(transaction),
            closed => Err(Error::InvalidTransaction(
                id.to_string(),
                format!("it is {}, not open", closed.as_str()),
            )),
        }
    }

    /// Say that the first operation of an open transaction that is not done
    /// is done, which is the operation `index`, and make what is installed
    /// say so too, in one write.
    ///
    /// Installing records `manifest`, which is the manifest of the
    /// operation's package. Removing takes the package out, unless another
    /// version was recorded in its place by an operation before this one.
    ///
    /// # Errors
    ///
    /// - [`Error::NoSuchTransaction`] if there is none of the id.
    /// - [`Error::InvalidTransaction`] if it is not open, the operation is
    ///   not the first that is not done, or the manifest is not there or
    ///   not that of the operation's package.
    pub fn complete(
        &mut self,
        id: &TransactionId,
        index: usize,
        manifest: Option<&Manifest>,
    ) -> Result<()> {
        let transaction = self.open_one(id)?;
        let wrong = |why: String| Error::InvalidTransaction(id.to_string(), why);
        let next = transaction.operations.iter().position(|op| !op.done);
        if next != Some(index) {
            return Err(wrong(match next {
                Some(next) => format!(
                    "operation {index} is not the next one to complete: operation {next} is"
                ),
                None => format!(
                    "every operation is already done, so operation {index} cannot be completed"
                ),
            }));
        }
        let operation = &transaction.operations[index];
        let tx = self.conn.transaction().map_err(db)?;
        match operation.change {
            Change::Install => {
                let manifest = manifest
                    .filter(|manifest| {
                        manifest.header().id().ok().as_ref() == Some(&operation.package)
                    })
                    .ok_or_else(|| {
                        wrong(format!(
                            "operation {index} installs {} and requires that package's manifest",
                            operation.package
                        ))
                    })?;
                State::record_in(&tx, manifest, operation.requested, operation.frozen, id)?;
            }
            Change::Remove => {
                let name = &operation.package.name;
                tx.execute(
                    "DELETE FROM package WHERE publisher = ?1 AND name = ?2 AND version = ?3",
                    params![
                        name.publisher.as_str(),
                        name.name.as_str(),
                        operation.package.version.to_string()
                    ],
                )
                .map_err(db)?;
            }
        }
        tx.execute(
            "UPDATE tx_operation SET done = 1 WHERE tx = ?1 AND seq = ?2",
            params![id.to_string(), index as i64],
        )
        .map_err(db)?;
        tx.commit().map_err(db)
    }

    fn close(&mut self, id: &TransactionId, status: Status) -> Result<()> {
        self.conn
            .execute(
                "UPDATE tx SET status = ?1 WHERE id = ?2",
                params![status.as_str(), id.to_string()],
            )
            .map_err(db)?;
        Ok(())
    }

    /// Close an open transaction whose operations are all done.
    ///
    /// # Errors
    ///
    /// [`Error::NoSuchTransaction`], and [`Error::InvalidTransaction`] if it
    /// is not open or has an operation that is not done.
    pub fn finish(&mut self, id: &TransactionId) -> Result<()> {
        let transaction = self.open_one(id)?;
        if let Some(index) = transaction.operations.iter().position(|op| !op.done) {
            return Err(Error::InvalidTransaction(
                id.to_string(),
                format!("operation {index} is not done"),
            ));
        }
        self.close(id, Status::Done)
    }

    /// Close an open transaction as it stands, and leave what is installed
    /// as it is.
    ///
    /// # Errors
    ///
    /// [`Error::NoSuchTransaction`], and [`Error::InvalidTransaction`] if it
    /// is not open.
    pub fn abandon(&mut self, id: &TransactionId) -> Result<()> {
        self.open_one(id)?;
        self.close(id, Status::Abandoned)
    }
}

fn status_of(text: &str) -> Result<Status> {
    match text {
        "open" => Ok(Status::Open),
        "done" => Ok(Status::Done),
        "abandoned" => Ok(Status::Abandoned),
        other => Err(invalid(format!("unknown transaction status {other:?}"))),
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
        "template" => Ok(Kind::Template),
        other => Err(invalid(format!("unknown path kind {other:?}"))),
    }
}

impl std::fmt::Display for Status {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::fmt::Display for Change {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}
