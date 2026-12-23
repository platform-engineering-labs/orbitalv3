//! Orbital on one tree: what a program that embeds the library opens, and
//! what `ops` opens.

use super::{
    change::{Proposal, apply, propose_exactly, propose_reversal, propose_with, retry},
    fetch::{fetch, validate},
    files::{Brought, bring},
    names::{Chooser, install_jobs, remove_jobs, resolve, resolve_installed, update_jobs},
    read::{PackageStatus, available, contents, info, status},
    repos::{
        Listed, init_repository, publish, repository_contents, repository_named, set_channel, yank,
    },
    treefile::Treefile,
};
use crate::{
    Error, Header, Id, Manifest, Platform, Request, Result,
    repository::{Changed, Channel, Published},
    solve::Installed,
    tree::{
        Access, Cleaned, Progress, Refreshed, Registry, Remote, State, Status, Transaction,
        TransactionId, Tree, TreeConfig, TrustEntry, become_owner, is_tree, tree_of, user_dir,
    },
};
use opki::Domain;
use std::{
    ffi::OsString,
    os::unix::{fs::MetadataExt, process::CommandExt},
    path::{Path, PathBuf},
    process::Command,
};
use time::OffsetDateTime;

/// The variable that tells a program not to print its banner, which is set
/// for a program that is run again under `sudo`: it printed one already.
pub const NO_BANNER: &str = "PEL_NO_BANNER";

/// Where `sudo` is looked for. It is not looked for on `PATH`: the user
/// types a password into what is found.
pub const SUDO_PLACES: [&str; 5] = [
    "/usr/bin/sudo",
    "/bin/sudo",
    "/usr/local/bin/sudo",
    "/opt/homebrew/bin/sudo",
    "/run/wrappers/bin/sudo",
];

/// Which tree to open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Which {
    /// The tree at a path.
    At(PathBuf),
    /// The current tree of the user's registry.
    Current,
    /// The tree the program that is running is in: its file is
    /// `<root>/bin/<name>`.
    OfProgram,
}

/// How a tree is opened. Nothing is on unless it is asked for: a tree is
/// opened to read, its trust list is left as it is, and nobody is switched
/// to.
pub struct Open {
    which: Which,
    access: Access,
    repositories: Option<Vec<TrustEntry>>,
    switch_user: bool,
    force: bool,
    registry: Option<PathBuf>,
    sudo: Option<PathBuf>,
    chooser: Option<Box<dyn Chooser>>,
    progress: Option<Box<dyn Progress>>,
    remote: Box<dyn Remote>,
    clock: fn() -> OffsetDateTime,
}

impl Open {
    /// To open `which`, reaching what is outside it with `remote`.
    pub fn new(which: Which, remote: Box<dyn Remote>) -> Open {
        Open {
            which,
            access: Access::ReadOnly,
            repositories: None,
            switch_user: false,
            force: false,
            registry: None,
            sudo: None,
            chooser: None,
            progress: None,
            remote,
            clock: OffsetDateTime::now_utc,
        }
    }

    /// To change the tree, and not only to read it.
    pub fn writable(mut self) -> Open {
        self.access = Access::Writable;
        self
    }

    /// The repositories of the program that embeds the library. Each time
    /// the tree is opened to be changed, its trust list is made to be these:
    /// what is missing is added, what differs is changed, and what is not
    /// among them is removed. `ops` says none, and the list is the user's.
    pub fn repositories(mut self, repositories: Vec<TrustEntry>) -> Open {
        self.repositories = Some(repositories);
        self
    }

    /// To switch user where a tree that is opened to be changed is another
    /// user's: a user on a tree that root owns runs the program again under
    /// `sudo`, and root on a user's tree becomes that user.
    pub fn switch_user(mut self) -> Open {
        self.switch_user = true;
        self
    }

