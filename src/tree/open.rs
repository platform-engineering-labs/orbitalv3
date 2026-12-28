//! Opening a tree, to read it or to change it.
//!
//! Every operation on a tree is one or the other. One that only reads takes
//! no lock and needs no more than to be able to read, which everybody can:
//! what is in a tree's own directory is readable by all. One that changes the
//! tree has to be run by the tree's owner, and holds the tree's lock until it
//! is done, so that a tree has one change at a time.

use super::{
    config::TreeConfig,
    progress::{Event, Listener, Progress},
    registry::{DATA_DIR, TREE_FILE, is_tree},
    state::State,
    trust::TrustEntry,
};
use crate::{Error, Result, error::io_at, repository::Channel};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    path::{Path, PathBuf},
};

/// The name of a tree's database, in its own directory.
pub const STATE_FILE: &str = "state.db";
/// The name of the file a change to a tree locks, in its own directory.
pub const LOCK_FILE: &str = ".lock";
/// The name of a tree's cache, in its own directory.
pub const CACHE_DIR: &str = "cache";

/// What a tree is opened for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// To read it.
    ReadOnly,
    /// To change it.
    Writable,
}

/// Whether the user `user` may change a tree that the user `owner` owns: a
/// tree is changed by its owner and by nobody else.
///
/// # Errors
///
/// - [`Error::Privileged`] for a tree that root owns and a user who is not
///   root. This is the one that running again as root answers.
/// - [`Error::NotOwner`] for a tree that another user owns, root too: what
///   root wrote in it, its owner could not change afterwards. A program
///   that is run as root answers this with [`become_owner`].
pub fn may_write(tree: &Path, owner: u32, user: u32) -> Result<()> {
    match (owner, user) {
        _ if owner == user => Ok(()),
        (0, _) => Err(Error::Privileged(tree.display().to_string())),
        (_, 0) => Err(Error::NotOwner(format!(
            "{} is owned by user {owner}: it must be changed as that user, not as root",
            tree.display()
        ))),
        _ => Err(Error::NotOwner(format!(
            "{} is owned by user {owner}: only its owner can change it",
            tree.display()
        ))),
    }
}

#[cfg(unix)]
fn owner_of(path: &Path) -> Result<u32> {
    use std::os::unix::fs::MetadataExt;
    Ok(fs::metadata(path).map_err(io_at(path))?.uid())
}

#[cfg(unix)]
fn user() -> u32 {
    // SAFETY: geteuid takes nothing, changes nothing and cannot fail.
    unsafe { libc::geteuid() }
}

/// Become the owner of the tree at `root`, for good, if this is run as root
/// and the tree is another user's: the user and the group that own the
/// tree's root. Returns whether it did.
///
/// A tree is changed by its owner. Run as root on a user's tree, a program
/// does that by being the owner from here on, so that everything it writes
/// is the owner's as if the owner had run it: there is no file that is left
/// as root's, and what is fetched is not fetched as root.
///
/// This changes who the whole process is, and cannot be undone. It is for a
/// program to call, before it opens the tree, and is not done for it.
///
/// # Errors
///
/// [`Error::Io`] if the process could not be made the owner.
#[cfg(unix)]
pub fn become_owner(root: &Path) -> Result<bool> {
    use std::os::unix::fs::MetadataExt;
    let about = fs::metadata(root).map_err(io_at(root))?;
    let (owner, group) = (about.uid(), about.gid());
    if user() != 0 || owner == 0 {
        return Ok(false);
    }
    let failed = |what: &str| {
        io_at(root)(std::io::Error::new(
            std::io::Error::last_os_error().kind(),
            format!("failed to {what} while switching to the tree's owner"),
        ))
    };
    // The groups first and the user last: once the user is not root, the
    // rest could not be done.
    //
    // SAFETY: each takes plain numbers, or a pointer to one that is alive
    // for the call, and says by what it returns whether it failed.
    unsafe {
        if libc::setgroups(1, &group) != 0 {
            return Err(failed("drop root's supplementary groups"));
        }
        if libc::setgid(group) != 0 {
            return Err(failed("set the group to the tree's group"));
        }
        if libc::setuid(owner) != 0 {
            return Err(failed("set the user to the tree's owner"));
        }
    }
    // it is not root any more, and cannot be again
    if user() != owner || unsafe { libc::setuid(0) } == 0 {
        return Err(failed("drop root privileges permanently"));
    }
    Ok(true)
}

