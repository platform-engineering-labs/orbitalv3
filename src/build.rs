//! Building an archive: from a directory, from actions given one by one, or
//! from what an Opkgfile declares.

use crate::{
    Action, Dir, Error, File, Header, Manifest, Mode, Owner, Result, SymLink, Target, Template,
    TreePath, archive, error::io_at,
};
use opki::Digest;
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

/// What a package is to be, as its author states it: the header, and the
/// actions the author wants to say something about. The rest come from the
/// directory the package is built from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spec {
    pub header: Header,
    pub actions: Vec<Declared>,
}

/// An action as an author states it. What is left out is filled in when the
/// package is built: an owner or a group from the [`Defaults`], a mode from
/// the directory the package is built from. A template's mode, left out, is
/// `0644`: it has nothing in that directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Declared {
    Dir {
        path: TreePath,
        owner: Option<Owner>,
        group: Option<Owner>,
        mode: Option<Mode>,
    },
    File {
        path: TreePath,
        owner: Option<Owner>,
        group: Option<Owner>,
        mode: Option<Mode>,
    },
    SymLink {
        path: TreePath,
        owner: Option<Owner>,
        group: Option<Owner>,
        target: Target,
    },
    Template {
        path: TreePath,
        owner: Option<Owner>,
        group: Option<Owner>,
        mode: Option<Mode>,
        name: String,
        source: TreePath,
    },
}

impl Declared {
    pub fn path(&self) -> &TreePath {
        match self {
            Declared::Dir { path, .. }
            | Declared::File { path, .. }
            | Declared::SymLink { path, .. }
            | Declared::Template { path, .. } => path,
        }
    }
}

/// Who owns what a package installs, where nothing says otherwise.
///
/// A package does not take these from whoever builds it: the builder's own
/// user name means nothing where the package is installed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Defaults {
    pub owner: Owner,
    pub group: Owner,
}

impl Default for Defaults {
    /// Owner `root`, group `root`.
    fn default() -> Defaults {
        let root: Owner = "root".parse().expect("root is a valid owner");
        Defaults {
            owner: root.clone(),
            group: root,
        }
    }
}

/// Where a file's contents come from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Contents {
    /// A regular file, read when the archive is written.
    Path(PathBuf),
    Bytes(Vec<u8>),
}

#[derive(Clone, Debug)]
enum Entry {
    Dir {
        owner: Owner,
        group: Owner,
        mode: Mode,
    },
    File {
        owner: Owner,
        group: Owner,
        mode: Mode,
        contents: Contents,
    },
    SymLink {
        owner: Owner,
        group: Owner,
        target: Target,
    },
    Template {
        owner: Owner,
        group: Owner,
        mode: Mode,
        name: String,
        source: TreePath,
    },
}

/// Collects what a package contains and writes its archive.
///
/// The archive is unsigned. [`archive::Archive::sign`] signs it.
#[derive(Clone, Debug)]
pub struct Builder {
    header: Header,
    entries: BTreeMap<TreePath, Entry>,
    level: i32,
    jobs: Option<usize>,
    scratch: Option<PathBuf>,
}

/// What becomes of what is found under the root a package is built from and
/// is not declared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Undeclared {
    /// It goes into the package, as it is found.
    Include,
    /// It is left out: only what is declared goes in.
    Leave,
}

impl Builder {
    pub fn new(header: Header) -> Builder {
        Builder {
            header,
            entries: BTreeMap::new(),
            level: archive::DEFAULT_LEVEL,
            jobs: None,
            scratch: None,
        }
    }