    /// To make a tree where there is one already: the one that is there is
    /// destroyed first, as [`Tree::destroy`] does it.
    pub fn force(mut self) -> Open {
        self.force = true;
        self
    }

    /// Where the registry of trees is, where it is not the user's: it says
    /// which tree is current, and a tree that is destroyed is forgotten
    /// there.
    pub fn registry(mut self, dir: impl Into<PathBuf>) -> Open {
        self.registry = Some(dir.into());
        self
    }

    /// The `sudo` to run, where it is not in one of [`SUDO_PLACES`].
    pub fn sudo(mut self, sudo: impl Into<PathBuf>) -> Open {
        self.sudo = Some(sudo.into());
        self
    }

    /// Who chooses when a name without a publisher is more than one
    /// package.
    pub fn chooser(mut self, chooser: Box<dyn Chooser>) -> Open {
        self.chooser = Some(chooser);
        self
    }

    /// What listens to what is done to the tree: a refresh, getting
    /// packages, and a transaction. It only hears, and cannot stop any of
    /// it.
    pub fn progress(mut self, progress: Box<dyn Progress>) -> Open {
        self.progress = Some(progress);
        self
    }

    /// What the time is, where it is not the machine's.
    pub fn clock(mut self, clock: fn() -> OffsetDateTime) -> Open {
        self.clock = clock;
        self
    }

    /// Where the tree is.
    ///
    /// # Errors
    ///
    /// [`Error::NoTree`] where there is no current tree, or the program is
    /// in none.
    pub fn root(&self) -> Result<PathBuf> {
        match &self.which {
            Which::At(path) => Ok(path.clone()),
            Which::Current => {
                let current = match Registry::open(&registry_dir(&self.registry)?)? {
                    Some(registry) => registry.current()?,
                    None => None,
                };
                current
                    .map(|tree| tree.path)
                    .ok_or_else(|| Error::NoTree("there is no current tree".to_string()))
            }
            Which::OfProgram => {
                let program = std::env::current_exe()?;
                tree_of(&program)
                    .ok_or_else(|| Error::NoTree(format!("{} is in no tree", program.display())))
            }
        }
    }

    /// Whether there is a tree where this would open one.
    pub fn ready(&self) -> bool {
        self.root().is_ok_and(|root| is_tree(&root))
    }

    /// Make the tree, with `config`, and open it to be changed. The
    /// repositories that were given are its trust list: this is where `ops`
    /// gives a new tree the default ones.
    ///
    /// # Errors
    ///
    /// What [`Tree::init`] gives, and what adding a repository gives.
    pub fn init(mut self, config: &TreeConfig) -> Result<Orbital> {
        let root = self.root()?;
        if self.force && is_tree(&root) {
            Tree::open(&root, Access::Writable)?.destroy()?;
        }
        let tree = Tree::init(&root, config)?;
        log::info!("made a tree for {} at {}", config.platform, root.display());
        let mut state = tree.state()?;
        for entry in self.repositories.take().unwrap_or_default() {
            state.add_repository(&entry)?;
        }
        Ok(self.orbital(tree))
    }

    /// Open the tree.
    ///
    /// Where the tree is opened to be changed and switching user was asked
    /// for, that comes first, and may not return: see [`Open::switch_user`].
    /// Then the tree is opened, and where repositories were given and no
    /// transaction is open, the trust list is made to be them.
    ///
    /// # Errors
    ///
    /// What [`Open::root`] and [`Tree::open`] give: [`Error::Privileged`]
    /// and [`Error::NotOwner`] where the tree is another user's and
    /// switching was not asked for. [`Error::Privileged`] too where no
    /// `sudo` is found. And what changing the trust list gives.
    pub fn open(self) -> Result<Orbital> {
        let root = self.root()?;
        if self.access == Access::Writable && self.switch_user && is_tree(&root) {
            // SAFETY: geteuid takes nothing, changes nothing and cannot fail.
            let me = unsafe { libc::geteuid() };
            let owner = std::fs::metadata(&root)?.uid();
            if me == 0 {
                become_owner(&root)?;
            } else if owner == 0 {
                log::info!("{} is root's: running again under sudo", root.display());
                return Err(self.run_again(&root));
            }
        }
        let tree = Tree::open(&root, self.access)?;
        if self.access == Access::Writable
            && let Some(declared) = &self.repositories
        {
            let mut state = tree.state()?;
            if state.unfinished()?.is_none() {
                reconcile(&mut state, declared)?;
            }
        }
        Ok(self.orbital(tree))
    }

