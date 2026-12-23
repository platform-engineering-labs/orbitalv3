//! Where a repository is kept.
//!
//! A store holds objects under keys: paths from the repository's root, with
//! `/` between their parts.
//!
//! Most objects are written once and never again: an archive has its
//! version and build time in its name, and the marker is empty. Those are
//! read and written plainly. Metadata is the one object that changes, and
//! for it a store says which version it has, as a [`Tag`], so that metadata
//! that has not changed is not fetched again, and so that it is written only
//! if it is as it was read. That is what lets two publishers change a
//! repository without a lock that both must hold.

use super::key::{ObjectKey, Prefix};
use crate::{Result, error::io_at};
use opki::Digest;
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Read, Seek, Write},
    path::{Path, PathBuf},
    sync::Mutex,
    time::SystemTime,
};

/// Which version of an object a store has. Two tags of one object are equal
/// only if its contents are the same.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Tag(pub String);

impl std::fmt::Display for Tag {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// What reading an object that changes gave.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Got {
    /// There is no object under the key.
    Missing,
    /// The object is the version that is known, and was not read.
    Unchanged,
    /// The object was read, and this is its version, where the store says
    /// one. Without one, there is no telling it from the next version: it
    /// is read each time, and is not written on a condition.
    Found(Option<Tag>),
}

/// What writing an object on a condition did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wrote {
    /// The condition held, and the object was written.
    Written,
    /// The condition did not hold, and nothing was written.
    Conflict,
}

/// The size of an object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    /// There is no object under the key.
    Missing,
    /// The object is there, and is this many bytes: which may be none.
    Known(u64),
    /// The object is there, and the store does not say how big it is.
    Unknown,
}

/// The condition an object that changes is written on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum When {
    /// Only if there is no object under the key.
    Absent,
    /// Only if the object under the key is this version.
    Is(Tag),
}

/// An object as a listing has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Object {
    pub key: ObjectKey,
    pub size: u64,
    /// When it was last written.
    pub modified: SystemTime,
}

/// A store that is read.
pub trait Source {
    /// Write the object under `key` to `to`. Returns whether there is one.
    fn read(&self, key: &ObjectKey, to: &mut dyn Write) -> Result<bool>;

    /// Write the object under `key` to `to`, and say which version it is.
    /// With `known`, an object that is that version is not read. This is for
    /// an object that changes: metadata. An archive is read with
    /// [`Source::read`], which does no more than stream it.
    fn read_versioned(
        &self,
        key: &ObjectKey,
        known: Option<&Tag>,
        to: &mut dyn Write,
    ) -> Result<Got>;

    /// Whether there is an object under `key`, and its size.
    fn size(&self, key: &ObjectKey) -> Result<Size>;
}

/// A store that is read and written.
pub trait Store: Source {
    /// Write the file at `from` under `key`, whatever is there.
    fn write(&self, key: &ObjectKey, from: &Path) -> Result<()>;

    /// Write the file at `from` under `key` if `when` holds, and say
    /// whether it did. This is for an object that changes: metadata. The
    /// version it then is is not said: whoever wants it reads it.
    fn write_if(&self, key: &ObjectKey, from: &Path, when: &When) -> Result<Wrote>;

    /// Delete the object under `key`. One that is not there is no error.
    fn delete(&self, key: &ObjectKey) -> Result<()>;

    /// The objects whose keys start with `prefix`, in the order of their
    /// keys.
    fn list(&self, prefix: &Prefix) -> Result<Vec<Object>>;
}

impl<S: Source + ?Sized> Source for &S {
    fn read(&self, key: &ObjectKey, to: &mut dyn Write) -> Result<bool> {
        (**self).read(key, to)
    }

    fn read_versioned(
        &self,
        key: &ObjectKey,
        known: Option<&Tag>,
        to: &mut dyn Write,
    ) -> Result<Got> {
        (**self).read_versioned(key, known, to)
    }

    fn size(&self, key: &ObjectKey) -> Result<Size> {
        (**self).size(key)
    }
}

impl<S: Store + ?Sized> Store for &S {
    fn write(&self, key: &ObjectKey, from: &Path) -> Result<()> {
        (**self).write(key, from)
    }

    fn write_if(&self, key: &ObjectKey, from: &Path, when: &When) -> Result<Wrote> {
        (**self).write_if(key, from, when)
    }

    fn delete(&self, key: &ObjectKey) -> Result<()> {
        (**self).delete(key)
    }