    /// A builder for what `spec` declares and what is found under `root`.
    ///
    /// Everything under `root` goes into the package. What `spec` declares
    /// overrides what is found at the same path, and may name a directory or a
    /// symlink that is not under `root` at all. A declared file must be there:
    /// that is where its contents come from. Nothing may be where a declared
    /// template is written to: that is for configuring a tree to write. Its
    /// source is a file of the package, declared or found.
    ///
    /// With [`Undeclared::Leave`], only what `spec` declares goes in.
    pub fn from_spec(
        spec: Spec,
        root: &Path,
        defaults: &Defaults,
        undeclared: Undeclared,
    ) -> Result<Builder> {
        let mut builder = Builder::new(spec.header);
        for declared in spec.actions {
            let place = root.join(declared.path().as_str());
            let found = fs::symlink_metadata(&place).ok();
            match declared {
                Declared::Dir {
                    path,
                    owner,
                    group,
                    mode,
                } => {
                    let mode = mode
                        .or_else(|| {
                            found
                                .filter(fs::Metadata::is_dir)
                                .map(|meta| mode_of(&meta))
                        })
                        .unwrap_or(Mode::new(0o755).expect("a valid mode"));
                    builder.dir(
                        path,
                        owner.unwrap_or_else(|| defaults.owner.clone()),
                        group.unwrap_or_else(|| defaults.group.clone()),
                        mode,
                    )?;
                }
                Declared::File {
                    path,
                    owner,
                    group,
                    mode,
                } => {
                    let Some(found) = found.filter(fs::Metadata::is_file) else {
                        return Err(Error::InvalidSource(format!(
                            "the file {path} is declared, but {} does not exist or is not a regular file",
                            place.display()
                        )));
                    };
                    builder.file(
                        path,
                        owner.unwrap_or_else(|| defaults.owner.clone()),
                        group.unwrap_or_else(|| defaults.group.clone()),
                        mode.unwrap_or_else(|| mode_of(&found)),
                        Contents::Path(place),
                    )?;
                }
                Declared::SymLink {
                    path,
                    owner,
                    group,
                    target,
                } => builder.symlink(
                    path,
                    owner.unwrap_or_else(|| defaults.owner.clone()),
                    group.unwrap_or_else(|| defaults.group.clone()),
                    target,
                )?,
                Declared::Template {
                    path,
                    owner,
                    group,
                    mode,
                    name,
                    source,
                } => {
                    if found.is_some() {
                        return Err(written_to(&name, &path, &place));
                    }
                    builder.template(
                        path,
                        owner.unwrap_or_else(|| defaults.owner.clone()),
                        group.unwrap_or_else(|| defaults.group.clone()),
                        mode.unwrap_or(Mode::new(0o644).expect("a valid mode")),
                        name,
                        source,
                    )?;
                }
            }
        }
        if undeclared == Undeclared::Include {
            builder.add_tree(root, defaults)?;
        }
        Ok(builder)
    }

    /// The compression level to write with, from 1 to
    /// [`archive::MAX_LEVEL`], which is 19 and what a higher one is taken
    /// for. It changes how large the archive is and how long building takes,
    /// and nothing about who can read it.
    pub fn level(&mut self, level: i32) -> &mut Builder {
        self.level = level.clamp(1, archive::MAX_LEVEL);
        self
    }

    /// How many files to compress at once. It changes how long building
    /// takes and how much memory it uses, and nothing about the archive: the
    /// same files give the same archive, whatever this is.
    ///
    /// Each takes the memory of one compressor, which grows with the level:
    /// about 85 MB at level 19, which archives are written with by default.
    /// Without this, up to four at once.
    pub fn jobs(&mut self, jobs: usize) -> &mut Builder {
        self.jobs = Some(jobs.max(1));
        self
    }

    /// The directory to keep the payload in while the archive is written. It
    /// is as large as the archive. Without this, the system's temporary
    /// directory.
    pub fn scratch(&mut self, dir: impl Into<PathBuf>) -> &mut Builder {
        self.scratch = Some(dir.into());
        self
    }

    /// Whether something is already to go at `path`.
    pub fn contains(&self, path: &TreePath) -> bool {
        self.entries.contains_key(path)
    }

    /// Add a directory.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidManifest`] if something is already to go at `path`. So
    /// too for [`Builder::file`], [`Builder::symlink`] and
    /// [`Builder::template`].
    pub fn dir(&mut self, path: TreePath, owner: Owner, group: Owner, mode: Mode) -> Result<()> {
        self.add(path, Entry::Dir { owner, group, mode })
    }