    /// Make the tree be what a Treefile says of it, and open it to be
    /// changed. This is the tree itself and its trust list: its packages
    /// are [`Orbital::propose_treefile`].
    ///
    /// - **Where there is no tree,** one is made, with the file's
    ///   configuration: what it does not say of the platform is the
    ///   machine's.
    /// - **Where there is one,** it is opened to be changed, with the user
    ///   switched where that was asked for. The platform the file says is
    ///   the tree's, or that is an error: what it does not say is the
    ///   tree's own. Its security and how many transactions can be reversed
    ///   are made to be the file's.
    /// - **The trust list is made to be the file's repositories,** whatever
    ///   repositories were given otherwise.
    ///
    /// # Errors
    ///
    /// What [`Open::init`] and [`Open::open`] give;
    /// [`Error::InvalidPlatform`] where the tree is for another platform
    /// than the file says, or the machine's is not one a tree may be for;
    /// and [`Error::UnfinishedTransaction`] where the tree has a
    /// transaction open, with nothing changed.
    pub fn with_treefile(mut self, file: &Treefile) -> Result<Orbital> {
        self.access = Access::Writable;
        if !is_tree(&self.root()?) {
            let machine = Platform::current().ok_or_else(|| {
                Error::InvalidPlatform(
                    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
                    "this machine's is not one a tree may be for: the Treefile has to say",
                )
            });
            let config = match (file.os, file.arch) {
                (Some(os), Some(arch)) => file.config(Platform::new(os, arch)?)?,
                _ => file.config(machine?)?,
            };
            self.repositories = Some(file.repositories.clone());
            return self.init(&config);
        }
        self.repositories = None;
        let mut orbital = self.open()?;
        let held = *orbital.tree.config();
        let differs = file.os.is_some_and(|os| os != held.platform.os)
            || file.arch.is_some_and(|arch| arch != held.platform.arch);
        if differs {
            return Err(Error::InvalidPlatform(
                held.platform.to_string(),
                "the tree is for this, and the Treefile for another",
            ));
        }
        let mut state = orbital.tree.state()?;
        if let Some(open) = state.unfinished()? {
            return Err(Error::UnfinishedTransaction(open.to_string()));
        }
        orbital.tree.set_config(&file.config(held.platform)?)?;
        reconcile(&mut state, &file.repositories)?;
        Ok(orbital)
    }

    /// Run the program again under `sudo`, in the place of this one. What
    /// is returned is why that could not be done.
    fn run_again(&self, root: &Path) -> Error {
        let Some(sudo) = find_sudo(self.sudo.as_deref()) else {
            return Error::Privileged(format!(
                "{}, and no sudo was found to run it with",
                root.display()
            ));
        };
        let program = match std::env::current_exe() {
            Ok(program) => program,
            Err(error) => return error.into(),
        };
        let arguments: Vec<OsString> = std::env::args_os().skip(1).collect();
        sudo_command(&sudo, &program, &arguments).exec().into()
    }

    fn orbital(self, mut tree: Tree) -> Orbital {
        tree.set_progress(self.progress);
        Orbital {
            tree,
            remote: self.remote,
            chooser: self.chooser,
            clock: self.clock,
            registry: self.registry,
            fetched: None,
        }
    }
}