/// Make what a tree has for everybody to read be so, whatever the mask of
/// the process is.
#[cfg(unix)]
fn readable(path: &Path, mode: u32) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).map_err(io_at(path))
}

/// A tree that is open.
#[derive(Debug)]
pub struct Tree {
    root: PathBuf,
    config: TreeConfig,
    access: Access,
    /// The channels every repository is read in, where they are not those
    /// of its entry in the trust list.
    channels: Option<BTreeSet<Channel>>,
    /// How publishers' keys are checked, where it is not as the
    /// configuration says.
    security: Option<crate::tree::Security>,
    /// What listens to what is done to the tree.
    listener: Listener,
    /// The lock, which is held for as long as this is.
    _lock: Option<File>,
}

impl Tree {
    /// Make a tree at `root` with the configuration `config`, and open it to
    /// change it. The directory is made if it is not there.
    ///
    /// # Errors
    ///
    /// [`Error::TreeExists`] if `root` is a tree already, or has a `.ops`.
    #[cfg(unix)]
    pub fn init(root: &Path, config: &TreeConfig) -> Result<Tree> {
        Tree::make(root, config)?;
        Tree::open(root, Access::Writable)
    }

    /// [`Tree::init`], with the tree's configuration not read back once it
    /// is written: the tree that is opened has `config` as it was given, and
    /// nothing is evaluated.
    ///
    /// # Errors
    ///
    /// As [`Tree::init`].
    #[cfg(unix)]
    pub fn init_given(root: &Path, config: &TreeConfig) -> Result<Tree> {
        Tree::make(root, config)?;
        Tree::open_given(root, Access::Writable, config)
    }

    /// Make what a tree is at `root`, and open nothing.
    #[cfg(unix)]
    fn make(root: &Path, config: &TreeConfig) -> Result<()> {
        // said before anything is made
        config.validate()?;
        let data = root.join(DATA_DIR);
        if data.symlink_metadata().is_ok() {
            return Err(Error::TreeExists(format!(
                "a tree already exists at {}",
                root.display()
            )));
        }
        fs::create_dir_all(root).map_err(io_at(root))?;
        fs::create_dir(&data).map_err(io_at(&data))?;
        readable(&data, 0o755)?;
        let cache = data.join(CACHE_DIR);
        fs::create_dir(&cache).map_err(io_at(&cache))?;
        readable(&cache, 0o755)?;
        let lock = data.join(LOCK_FILE);
        File::create(&lock).map_err(io_at(&lock))?;
        readable(&lock, 0o644)?;
        // the database is there from the start, so that what only reads
        // the tree finds one
        drop(super::state::State::open(
            &data.join(STATE_FILE),
            Access::Writable,
        )?);
        // the configuration is what makes the directory a tree, and is
        // written last and whole
        let staged = tempfile::NamedTempFile::new_in(&data).map_err(io_at(&data))?;
        fs::write(staged.path(), config.to_pkl()).map_err(io_at(&data))?;
        readable(staged.path(), 0o644)?;
        let file = data.join(TREE_FILE);
        staged
            .persist(&file)
            .map_err(|error| io_at(&file)(error.error))?;
        Ok(())
    }

    /// Open the tree at `root`.
    ///
    /// To read it, nothing is locked and nothing is asked of who runs this.
    /// To change it, whoever runs this must be the tree's owner, and the
    /// tree's lock is taken, and waited for while another change holds it.
    ///
    /// # Errors
    ///
    /// - [`Error::InvalidTree`] if there is no tree at `root`, and what
    ///   reading its configuration gives.
    /// - [`Error::Privileged`] and [`Error::NotOwner`] to change a tree that
    ///   is not the user's: see [`may_write`].
    #[cfg(unix)]
    pub fn open(root: &Path, access: Access) -> Result<Tree> {
        Tree::open_as(root, access, None)
    }