    /// Add a file.
    pub fn file(
        &mut self,
        path: TreePath,
        owner: Owner,
        group: Owner,
        mode: Mode,
        contents: Contents,
    ) -> Result<()> {
        self.add(
            path,
            Entry::File {
                owner,
                group,
                mode,
                contents,
            },
        )
    }

    /// Add a symlink.
    pub fn symlink(
        &mut self,
        path: TreePath,
        owner: Owner,
        group: Owner,
        target: Target,
    ) -> Result<()> {
        self.add(
            path,
            Entry::SymLink {
                owner,
                group,
                target,
            },
        )
    }

    /// Add a template: a file written at `path` when a tree is configured,
    /// from the file of this package at `source`. It is called `name`.
    ///
    /// That `source` is a file of the package is checked when the archive is
    /// written: the file may be added after.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidAction`] if `name` may not be a template's.
    pub fn template(
        &mut self,
        path: TreePath,
        owner: Owner,
        group: Owner,
        mode: Mode,
        name: String,
        source: TreePath,
    ) -> Result<()> {
        Template::check_name(&name)?;
        self.add(
            path,
            Entry::Template {
                owner,
                group,
                mode,
                name,
                source,
            },
        )
    }

    fn add(&mut self, path: TreePath, entry: Entry) -> Result<()> {
        if self.entries.contains_key(&path) {
            return Err(Error::InvalidManifest(format!(
                "the path {path} is specified more than once"
            )));
        }
        self.entries.insert(path, entry);
        Ok(())
    }

    /// Add every directory, file and symlink under `root` that nothing has
    /// been added for yet.
    ///
    /// Each gets the permission bits it has under `root`, without the
    /// set-user-id, set-group-id and sticky bits: those come only from an
    /// action that states them. Symlinks are added as symlinks and not
    /// followed.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidSource`] if `root` is not a directory, or holds
    /// something that is none of the three, such as a socket or a device, or
    /// has something where a template that was added is written to.
    pub fn add_tree(&mut self, root: &Path, defaults: &Defaults) -> Result<()> {
        if !fs::metadata(root).is_ok_and(|meta| meta.is_dir()) {
            return Err(Error::InvalidSource(format!(
                "{} is not a directory",
                root.display()
            )));
        }
        self.walk(root, "", defaults)
    }

    fn walk(&mut self, dir: &Path, prefix: &str, defaults: &Defaults) -> Result<()> {
        let mut names = Vec::new();
        for entry in fs::read_dir(dir).map_err(io_at(dir))? {
            let name = entry.map_err(io_at(dir))?.file_name();
            let Some(name) = name.to_str() else {
                return Err(Error::InvalidSource(format!(
                    "the name of {} is not valid UTF-8",
                    dir.join(&name).display()
                )));
            };
            names.push(name.to_string());
        }
        names.sort();
        for name in names {
            let place = dir.join(&name);
            let path: TreePath = format!("{prefix}{name}").parse()?;
            let found = fs::symlink_metadata(&place).map_err(io_at(&place))?;
            let kind = found.file_type();
            let (owner, group) = (defaults.owner.clone(), defaults.group.clone());
            let declared = self.contains(&path);
            if let Some(Entry::Template { name, .. }) = self.entries.get(&path) {
                return Err(written_to(name, &path, &place));
            }
            if kind.is_dir() {
                if !declared {
                    self.dir(path.clone(), owner, group, mode_of(&found))?;
                }
                self.walk(&place, &format!("{path}/"), defaults)?;
            } else if declared {
                // what was added for the path stands
            } else if kind.is_file() {
                self.file(path, owner, group, mode_of(&found), Contents::Path(place))?;
            } else if kind.is_symlink() {
                let target = fs::read_link(&place).map_err(io_at(&place))?;
                let Some(target) = target.to_str() else {
                    return Err(Error::InvalidSource(format!(
                        "the target of the symlink {} is not valid UTF-8",
                        place.display()
                    )));
                };
                self.symlink(path, owner, group, target.parse()?)?;
            } else {
                return Err(Error::InvalidSource(format!(
                    "{} is not a directory, regular file or symlink",
                    place.display()
                )));
            }
        }
        Ok(())
    }