/// The `sudo` to run: the one that was named, or the first there is of
/// [`SUDO_PLACES`].
pub fn find_sudo(named: Option<&Path>) -> Option<PathBuf> {
    match named {
        Some(named) => named.is_file().then(|| named.to_path_buf()),
        None => SUDO_PLACES
            .iter()
            .map(PathBuf::from)
            .find(|place| place.is_file()),
    }
}

/// The command that runs `program` again under `sudo` with the arguments it
/// was run with. Nothing of the environment is asked to be carried but
/// [`NO_BANNER`], and no shell is between.
pub fn sudo_command(sudo: &Path, program: &Path, arguments: &[OsString]) -> Command {
    let mut command = Command::new(sudo);
    command
        .arg(format!("{NO_BANNER}=true"))
        .arg(program)
        .args(arguments);
    command
}

/// Make the trust list be `declared`.
fn reconcile(state: &mut State, declared: &[TrustEntry]) -> Result<()> {
    let held = state.repositories()?;
    for entry in &held {
        let (publisher, name) = (entry.address.publisher(), entry.address.name());
        let stays = declared
            .iter()
            .any(|other| other.address.publisher() == publisher && other.address.name() == name);
        if !stays {
            state.remove_repository(publisher, name)?;
            log::info!("took {} out of the trust list", entry.repository());
        }
    }
    for entry in declared {
        let (publisher, name) = (entry.address.publisher(), entry.address.name());
        let was = held
            .iter()
            .find(|other| other.address.publisher() == publisher && other.address.name() == name);
        match was {
            Some(was) if was == entry => {}
            Some(_) => {
                state.update_repository(entry)?;
                log::info!("changed {} in the trust list", entry.repository());
            }
            None => {
                state.add_repository(entry)?;
                log::info!("added {} to the trust list", entry.repository());
            }
        }
    }
    Ok(())
}

/// Orbital on one tree.
pub struct Orbital {
    tree: Tree,
    remote: Box<dyn Remote>,
    chooser: Option<Box<dyn Chooser>>,
    clock: fn() -> OffsetDateTime,
    /// Where the registry of trees is, where it is not the user's.
    registry: Option<PathBuf>,
    /// Where packages that were given by a URL are fetched to: it goes
    /// when this does.
    fetched: Option<tempfile::TempDir>,
}

impl std::fmt::Debug for Orbital {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Orbital({})", self.tree.root().display())
    }
}

impl Orbital {
    /// The tree.
    pub fn tree(&self) -> &Tree {
        &self.tree
    }

    /// Where the tree is.
    pub fn path(&self) -> &Path {
        self.tree.root()
    }

    // --- changing packages ---

    /// Propose installing what `requests` ask for.
    pub fn propose_install(&mut self, requests: &[Request]) -> Result<Proposal> {
        self.propose_install_with(requests, &[])
    }

    /// Bring the package that `given` is, where what was asked for is a
    /// file and not a name: see [`is_file`](super::is_file) and [`bring`].
    /// One at a URL is fetched, and kept for as long as this is.
    pub fn bring(&mut self, given: &str) -> Result<Brought> {
        let dir = match &self.fetched {
            Some(dir) => dir.path().to_path_buf(),
            None => {
                let dir = tempfile::tempdir()?;
                let path = dir.path().to_path_buf();
                self.fetched = Some(dir);
                path
            }
        };
        bring(&*self.remote, given, &dir)
    }

    /// Propose installing what `requests` ask for and the packages that
    /// were given as files: see [`propose_with`].
    pub fn propose_install_with(
        &mut self,
        requests: &[Request],
        brought: &[Brought],
    ) -> Result<Proposal> {
        let jobs = install_jobs(&self.tree, requests, chooser_of(&mut self.chooser))?;
        propose_with(&self.tree, &jobs, brought)
    }