    fn list(&self, prefix: &Prefix) -> Result<Vec<Object>> {
        (**self).list(prefix)
    }
}

impl<S: Source + ?Sized> Source for Box<S> {
    fn read(&self, key: &ObjectKey, to: &mut dyn Write) -> Result<bool> {
        (**self).read(key, to)
    }

    fn read_versioned(
        &self,
        key: &ObjectKey,
        known: Option<&Tag>,
        to: &mut dyn Write,
    ) -> Result<Got> {
        (**self).read_versioned(key, known, to)
    }

    fn size(&self, key: &ObjectKey) -> Result<Size> {
        (**self).size(key)
    }
}

impl<S: Store + ?Sized> Store for Box<S> {
    fn write(&self, key: &ObjectKey, from: &Path) -> Result<()> {
        (**self).write(key, from)
    }

    fn write_if(&self, key: &ObjectKey, from: &Path, when: &When) -> Result<Wrote> {
        (**self).write_if(key, from, when)
    }

    fn delete(&self, key: &ObjectKey) -> Result<()> {
        (**self).delete(key)
    }

    fn list(&self, prefix: &Prefix) -> Result<Vec<Object>> {
        (**self).list(prefix)
    }
}

impl<S: Source + ?Sized> Source for std::rc::Rc<S> {
    fn read(&self, key: &ObjectKey, to: &mut dyn Write) -> Result<bool> {
        (**self).read(key, to)
    }

    fn read_versioned(
        &self,
        key: &ObjectKey,
        known: Option<&Tag>,
        to: &mut dyn Write,
    ) -> Result<Got> {
        (**self).read_versioned(key, known, to)
    }

    fn size(&self, key: &ObjectKey) -> Result<Size> {
        (**self).size(key)
    }
}

impl<S: Store + ?Sized> Store for std::rc::Rc<S> {
    fn write(&self, key: &ObjectKey, from: &Path) -> Result<()> {
        (**self).write(key, from)
    }

    fn write_if(&self, key: &ObjectKey, from: &Path, when: &When) -> Result<Wrote> {
        (**self).write_if(key, from, when)
    }

    fn delete(&self, key: &ObjectKey) -> Result<()> {
        (**self).delete(key)
    }

    fn list(&self, prefix: &Prefix) -> Result<Vec<Object>> {
        (**self).list(prefix)
    }
}

impl<S: Source + ?Sized> Source for std::sync::Arc<S> {
    fn read(&self, key: &ObjectKey, to: &mut dyn Write) -> Result<bool> {
        (**self).read(key, to)
    }

    fn read_versioned(
        &self,
        key: &ObjectKey,
        known: Option<&Tag>,
        to: &mut dyn Write,
    ) -> Result<Got> {
        (**self).read_versioned(key, known, to)
    }

    fn size(&self, key: &ObjectKey) -> Result<Size> {
        (**self).size(key)
    }
}

impl<S: Store + ?Sized> Store for std::sync::Arc<S> {
    fn write(&self, key: &ObjectKey, from: &Path) -> Result<()> {
        (**self).write(key, from)
    }

    fn write_if(&self, key: &ObjectKey, from: &Path, when: &When) -> Result<Wrote> {
        (**self).write_if(key, from, when)
    }

    fn delete(&self, key: &ObjectKey) -> Result<()> {
        (**self).delete(key)
    }

    fn list(&self, prefix: &Prefix) -> Result<Vec<Object>> {
        (**self).list(prefix)
    }
}

/// The name of the file a directory's writers lock. It is never an object.
const LOCK: &str = ".lock";

/// A repository in a directory.
///
/// The version of an object that changes is the digest of its contents, and
/// it is written while a lock on its directory is held, so that the
/// condition it is written on holds when it is written. Reading takes no
/// lock: an object is put in place whole, by renaming it.
#[derive(Clone, Debug)]
pub struct FsStore {
    root: PathBuf,
}