    /// Whether an archive can be made of this, by what is known before any
    /// file is read: the header keeps its rules, nothing is beneath what is
    /// not a directory, and a template is a file of the package and has a
    /// name no other has. The manifest checks the rest when it is made.
    fn check(&self) -> Result<()> {
        self.header.validate()?;
        for path in self.entries.keys() {
            let above = path.ancestors().find(|above| {
                above
                    .parse::<TreePath>()
                    .ok()
                    .and_then(|above| self.entries.get(&above))
                    .is_some_and(|entry| !matches!(entry, Entry::Dir { .. }))
            });
            if let Some(parent) = above {
                return Err(Error::InvalidManifest(format!(
                    "{path} is inside {parent}, which is not a directory"
                )));
            }
        }
        let mut names = HashSet::new();
        for entry in self.entries.values() {
            let Entry::Template { name, source, .. } = entry else {
                continue;
            };
            if !matches!(self.entries.get(source), Some(Entry::File { .. })) {
                return Err(Error::InvalidManifest(format!(
                    "the template {name} has the source {source}, which is not a file of the package"
                )));
            }
            if !names.insert(name.as_str()) {
                return Err(Error::InvalidManifest(format!(
                    "more than one template with the name {name}"
                )));
            }
        }
        Ok(())
    }

    /// Write the archive to `out`. Returns the manifest written.
    pub fn write(self, out: &mut dyn Write) -> Result<Manifest> {
        // said before anything is compressed
        self.check()?;
        let jobs = self.jobs.unwrap_or_else(default_jobs);
        // in path order, which is the order the payload is in
        let sources: Vec<&Contents> = self
            .entries
            .values()
            .filter_map(|entry| match entry {
                Entry::File { contents, .. } => Some(contents),
                _ => None,
            })
            .collect();
        let (mut scratch, packed) = pack_all(&sources, self.level, jobs, self.scratch.as_deref())?;

        let mut actions = Vec::with_capacity(self.entries.len());
        let mut offset = 0u64;
        let mut files = packed.iter();
        for (path, entry) in self.entries {
            actions.push(match entry {
                Entry::Dir { owner, group, mode } => Action::Dir(Dir {
                    path,
                    owner,
                    group,
                    mode,
                }),
                Entry::SymLink {
                    owner,
                    group,
                    target,
                } => Action::SymLink(SymLink {
                    path,
                    owner,
                    group,
                    target,
                }),
                Entry::Template {
                    owner,
                    group,
                    mode,
                    name,
                    source,
                } => Action::Template(Template {
                    path,
                    owner,
                    group,
                    mode,
                    name,
                    source,
                }),
                Entry::File {
                    owner, group, mode, ..
                } => {
                    let packed = files.next().expect("every file was compressed");
                    let file = File {
                        path,
                        owner,
                        group,
                        mode,
                        digest: packed.digest,
                        offset,
                        csize: packed.csize,
                        size: packed.size,
                    };
                    offset += packed.csize;
                    Action::File(file)
                }
            });
        }
        let manifest = Manifest::new(self.header, actions)?;
        let mut payload = Payload {
            scratch: &mut scratch,
            files: packed.iter(),
            current: None,
        };
        archive::write(out, &manifest, &mut payload, self.level)?;
        Ok(manifest)
    }

