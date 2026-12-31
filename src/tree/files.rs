//! Putting a package's directories, files and symlinks in a tree, and taking
//! them out.
//!
//! A file is written beside where it goes and put in place whole, so that a
//! program that is running is never half written over. Before anything is
//! written, what is in the way is found, and so is a user or a group that the
//! machine does not have.

use crate::{Action, Error, File, Manifest, Os, Result, archive::Archive, error::io_at};
use std::{
    collections::BTreeSet,
    ffi::CString,
    fs,
    io::{self, Read, Seek, Write},
    os::unix::fs::{PermissionsExt, lchown, symlink},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

/// The mode of a directory that a package has something in and no package
/// lists.
pub(super) const UNLISTED_DIR: u32 = 0o755;

/// Where the contents of a package's files come from.
pub trait Contents {
    /// Write the contents of `file` to `out`.
    fn write(&mut self, file: &File, out: &mut dyn Write) -> Result<()>;
}

/// An archive gives its files, each checked against its digest as it is
/// written.
impl<R: Read + Seek> Contents for Archive<R> {
    fn write(&mut self, file: &File, out: &mut dyn Write) -> Result<()> {
        self.read_file(&file.path, out)
    }
}

/// Which users and groups a machine has.
pub trait Owners {
    /// The id of the user `name`, if there is one.
    fn user(&self, name: &str) -> Result<Option<u32>>;
    /// The id of the group `name`, if there is one.
    fn group(&self, name: &str) -> Result<Option<u32>>;
}

/// The users and groups of the machine this is run on.
#[derive(Clone, Copy, Debug, Default)]
pub struct MachineOwners;

impl Owners for MachineOwners {
    fn user(&self, name: &str) -> Result<Option<u32>> {
        let Ok(name) = CString::new(name) else {
            return Ok(None);
        };
        let mut buffer = vec![0 as libc::c_char; 1 << 14];
        loop {
            // SAFETY: every pointer is to something that is alive for the
            // call, the buffer's length is the one given, and the entry is
            // read only if the call says it filled one in.
            unsafe {
                let mut entry: libc::passwd = std::mem::zeroed();
                let mut found: *mut libc::passwd = std::ptr::null_mut();
                let failed = libc::getpwnam_r(
                    name.as_ptr(),
                    &mut entry,
                    buffer.as_mut_ptr(),
                    buffer.len(),
                    &mut found,
                );
                match failed {
                    0 if found.is_null() => return Ok(None),
                    0 => return Ok(Some(entry.pw_uid)),
                    libc::ERANGE if buffer.len() < 1 << 24 => {
                        let longer = buffer.len() * 4;
                        buffer.resize(longer, 0);
                    }
                    // some systems say a name they do not have this way
                    libc::ENOENT | libc::ESRCH | libc::EBADF | libc::EPERM => return Ok(None),
                    other => return Err(io::Error::from_raw_os_error(other).into()),
                }
            }
        }
    }

    fn group(&self, name: &str) -> Result<Option<u32>> {
        let Ok(name) = CString::new(name) else {
            return Ok(None);
        };
        let mut buffer = vec![0 as libc::c_char; 1 << 14];
        loop {
            // SAFETY: as for a user.
            unsafe {
                let mut entry: libc::group = std::mem::zeroed();
                let mut found: *mut libc::group = std::ptr::null_mut();
                let failed = libc::getgrnam_r(
                    name.as_ptr(),
                    &mut entry,
                    buffer.as_mut_ptr(),
                    buffer.len(),
                    &mut found,
                );
                match failed {
                    0 if found.is_null() => return Ok(None),
                    0 => return Ok(Some(entry.gr_gid)),
                    libc::ERANGE if buffer.len() < 1 << 24 => {
                        let longer = buffer.len() * 4;
                        buffer.resize(longer, 0);
                    }
                    libc::ENOENT | libc::ESRCH | libc::EBADF | libc::EPERM => return Ok(None),
                    other => return Err(io::Error::from_raw_os_error(other).into()),
                }
            }
        }
    }
}

/// The group that a package's group `name` is on a machine of the operating
/// system `os`: on a Mac, which has no group `root`, that is `admin`.
pub fn group_on(os: Os, name: &str) -> &str {
    match (os, name) {
        (Os::Darwin, "root") => "admin",
        _ => name,
    }
}

/// The operating system this is run on, where that changes what a group is.
fn host() -> Os {
    match cfg!(target_os = "macos") {
        true => Os::Darwin,
        false => Os::Linux,
    }
}

pub(super) fn in_the_way(place: &Path, why: &str) -> Error {
    Error::InTheWay(format!("{}: {why}", place.display()))
}

/// The user and group of something a package has, as ids.
pub(super) fn ids(owners: &dyn Owners, owner: &str, group: &str) -> Result<(u32, u32)> {
    let user = owners.user(owner)?.ok_or_else(|| {
        Error::NoSuchOwner(format!("user {owner:?} does not exist on this system"))
    })?;
    let named = group_on(host(), group);
    let group = owners.group(named)?.ok_or_else(|| {
        Error::NoSuchOwner(format!("group {named:?} does not exist on this system"))
    })?;
    Ok((user, group))
}

pub(super) fn owner_of(action: &Action) -> Option<(&str, &str)> {
    match action {
        Action::Dir(dir) => Some((dir.owner.as_str(), dir.group.as_str())),
        Action::File(file) => Some((file.owner.as_str(), file.group.as_str())),
        Action::SymLink(link) => Some((link.owner.as_str(), link.group.as_str())),
        // configure: what a template writes is given its owner when a tree is configured
        Action::Template(_) => None,
        Action::Signature(_) => None,
    }
}

/// What a package puts in a tree when it is installed: its directories, files
/// and symlinks.
// configure: a template is written when a tree is configured, and is none of
// these. Until that is built it is as though the package had none.
pub(super) fn placed(manifest: &Manifest) -> impl Iterator<Item = &Action> {
    manifest
        .contents()
        .filter(|action| !matches!(action, Action::Template(_)))
}

/// The directories a manifest has something in and does not list, outermost
/// first.
pub(super) fn unlisted(manifest: &Manifest) -> BTreeSet<String> {
    let mut above = BTreeSet::new();
    for path in placed(manifest).filter_map(Action::path) {
        above.extend(path.ancestors().map(str::to_string));
    }
    for path in placed(manifest).filter_map(Action::path) {
        above.remove(path.as_str());
    }
    above
}

/// Find what would stop the package of `manifest` from being put in the tree
/// at `root`, and change nothing. With `owners`, the users and groups the
/// package names are looked for too: that is for a tree that root owns, where
/// they are applied.
///
/// # Errors
///
/// - [`Error::InTheWay`] where a file or a symlink is to go and there is a
///   directory with something in it, and where a directory that the package
///   does not list is something else.
/// - [`Error::NoSuchOwner`] for a user or a group the machine does not have.
pub fn check_files(root: &Path, manifest: &Manifest, owners: Option<&dyn Owners>) -> Result<()> {
    // A directory the package lists takes the place of a file or a symlink
    // that is there: nothing beneath it is there to be in the way.
    let replaced: Vec<&str> = placed(manifest)
        .filter(|action| matches!(action, Action::Dir(_)))
        .filter_map(Action::path)
        .map(|path| path.as_str())
        .filter(|path| fs::symlink_metadata(root.join(path)).is_ok_and(|found| !found.is_dir()))
        .collect();
    for above in unlisted(manifest) {
        if replaced.iter().any(|listed| {
            above
                .strip_prefix(listed)
                .is_some_and(|rest| rest.starts_with('/'))
        }) {
            continue;
        }
        let place = root.join(&above);
        // through a symlink: one that leads to a directory is one
        match fs::metadata(&place) {
            Ok(found) if !found.is_dir() => {
                return Err(in_the_way(
                    &place,
                    "not a directory, but the package installs files inside it",
                ));
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                // a symlink that leads nowhere
                if fs::symlink_metadata(&place).is_ok() {
                    return Err(in_the_way(
                        &place,
                        "not a directory, but the package installs files inside it",
                    ));
                }
            }
            Err(error) => return Err(io_at(&place)(error)),
        }
    }
    for action in placed(manifest) {
        let Some(path) = action.path() else { continue };
        let place = root.join(path.as_str());
        if !matches!(action, Action::Dir(_))
            && let Ok(found) = fs::symlink_metadata(&place)
            && found.is_dir()
            && fs::read_dir(&place)
                .map_err(io_at(&place))?
                .next()
                .is_some()
        {
            return Err(in_the_way(
                &place,
                "non-empty directory, but the package installs a file or symlink there",
            ));
        }
        if let (Some(owners), Some((owner, group))) = (owners, owner_of(action)) {
            ids(owners, owner, group)?;
        }
    }
    Ok(())
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// A name beside `place` that nothing has, for what is put in its place
/// once it is whole.
pub(super) fn beside(place: &Path) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.subsec_nanos());
    let name = format!(
        ".ops-{}-{}-{nanos}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    );
    place.with_file_name(name)
}

/// Put what is at `staged` at `place`, in the place of what is there.
pub(super) fn put(staged: &Path, place: &Path) -> Result<()> {
    // a directory is not replaced by a rename: it is empty, which was
    // looked at before anything was written
    if fs::symlink_metadata(place).is_ok_and(|found| found.is_dir()) {
        fs::remove_dir(place).map_err(io_at(place))?;
    }
    fs::rename(staged, place).map_err(|error| {
        let _ = fs::remove_file(staged);
        io_at(place)(error)
    })
}

/// Put the directories, files and symlinks of the package of `manifest` in
/// the tree at `root`, with the files' contents from `contents`.
///
/// With `owners`, each is given the user and group the package names, and
/// its mode whole. That is for a tree that root owns. Without, everything is
/// whoever runs this, and a mode is applied without its set-user-id,
/// set-group-id and sticky bits.
///
/// What a package has takes the place of a file or a symlink that is there.
/// A directory that is there stays, and is given the package's mode.
///
/// # Errors
///
/// Those of [`check_files`], before anything is written. After that, on an
/// error, what was written so far stays.
pub fn install_files(
    root: &Path,
    manifest: &Manifest,
    contents: &mut dyn Contents,
    owners: Option<&dyn Owners>,
) -> Result<()> {
    check_files(root, manifest, owners)?;
    let mode_of = |bits: u16| match owners {
        Some(_) => u32::from(bits) & 0o7777,
        None => u32::from(bits) & 0o777,
    };
    let own = |place: &Path, action: &Action| -> Result<()> {
        if let (Some(owners), Some((owner, group))) = (owners, owner_of(action)) {
            let (user, group) = ids(owners, owner, group)?;
            // on the thing itself, and never on what a symlink leads to
            lchown(place, Some(user), Some(group)).map_err(io_at(place))?;
        }
        Ok(())
    };
    let chmod = |place: &Path, mode: u32| {
        fs::set_permissions(place, fs::Permissions::from_mode(mode)).map_err(io_at(place))
    };

    let unlisted = unlisted(manifest);
    // A directory's mode is set last, innermost first: one that cannot be
    // written to would keep its own contents out.
    let mut directories = Vec::new();
    for action in placed(manifest) {
        let Some(path) = action.path() else { continue };
        // The directories it is in that the package does not list are made
        // as it is come to, outermost first: what is listed above them is
        // there by then, since the contents are in the order of their paths.
        for above in path.ancestors().filter(|above| unlisted.contains(*above)) {
            let place = root.join(above);
            if fs::metadata(&place).is_err() {
                fs::create_dir(&place).map_err(io_at(&place))?;
                chmod(&place, UNLISTED_DIR)?;
            }
        }
        let place = root.join(path.as_str());
        match action {
            Action::Dir(dir) => {
                match fs::symlink_metadata(&place) {
                    Ok(found) if found.is_dir() => {}
                    Ok(_) => {
                        fs::remove_file(&place).map_err(io_at(&place))?;
                        fs::create_dir(&place).map_err(io_at(&place))?;
                    }
                    Err(_) => fs::create_dir(&place).map_err(io_at(&place))?,
                }
                // so that it can be written in, whatever it was: what it
                // lets others do is left as it is until its own mode is
                // set, since a directory that is there may be in use
                let now = fs::metadata(&place).map_err(io_at(&place))?;
                chmod(&place, (now.permissions().mode() & 0o7777) | 0o700)?;
                own(&place, action)?;
                directories.push((place, mode_of(dir.mode.bits())));
            }
            Action::File(file) => {
                let staged = beside(&place);
                let written = (|| -> Result<()> {
                    let mut out = fs::File::create_new(&staged).map_err(io_at(&staged))?;
                    contents.write(file, &mut out)?;
                    out.flush().map_err(io_at(&staged))?;
                    drop(out);
                    // the owner first: changing it takes the bits away
                    own(&staged, action)?;
                    chmod(&staged, mode_of(file.mode.bits()))
                })();
                if let Err(error) = written {
                    let _ = fs::remove_file(&staged);
                    return Err(error);
                }
                put(&staged, &place)?;
            }
            Action::SymLink(link) => {
                let staged = beside(&place);
                symlink(link.target.as_str(), &staged).map_err(io_at(&staged))?;
                if let Err(error) = own(&staged, action) {
                    let _ = fs::remove_file(&staged);
                    return Err(error);
                }
                put(&staged, &place)?;
            }
            // configure: a template is written when a tree is configured
            Action::Template(_) => {}
            Action::Signature(_) => {}
        }
    }
    for (place, mode) in directories.into_iter().rev() {
        chmod(&place, mode)?;
    }
    Ok(())
}

/// Take the directories, files and symlinks of the package of `manifest`
/// out of the tree at `root`, apart from each path that `keep` says stays:
/// one that another package has, or that a newer version of this one has.
///
/// A file or a symlink is deleted whatever it now holds. A directory goes
/// only if it is empty, and so does a directory the package has something in
/// and does not list. What is not there any more is no error.
pub fn remove_files(
    root: &Path,
    manifest: &Manifest,
    keep: &mut dyn FnMut(&str) -> Result<bool>,
) -> Result<()> {
    let gone = |error: &io::Error| {
        matches!(
            error.kind(),
            io::ErrorKind::NotFound
                | io::ErrorKind::DirectoryNotEmpty
                | io::ErrorKind::NotADirectory
        ) || error.raw_os_error() == Some(libc::EEXIST)
    };
    let contents: Vec<&Action> = placed(manifest).collect();
    // innermost first
    let mut directories: Vec<String> = unlisted(manifest).into_iter().collect();
    for action in contents.iter().rev() {
        let Some(path) = action.path() else { continue };
        if matches!(action, Action::Dir(_)) {
            directories.push(path.as_str().to_string());
        }
    }
    for action in contents.iter().rev() {
        let Some(path) = action.path() else { continue };
        if matches!(action, Action::Dir(_)) || keep(path.as_str())? {
            continue;
        }
        let place = root.join(path.as_str());
        match fs::symlink_metadata(&place) {
            // a directory there is not what the package put there
            Ok(found) if found.is_dir() => {}
            Ok(_) => match fs::remove_file(&place) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => {
                    return Err(io_at(&place)(error));
                }
                _ => {}
            },
            Err(_) => {}
        }
    }
    directories.sort();
    for path in directories.iter().rev() {
        if keep(path)? {
            continue;
        }
        let place = root.join(path);
        // a symlink to a directory is not one, and is left
        if let Err(error) = fs::remove_dir(&place)
            && !gone(&error)
        {
            return Err(io_at(&place)(error));
        }
    }
    Ok(())
}
