//! The registry of a user's trees, and which of them is current.
//!
//! The registry is the user's: a database of names and paths in the user's
//! directory for orbital, with a symlink beside it, `current`, that points at
//! the tree that commands act on. The symlink is the one record of which tree
//! is current.

use crate::{Error, Name, Result, error::io_at};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

/// What says a SQLite database is a registry of trees.
pub const REGISTRY_APPLICATION_ID: i64 = 1_330_795_602;
/// The version of the registry's table that this implementation reads and
/// writes.
pub const REGISTRY_VERSION: i64 = 1;
/// The statements that make the registry's table.
pub const REGISTRY_SCHEMA: &str = include_str!("../../sql/trees.sql");
/// The name of the registry, in the user's directory.
pub const REGISTRY_FILE: &str = "trees.db";
/// The name of the symlink to the current tree, in the user's directory.
pub const CURRENT: &str = "current";
/// The directory in a tree that is the tree's own.
pub const DATA_DIR: &str = ".ops";

/// The user's directory for orbital: `orbital` under `XDG_CONFIG_HOME`, or
/// under `.config` in the user's home where that is not set.
///
/// # Errors
///
/// [`Error::NoTree`] if neither `XDG_CONFIG_HOME` nor `HOME` says where.
pub fn user_dir() -> Result<PathBuf> {
    let set = |name: &str| env::var_os(name).filter(|value| !value.is_empty());
    let config = match set("XDG_CONFIG_HOME") {
        Some(config) => PathBuf::from(config),
        None => PathBuf::from(set("HOME").ok_or_else(|| {
            Error::NoTree(
                "cannot locate the tree registry: neither XDG_CONFIG_HOME nor HOME is set".into(),
            )
        })?)
        .join(".config"),
    };
    Ok(config.join("orbital"))
}

/// Whether a directory is a tree: it has a tree's database,
/// `.ops/state.db`. That is a SQLite file that says it is one, in its first
/// bytes, which are all that is read.
pub fn is_tree(path: &Path) -> bool {
    use std::io::Read;
    let mut start = [0u8; 72];
    let read = fs::File::open(path.join(DATA_DIR).join(super::open::STATE_FILE))
        .and_then(|mut file| file.read_exact(&mut start));
    // SQLite's own header, with the application's id in it
    read.is_ok()
        && start.starts_with(b"SQLite format 3\0")
        && i64::from(u32::from_be_bytes([
            start[68], start[69], start[70], start[71],
        ])) == super::state::STATE_APPLICATION_ID
}

/// The tree a program is run from, if it is in one: its file, with symlinks
/// followed, is `<root>/bin/<name>`, and `<root>` is a tree.
pub fn tree_of(executable: &Path) -> Option<PathBuf> {
    let real = fs::canonicalize(executable).ok()?;
    let bin = real.parent()?;
    let root = bin.parent()?;
    (bin.file_name()? == "bin" && is_tree(root)).then(|| root.to_path_buf())
}

/// A tree that the registry has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Registered {
    pub name: Name,
    pub path: PathBuf,
}

/// A tree as the registry lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub tree: Registered,
    /// Whether it is the current tree.
    pub current: bool,
    /// Whether there is no tree at its path any more.
    pub missing: bool,
}

/// The registry of a user's trees.
#[derive(Debug)]
pub struct Registry {
    dir: PathBuf,
    conn: Connection,
}

fn db(error: rusqlite::Error) -> Error {
    use rusqlite::ErrorCode::{DatabaseCorrupt, NotADatabase};
    match &error {
        rusqlite::Error::SqliteFailure(failure, _)
            if matches!(failure.code, DatabaseCorrupt | NotADatabase) =>
        {
            Error::InvalidTree(format!(
                "the tree registry is corrupt or not a database: {error}"
            ))
        }
        _ => Error::Database(error.to_string()),
    }
}

/// A path as the registry keeps it: the one path of the directory, from the
/// root and with symlinks followed, so that a tree is registered once
/// however its path is written. A path where nothing is, is kept from the
/// root as it is written.
fn kept(path: &Path) -> Result<PathBuf> {
    match fs::canonicalize(path) {
        Ok(real) => Ok(real),
        Err(_) => std::path::absolute(path).map_err(io_at(path)),
    }
}