    /// Write the archive into the directory `dir`, under the name
    /// [`archive::file_name`] gives it. Returns the manifest and the path.
    ///
    /// The file appears under its name only once it is whole.
    pub fn write_into(self, dir: &Path) -> Result<(Manifest, PathBuf)> {
        // said before anything is made in the directory
        self.check()?;
        let path = dir.join(archive::file_name(&self.header));
        let mut staged = tempfile::NamedTempFile::new_in(dir).map_err(io_at(dir))?;
        let manifest = self.write(staged.as_file_mut())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            staged
                .as_file()
                .set_permissions(fs::Permissions::from_mode(0o644))?;
        }
        staged.as_file().sync_all().map_err(io_at(staged.path()))?;
        staged
            .persist(&path)
            .map_err(|err| io_at(&path)(err.error))?;
        // the name is kept only once the directory is written too
        #[cfg(unix)]
        fs::File::open(dir)
            .and_then(|dir| dir.sync_all())
            .map_err(io_at(dir))?;
        Ok((manifest, path))
    }
}

/// What is said where something is found at the path a template is written
/// to.
fn written_to(name: &str, path: &TreePath, place: &Path) -> Error {
    Error::InvalidSource(format!(
        "the template {name} is written to {path} when a tree is configured, but {} exists",
        place.display()
    ))
}

/// The permission bits of something found on disk, without the set-user-id,
/// set-group-id and sticky bits.
fn mode_of(found: &fs::Metadata) -> Mode {
    #[cfg(unix)]
    let bits = {
        use std::os::unix::fs::PermissionsExt;
        (found.permissions().mode() & 0o777) as u16
    };
    #[cfg(not(unix))]
    let bits = match (found.is_dir(), found.permissions().readonly()) {
        (true, _) => 0o755,
        (false, true) => 0o444,
        (false, false) => 0o644,
    };
    Mode::new(bits).expect("nine permission bits are a valid mode")
}

/// How many files are compressed at once unless the builder is told.
fn default_jobs() -> usize {
    std::thread::available_parallelism().map_or(1, |cores| cores.get().min(4))
}

/// A file's contents once they are compressed: what they were, and where they
/// wait to be written to the archive.
struct Packed {
    digest: Digest,
    /// How many bytes the file has.
    size: u64,
    /// Which scratch file holds the compressed contents, from where, and how
    /// many bytes they take.
    scratch: usize,
    start: u64,
    csize: u64,
}

/// Compress the contents of every file, `jobs` at once. Returns the scratch
/// files that hold them, and where each file's are, in the order given.
///
/// Each file is compressed on its own and by one thread, exactly as it would
/// be alone, so what is written does not depend on `jobs` or on which thread
/// took which file. Each thread appends to a scratch file of its own.
fn pack_all(
    sources: &[&Contents],
    level: i32,
    jobs: usize,
    dir: Option<&Path>,
) -> Result<(Vec<fs::File>, Vec<Packed>)> {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let jobs = jobs.clamp(1, sources.len().max(1));
    let mut scratch = Vec::with_capacity(jobs);
    for _ in 0..jobs {
        scratch.push(match dir {
            Some(dir) => tempfile::tempfile_in(dir).map_err(io_at(dir))?,
            None => tempfile::tempfile().map_err(io_at(&std::env::temp_dir()))?,
        });
    }

    // Files are taken in order. Once one fails, none after it is started, and
    // every one before it has been: the failure reported is the first in path
    // order, as it would be one file at a time.
    let next = AtomicUsize::new(0);
    let failed = AtomicUsize::new(usize::MAX);
    let work = |worker: usize, scratch: &mut fs::File| {
        let mut done = Vec::new();
        loop {
            let index = next.fetch_add(1, Ordering::SeqCst);
            if index >= sources.len() || index > failed.load(Ordering::SeqCst) {
                return done;
            }
            let outcome =
                pack_one(sources[index], scratch, level).map(|(digest, size, start, csize)| {
                    Packed {
                        digest,
                        size,
                        scratch: worker,
                        start,
                        csize,
                    }
                });
            if outcome.is_err() {
                failed.fetch_min(index, Ordering::SeqCst);
            }
            done.push((index, outcome));
        }
    };

    let done: Vec<(usize, Result<Packed>)> = if jobs == 1 {
        work(0, &mut scratch[0])
    } else {
        std::thread::scope(|scope| {
            let workers: Vec<_> = scratch
                .iter_mut()
                .enumerate()
                .map(|(worker, scratch)| {
                    let work = &work;
                    scope.spawn(move || work(worker, scratch))
                })
                .collect();
            workers
                .into_iter()
                .flat_map(|worker| {
                    worker
                        .join()
                        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
                })
                .collect()
        })
    };

    let mut packed: Vec<Option<Result<Packed>>> = sources.iter().map(|_| None).collect();
    for (index, outcome) in done {
        packed[index] = Some(outcome);
    }
    let packed = packed
        .into_iter()
        // one that was not started comes after one that failed
        .map_while(|outcome| outcome)
        .collect::<Result<Vec<Packed>>>()?;
    Ok((scratch, packed))
}