    /// Install what `requests` ask for and the packages that were given as
    /// files: proposed, and applied.
    pub fn install_with(
        &mut self,
        requests: &[Request],
        brought: &[Brought],
    ) -> Result<Option<TransactionId>> {
        let proposal = self.propose_install_with(requests, brought)?;
        self.apply(&proposal)
    }

    /// Propose removing what `requests` name: with `dependents`, what needs
    /// each too.
    pub fn propose_remove(&mut self, requests: &[Request], dependents: bool) -> Result<Proposal> {
        let chooser = chooser_of(&mut self.chooser);
        let jobs = remove_jobs(&self.tree, requests, dependents, chooser)?;
        propose_with(&self.tree, &jobs, &[])
    }

    /// Propose updating what `requests` name, or with none, every installed
    /// package.
    pub fn propose_update(&mut self, requests: &[Request]) -> Result<Proposal> {
        let jobs = update_jobs(&self.tree, requests, chooser_of(&mut self.chooser))?;
        propose_with(&self.tree, &jobs, &[])
    }

    /// Propose that the tree have exactly the packages a Treefile lists
    /// and what they need: see [`propose_exactly`]. Nothing is refreshed.
    pub fn propose_treefile(&self, file: &Treefile) -> Result<Proposal> {
        propose_exactly(&self.tree, &file.requirements())
    }

    /// Make the tree's packages be what a Treefile lists: refreshed,
    /// proposed, and applied. The tree is one that was opened with the
    /// file: see [`Open::with_treefile`].
    ///
    /// A repository that cannot be refreshed does not stop it: what the
    /// tree has of it is used, and a package that cannot be had is the
    /// error.
    pub fn apply_treefile(&mut self, file: &Treefile) -> Result<Option<TransactionId>> {
        self.refresh()?;
        let proposal = self.propose_treefile(file)?;
        self.apply(&proposal)
    }

    /// Propose reversing a transaction.
    pub fn propose_reversal(&self, id: &TransactionId) -> Result<Proposal> {
        propose_reversal(&self.tree, id)
    }

    /// Apply a proposal: the transaction it made, or nothing where there
    /// was nothing to do.
    pub fn apply(&mut self, proposal: &Proposal) -> Result<Option<TransactionId>> {
        let now = (self.clock)();
        apply(&mut self.tree, &*self.remote, proposal, now)
    }

    /// Install what `requests` ask for: proposed, and applied.
    pub fn install(&mut self, requests: &[Request]) -> Result<Option<TransactionId>> {
        let proposal = self.propose_install(requests)?;
        self.apply(&proposal)
    }

    /// Remove what `requests` name: proposed, and applied.
    pub fn remove(
        &mut self,
        requests: &[Request],
        dependents: bool,
    ) -> Result<Option<TransactionId>> {
        let proposal = self.propose_remove(requests, dependents)?;
        self.apply(&proposal)
    }

    /// Update what `requests` name, or with none, every installed package:
    /// proposed, and applied.
    pub fn update(&mut self, requests: &[Request]) -> Result<Option<TransactionId>> {
        let proposal = self.propose_update(requests)?;
        self.apply(&proposal)
    }

    // --- transactions ---

    /// The transactions, oldest first, and how each stands.
    pub fn transactions(&self) -> Result<Vec<(TransactionId, Status)>> {
        self.tree.state()?.transactions()
    }

    /// A transaction.
    pub fn transaction(&self, id: &TransactionId) -> Result<Transaction> {
        let found = self.tree.state()?.transaction(id)?;
        found.ok_or_else(|| Error::NoSuchTransaction(id.to_string()))
    }

    /// The transaction that is open, if one is.
    pub fn unfinished(&self) -> Result<Option<TransactionId>> {
        self.tree.state()?.unfinished()
    }

    /// Take an open transaction up again.
    pub fn retry(&mut self, id: &TransactionId) -> Result<()> {
        let now = (self.clock)();
        retry(&mut self.tree, &*self.remote, id, now)
    }

