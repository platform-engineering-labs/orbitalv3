//! Orbital on one tree: what a program that embeds the library opens, and
//! what `ops` opens.

use super::{
    change::{
        Applied, Catalog, Proposal, apply, propose_exactly, propose_from, propose_reversal,
        propose_with, retry,
    },
    fetch::{fetch, verify_archive},
    files::{Brought, InstallTarget, bring, bring_file},
    intent::{Asked, Change, Intent, Outcome, work_out},
    names::{
        Chooser, install_jobs_in, remove_jobs, resolve, resolve_in, resolve_installed, update_jobs,
    },
    obtain::obtain,
    query::Query,
    reach::Lazy,
    read::{
        PackageStatus, available, contents, info, installed_matching, owner_of, releases, search,
        status,
    },
    releases::Releases,
    repos::TrustedRepository,
    treefile::{NamedRepository, RepositoryRecords, Treefile},
};
use crate::archive::Archive;
use crate::solve::Dependents;
use crate::tree::{Contents, Issue, Repaired};
use crate::{
    Error, Header, Id, Manifest, PackageName, Platform, Reference, Request, Result,
    repository::{Channel, RepositoryName},
    solve::Installed,
    tree::{
        Access, Cleaned, Facts, PROPERTIES, Progress, RefreshReport, Registry, Remote, SYS,
        Setting, State, Status, TREE, Transaction, TransactionId, Tree, TreeConfig, TrustEntry,
        become_owner, is_tree, tree_of, user_dir,
    },
};
use std::cell::RefCell;
use std::{
    cell::OnceCell,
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
enum Which {
    /// The tree at a path.
    At(PathBuf),
    /// The current tree of the user's registry.
    Current,
    /// The tree the program that is running is in: its file is
    /// `<root>/bin/<name>`.
    OfProgram,
    /// The tree a program acts on when none is named: the one it is in, or
    /// for a program that is in no tree, the current one.
    ForProgram,
}

/// How a program names a tree before what it was asked: the arguments that
/// say the tree at a path, as `ops` says `--tree <path>`.
type Naming = Box<dyn Fn(&Path) -> Vec<OsString>>;

/// How a tree is opened. Nothing is on unless it is asked for: a tree is
/// opened to read, its trust list is left as it is, and nobody is switched
/// to.
pub struct Open {
    which: Which,
    access: Access,
    initial: Option<Vec<TrustEntry>>,
    given: Option<Vec<TrustEntry>>,
    named: Option<Vec<NamedRepository>>,
    channels: Option<Vec<Channel>>,
    security: Option<crate::tree::Security>,
    switch_user: bool,
    force: bool,
    registry: Option<PathBuf>,
    sudo: Option<PathBuf>,
    naming: Option<Naming>,
    chooser: RefCell<Option<Box<dyn Chooser>>>,
    progress: Option<Box<dyn Progress>>,
    remote: Option<Box<dyn Remote>>,
    clock: Box<dyn Fn() -> OffsetDateTime>,
}

impl std::fmt::Debug for Open {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Open")
            .field("which", &self.which)
            .field("access", &self.access)
            .field("initial", &self.initial)
            .field("given", &self.given)
            .field("named", &self.named)
            .field("channels", &self.channels)
            .field("security", &self.security)
            .field("switch_user", &self.switch_user)
            .field("force", &self.force)
            .field("registry", &self.registry)
            .field("sudo", &self.sudo)
            .finish_non_exhaustive()
    }
}

impl Open {
    /// To open `which`: [`Orbital::at`], [`Orbital::current`] and
    /// [`Orbital::of_program`] are how one is begun.
    fn new(which: Which) -> Open {
        Open {
            which,
            access: Access::ReadOnly,
            initial: None,
            given: None,
            named: None,
            channels: None,
            security: None,
            switch_user: false,
            force: false,
            registry: None,
            sudo: None,
            naming: None,
            chooser: RefCell::new(None),
            progress: None,
            remote: None,
            clock: Box::new(OffsetDateTime::now_utc),
        }
    }

    /// What reaches outside the tree: the lookup of a publisher's trust,
    /// and the stores repositories are in.
    ///
    /// Without one, nothing is made to reach outside until something is
    /// asked that has to: what only reads the tree needs none. Then it is
    /// the standard one, which reads DNS and reaches a repository where its
    /// address says, where this was built with `dns`. Where it was not, what
    /// has to reach outside is [`Error::InvalidRequest`], and says so.
    pub fn remote(mut self, remote: impl Remote + 'static) -> Open {
        self.remote = Some(Box::new(remote));
        self
    }

    /// To change the tree, and not only to read it.
    pub fn writable(mut self) -> Open {
        self.access = Access::Writable;
        self
    }

    /// The repositories a tree that is made begins with: its trust list,
    /// when [`Open::init`] makes it. `ops` gives a new tree the default
    /// ones here.
    ///
    /// They are of making a tree and of nothing else. A tree that is there
    /// does not begin, and its trust list is never made to be these:
    /// opening one with any is [`Error::InvalidRequest`]. The repositories
    /// a program has for a tree each time it opens it are
    /// [`Open::repositories`], which are not written. A tree that is made
    /// or opened with a Treefile has the Treefile's, and not these.
    pub fn initial_repositories(mut self, repositories: Vec<TrustEntry>) -> Open {
        self.initial = Some(repositories);
        self
    }

    /// The repositories of the tree for what is opened, in the place of its
    /// trust list: all of them, each by where it is. With none, and none
    /// given by their short names either, the tree has no repository at
    /// all.
    ///
    /// **They are of what is opened and not of the tree.** The trust list
    /// is not read for what there is to install, is not added to these, and
    /// is not written: it is as it was when the tree is closed, whether it
    /// was opened to read or to be changed. The next time the tree is
    /// opened without this, its repositories are the trust list's again.
    ///
    /// They hold wherever the tree's repositories are read: how a name
    /// stands and its releases, searching, resolving a name, proposing and
    /// applying a change, fetching, what a repository has, publishing to
    /// one, and a refresh, which refreshes these. The channels of
    /// [`Open::channels`] are read in the place of theirs, as they are for
    /// the trust list.
    ///
    /// **What the tree keeps of them is cache,** by the repository's
    /// publisher and name: the copies of its metadata, and where it was
    /// last reached. So a tree that is opened to read with the same
    /// repositories, later and with no network, has what the last refresh
    /// brought.
    ///
    /// An entry that says it was added by its short name is as one of
    /// [`Open::named_repositories`], with the address it has for where it
    /// was last found until the tree's cache says another.
    ///
    /// A tree is not opened with a Treefile and these: that is
    /// [`Error::InvalidRequest`]. For a tree that is made, these are not
    /// what it begins with, which is [`Open::initial_repositories`]: they
    /// are of what is opened.
    pub fn repositories(mut self, repositories: Vec<TrustEntry>) -> Open {
        self.given = Some(repositories);
        self
    }

    /// Repositories of the tree for what is opened that are given by their
    /// short names, `publisher/reponame`: with those of
    /// [`Open::repositories`], where they were said too, they are all of
    /// the tree's repositories, as is said there.
    ///
    /// Where each is is found by its publisher's records:
    ///
    /// - One the tree's cache has an address for is where it was last
    ///   reached, and nothing is looked up to open the tree: where it is
    ///   now is found when the tree next reaches it, as for one of the
    ///   trust list that was added by its short name.
    /// - Any other is looked up when the tree is opened, and what fails to
    ///   be found fails the opening as adding one does. Where the security
    ///   is `offline` nothing is looked up, and that is
    ///   [`Error::InvalidRequest`].
    /// - One that has moved is said to have, as always. Where it is is kept
    ///   in the cache by a tree that was opened to be changed, and nothing
    ///   of it is written to the trust list.
    pub fn named_repositories(mut self, repositories: Vec<NamedRepository>) -> Open {
        self.named = Some(repositories);
        self
    }