/// Compress the contents of one file onto the end of `scratch`. Returns their
/// digest, how many bytes the file has, and where in `scratch` its compressed
/// contents start and how many bytes they take.
fn pack_one(
    contents: &Contents,
    scratch: &mut fs::File,
    level: i32,
) -> Result<(Digest, u64, u64, u64)> {
    let start = scratch.stream_position()?;
    let (digest, size) = match contents {
        Contents::Bytes(bytes) => pack(&bytes[..], scratch, level)?,
        Contents::Path(source) => {
            let file = fs::File::open(source).map_err(io_at(source))?;
            if !file.metadata().map_err(io_at(source))?.is_file() {
                return Err(Error::InvalidSource(format!(
                    "{} is not a regular file",
                    source.display()
                )));
            }
            pack(file, scratch, level).map_err(|err| match err {
                Error::Io(err) => io_at(source)(err),
                other => other,
            })?
        }
    };
    // an empty file takes nothing in the payload
    if size == 0 {
        scratch.set_len(start)?;
        scratch.seek(SeekFrom::Start(start))?;
    }
    let end = scratch.stream_position()?;
    Ok((digest, size, start, end - start))
}

/// The payload: the compressed contents of each file in turn, read from the
/// scratch file that holds them.
struct Payload<'a> {
    scratch: &'a mut [fs::File],
    files: std::slice::Iter<'a, Packed>,
    /// The scratch file being read, and how many bytes of the file are left.
    current: Option<(usize, u64)>,
}

impl Read for Payload<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        loop {
            match &mut self.current {
                Some((scratch, left)) if *left > 0 => {
                    let most = buffer
                        .len()
                        .min(usize::try_from(*left).unwrap_or(usize::MAX));
                    let count = self.scratch[*scratch].read(&mut buffer[..most])?;
                    if count == 0 && most > 0 {
                        return Err(io::ErrorKind::UnexpectedEof.into());
                    }
                    *left -= count as u64;
                    return Ok(count);
                }
                _ => {
                    let Some(file) = self.files.next() else {
                        return Ok(0);
                    };
                    self.scratch[file.scratch].seek(SeekFrom::Start(file.start))?;
                    self.current = Some((file.scratch, file.csize));
                }
            }
        }
    }
}

/// Compress all of `source` onto the end of `payload`. Returns the digest of
/// what was read and how many bytes it was.
fn pack(source: impl Read, payload: &mut fs::File, level: i32) -> Result<(Digest, u64)> {
    let mut encoder = archive::encoder(payload, level)?;
    let mut copy = Copy {
        source,
        encoder: &mut encoder,
        count: 0,
    };
    let digest = Digest::from_reader(&mut copy)?;
    let count = copy.count;
    encoder.finish()?;
    Ok((digest, count))
}

/// Reads a file's contents, compressing each piece as it passes.
struct Copy<'a, S, W: Write> {
    source: S,
    encoder: &'a mut W,
    count: u64,
}

impl<S: Read, W: Write> Read for Copy<'_, S, W> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.source.read(buffer)?;
        self.encoder.write_all(&buffer[..count])?;
        self.count += count as u64;
        Ok(count)
    }
}