    /// Close an open transaction as it stands.
    pub fn abandon(&mut self, id: &TransactionId) -> Result<()> {
        self.tree.abandon(id)
    }

    // --- reading ---

    /// What is installed, in the order of the names.
    pub fn installed(&self) -> Result<Vec<Installed>> {
        self.tree.state()?.installed()
    }

    /// How every name stands.
    pub fn available(&self) -> Result<Vec<PackageStatus>> {
        available(&self.tree)
    }

    /// How the name a request names stands.
    pub fn status(&mut self, request: &Request) -> Result<PackageStatus> {
        let name = resolve(&self.tree, request, chooser_of(&mut self.chooser))?;
        status(&self.tree, &name)
    }

    /// The header of the package a request names.
    pub fn info(&mut self, request: &Request) -> Result<Header> {
        let name = resolve(&self.tree, request, chooser_of(&mut self.chooser))?;
        info(&self.tree, &name)
    }

    /// What the installed package a request names has in the tree.
    pub fn contents(&mut self, request: &Request) -> Result<Manifest> {
        let name = resolve_installed(&self.tree, request, chooser_of(&mut self.chooser))?;
        contents(&self.tree, &name)
    }

    // --- the rest ---

    /// Refresh the tree.
    pub fn refresh(&mut self) -> Result<Vec<Refreshed>> {
        let now = (self.clock)();
        self.tree.refresh(&*self.remote, now)
    }

    /// Freeze what `requests` name, or thaw it: whether each was changed.
    pub fn set_frozen(&mut self, requests: &[Request], frozen: bool) -> Result<Vec<bool>> {
        self.tree.writable()?;
        let mut changed = Vec::new();
        for request in requests {
            let name = resolve_installed(&self.tree, request, chooser_of(&mut self.chooser))?;
            changed.push(self.tree.state()?.set_frozen(&name, frozen)?);
        }
        Ok(changed)
    }

    /// Delete from the cache what the tree has no more use for.
    pub fn cache_clean(&mut self) -> Result<Cleaned> {
        self.tree.cache_clean()
    }

    /// Delete everything in the cache.
    pub fn cache_clear(&mut self) -> Result<Cleaned> {
        self.tree.cache_clear()
    }

    /// The trust list, in the order the repositories come.
    pub fn repositories(&self) -> Result<Vec<TrustEntry>> {
        self.tree.state()?.repositories()
    }

    /// Add a repository to the trust list.
    pub fn add_repository(&mut self, entry: &TrustEntry) -> Result<()> {
        self.tree.writable()?;
        self.tree.state()?.add_repository(entry)
    }

    /// Change a repository of the trust list.
    pub fn update_repository(&mut self, entry: &TrustEntry) -> Result<()> {
        self.tree.writable()?;
        self.tree.state()?.update_repository(entry)
    }

    /// Take a repository out of the trust list.
    pub fn remove_repository(
        &mut self,
        publisher: &Domain,
        name: &crate::Name,
    ) -> Result<TrustEntry> {
        self.tree.writable()?;
        self.tree.state()?.remove_repository(publisher, name)
    }

    /// Destroy the tree: see [`Tree::destroy`]. A tree that the registry
    /// has is first forgotten there, as [`Registry::forget`] does it: where
    /// it is the current tree, the first of the rest is made current, and
    /// the current tree that is the only one is not destroyed, which is
    /// [`Error::InvalidRequest`], with nothing deleted.
    pub fn destroy(self) -> Result<()> {
        forget(registered(&self.registry, self.tree.root())?)?;
        self.tree.destroy()
    }

    /// Destroy the tree and everything in its directory: see
    /// [`Tree::nuke`]. It is forgotten in the registry as
    /// [`Orbital::destroy`] forgets it.
    pub fn nuke(self) -> Result<()> {
        forget(registered(&self.registry, self.tree.root())?)?;
        self.tree.nuke()
    }