impl FsStore {
    /// A store in the directory `root`, which need not be there yet.
    pub fn new(root: impl Into<PathBuf>) -> FsStore {
        FsStore { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn path(&self, key: &ObjectKey) -> PathBuf {
        self.root.join(key.as_str())
    }

    /// The version of the file at `path`, if there is one.
    fn tag(path: &Path) -> Result<Option<Tag>> {
        match File::open(path) {
            Ok(file) => Ok(Some(tag_of(file).map_err(io_at(path))?)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(io_at(path)(error)),
        }
    }
}

fn tag_of(file: impl Read) -> io::Result<Tag> {
    let digest = Digest::from_reader(file).map_err(|error| io::Error::other(error.to_string()))?;
    Ok(Tag(digest.to_string()))
}

impl FsStore {
    /// Put a copy of the file at `from` at `path`, whole or not at all, and
    /// return the copy, at its start.
    fn place(from: &Path, path: &Path, dir: &Path) -> Result<File> {
        let mut source = File::open(from).map_err(io_at(from))?;
        let mut staged = tempfile::NamedTempFile::new_in(dir).map_err(io_at(dir))?;
        io::copy(&mut source, &mut staged).map_err(io_at(path))?;
        staged.as_file().sync_all().map_err(io_at(path))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(staged.path(), fs::Permissions::from_mode(0o644))
                .map_err(io_at(path))?;
        }
        let mut placed = staged
            .persist(path)
            .map_err(|error| io_at(path)(error.error))?;
        placed.rewind().map_err(io_at(path))?;
        Ok(placed)
    }
}

impl Source for FsStore {
    fn read(&self, key: &ObjectKey, to: &mut dyn Write) -> Result<bool> {
        let path = self.path(key);
        match File::open(&path) {
            Ok(mut file) => {
                io::copy(&mut file, to).map_err(io_at(&path))?;
                Ok(true)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(io_at(&path)(error)),
        }
    }

    fn read_versioned(
        &self,
        key: &ObjectKey,
        known: Option<&Tag>,
        to: &mut dyn Write,
    ) -> Result<Got> {
        let path = self.path(key);
        let mut file = match File::open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Got::Missing),
            Err(error) => return Err(io_at(&path)(error)),
        };
        // The file that was opened is read twice, whatever is put under its
        // name meanwhile.
        let tag = tag_of(&mut file).map_err(io_at(&path))?;
        if known == Some(&tag) {
            return Ok(Got::Unchanged);
        }
        file.rewind().map_err(io_at(&path))?;
        io::copy(&mut file, to).map_err(io_at(&path))?;
        Ok(Got::Found(Some(tag)))
    }

    fn size(&self, key: &ObjectKey) -> Result<Size> {
        let path = self.path(key);
        match fs::metadata(&path) {
            Ok(found) if found.is_file() => Ok(Size::Known(found.len())),
            Ok(_) => Ok(Size::Missing),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Size::Missing),
            Err(error) => Err(io_at(&path)(error)),
        }
    }
}

impl Store for FsStore {
    fn write(&self, key: &ObjectKey, from: &Path) -> Result<()> {
        let path = self.path(key);
        let dir = path.parent().unwrap_or(&self.root);
        fs::create_dir_all(dir).map_err(io_at(dir))?;
        FsStore::place(from, &path, dir)?;
        Ok(())
    }

    fn write_if(&self, key: &ObjectKey, from: &Path, when: &When) -> Result<Wrote> {
        let path = self.path(key);
        let dir = path.parent().unwrap_or(&self.root);
        fs::create_dir_all(dir).map_err(io_at(dir))?;

        // Held until this returns: the lock is what makes the check and the
        // write one step.
        let at = dir.join(LOCK);
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&at)
            .map_err(io_at(&at))?;
        lock.lock().map_err(io_at(&at))?;
        let holds = match when {
            When::Absent => path.symlink_metadata().is_err(),
            When::Is(tag) => FsStore::tag(&path)?.as_ref() == Some(tag),
        };
        if !holds {
            return Ok(Wrote::Conflict);
        }

        FsStore::place(from, &path, dir)?;
        Ok(Wrote::Written)
    }

    fn delete(&self, key: &ObjectKey) -> Result<()> {
        let path = self.path(key);
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(io_at(&path)(error)),
        }
    }

    fn list(&self, prefix: &Prefix) -> Result<Vec<Object>> {
        fn walk(dir: &Path, key: &str, found: &mut Vec<Object>) -> Result<()> {
            let entries = match fs::read_dir(dir) {
                Ok(entries) => entries,
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
                Err(error) => return Err(io_at(dir)(error)),
            };
            for entry in entries {
                let entry = entry.map_err(io_at(dir))?;
                let path = entry.path();
                let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                    continue;
                };
                let key = match key.is_empty() {
                    true => name.clone(),
                    false => format!("{key}/{name}"),
                };
                let kind = entry.file_type().map_err(io_at(&path))?;
                if kind.is_dir() {
                    walk(&path, &key, found)?;
                } else if kind.is_file() && name != LOCK {
                    let about = entry.metadata().map_err(io_at(&path))?;
                    // what is in the directory under a name that is no key
                    // is no object of the store
                    let Ok(key) = ObjectKey::new(key) else {
                        continue;
                    };
                    found.push(Object {
                        key,
                        size: about.len(),
                        modified: about.modified().map_err(io_at(&path))?,
                    });
                }
            }
            Ok(())
        }
        let mut found = Vec::new();
        // only the directory the prefix is in is walked, and not the whole
        // of the store
        let within = prefix.as_str().rsplit_once('/').map_or("", |(dir, _)| dir);
        walk(&self.root.join(within), within, &mut found)?;
        found.retain(|object| object.key.starts_with(prefix.as_str()));
        found.sort_by(|a, b| a.key.cmp(&b.key));
        Ok(found)
    }
}