    /// [`Tree::open`], with the tree's configuration given and not read:
    /// `tree.pkl` is not evaluated, and `config` is what the tree is opened
    /// with. The directory is still a tree by having the file.
    ///
    /// This is for a program that keeps the configuration of its tree
    /// itself. What the file says is not looked at, so a configuration that
    /// differs from it is not noticed here.
    ///
    /// # Errors
    ///
    /// As [`Tree::open`], without what reading the configuration gives, and
    /// [`Error::InvalidPlatform`] for a configuration that no tree may have.
    #[cfg(unix)]
    pub fn open_given(root: &Path, access: Access, config: &TreeConfig) -> Result<Tree> {
        config.validate()?;
        Tree::open_as(root, access, Some(*config))
    }

    #[cfg(unix)]
    fn open_as(root: &Path, access: Access, given: Option<TreeConfig>) -> Result<Tree> {
        if !is_tree(root) {
            return Err(Error::InvalidTree(format!(
                "no tree found at {}",
                root.display()
            )));
        }
        let data = root.join(DATA_DIR);
        let lock = match access {
            Access::ReadOnly => None,
            Access::Writable => {
                // said before anything is waited for
                may_write(root, owner_of(root)?, user())?;
                let path = data.join(LOCK_FILE);
                // The file stays when the lock is given up: one that was
                // deleted could be locked by one change while the next made
                // and locked another of its name.
                let file = File::options()
                    .create(true)
                    .truncate(false)
                    .write(true)
                    .open(&path)
                    .map_err(io_at(&path))?;
                file.lock().map_err(io_at(&path))?;
                Some(file)
            }
        };
        // read once the lock is held, so that it is what the change sees
        let config = match given {
            Some(config) => config,
            None => TreeConfig::load(&data.join(TREE_FILE))?,
        };
        Ok(Tree {
            root: root.to_path_buf(),
            config,
            access,
            channels: None,
            security: None,
            listener: Listener::default(),
            _lock: lock,
        })
    }

    /// Write the tree's configuration again, as `config`. The platform is
    /// what a tree is for, and is not changed.
    ///
    /// # Errors
    ///
    /// [`Error::ReadOnly`] on a tree that was opened to read, and
    /// [`Error::InvalidPlatform`] where `config` is for another platform.
    #[cfg(unix)]
    pub fn set_config(&mut self, config: &TreeConfig) -> Result<()> {
        self.writable()?;
        if config.platform != self.config.platform {
            return Err(Error::InvalidPlatform(
                config.platform.to_string(),
                "the tree was created for a different platform, which cannot be changed",
            ));
        }
        if *config == self.config {
            return Ok(());
        }
        let data = self.data_dir();
        let staged = tempfile::NamedTempFile::new_in(&data).map_err(io_at(&data))?;
        fs::write(staged.path(), config.to_pkl()).map_err(io_at(&data))?;
        readable(staged.path(), 0o644)?;
        let file = data.join(TREE_FILE);
        staged
            .persist(&file)
            .map_err(|error| io_at(&file)(error.error))?;
        self.config = *config;
        log::info!("wrote configuration for {}", self.root.display());
        Ok(())
    }

    /// Destroy the tree: take out the files of every package that is
    /// installed, and then the tree's own directory, with its database and
    /// its cache. What is in the tree's directory that no package put
    /// there is left, and the directory itself goes only if it is empty.
    /// The registry is not touched: a tree that is in it is forgotten
    /// there by whoever keeps it.
    ///
    /// # Errors
    ///
    /// [`Error::ReadOnly`] on a tree that was opened to read, and what
    /// taking files out gives. What was taken out before an error stays
    /// out.
    #[cfg(unix)]
    pub fn destroy(self) -> Result<()> {
        self.writable()?;
        {
            let state = self.state()?;
            for package in state.installed()? {
                let name = package.header.package_name();
                if let Some(record) = state.get(&name)? {
                    super::files::remove_files(&self.root, &record.manifest, &mut |_| Ok(false))?;
                }
            }
        }
        let data = self.data_dir();
        fs::remove_dir_all(&data).map_err(io_at(&data))?;
        // the directory goes if nothing else is in it
        let _ = fs::remove_dir(&self.root);
        log::info!("destroyed tree at {}", self.root.display());
        Ok(())
    }