impl Registry {
    /// Open the registry in the user's directory `dir`, if there is one.
    pub fn open(dir: &Path) -> Result<Option<Registry>> {
        let file = dir.join(REGISTRY_FILE);
        if !file.is_file() {
            return Ok(None);
        }
        let conn = Connection::open_with_flags(
            &file,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(db)?;
        let pragma = |name: &str| -> Result<i64> {
            conn.pragma_query_value(None, name, |row| row.get(0))
                .map_err(db)
        };
        if pragma("application_id")? != REGISTRY_APPLICATION_ID {
            return Err(Error::InvalidTree(format!(
                "{} is not a tree registry",
                file.display()
            )));
        }
        let version = pragma("user_version")?;
        if version != REGISTRY_VERSION {
            return Err(Error::UnsupportedVersion(
                u64::try_from(version).unwrap_or(u64::MAX),
            ));
        }
        conn.prepare("SELECT name, path FROM tree LIMIT 0")
            .map_err(|error| {
                Error::InvalidTree(format!(
                    "the tree registry does not have the expected schema: {error}"
                ))
            })?;
        Ok(Some(Registry {
            dir: dir.to_path_buf(),
            conn,
        }))
    }

    /// Open the registry in `dir`, making an empty one if there is none. The
    /// directory is made too, for its user alone: it also holds the user's
    /// keys.
    pub fn open_or_create(dir: &Path) -> Result<Registry> {
        if let Some(registry) = Registry::open(dir)? {
            return Ok(registry);
        }
        fs::create_dir_all(dir).map_err(io_at(dir))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).map_err(io_at(dir))?;
        }
        let file = dir.join(REGISTRY_FILE);
        // made under another name and put in place whole, so that a registry
        // is never found half made
        let staged = tempfile::NamedTempFile::new_in(dir).map_err(io_at(dir))?;
        {
            let mut conn = Connection::open(staged.path()).map_err(db)?;
            conn.pragma_update(None, "journal_mode", "DELETE")
                .map_err(db)?;
            let tx = conn.transaction().map_err(db)?;
            tx.pragma_update(None, "application_id", REGISTRY_APPLICATION_ID)
                .map_err(db)?;
            tx.pragma_update(None, "user_version", REGISTRY_VERSION)
                .map_err(db)?;
            tx.execute_batch(REGISTRY_SCHEMA).map_err(db)?;
            tx.commit().map_err(db)?;
        }
        staged
            .persist_noclobber(&file)
            .map(|_| ())
            .or_else(|error| match error.error.kind() {
                // another run made it meanwhile, and that one is used
                io::ErrorKind::AlreadyExists => Ok(()),
                _ => Err(io_at(&file)(error.error)),
            })?;
        Registry::open(dir)?.ok_or_else(|| io_at(&file)(io::ErrorKind::NotFound.into()))
    }

    /// Open the registry for a program that is run. Where there is none and
    /// the program is run from a tree, one is made with that tree in it,
    /// named `default`, as the current tree: `executable` is the program's
    /// own file, and is looked at for this and for nothing else.
    ///
    /// # Errors
    ///
    /// [`Error::NoTree`] if there is no registry and the program is not run
    /// from a tree: no tree is made without being asked.
    pub fn open_or_adopt(dir: &Path, executable: Option<&Path>) -> Result<Registry> {
        if let Some(registry) = Registry::open(dir)? {
            return Ok(registry);
        }
        let Some(root) = executable.and_then(tree_of) else {
            return Err(Error::NoTree("no trees are registered".to_string()));
        };
        let mut registry = Registry::open_or_create(dir)?;
        let name: Name = "default".parse()?;
        // another run may have adopted it meanwhile
        match registry.add(&name, &root) {
            Ok(()) | Err(Error::TreeExists(_)) => {}
            Err(error) => return Err(error),
        }
        if registry.current()?.is_none() {
            registry.switch(&name)?;
        }
        Ok(registry)
    }

    /// The user's directory that the registry is in.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Register the tree at `path` under `name`. It is not made current.
    ///
    /// # Errors
    ///
    /// - [`Error::InvalidTree`] if there is no tree at the path.
    /// - [`Error::TreeExists`] if the name is taken, or the path is
    ///   registered already.
    pub fn add(&mut self, name: &Name, path: &Path) -> Result<()> {
        let path = kept(path)?;
        if !is_tree(&path) {
            return Err(Error::InvalidTree(format!(
                "no tree found at {}",
                path.display()
            )));
        }
        let text = path_text(&path)?;
        let tx = self.conn.transaction().map_err(db)?;
        let taken: Option<String> = tx
            .query_row(
                "SELECT name FROM tree WHERE name = ?1 OR path = ?2",
                params![name.as_str(), text],
                |row| row.get(0),
            )
            .optional()
            .map_err(db)?;
        if let Some(taken) = taken {
            return Err(Error::TreeExists(match taken == name.as_str() {
                true => format!("a tree named {name} is already registered"),
                false => format!("{} is already registered as {taken}", path.display()),
            }));
        }
        tx.execute(
            "INSERT INTO tree (name, path) VALUES (?1, ?2)",
            params![name.as_str(), text],
        )
        .map_err(db)?;
        tx.commit().map_err(db)
    }

    /// Whether the tree of a name may be forgotten: the current tree may
    /// not while it is the only one the registry has, so that there is a
    /// current tree for as long as there was one.
    ///
    /// # Errors
    ///
    /// [`Error::NoSuchTree`] if the registry has no tree of the name, and
    /// [`Error::InvalidRequest`] for the current tree where there is no
    /// other.
    pub fn may_forget(&self, name: &Name) -> Result<()> {
        let tree = self.get(name)?;
        if self.current()?.as_ref() != Some(&tree) {
            return Ok(());
        }
        let trees: u32 = self
            .conn
            .query_row("SELECT count(*) FROM tree", [], |row| row.get(0))
            .map_err(db)?;
        match trees {
            1 => Err(Error::InvalidRequest(
                name.to_string(),
                "it is the current tree and the only one registered, so no other tree can become current",
            )),
            _ => Ok(()),
        }
    }

    /// Take a tree out of the registry, and leave its files. Where it is
    /// the current tree, the first of the rest, in the order of their
    /// names, that is at its path is made current, and where none is, no
    /// tree is current afterwards.
    ///
    /// # Errors
    ///
    /// As [`Registry::may_forget`]: the current tree is not forgotten while
    /// it is the only one.
    pub fn forget(&mut self, name: &Name) -> Result<Registered> {
        self.may_forget(name)?;
        let tree = self.get(name)?;
        let was_current = self.current()?.as_ref() == Some(&tree);
        self.conn
            .execute("DELETE FROM tree WHERE name = ?1", params![name.as_str()])
            .map_err(db)?;
        if was_current {
            let next = self.list()?.into_iter().find(|listed| !listed.missing);
            match next {
                Some(next) => self.switch(&next.tree.name)?,
                None => {
                    let link = self.dir.join(CURRENT);
                    fs::remove_file(&link).map_err(io_at(&link))?;
                }
            }
        }
        Ok(tree)
    }

    /// The tree of a name.
    ///
    /// # Errors
    ///
    /// [`Error::NoSuchTree`] if the registry has none.
    pub fn get(&self, name: &Name) -> Result<Registered> {
        let path: Option<String> = self
            .conn
            .query_row(
                "SELECT path FROM tree WHERE name = ?1",
                params![name.as_str()],
                |row| row.get(0),
            )
            .optional()
            .map_err(db)?;
        match path {
            Some(path) => Ok(Registered {
                name: name.clone(),
                path: PathBuf::from(path),
            }),
            None => Err(Error::NoSuchTree(name.to_string())),
        }
    }

    /// The tree at a path, if the registry has it.
    pub fn find(&self, path: &Path) -> Result<Option<Registered>> {
        let path = kept(path)?;
        let name: Option<String> = self
            .conn
            .query_row(
                "SELECT name FROM tree WHERE path = ?1",
                params![path_text(&path)?],
                |row| row.get(0),
            )
            .optional()
            .map_err(db)?;
        match name {
            Some(name) => Ok(Some(Registered {
                name: registered_name(&name)?,
                path,
            })),
            None => Ok(None),
        }
    }

    /// The current tree: the one the `current` symlink points at. `None` if
    /// there is no symlink.
    ///
    /// # Errors
    ///
    /// [`Error::NoSuchTree`] if the symlink points where the registry has no
    /// tree: there are no trees that are in no registry.
    pub fn current(&self) -> Result<Option<Registered>> {
        let link = self.dir.join(CURRENT);
        let target = match fs::read_link(&link) {
            Ok(target) => target,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(io_at(&link)(error)),
        };
        match self.find(&target)? {
            Some(tree) => Ok(Some(tree)),
            None => Err(Error::NoSuchTree(format!(
                "at {} (the target of {})",
                target.display(),
                link.display()
            ))),
        }
    }

    /// Make the tree of a name the current one. The symlink is put in place
    /// whole.
    ///
    /// # Errors
    ///
    /// - [`Error::NoSuchTree`] if the registry has no tree of the name.
    /// - [`Error::InvalidTree`] if the tree is gone from its path.
    pub fn switch(&mut self, name: &Name) -> Result<()> {
        let tree = self.get(name)?;
        if !is_tree(&tree.path) {
            return Err(gone(&tree));
        }
        let link = self.dir.join(CURRENT);
        let staged = self.dir.join(format!(".{CURRENT}.{}", std::process::id()));
        let _ = fs::remove_file(&staged);
        #[cfg(unix)]
        std::os::unix::fs::symlink(&tree.path, &staged).map_err(io_at(&staged))?;
        #[cfg(not(unix))]
        return Err(Error::InvalidTree(
            "setting the current tree is not supported on this system".to_string(),
        ));
        #[cfg(unix)]
        fs::rename(&staged, &link).map_err(io_at(&link))
    }

    /// Every tree, in the order of the names.
    pub fn list(&self) -> Result<Vec<Listed>> {
        // a symlink that points at no registered tree marks none as current
        let current = self.current().ok().flatten();
        let mut statement = self
            .conn
            .prepare("SELECT name, path FROM tree ORDER BY name")
            .map_err(db)?;
        let rows = statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(db)?;
        let mut listed = Vec::new();
        for row in rows {
            let (name, path) = row.map_err(db)?;
            let tree = Registered {
                name: registered_name(&name)?,
                path: PathBuf::from(path),
            };
            listed.push(Listed {
                current: current.as_ref() == Some(&tree),
                missing: !is_tree(&tree.path),
                tree,
            });
        }
        Ok(listed)
    }

    /// The tree a command acts on: the one that is named, by its name or by
    /// its path, or the current tree when none is.
    ///
    /// # Errors
    ///
    /// - [`Error::NoTree`] if none is named and none is current.
    /// - [`Error::NoSuchTree`] if the one that is named is not in the
    ///   registry: a tree is not acted on because it is there.
    /// - [`Error::InvalidTree`] if the tree is gone from its path.
    pub fn resolve(&self, named: Option<&str>) -> Result<Registered> {
        let tree = match named {
            None => self
                .current()?
                .ok_or_else(|| Error::NoTree("no current tree is set".to_string()))?,
            // what has a `/` in it is a path, and anything else a name
            Some(text) if text.contains('/') => self.find(Path::new(text))?.ok_or_else(|| {
                Error::NoSuchTree(format!("at {text} (register it with `tree add`)"))
            })?,
            Some(text) => {
                let name: Name = text
                    .parse()
                    .map_err(|_| Error::NoSuchTree(text.to_string()))?;
                self.get(&name)?
            }
        };
        match is_tree(&tree.path) {
            true => Ok(tree),
            false => Err(gone(&tree)),
        }
    }
}

fn gone(tree: &Registered) -> Error {
    Error::InvalidTree(format!(
        "{} is registered at {}, but no tree exists there: remove it with `tree forget` or \
         register its new location with `tree add`",
        tree.name,
        tree.path.display()
    ))
}

fn path_text(path: &Path) -> Result<&str> {
    path.to_str()
        .ok_or_else(|| Error::InvalidTree(format!("path {} is not valid UTF-8", path.display())))
}

fn registered_name(text: &str) -> Result<Name> {
    text.parse().map_err(|error| {
        Error::InvalidTree(format!(
            "the tree registry has an invalid tree name {text:?}: {error}"
        ))
    })
}