    // --- without installing ---

    /// Fetch the package each of `requests` asks for into `dir`, for
    /// `platform`, or for what the tree is for: see
    /// [`fetch`](super::fetch()). A name without a publisher is resolved
    /// among what the tree has to install.
    pub fn fetch(
        &mut self,
        requests: &[Request],
        platform: Option<Platform>,
        dir: &Path,
    ) -> Result<Vec<PathBuf>> {
        let mut requirements = Vec::new();
        for request in requests {
            let name = resolve(&self.tree, request, chooser_of(&mut self.chooser))?;
            requirements.push(request.requirement(name));
        }
        let platform = platform.unwrap_or(self.tree.config().platform);
        let now = (self.clock)();
        fetch(&self.tree, &*self.remote, &requirements, platform, dir, now)
    }

    /// Check an archive that is in no tree: see [`validate`].
    pub fn validate(&self, path: &Path) -> Result<Id> {
        validate(&*self.remote, path, (self.clock)())
    }

    // --- a repository of the trust list, by its name ---

    /// What a repository of the trust list has: see
    /// [`repository_contents`].
    pub fn repository_contents(&self, named: &str, all: bool) -> Result<Vec<Listed>> {
        let entry = repository_named(&self.tree, named)?;
        repository_contents(&self.tree, &*self.remote, &entry, all, (self.clock)())
    }

    /// Make a repository of the trust list, where it is published to.
    pub fn init_repository(&self, named: &str) -> Result<()> {
        init_repository(&*self.remote, &repository_named(&self.tree, named)?)
    }

    /// Publish archives to a repository of the trust list: see
    /// [`publish`](super::publish()).
    pub fn publish(
        &self,
        named: &str,
        archives: &[PathBuf],
        channels: &[Channel],
    ) -> Result<Vec<Published>> {
        let entry = repository_named(&self.tree, named)?;
        publish(&*self.remote, &entry, archives, channels)
    }

    /// Yank a package from a repository of the trust list.
    pub fn yank(&self, named: &str, id: &Id) -> Result<Vec<Changed>> {
        yank(&*self.remote, &repository_named(&self.tree, named)?, id)
    }

    /// Put a package of a repository of the trust list in a channel, or
    /// with `add` false take it from one.
    pub fn set_channel(
        &self,
        named: &str,
        id: &Id,
        channel: &Channel,
        add: bool,
    ) -> Result<Vec<Changed>> {
        let entry = repository_named(&self.tree, named)?;
        set_channel(&*self.remote, &entry, id, channel, add)
    }
}

/// Where the registry of trees is: where it was said to be, or the user's.
fn registry_dir(said: &Option<PathBuf>) -> Result<PathBuf> {
    match said {
        Some(dir) => Ok(dir.clone()),
        None => user_dir(),
    }
}

/// The registry, and the name it has the tree at `root` under, where it has
/// it and may forget it.
fn registered(said: &Option<PathBuf>, root: &Path) -> Result<Option<(Registry, crate::Name)>> {
    let Some(registry) = Registry::open(&registry_dir(said)?)? else {
        return Ok(None);
    };
    let Some(found) = registry.find(root)? else {
        return Ok(None);
    };
    // said before anything is deleted
    registry.may_forget(&found.name)?;
    Ok(Some((registry, found.name)))
}

/// Forget a tree that is about to be destroyed: while it is there, so that
/// which tree is current is known and another can be made current.
fn forget(registered: Option<(Registry, crate::Name)>) -> Result<()> {
    if let Some((mut registry, name)) = registered {
        registry.forget(&name)?;
        log::info!("forgot the tree {name}");
    }
    Ok(())
}

/// The chooser, to ask.
fn chooser_of(chooser: &mut Option<Box<dyn Chooser>>) -> Option<&mut dyn Chooser> {
    match chooser {
        Some(chooser) => Some(&mut **chooser),
        None => None,
    }
}