    /// The channels every repository of the trust list is read in, in the
    /// place of those of its entry: at least one. None at all is
    /// [`Error::InvalidChannel`] when the tree is opened.
    ///
    /// It is of what is opened and not of the tree: nothing is written, and
    /// the trust list keeps the channels it has. It holds wherever what the
    /// repositories have is read: how a name stands and its releases,
    /// searching, resolving a name, proposing and applying a change,
    /// fetching, and what a repository has that the tree takes. Publishing
    /// is not changed by it, and neither is a refresh: the metadata a tree
    /// keeps is of every channel.
    pub fn channels(mut self, channels: &[Channel]) -> Open {
        self.channels = Some(channels.to_vec());
        self
    }

    /// How publishers' keys are checked, in the place of what the tree's
    /// configuration says: `offline` to look nothing up and use the trust
    /// the tree has, however old it is, or `default` to look up what has
    /// run out for a tree that is `offline`.
    ///
    /// It is of what is opened and not of the tree: nothing is written, and
    /// the configuration says what it said.
    pub fn security(mut self, security: crate::tree::Security) -> Open {
        self.security = Some(security);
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
    /// destroyed first, as [`Tree::destroy`] does it. It is of making a tree
    /// only: opening one takes no notice of it.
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

    /// How the program names a tree before what it was asked, for when it
    /// is run again under `sudo`: what is run again is then told the tree,
    /// and does not look for it. `ops` gives `--tree` and the path.
    ///
    /// It is not given where the tree was named to the program already, in
    /// what it was asked: that is passed as it was. Without it, what is run
    /// again finds the tree as the program did, which is the same tree only
    /// where that is the tree the program is in.
    pub fn name_tree_with(mut self, naming: impl Fn(&Path) -> Vec<OsString> + 'static) -> Open {
        self.naming = Some(Box::new(naming));
        self
    }

    /// Who chooses when a name without a publisher is more than one
    /// package.
    pub fn chooser(mut self, chooser: impl Chooser + 'static) -> Open {
        self.chooser = RefCell::new(Some(Box::new(chooser)));
        self
    }

    /// What listens to what is done to the tree: a refresh, getting
    /// packages, and a transaction. It only hears, and cannot stop any of
    /// it.
    pub fn progress(mut self, progress: impl Progress + 'static) -> Open {
        self.progress = Some(Box::new(progress));
        self
    }

    /// What the time is, where it is not the machine's: asked each time
    /// the time is needed.
    pub fn clock(mut self, clock: impl Fn() -> OffsetDateTime + 'static) -> Open {
        self.clock = Box::new(clock);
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
                    .ok_or_else(|| Error::NoTree("no current tree is set".to_string()))
            }
            Which::OfProgram => {
                let program = std::env::current_exe()?;
                tree_of(&program).ok_or_else(|| {
                    Error::NoTree(format!("{} is not installed in a tree", program.display()))
                })
            }
            Which::ForProgram => {
                // the tree the program is in, which is the same whoever runs
                // it and asks nothing of a registry
                if let Some(own) = std::env::current_exe().ok().and_then(|at| tree_of(&at)) {
                    return Ok(own);
                }
                // and for a program in no tree, the current one. What sudo
                // runs for somebody has no registry to ask: the registry is
                // of who asked
                let current = match on_behalf() {
                    true => None,
                    false => match Registry::open(&registry_dir(&self.registry)?)? {
                        Some(registry) => registry.current()?,
                        None => None,
                    },
                };
                current.map(|tree| tree.path).ok_or_else(|| {
                    Error::NoTree(
                        "this program is not installed in a tree and no current tree is set"
                            .to_string(),
                    )
                })
            }
        }
    }

    /// Whether there is a tree where this would open one.
    pub fn ready(&self) -> bool {
        self.root().is_ok_and(|root| is_tree(&root))
    }

    /// Make the tree, with `config`, and open it to be changed. The
    /// repositories it was said to begin with are its trust list
    /// ([`Open::initial_repositories`]), or it has none: this is where
    /// `ops` gives a new tree the default ones. Those that were given for
    /// what is opened ([`Open::repositories`]) are not written, and are the
    /// repositories of the tree that this gives.
    ///
    /// # Errors
    ///
    /// What [`Tree::init`] gives, and what adding a repository gives.
    pub fn init(mut self, config: &TreeConfig) -> Result<Orbital> {
        let root = self.root()?;
        // what the tree is to be and to have is looked at before anything is
        // made, or destroyed to make room
        config.validate()?;
        self.channels_said()?;
        self.repositories_said()?;
        let entries = self.initial.take().unwrap_or_default();
        let mut listed = std::collections::BTreeSet::new();
        for entry in &entries {
            entry.validate()?;
            if !listed.insert(entry.repository()) {
                return Err(Error::InvalidRepository(format!(
                    "{} is listed more than once",
                    entry.repository()
                )));
            }
        }
        if self.force && is_tree(&root) {
            // as whoever the tree that is there is to be changed by
            self.switch(&root)?;
            self.tree_at(&root, Access::Writable)?.destroy()?;
        }
        // where what is given by its short name for what is opened is,
        // before a tree is made: a tree that is made has kept nothing
        let security = self.security.unwrap_or(config.security);
        let found = self.found(security, &|_| None)?;
        let tree = Tree::init(&root, config)?;
        log::info!(
            "created a tree for {} at {}",
            config.platform,
            root.display()
        );
        // all of them, or none
        tree.state()?.set_repositories(&entries)?;
        self.orbital(tree, found)
    }

    /// Switch user, where that was asked for and the tree at `root` is
    /// another user's: root on a user's tree becomes that user, and a user
    /// on a tree that root owns runs the program again under `sudo`, which
    /// does not return.
    fn switch(&self, root: &Path) -> Result<()> {
        if !self.switch_user || !is_tree(root) {
            return Ok(());
        }
        // SAFETY: geteuid takes nothing, changes nothing and cannot fail.
        let me = unsafe { libc::geteuid() };
        let owner = std::fs::metadata(root)?.uid();
        if me == 0 {
            become_owner(root)?;
        } else if owner == 0 {
            log::info!("{} is owned by root: re-running under sudo", root.display());
            return Err(self.run_again(root));
        }
        Ok(())
    }

    /// Open the tree.
    ///
    /// Where the tree is opened to be changed and switching user was asked
    /// for, that comes first, and may not return: see [`Open::switch_user`].
    /// Then the tree is opened, with its trust list left as it is. Where
    /// the repositories of what is opened were given
    /// ([`Open::repositories`]), they are the tree's, and the trust list
    /// is neither read nor written.
    ///
    /// # Errors
    ///
    /// What [`Open::root`] and [`Tree::open`] give: [`Error::Privileged`]
    /// and [`Error::NotOwner`] where the tree is another user's and
    /// switching was not asked for. [`Error::Privileged`] too where no
    /// `sudo` is found. [`Error::InvalidRequest`] where the repositories a
    /// tree begins with were given ([`Open::initial_repositories`]): the
    /// tree is there. And what finding a repository that was given by its
    /// short name gives: see [`Open::named_repositories`].
    pub fn open(mut self) -> Result<Orbital> {
        let root = self.root()?;
        self.channels_said()?;
        self.repositories_said()?;
        if self
            .initial
            .as_ref()
            .is_some_and(|initial| !initial.is_empty())
        {
            return Err(Error::InvalidRequest(
                "the repositories a tree begins with".to_string(),
                "the tree is already there, and its trust list is not made to be them: give the \
                 repositories for this open, or change the trust list",
            ));
        }
        if self.access == Access::Writable {
            self.switch(&root)?;
        }
        let tree = self.tree_at(&root, self.access)?;
        // where what is given by its short name is: where the tree's cache
        // says it was last reached, or looked up now
        let security = self.security.unwrap_or(tree.config().security);
        let found = self.found(security, &|name| tree.last_reached(name))?;
        self.orbital(tree, found)
    }

    /// Do what is `asked` of the tree's intent, and open the tree to be
    /// changed: see [`work_out`], which says what comes of what is asked.
    /// This is the tree itself, its trust list and its intent: its
    /// packages are [`Orbital::propose_outcome`].
    ///
    /// - **Where there is no tree,** one is made, with what the Treefiles
    ///   say: what they do not say of the platform is the machine's.
    /// - **Where the tree is to be exactly what its intent says,** it is
    ///   opened to be changed, with the user switched where that was asked
    ///   for. The platform the intent says is the tree's, or that is an
    ///   error. Its security and how many transactions keep what they
    ///   removed are made the intent's, and its trust list is made to be
    ///   the intent's repositories, whatever the tree was said to begin
    ///   with.
    /// - **Where Treefiles are laid over the intent,** the tree's security
    ///   and how many transactions keep what they removed are theirs where
    ///   they say, and their repositories are added to its trust list, or
    ///   are in the place of those it has of the same name. No repository
    ///   is taken away.
    ///
    /// The intent that comes of it is the tree's from then on, with the
    /// values its Treefiles' properties were given.
    ///
    /// # Errors
    ///
    /// What [`work_out`], [`Open::init`] and [`Open::open`] give;
    /// [`Error::InvalidPlatform`] where the tree is for another platform
    /// than is said, or the machine's is not one a tree may be for; and
    /// [`Error::UnfinishedTransaction`] where the tree has a transaction
    /// open, with nothing changed.
    pub fn with_intent(self, asked: &Asked) -> Result<(Orbital, Outcome)> {
        self.not_given()?;
        let root = self.root()?;
        let there = is_tree(&root);
        // what the tree has is read before it is opened, since what comes
        // of it is what it is opened with
        let (recorded, kept) = match there {
            true => recorded(&root)?,
            false => (None, Vec::new()),
        };
        let now = said_time((self.clock)());
        let outcome = work_out(recorded.as_ref(), &kept, asked, &now)?;
        let mut orbital = match &outcome.change {
            Change::Adding(over) if there => self.laid_over(over)?,
            _ => self.with_treefile(&outcome.intent.said)?,
        };
        orbital.record_intent(&outcome)?;
        orbital.tell(recorded.as_ref(), &outcome)?;
        Ok((orbital, outcome))
    }

    /// Open the tree to be changed, and lay `over` over it: see
    /// [`Open::with_intent`].
    fn laid_over(mut self, over: &Treefile) -> Result<Orbital> {
        over.validate()?;
        self.not_given()?;
        self.access = Access::Writable;
        self.initial = None;
        let said = self.security;
        let mut orbital = self.open()?;
        let held = *orbital.tree.config();
        let differs = over.os.is_some_and(|os| os != held.platform.os())
            || over.arch.is_some_and(|arch| arch != held.platform.arch());
        if differs {
            return Err(Error::InvalidPlatform(
                held.platform.to_string(),
                "the tree is for this platform, but the Treefile specifies a different one",
            ));
        }
        let mut state = orbital.tree.state()?;
        if let Some(open) = state.unfinished()? {
            return Err(Error::UnfinishedTransaction(open.to_string()));
        }
        // where what is given by its short name is, before anything changes
        let security = said.unwrap_or(over.security.unwrap_or(held.security));
        let found = over.entries(&state.repositories()?, security, &mut |name| {
            orbital.tree.resolve(&Lazy(&orbital.remote), name)
        })?;
        orbital.tree.set_config(&TreeConfig {
            security: over.security.unwrap_or(held.security),
            history: over.history.unwrap_or(held.history),
            ..held
        })?;
        for entry in &found {
            match state.repository(&entry.repository())? {
                Some(_) => {
                    state.update_repository(entry)?;
                    log::info!("tree repositories: changed {}", entry.repository());
                }
                None => {
                    state.add_repository(entry)?;
                    log::info!("tree repositories: added {}", entry.repository());
                }
            }
        }
        Ok(orbital)
    }

    /// Make the tree, or open it, and make it be exactly what `file` says:
    /// the tree itself and its trust list. Its intent is left as it is:
    /// see [`Open::with_intent`], which records it.
    pub fn with_treefile(mut self, file: &Treefile) -> Result<Orbital> {
        // said before a tree is made or anything of one is changed
        file.validate()?;
        self.not_given()?;
        self.access = Access::Writable;
        if !is_tree(&self.root()?) {
            let machine = Platform::current().ok_or_else(|| {
                Error::InvalidPlatform(
                    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
                    "a tree cannot be created for this machine's platform: set `os` and `arch` in the Treefile",
                )
            });
            let config = match (file.os, file.arch) {
                (Some(os), Some(arch)) => file.config(Platform::new(os, arch)?)?,
                _ => file.config(machine?)?,
            };
            // where what is given by its short name is, before a tree is made
            let security = self.security.unwrap_or(config.security);
            let remote = match self.remote.take() {
                Some(remote) => OnceCell::from(remote),
                None => OnceCell::new(),
            };
            let found = file.found_entries(&Lazy(&remote), security);
            // what reaches outside, and was made to, is the tree's from here
            self.remote = remote.into_inner();
            let (found, records) = found?;
            self.initial = Some(found);
            let orbital = self.init(&config)?;
            orbital.tree.set_repository_records(records);
            return Ok(orbital);
        }
        self.initial = None;
        let said = self.security;
        let mut orbital = self.open()?;
        let held = *orbital.tree.config();
        let differs = file.os.is_some_and(|os| os != held.platform.os())
            || file.arch.is_some_and(|arch| arch != held.platform.arch());
        if differs {
            return Err(Error::InvalidPlatform(
                held.platform.to_string(),
                "the tree is for this platform, but the Treefile specifies a different one",
            ));
        }
        let mut state = orbital.tree.state()?;
        if let Some(open) = state.unfinished()? {
            return Err(Error::UnfinishedTransaction(open.to_string()));
        }
        let config = file.config(held.platform)?;
        // where what is given by its short name is, before anything changes
        let security = said.unwrap_or(config.security);
        let found = file.entries(&state.repositories()?, security, &mut |name| {
            orbital.tree.resolve(&Lazy(&orbital.remote), name)
        })?;
        orbital.tree.set_config(&config)?;
        reconcile(&mut state, &found)?;
        Ok(orbital)
    }

    /// Run the program again under `sudo`, in the place of this one. What
    /// is returned is why that could not be done.
    fn run_again(&self, root: &Path) -> Error {
        let Some(sudo) = find_sudo(self.sudo.as_deref()) else {
            return Error::Privileged(format!("sudo was not found, and {}", root.display()));
        };
        // its own file, with symlinks followed: what is run by its name
        // through the current tree's symlink is run again as what it is
        let program = match std::env::current_exe().and_then(std::fs::canonicalize) {
            Ok(program) => program,
            Err(error) => return error.into(),
        };
        // where sudo will ask for a password, why it asks is said first
        let ready = Command::new(&sudo)
            .args(["-n", "true"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|status| status.success());
        if !ready {
            log::warn!(
                "{} is owned by root: root privileges are required to change it, so sudo will ask for a password",
                root.display()
            );
        }
        // what is run again is told the tree, where the program says how
        let mut arguments: Vec<OsString> = match &self.naming {
            Some(naming) => naming(root),
            None => Vec::new(),
        };
        arguments.extend(std::env::args_os().skip(1));
        sudo_command(&sudo, &program, &arguments).exec().into()
    }

    /// Open the tree at `root`.
    fn tree_at(&self, root: &Path, access: Access) -> Result<Tree> {
        Tree::open(root, access)
    }

    /// Whether the channels to read every repository in, where they were
    /// said, are at least one: said before anything is opened or made.
    fn channels_said(&self) -> Result<()> {
        match &self.channels {
            Some(channels) if channels.is_empty() => Err(Error::InvalidChannel(
                "no channels were given to read the repositories in: at least one is required"
                    .to_string(),
            )),
            _ => Ok(()),
        }
    }

    /// Whether the repositories of what is opened were given, by where
    /// they are or by their short names.
    fn repositories_given(&self) -> bool {
        self.given.is_some() || self.named.is_some()
    }

    /// Whether the repositories of what is opened, where they were given,
    /// are each what an entry may be, and each given once: said before
    /// anything is opened or made.
    fn repositories_said(&self) -> Result<()> {
        let mut listed = std::collections::BTreeSet::new();
        let entries = self.given.iter().flatten();
        for entry in entries {
            entry.validate()?;
            if !listed.insert(entry.repository()) {
                return Err(Error::InvalidRepository(format!(
                    "{} is listed more than once",
                    entry.repository()
                )));
            }
        }
        for named in self.named.iter().flatten() {
            named.validate()?;
            if !listed.insert(named.name.clone()) {
                return Err(Error::InvalidRepository(format!(
                    "{} is listed more than once",
                    named.name
                )));
            }
        }
        Ok(())
    }

    /// That no repositories were given for what is opened: a Treefile says
    /// the tree's repositories, and they are written to its trust list.
    fn not_given(&self) -> Result<()> {
        if self.repositories_given() {
            return Err(Error::InvalidRequest(
                "the repositories".to_string(),
                "they were given for this open only, and a Treefile sets the tree's trust list: open the tree without them to apply a Treefile",
            ));
        }
        Ok(())
    }

    /// The repositories that were given for what is opened, as entries, or
    /// `None` where none were given: those that were given by where they
    /// are, and then those that were given by their short names, each as
    /// one that was added by its short name is, with where it is.
    ///
    /// - One that `kept` has an address for, which is what the tree's cache
    ///   says of where it was last reached, is there: nothing is looked up
    ///   for it.
    /// - Any other is found now, by its publisher's records, as adding one
    ///   by its short name finds it. With them are the records that were
    ///   looked up, each publisher's once, which the tree is given.
    ///
    /// # Errors
    ///
    /// What looking a repository up gives, and [`Error::InvalidRequest`]
    /// where one is to be found and `security` is `offline`, which looks
    /// nothing up.
    fn found(
        &mut self,
        security: crate::tree::Security,
        kept: &dyn Fn(&RepositoryName) -> Option<crate::repository::Address>,
    ) -> Result<Option<(Vec<TrustEntry>, RepositoryRecords)>> {
        if !self.repositories_given() {
            return Ok(None);
        }
        let mut entries = self.given.take().unwrap_or_default();
        let named = self.named.take().unwrap_or_default();
        let mut records = RepositoryRecords::new();
        // what reaches outside is made only if something is looked up, and
        // is the tree's from here
        let remote = match self.remote.take() {
            Some(remote) => OnceCell::from(remote),
            None => OnceCell::new(),
        };
        let mut find = |named: &NamedRepository| -> Result<TrustEntry> {
            if let Some(address) = kept(&named.name) {
                return Ok(named.at(address));
            }
            if security == crate::tree::Security::Offline {
                return Err(Error::InvalidRequest(
                    named.name.to_string(),
                    "a repository is given by its short name by looking up where it is, which is not done with the security `offline`, and the tree has not kept where it was last found: give its address instead",
                ));
            }
            let publisher = &named.name.publisher;
            if !records.contains_key(publisher) {
                let looked_up = crate::tree::repository_records(&Lazy(&remote), publisher)?;
                records.insert(publisher.clone(), looked_up);
            }
            let records = records.get(publisher).map_or(&[][..], Vec::as_slice);
            Ok(named.at(crate::repository::find(&named.name, records)?))
        };
        let found: Result<Vec<TrustEntry>> = named.iter().map(&mut find).collect();
        self.remote = remote.into_inner();
        entries.extend(found?);
        Ok(Some((entries, records)))
    }

    fn orbital(
        self,
        mut tree: Tree,
        found: Option<(Vec<TrustEntry>, RepositoryRecords)>,
    ) -> Result<Orbital> {
        tree.set_progress(self.progress);
        tree.set_security(self.security);
        if let Some(channels) = self.channels
            && !channels.is_empty()
        {
            // at least one, so it is not refused
            let _ = tree.set_channels(Some(channels.into_iter().collect()));
        }
        if let Some((entries, records)) = found {
            tree.set_repositories(Some(entries))?;
            tree.set_repository_records(records);
        }
        Ok(Orbital {
            tree,
            remote: match self.remote {
                Some(remote) => OnceCell::from(remote),
                None => OnceCell::new(),
            },
            chooser: self.chooser,
            clock: self.clock,
            registry: self.registry,
            fetched: OnceCell::new(),
        })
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

/// Whether this was run by `sudo` for somebody: it is root, and `sudo` says
/// who asked. The registry of trees is of who asked, so what is run for them
/// neither reads one nor writes one.
pub fn on_behalf() -> bool {
    // SAFETY: geteuid takes nothing, changes nothing and cannot fail.
    let root = unsafe { libc::geteuid() } == 0;
    root && std::env::var_os("SUDO_UID").is_some_and(|uid| uid != "0")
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

/// Make the trust list be `declared`, whole or not at all: see
/// [`State::set_repositories`].
fn reconcile(state: &mut State, declared: &[TrustEntry]) -> Result<()> {
    for change in state.set_repositories(declared)? {
        log::info!("tree repositories: {} {}", change.done, change.repository);
    }
    Ok(())
}

/// The intent the tree at `root` has, and the values it kept for the
/// properties of its Treefiles, read without opening the tree.
fn recorded(root: &Path) -> Result<(Option<Intent>, Vec<Setting>)> {
    let path = root
        .join(crate::tree::DATA_DIR)
        .join(crate::tree::STATE_FILE);
    let state = State::open(&path, Access::ReadOnly)?;
    let intent = state.intent()?.map(Intent::read).transpose()?;
    Ok((intent, state.config(PROPERTIES)?))
}

/// The properties of the Treefiles the intent of the tree at `root` is
/// from, each once, in the order of their names: what a value can be given
/// for where no Treefile is. None, where there is no tree, it has no
/// intent, or a Treefile of it cannot be evaluated again.
pub fn recorded_properties(root: &Path) -> Vec<super::treefile::Property> {
    let found = || -> Result<Vec<super::treefile::Property>> {
        if !is_tree(root) {
            return Ok(Vec::new());
        }
        let Some(intent) = recorded(root)?.0 else {
            return Ok(Vec::new());
        };
        super::intent::properties_of(&intent)
    };
    found().unwrap_or_default()
}

/// The error for setting or unsetting what the machine is.
fn not_set() -> Error {
    Error::InvalidTree(
        "the namespace `sys` is what the machine is: it is found, and is not set".to_string(),
    )
}

/// A time as it is recorded: as RFC 3339 says it, to the second.
fn said_time(time: OffsetDateTime) -> String {
    time.replace_nanosecond(0)
        .ok()
        .and_then(|time| {
            time.format(&time::format_description::well_known::Rfc3339)
                .ok()
        })
        .unwrap_or_default()
}

/// The contents of an archive, given only where a file is the one that was
/// installed: a package that was taken into a tree from an older one has
/// the digests of what was in the tree, which an archive of its name may
/// not have.
struct AsInstalled<R>(Archive<R>);

impl<R: std::io::Read + std::io::Seek> Contents for AsInstalled<R> {
    fn write(&mut self, file: &crate::File, out: &mut dyn std::io::Write) -> Result<()> {
        let same = self.0.manifest().contents().any(|action| {
            matches!(action, crate::Action::File(has)
                if has.path == file.path && has.digest == file.digest)
        });
        if !same {
            return Err(Error::Io(std::io::Error::other(format!(
                "{}: the package's archive does not have the file that was installed",
                file.path
            ))));
        }
        self.0.read_file(&file.path, out)
    }
}

/// Orbital on one tree.
pub struct Orbital {
    pub(super) tree: Tree,
    /// What reaches outside the tree: the one that was given, or the
    /// standard one, made the first time something has to reach outside.
    remote: OnceCell<Box<dyn Remote>>,
    pub(super) chooser: RefCell<Option<Box<dyn Chooser>>>,
    clock: Box<dyn Fn() -> OffsetDateTime>,
    /// Where the registry of trees is, where it is not the user's.
    registry: Option<PathBuf>,
    /// Where packages that were given by a URL are fetched to: it goes
    /// when this does.
    fetched: OnceCell<tempfile::TempDir>,
}

impl std::fmt::Debug for Orbital {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Orbital({})", self.tree.root().display())
    }
}

impl Orbital {
    /// To open the tree at a path, or to make one there.
    pub fn at(path: impl Into<PathBuf>) -> Open {
        Open::new(Which::At(path.into()))
    }

    /// To open the current tree of the user's registry.
    pub fn current() -> Open {
        Open::new(Which::Current)
    }

    /// To open the tree the program that is running is in: its file is
    /// `<root>/bin/<name>`.
    pub fn of_program() -> Open {
        Open::new(Which::OfProgram)
    }

    /// To open the tree a program acts on when none is named to it: the
    /// tree it is in, and for a program that is in no tree, the current
    /// tree of the user's registry. This is what `ops` opens.
    pub fn for_program() -> Open {
        Open::new(Which::ForProgram)
    }

    /// The tree.
    pub fn tree(&self) -> &Tree {
        &self.tree
    }

    /// Where the tree is.
    pub fn path(&self) -> &Path {
        self.tree.root()
    }

    // --- changing packages ---

    /// Propose installing `targets`: packages that are asked for by name,
    /// and packages that are given as a file or by a URL, together. See
    /// [`propose_with`](super::foundation::propose_with) for how one that
    /// is given takes part.
    ///
    /// One that names a version, a release or a build, is installed at that
    /// version: where another build of the package is installed, it is
    /// replaced by the one that is named, whether that is newer or older.
    /// This is how a package is moved to a version that is chosen, and an
    /// update is not: an update names no version.
    ///
    /// One at a URL is fetched now, to a place that is kept for as long as
    /// this is, and is this's to delete.
    pub fn propose_install(&self, targets: &[InstallTarget]) -> Result<Proposal> {
        let mut requests = Vec::new();
        let mut brought = Vec::new();
        for target in targets {
            match target {
                InstallTarget::Package(request) => requests.push(request.clone()),
                // a file is opened where it is, and nothing is made for it
                InstallTarget::File(path) => brought.push(bring_file(path)?),
                InstallTarget::Url(url) => brought.push(self.bring(url)?),
            }
        }
        // read once, for the names and for the solving
        let catalog = Catalog::of(&self.tree)?;
        let jobs = install_jobs_in(
            &catalog,
            &requests,
            chooser_of(&mut self.chooser.borrow_mut()),
        )?;
        propose_from(&self.tree, catalog, &jobs, &brought)
    }

    /// Bring a package that was given as a file or by a URL.
    fn bring(&self, given: &str) -> Result<Brought> {
        let dir = match self.fetched.get() {
            Some(dir) => dir,
            None => {
                let made = tempfile::tempdir()?;
                self.fetched.get_or_init(|| made)
            }
        };
        bring(&Lazy(&self.remote), given, dir.path())
    }

    /// Propose removing the packages `names` name, and with
    /// [`Dependents::Remove`] what needs each too.
    pub fn propose_remove(&self, names: &[Reference], dependents: Dependents) -> Result<Proposal> {
        let mut chooser = self.chooser.borrow_mut();
        let jobs = remove_jobs(&self.tree, names, dependents, chooser_of(&mut chooser))?;
        propose_with(&self.tree, &jobs, &[])
    }

    /// Propose updating the packages `names` name, or with none, every
    /// installed package: each is moved to the best there is to install of
    /// it. No version is named, and none can be: a package is moved to a
    /// version that is chosen by installing that version.
    pub fn propose_update(&self, names: &[Reference]) -> Result<Proposal> {
        let jobs = update_jobs(
            &self.tree,
            names,
            chooser_of(&mut self.chooser.borrow_mut()),
        )?;
        propose_with(&self.tree, &jobs, &[])
    }

    /// Propose that the tree have exactly the packages a Treefile lists
    /// and what they need: see [`propose_exactly`]. Nothing is refreshed.
    pub fn propose_treefile(&self, file: &Treefile) -> Result<Proposal> {
        propose_exactly(&self.tree, &file.requirements()?)
    }

    /// Make the tree's packages be what a Treefile lists: refreshed,
    /// proposed, and applied. The tree is one that was opened with the
    /// file: see [`Open::with_treefile`].
    ///
    /// A repository that cannot be refreshed does not stop it: what the
    /// tree has of it is used, and a package that cannot be had is the
    /// error.
    pub fn apply_treefile(&mut self, file: &Treefile) -> Result<Applied> {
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
    pub fn apply(&mut self, proposal: &Proposal) -> Result<Applied> {
        let now = (self.clock)();
        apply(&mut self.tree, &Lazy(&self.remote), proposal, now)
    }

    /// Install `targets`: proposed, and applied.
    pub fn install(&mut self, targets: &[InstallTarget]) -> Result<Applied> {
        let proposal = self.propose_install(targets)?;
        self.apply(&proposal)
    }

    /// Remove the packages `names` name: proposed, and applied.
    pub fn remove(&mut self, names: &[Reference], dependents: Dependents) -> Result<Applied> {
        let proposal = self.propose_remove(names, dependents)?;
        self.apply(&proposal)
    }

    /// Update the packages `names` name, or with none, every installed
    /// package: proposed, and applied.
    pub fn update(&mut self, names: &[Reference]) -> Result<Applied> {
        let proposal = self.propose_update(names)?;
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
        retry(&mut self.tree, &Lazy(&self.remote), id, now)
    }

    /// Close an open transaction as it stands.
    pub fn abandon(&mut self, id: &TransactionId) -> Result<()> {
        self.tree.abandon(id)
    }

    // --- what is in the tree, against what is installed ---

    /// Look at the installed packages `names` name, or at every one where
    /// none is named, against what the tree's database says each has: see
    /// [`Tree::verify`]. Nothing is changed.
    pub fn verify(&self, names: &[Reference]) -> Result<Vec<Issue>> {
        let mut held = super::names::Held::of(&self.tree);
        let mut resolved = Vec::new();
        for name in names {
            resolved.push(held.resolve(name, chooser_of(&mut self.chooser.borrow_mut()))?);
        }
        self.tree.verify(&resolved)
    }

    /// Put right what [`Orbital::verify`] finds for `names`: see
    /// [`Tree::repair`].
    ///
    /// A package with a file to write again has its archive taken from the
    /// cache, or fetched from a repository and verified as one that is
    /// installed is: see [`obtain`]. Where that archive cannot be got, or
    /// its file is not the one that was installed, the file is not written,
    /// and is given back with why. The rest is put right all the same.
    ///
    /// # Errors
    ///
    /// Those of [`Tree::repair`], before anything is changed.
    pub fn repair(&mut self, names: &[Reference]) -> Result<Repaired> {
        self.tree.writable()?;
        let issues = self.verify(names)?;
        // What a template wrote is put right by configuring its package
        // again, once the package's own files are as they are to be: the
        // template is one of them.
        let (written, issues): (Vec<Issue>, Vec<Issue>) = issues
            .into_iter()
            .partition(|issue| issue.kind == Some(crate::tree::Kind::Template));
        let mut done = self.repair_files(&issues)?;
        let mut packages: Vec<PackageName> =
            written.iter().map(|issue| issue.package.clone()).collect();
        packages.sort();
        packages.dedup();
        for package in packages {
            let name = Reference {
                publisher: Some(package.publisher.clone()),
                name: package.name.clone(),
            };
            let theirs = written.iter().filter(|issue| issue.package == package);
            match self.configure(&[name]) {
                Ok(_) => done.repaired.extend(theirs.cloned()),
                Err(error) => done
                    .unrepaired
                    .extend(theirs.map(|issue| crate::tree::Unrepaired {
                        issue: issue.clone(),
                        why: format!("its package could not be configured: {error}"),
                    })),
            }
        }
        done.repaired.sort();
        Ok(done)
    }

    /// Put right what is wrong with the files packages have, from their
    /// archives: see [`Orbital::repair`].
    fn repair_files(&mut self, issues: &[Issue]) -> Result<Repaired> {
        let now = (self.clock)();
        let (tree, remote) = (&self.tree, Lazy(&self.remote));
        tree.repair(issues, &mut |manifest| {
            let got = (|| -> Result<Box<dyn Contents>> {
                let id = manifest.header().id()?;
                let obtained = obtain(tree, &remote, &[id], now)?;
                let path = &obtained
                    .first()
                    .ok_or_else(|| {
                        Error::NoSuchPackage(manifest.header().package_name().to_string())
                    })?
                    .path;
                let file = std::fs::File::open(path).map_err(crate::error::io_at(path))?;
                Ok(Box::new(AsInstalled(Archive::open(file)?)))
            })();
            got.map_err(|error| match error {
                // neither in the cache nor in the copies of metadata the
                // tree has, which may be old or cleared
                Error::NoSuchPackage(_) => "its package is not in the cache or in the tree's \
                                            copy of any repository's metadata: run `ops refresh` \
                                            and repair again"
                    .to_string(),
                error => format!("its package could not be fetched: {error}"),
            })
        })
    }

    // --- what a tree is told ---

    /// Everything the tree was told that is no package and no repository,
    /// each with its namespace, in the order of the namespaces and then of
    /// the names: see [`State::settings`].
    ///
    /// The namespace [`TREE`] is what the tree is opened with, whether or
    /// not its database says all of it yet.
    pub fn settings(&self) -> Result<Vec<(String, Setting)>> {
        let mut all: Vec<(String, Setting)> = self
            .tree
            .state()?
            .settings()?
            .into_iter()
            .filter(|(namespace, _)| namespace != TREE)
            .collect();
        let mut tree = self.tree.config().settings();
        tree.sort();
        all.extend(tree.into_iter().map(|setting| (TREE.to_string(), setting)));
        // what the machine is is found, and is not what was kept
        all.retain(|(namespace, _)| namespace != SYS);
        let machine = Facts::gather().settings();
        all.extend(
            machine
                .into_iter()
                .map(|setting| (SYS.to_string(), setting)),
        );
        all.sort();
        Ok(all)
    }

    /// Tell the tree `setting` in `namespace`, in place of what it had
    /// there of that name. In the namespace [`PROPERTIES`] it is the value
    /// of a property, which the next Treefile that is applied has where it
    /// is given none.
    ///
    /// # Errors
    ///
    /// [`Error::ReadOnly`] if the tree was opened to read.
    ///
    /// **The namespace [`TREE`] is what the tree itself is,** and is held
    /// to what a tree may be: `security` is `default` or `offline`, and
    /// `history` a number from 0 to 65535, or it is
    /// [`Error::InvalidTree`]. `os` and `arch` are what a tree is for, and
    /// are not changed: either is [`Error::InvalidPlatform`] unless it is
    /// what the tree is already. Any other name is [`Error::InvalidTree`].
    pub fn set(&mut self, namespace: &str, setting: &Setting) -> Result<()> {
        self.tree.writable()?;
        if namespace == SYS {
            return Err(not_set());
        }
        if namespace != TREE {
            return self.tree.state()?.set(namespace, setting);
        }
        let mut config = *self.tree.config();
        match setting.name.as_str() {
            "security" => config.security = TreeConfig::security_of(&setting.value)?,
            "history" => config.history = TreeConfig::history_of(&setting.value)?,
            "os" | "arch" => {
                let held = match setting.name.as_str() {
                    "os" => config.platform.os().to_string(),
                    _ => config.platform.arch().to_string(),
                };
                if held != setting.value {
                    return Err(Error::InvalidPlatform(
                        setting.value.clone(),
                        "the tree was created for a different platform, which cannot be changed",
                    ));
                }
            }
            other => {
                return Err(Error::InvalidTree(format!(
                    "the tree's configuration has no setting `{other}`: it has os, arch, security and history"
                )));
            }
        }
        self.tree.set_config(&config)
    }

    /// Take out what the tree was told in `namespace` by `name`: whether
    /// there was anything.
    ///
    /// # Errors
    ///
    /// [`Error::ReadOnly`] if the tree was opened to read.
    ///
    /// **In the namespace [`TREE`] a setting is not taken out:** it is made
    /// what a new tree has, and whether that changed it is what is given.
    /// `os` and `arch` are what a tree is for, and are
    /// [`Error::InvalidPlatform`] to unset.
    pub fn unset(&mut self, namespace: &str, name: &str) -> Result<bool> {
        self.tree.writable()?;
        if namespace == SYS {
            return Err(not_set());
        }
        if namespace != TREE {
            return self.tree.state()?.unset(namespace, name);
        }
        let was = *self.tree.config();
        let new = TreeConfig::new(was.platform)?;
        let mut config = was;
        match name {
            "security" => config.security = new.security,
            "history" => config.history = new.history,
            "os" | "arch" => {
                return Err(Error::InvalidPlatform(
                    was.platform.to_string(),
                    "the platform a tree was created for cannot be unset",
                ));
            }
            other => {
                return Err(Error::InvalidTree(format!(
                    "the tree's configuration has no setting `{other}`: it has os, arch, security and history"
                )));
            }
        }
        self.tree.set_config(&config)?;
        Ok(config != was)
    }

    // --- the tree's intent ---

    /// The tree's intent, if it has one: what the Treefiles that were
    /// applied to it said, as one.
    pub fn intent(&self) -> Result<Option<Intent>> {
        self.tree.state()?.intent()?.map(Intent::read).transpose()
    }

    /// The values the tree kept for the properties of its Treefiles: what
    /// they were given, in the order of their names.
    pub fn properties(&self) -> Result<Vec<Setting>> {
        self.tree.state()?.config(PROPERTIES)
    }

    /// Work out what comes of what is `asked` of this tree's intent, and
    /// change nothing: see [`work_out`]. This is to see what applying
    /// would do.
    pub fn plan_intent(&self, asked: &Asked) -> Result<Outcome> {
        let now = said_time((self.clock)());
        work_out(self.intent()?.as_ref(), &self.properties()?, asked, &now)
    }

    /// Make the tree's intent, and the values it keeps for the properties
    /// of its Treefiles, be what `outcome` has: what [`Open::with_intent`]
    /// does, for a tree that was made what is said another way.
    ///
    /// # Errors
    ///
    /// [`Error::ReadOnly`] if the tree was opened to read.
    pub fn record_intent(&mut self, outcome: &Outcome) -> Result<()> {
        self.tree.writable()?;
        let mut state = self.tree.state()?;
        state.set_intent(Some(&outcome.intent.record()))?;
        state.set_config(PROPERTIES, &outcome.keep)
    }

    /// Tell the tree what the Treefiles of `outcome` say it is told, by
    /// namespace: its intent before was `before`.
    ///
    /// - Where the tree is made exactly what its intent says, each
    ///   namespace the intent says is made exactly what it says, and one
    ///   that the intent said before and says no more is left with
    ///   nothing.
    /// - Where Treefiles are laid over the intent, what they say is added
    ///   to each namespace, and is in the place of what was said of the
    ///   same name.
    ///
    /// A namespace that no Treefile says is left as it is.
    fn tell(&mut self, before: Option<&Intent>, outcome: &Outcome) -> Result<()> {
        let mut state = self.tree.state()?;
        match &outcome.change {
            Change::Exactly => {
                let said = &outcome.intent.said.config;
                for (namespace, settings) in said {
                    state.set_config(namespace, settings)?;
                }
                let was = before.map(|intent| &intent.said.config);
                for namespace in was.into_iter().flat_map(|was| was.keys()) {
                    if !said.contains_key(namespace) {
                        state.set_config(namespace, &[])?;
                    }
                }
            }
            Change::Adding(over) => {
                for (namespace, settings) in &over.config {
                    for setting in settings {
                        state.set(namespace, setting)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Leave the tree with no intent, and with nothing kept for the
    /// properties of its Treefiles. The tree is otherwise as it was.
    /// Whether it had an intent is what is given.
    ///
    /// # Errors
    ///
    /// [`Error::ReadOnly`] if the tree was opened to read.
    pub fn clear_intent(&mut self) -> Result<bool> {
        self.tree.writable()?;
        let mut state = self.tree.state()?;
        let had = state.intent()?.is_some();
        state.set_intent(None)?;
        state.set_config(PROPERTIES, &[])?;
        Ok(had)
    }

    /// Propose what `outcome` is to do to the tree's packages. Nothing is
    /// refreshed.
    ///
    /// - [`Change::Exactly`]: that the tree have exactly the packages its
    ///   intent lists and what they need. See [`propose_exactly`].
    /// - [`Change::Adding`]: that it have the packages that were laid over
    ///   its intent, each as it is asked for there, with nothing removed
    ///   for not being listed.
    pub fn propose_outcome(&self, outcome: &Outcome) -> Result<Proposal> {
        match &outcome.change {
            Change::Exactly => self.propose_treefile(&outcome.intent.said),
            Change::Adding(over) => {
                over.validate()?;
                let targets: Vec<InstallTarget> = over
                    .packages
                    .iter()
                    .map(|request| InstallTarget::Package(request.clone()))
                    .collect();
                self.propose_install(&targets)
            }
        }
    }

    // --- reading ---

    /// What is installed, in the order of the names.
    pub fn installed(&self) -> Result<Vec<Installed>> {
        self.tree.state()?.installed()
    }

    /// The trust snapshot the tree has for a publisher, if it has one, and
    /// whether it has run out: see [`Tree::snapshot`]. Nothing is looked
    /// up.
    pub fn snapshot(&self, publisher: &opki::Domain) -> Result<Option<crate::tree::Snapshot>> {
        self.tree.snapshot(publisher, (self.clock)())
    }

    /// Write the tree's configuration again, as `config`: see
    /// [`Tree::set_config`]. The platform is what a tree is for, and is
    /// not changed.
    pub fn set_config(&mut self, config: &TreeConfig) -> Result<()> {
        self.tree.set_config(config)
    }

    /// How every name stands.
    pub fn available(&self) -> Result<Vec<PackageStatus>> {
        available(&self.tree)
    }

    /// How a name stands.
    pub fn status(&self, name: &Reference) -> Result<PackageStatus> {
        let name = resolve(&self.tree, name, chooser_of(&mut self.chooser.borrow_mut()))?;
        status(&self.tree, &name)
    }

    /// The releases of a name: what is installed of it and what there is
    /// to install, with the builds of one release taken together. The name
    /// is resolved as [`Orbital::status`] resolves it.
    ///
    /// # Errors
    ///
    /// [`Error::NoSuchPackage`] where nothing of the name is installed and
    /// no repository of the trust list has it.
    pub fn releases(&self, name: &Reference) -> Result<Releases> {
        let name = resolve(&self.tree, name, chooser_of(&mut self.chooser.borrow_mut()))?;
        releases(&self.tree, &name)
    }

    /// The releases of every name that is installed or that there is to
    /// install and is what `query` asks for, in the order of the names: see
    /// [`search`](super::foundation::search).
    pub fn search(&self, query: &Query) -> Result<Vec<Releases>> {
        search(&self.tree, query)
    }

    /// The installed packages that are what `query` asks for, in the order
    /// of the names.
    pub fn installed_matching(&self, query: &Query) -> Result<Vec<Installed>> {
        installed_matching(&self.tree, query)
    }

    /// The installed package that has the file at `path`, or `None` where
    /// the path is not in this tree or no package has a file there: see
    /// [`owner_of`](super::foundation::owner_of).
    pub fn owner_of(&self, path: &Path) -> Result<Option<PackageName>> {
        owner_of(&self.tree, path)
    }

    /// The installed package the program that is running belongs to: the
    /// one that has the program's own file, with symlinks followed. `None`
    /// where the program is not in this tree, or is a file no package put
    /// there.
    pub fn own_package(&self) -> Result<Option<PackageName>> {
        self.owner_of(&std::env::current_exe()?)
    }

    /// The header of the package a name names.
    pub fn info(&self, name: &Reference) -> Result<Header> {
        let name = resolve(&self.tree, name, chooser_of(&mut self.chooser.borrow_mut()))?;
        info(&self.tree, &name)
    }

    /// What the installed package a name names has in the tree.
    pub fn contents(&self, name: &Reference) -> Result<Manifest> {
        let name = resolve_installed(&self.tree, name, chooser_of(&mut self.chooser.borrow_mut()))?;
        contents(&self.tree, &name)
    }

    // --- the rest ---

    /// Refresh the tree.
    pub fn refresh(&mut self) -> Result<RefreshReport> {
        let now = (self.clock)();
        self.tree.refresh(&Lazy(&self.remote), now)
    }

    /// Freeze the installed packages `names` name, so that each stays as
    /// it is: whether each was changed by this.
    pub fn freeze(&mut self, names: &[Reference]) -> Result<Vec<bool>> {
        self.frozen(names, true)
    }

    /// Thaw the installed packages `names` name: whether each was changed
    /// by this.
    pub fn thaw(&mut self, names: &[Reference]) -> Result<Vec<bool>> {
        self.frozen(names, false)
    }

    fn frozen(&mut self, names: &[Reference], frozen: bool) -> Result<Vec<bool>> {
        self.tree.writable()?;
        let mut changed = Vec::new();
        // what is installed is read once, and the state opened once
        let mut held = super::names::Held::of(&self.tree);
        let mut state = self.tree.state()?;
        for name in names {
            let name = held.resolve(name, chooser_of(&mut self.chooser.borrow_mut()))?;
            changed.push(state.set_frozen(&name, frozen)?);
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

    /// The tree's repositories, in the order they come: the trust list,
    /// or where repositories were given for what was opened
    /// ([`Open::repositories`]), those, and nothing of the trust list.
    pub fn repositories(&self) -> Result<Vec<TrustEntry>> {
        self.tree.repositories()
    }

    /// That the trust list may be changed through this: it may not where
    /// repositories were given for what was opened, which are not the trust
    /// list and are not written to it.
    fn trust_list(&self, repository: &RepositoryName) -> Result<()> {
        self.tree.writable()?;
        if self.tree.repositories_given() {
            return Err(Error::InvalidRequest(
                repository.to_string(),
                "the repositories were given for this open only, and the tree's trust list is not changed through it: open the tree without them to change its trust list",
            ));
        }
        Ok(())
    }

    /// Where the repository `repository` is, by the records its publisher
    /// has in DNS, looked up now: see [`Tree::resolve`]. It is how a
    /// repository is added by its short name: what is found is the address
    /// of a [`TrustEntry::named`].
    ///
    /// # Errors
    ///
    /// What [`Tree::resolve`] gives, and [`Error::InvalidRequest`] where
    /// the tree's security is `offline`, which looks nothing up.
    pub fn resolve_repository(
        &self,
        repository: &RepositoryName,
    ) -> Result<crate::repository::Address> {
        if self.tree.security() == crate::tree::Security::Offline {
            return Err(Error::InvalidRequest(
                repository.to_string(),
                "a repository is added by its short name by looking up where it is, which is not \
                 done with the security `offline`: give its address instead",
            ));
        }
        self.tree.resolve(&Lazy(&self.remote), repository)
    }

    /// Add a repository to the trust list.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidRequest`] where repositories were given for what
    /// was opened: the trust list is not changed through it. The same is
    /// so of changing one and of taking one out.
    pub fn add_repository(&mut self, entry: &TrustEntry) -> Result<()> {
        self.trust_list(&entry.repository())?;
        self.tree.state()?.add_repository(entry)
    }

    /// Change a repository of the trust list.
    pub fn update_repository(&mut self, entry: &TrustEntry) -> Result<()> {
        self.trust_list(&entry.repository())?;
        self.tree.state()?.update_repository(entry)
    }

    /// Take a repository out of the trust list.
    pub fn remove_repository(&mut self, repository: &RepositoryName) -> Result<TrustEntry> {
        self.trust_list(repository)?;
        self.tree.state()?.remove_repository(repository)
    }

    /// Destroy the tree: see [`Tree::destroy`]. A tree that the registry
    /// has is then forgotten there, as [`Registry::forget`] does it: where
    /// it is the current tree, the first of the rest is made current, and
    /// the current tree that is the only one is not destroyed, which is
    /// [`Error::InvalidRequest`], with nothing deleted.
    pub fn destroy(self) -> Result<()> {
        // whether the tree may be destroyed, and forgotten, is said before
        // anything is deleted
        self.tree.writable()?;
        let registered = registered(&self.registry, self.tree.root())?;
        self.tree.destroy()?;
        forget(registered)
    }

    /// Destroy the tree and everything in its directory: see
    /// [`Tree::purge`]. It is forgotten in the registry as
    /// [`Orbital::destroy`] forgets it.
    pub fn purge(self) -> Result<()> {
        // whether the tree may be destroyed, and forgotten, is said before
        // anything is deleted
        self.tree.purgeable()?;
        let registered = registered(&self.registry, self.tree.root())?;
        self.tree.purge()?;
        forget(registered)
    }

    // --- without installing ---

    /// Fetch the package each of `requests` asks for into `dir`, for
    /// `platform`, or for what the tree is for: see
    /// [`fetch`](super::foundation::fetch()). A name without a publisher is resolved
    /// among what the tree has to install.
    pub fn fetch(
        &self,
        requests: &[Request],
        platform: Option<Platform>,
        dir: &Path,
    ) -> Result<Vec<PathBuf>> {
        let mut requirements = Vec::new();
        // read once, and only if a name has to be looked for
        let mut catalog = None;
        for request in requests {
            let name = match request.reference.package_name() {
                Some(name) => name,
                None => {
                    let catalog = match &catalog {
                        Some(catalog) => catalog,
                        None => catalog.insert(Catalog::of(&self.tree)?),
                    };
                    resolve_in(
                        catalog,
                        &request.reference,
                        chooser_of(&mut self.chooser.borrow_mut()),
                    )?
                }
            };
            requirements.push(request.requirement(name));
        }
        let platform = platform.unwrap_or(self.tree.config().platform);
        let now = (self.clock)();
        fetch(
            &self.tree,
            &Lazy(&self.remote),
            &requirements,
            platform,
            dir,
            now,
        )
    }

    /// Verify an archive that is in no tree: see [`verify_archive`].
    pub fn verify_archive(&self, path: &Path) -> Result<Id> {
        verify_archive(&Lazy(&self.remote), path, (self.clock)())
    }

    // --- a repository of the trust list ---

    /// A repository of the trust list, or of those that were given for
    /// what was opened where they were, to read what it has and to change
    /// it: see [`TrustedRepository`].
    ///
    /// # Errors
    ///
    /// [`Error::NoSuchRepository`] where the tree's repositories have none
    /// of the name.
    pub fn repository(&self, name: &RepositoryName) -> Result<TrustedRepository<'_>> {
        TrustedRepository::of(&self.tree, &self.remote, name, (self.clock)())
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
    // the registry is of who asked: what sudo runs for them leaves it, and
    // the tree is then listed there as one that is gone
    if on_behalf() && said.is_none() {
        return Ok(None);
    }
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

/// Forget a tree that was destroyed: once it is gone, so that one that
/// could not be destroyed is still known. Where it was the current tree,
/// another is made current.
fn forget(registered: Option<(Registry, crate::Name)>) -> Result<()> {
    if let Some((mut registry, name)) = registered {
        registry.forget(&name)?;
        log::info!("unregistered tree {name}");
    }
    Ok(())
}

/// The chooser, to ask.
pub(super) fn chooser_of(chooser: &mut Option<Box<dyn Chooser>>) -> Option<&mut dyn Chooser> {
    match chooser {
        Some(chooser) => Some(&mut **chooser),
        None => None,
    }
}