/// A repository in memory, for tests and for trying things out. An object's
/// version is a count of the writes the store has had.
#[derive(Debug, Default)]
pub struct MemoryStore {
    objects: Mutex<Objects>,
}

#[derive(Debug, Default)]
struct Objects {
    writes: u64,
    held: BTreeMap<ObjectKey, (Vec<u8>, u64, SystemTime)>,
}

impl MemoryStore {
    pub fn new() -> MemoryStore {
        MemoryStore::default()
    }

    /// Set when the object under `key` was last written, if there is one.
    pub fn set_modified(&self, key: &ObjectKey, modified: SystemTime) {
        if let Some(object) = self.objects.lock().unwrap().held.get_mut(key) {
            object.2 = modified;
        }
    }
}

impl Source for MemoryStore {
    fn read(&self, key: &ObjectKey, to: &mut dyn Write) -> Result<bool> {
        let objects = self.objects.lock().unwrap();
        match objects.held.get(key) {
            Some((bytes, _, _)) => {
                to.write_all(bytes)?;
                Ok(true)
            }
            None => Ok(false),
        }
    }

    fn read_versioned(
        &self,
        key: &ObjectKey,
        known: Option<&Tag>,
        to: &mut dyn Write,
    ) -> Result<Got> {
        let objects = self.objects.lock().unwrap();
        let Some((bytes, version, _)) = objects.held.get(key) else {
            return Ok(Got::Missing);
        };
        let tag = Tag(version.to_string());
        if known == Some(&tag) {
            return Ok(Got::Unchanged);
        }
        to.write_all(bytes)?;
        Ok(Got::Found(Some(tag)))
    }

    fn size(&self, key: &ObjectKey) -> Result<Size> {
        let objects = self.objects.lock().unwrap();
        Ok(match objects.held.get(key) {
            Some((bytes, _, _)) => Size::Known(bytes.len() as u64),
            None => Size::Missing,
        })
    }
}

impl MemoryStore {
    fn store(objects: &mut Objects, key: &ObjectKey, bytes: Vec<u8>) -> Tag {
        objects.writes += 1;
        let version = objects.writes;
        objects
            .held
            .insert(key.clone(), (bytes, version, SystemTime::now()));
        Tag(version.to_string())
    }
}

impl Store for MemoryStore {
    fn write(&self, key: &ObjectKey, from: &Path) -> Result<()> {
        let bytes = fs::read(from).map_err(io_at(from))?;
        MemoryStore::store(&mut self.objects.lock().unwrap(), key, bytes);
        Ok(())
    }

    fn write_if(&self, key: &ObjectKey, from: &Path, when: &When) -> Result<Wrote> {
        let bytes = fs::read(from).map_err(io_at(from))?;
        let mut objects = self.objects.lock().unwrap();
        let held = objects
            .held
            .get(key)
            .map(|(_, version, _)| version.to_string());
        let holds = match when {
            When::Absent => held.is_none(),
            When::Is(tag) => held.as_ref() == Some(&tag.0),
        };
        if !holds {
            return Ok(Wrote::Conflict);
        }
        MemoryStore::store(&mut objects, key, bytes);
        Ok(Wrote::Written)
    }

    fn delete(&self, key: &ObjectKey) -> Result<()> {
        self.objects.lock().unwrap().held.remove(key);
        Ok(())
    }

    fn list(&self, prefix: &Prefix) -> Result<Vec<Object>> {
        let objects = self.objects.lock().unwrap();
        Ok(objects
            .held
            .iter()
            .filter(|(key, _)| key.starts_with(prefix.as_str()))
            .map(|(key, (bytes, _, modified))| Object {
                key: key.clone(),
                size: bytes.len() as u64,
                modified: *modified,
            })
            .collect())
    }
}