    /// Destroy the tree and everything in its directory, whoever put it
    /// there: the directory is deleted whole. [`Tree::destroy`] is the one
    /// that leaves what no package put there.
    ///
    /// # Errors
    ///
    /// [`Error::ReadOnly`] on a tree that was opened to read, and
    /// [`Error::InvalidRequest`] for a tree whose directory is `/`, which
    /// is never deleted: with nothing deleted.
    #[cfg(unix)]
    pub fn purge(self) -> Result<()> {
        let real = self.purgeable()?;
        fs::remove_dir_all(&real).map_err(io_at(&real))?;
        log::info!(
            "destroyed tree at {} and everything in it",
            self.root.display()
        );
        Ok(())
    }

    /// Whether the tree may be destroyed with everything in it: it was
    /// opened to be changed, and its directory is not `/`. Gives the
    /// directory that would be deleted.
    #[cfg(unix)]
    pub(crate) fn purgeable(&self) -> Result<PathBuf> {
        self.writable()?;
        let real = fs::canonicalize(&self.root).map_err(io_at(&self.root))?;
        if real.parent().is_none() {
            return Err(Error::InvalidRequest(
                self.root.display().to_string(),
                "refusing to delete the file system root: destroy the tree without that option",
            ));
        }
        Ok(real)
    }

    /// Say what listens to what is done to the tree from here on: a
    /// refresh, getting packages, and a transaction. With `None`, nothing
    /// does.
    pub fn set_progress(&mut self, progress: Option<Box<dyn Progress>>) {
        self.listener.set(progress);
    }

    /// Say the channels every repository of the trust list is read in from
    /// here on, in the place of those of its entry: what the repositories
    /// have to install is then what they have in these. With `None`, each
    /// is read in the channels of its entry again.
    ///
    /// Nothing is written: the trust list keeps the channels it has, and
    /// this is of the tree that is open and not of the tree.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidChannel`] for no channels at all, with nothing
    /// changed.
    pub fn set_channels(&mut self, channels: Option<BTreeSet<Channel>>) -> Result<()> {
        if channels.as_ref().is_some_and(BTreeSet::is_empty) {
            return Err(Error::InvalidChannel(
                "no channels were given to read the repositories in: at least one is required"
                    .to_string(),
            ));
        }
        self.channels = channels;
        Ok(())
    }

    /// Check publishers' keys as `security` says and not as the tree's
    /// configuration does, or as it does again for `None`. It is of what is
    /// opened: nothing is written, and the configuration says what it said.
    pub fn set_security(&mut self, security: Option<crate::tree::Security>) {
        self.security = security;
    }

    /// How publishers' keys are checked: as was said for what is opened,
    /// or where nothing was, as the tree's configuration says.
    pub fn security(&self) -> crate::tree::Security {
        self.security.unwrap_or(self.config.security)
    }

    /// The channels a repository of the trust list is read in: those that
    /// were said for every repository, or where none were, those of its
    /// entry.
    pub fn channels_of<'a>(&'a self, entry: &'a TrustEntry) -> &'a BTreeSet<Channel> {
        self.channels.as_ref().unwrap_or(&entry.channels)
    }

    /// Say something that happened to what listens, if anything does.
    pub(crate) fn report(&self, event: &Event<'_>) {
        self.listener.report(event);
    }

    /// The directory the tree is in.
    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn config(&self) -> &TreeConfig {
        &self.config
    }

    pub fn access(&self) -> Access {
        self.access
    }

    /// The tree's own directory, `.ops`.
    pub fn data_dir(&self) -> PathBuf {
        self.root.join(DATA_DIR)
    }

    /// The tree's database.
    pub fn state_path(&self) -> PathBuf {
        self.data_dir().join(STATE_FILE)
    }

    /// The tree's cache.
    pub fn cache_dir(&self) -> PathBuf {
        self.data_dir().join(CACHE_DIR)
    }

    /// The tree's database, opened as the tree is.
    pub fn state(&self) -> Result<State> {
        State::open(&self.state_path(), self.access())
    }

    pub(crate) fn writable(&self) -> Result<()> {
        match self.access() {
            Access::Writable => Ok(()),
            Access::ReadOnly => Err(Error::ReadOnly(self.root().display().to_string())),
        }
    }

    /// Whether root owns the tree, so that changing it needs root.
    #[cfg(unix)]
    pub fn is_privileged(&self) -> Result<bool> {
        Ok(owner_of(&self.root)? == 0)
    }
}
