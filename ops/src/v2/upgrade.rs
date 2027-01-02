//! Making a tree of the old orbital one of this orbital, where it is.
//!
//! What the tree is to be is made beside what it is, and put in its place
//! when it is ready:
//!
//! 0. **Found.** Where each repository that is given by its short name is
//!    is looked up, before anything is staged: one that is not found stops
//!    the upgrade with the tree as it was.
//! 1. **Staged.** The old state is read, and each package made one this
//!    orbital records. A tree's own directory is made at `.ops-upgrade/.ops`
//!    in the tree, with the tree's platform, the repositories that were
//!    given, and every package recorded as installed. Nothing of the tree
//!    is changed by this: `.ops-upgrade` is a tree of its own, with no files,
//!    that says what this one has.
//! 2. **Made ready.** What is staged is a tree, and is opened as one: its
//!    repositories are refreshed, and what an update needs is fetched into
//!    its cache. What fails here leaves the tree as the old orbital had it,
//!    and what was staged is thrown away.
//! 3. **Adopted.** `.ops` is renamed `.ops-v2`, and what was staged is
//!    renamed `.ops`. From here the tree is this orbital's, and what was
//!    fetched is in its cache.
//!
//! No file a package installed is touched by any of it.

use super::{
    adopt::{Adoption, adopt},
    bolt::Result,
    state::Kept,
};
use orbital::{
    Arch, Os, Platform,
    engine::{Open, Orbital, RepositoryRecords, Treefile, foundation::obtain},
    tree::{Remote, Security, TransactionId, TreeConfig, TrustEntry},
};
use std::path::{Path, PathBuf};

/// A tree's own directory, where the old orbital had it and this one has it.
const DATA: &str = ".ops";
/// Where what the old orbital had is kept, once the tree is adopted.
pub const KEPT: &str = ".ops-v2";
/// Where what the tree is to be is made: a tree of its own.
const STAGING: &str = ".ops-upgrade";

/// What is at a path.
#[derive(Debug, PartialEq, Eq)]
pub enum Found {
    /// A tree of the old orbital.
    Old,
    /// A tree of this orbital.
    Current,
    /// No tree, or one that is neither.
    Neither,
}

/// What is at `root`: told by the state a tree keeps, which was a bbolt file
/// and is an SQLite one.
pub fn found(root: &Path) -> Found {
    let mut start = [0u8; 20];
    let read = std::fs::File::open(root.join(DATA).join("state.db"))
        .and_then(|mut file| std::io::Read::read_exact(&mut file, &mut start));
    match read {
        Ok(()) if start.starts_with(b"SQLite format 3\0") => Found::Current,
        // bbolt's magic, after the header of its first page
        Ok(()) if start[16..] == [0xED, 0xDA, 0x0C, 0xED] => Found::Old,
        _ => Found::Neither,
    }
}

/// The platform a tree of the old orbital is for: what its `tree.pkl` says,
/// read as the two lines it is written as and not evaluated, since its
/// schema is the old orbital's. What it does not say is this machine's, as
/// it was for the old orbital.
pub fn platform(root: &Path) -> Result<Platform> {
    let text = std::fs::read_to_string(root.join(DATA).join("tree.pkl")).unwrap_or_default();
    let said = |field: &str| -> Option<String> {
        text.lines().find_map(|line| {
            let value = line.trim().strip_prefix(field)?.trim_start();
            let value = value.strip_prefix('=')?.trim();
            Some(value.strip_prefix('"')?.split('"').next()?.to_string())
        })
    };
    let machine = Platform::current();
    let os: Os = match (said("os"), machine) {
        (Some(os), _) => os
            .parse()
            .map_err(|error: orbital::Error| error.to_string())?,
        (None, Some(machine)) => machine.os(),
        (None, None) => {
            return Err(
                "its tree.pkl says no os, and this machine's is none this orbital has".to_string(),
            );
        }
    };
    let arch: Arch = match (said("arch"), machine) {
        (Some(arch), _) => arch
            .parse()
            .map_err(|error: orbital::Error| error.to_string())?,
        (None, Some(machine)) => machine.arch(),
        (None, None) => {
            return Err(
                "its tree.pkl says no arch, and this machine's is none this orbital has"
                    .to_string(),
            );
        }
    };
    Platform::new(os, arch).map_err(|error| error.to_string())
}

/// Take the old orbital's lock on the tree at `root`: the lock on `.lock` in
/// the tree's own directory that it takes to change a tree. It is not
/// waited for: a tree that is being changed is not one to upgrade now.
///
/// The old orbital deletes the file when it is done, so it is made where it
/// is not there. It is left where it is: once the tree is adopted it is in
/// what is kept of the old orbital, with the rest.
fn locked(root: &Path) -> Result<std::fs::File> {
    let path = root.join(DATA).join(".lock");
    let file = std::fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(|error| format!("{}: {error}", path.display()))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(std::fs::TryLockError::WouldBlock) => {
            Err("it is in use by another ops: upgrade it when that has finished".to_string())
        }
        Err(std::fs::TryLockError::Error(error)) => Err(format!("{}: {error}", path.display())),
    }
}

/// What a tree is to be, made beside what it is.
#[derive(Debug)]
pub struct Staged {
    root: PathBuf,
    /// The old orbital's lock on the tree, which is held from before its
    /// state is read until this is done with: an `ops` of the old orbital
    /// that is run meanwhile waits, and changes nothing that was read.
    _lock: std::fs::File,
    /// What was found on the way that the user is told.
    pub notes: Vec<String>,
    /// How many packages are recorded.
    pub packages: usize,
    /// The records that were looked up to find the repositories that were
    /// given by their short names: what is staged is given them when it is
    /// made ready, and does not look them up again.
    pub records: RepositoryRecords,
}

/// The repositories a Treefile says the tree is to have, each with where it
/// is, and the records that were looked up to find those it gives by their
/// short names: as a tree that is made from the Treefile finds them. This
/// is done before anything is staged, and reads and changes nothing of the
/// tree.
///
/// # Errors
///
/// What adding a repository by its short name gives: `no-such-repository`,
/// `invalid-repository` and `trust-lookup`, and `invalid-request` where
/// the security is `offline`.
pub fn repositories_of(
    file: &Treefile,
    remote: &dyn Remote,
    security: Security,
) -> orbital::Result<(Vec<TrustEntry>, RepositoryRecords)> {
    file.found_entries(remote, security)
}

/// Stage the upgrade of the tree at `root`: see the module.
///
/// `repositories` are what the tree is to have. Those the old orbital had
/// are not carried over: a repository of the old format is at another
/// address in this one. `settings` says what else of the tree's
/// configuration is not as a new tree has it.
///
/// # Errors
///
/// Where `root` is no tree of the old orbital, where it was upgraded before
/// and what it was is still kept, and what reading and adopting it give.
/// Nothing is left behind by one that fails.
pub fn stage(
    root: &Path,
    repositories: &[TrustEntry],
    settings: impl FnOnce(&mut TreeConfig),
) -> Result<Staged> {
    let at = |why: String| format!("{}: {why}", root.display());
    match found(root) {
        Found::Old => {}
        Found::Current => return Err(at("it is a tree of this orbital already".to_string())),
        Found::Neither => return Err(at("it is not a tree of the old orbital".to_string())),
    }
    if root.join(KEPT).symlink_metadata().is_ok() {
        return Err(at(format!(
            "{KEPT} is there, from an upgrade that was begun before: move it away first"
        )));
    }
    let lock = locked(root).map_err(at)?;
    let kept = Kept::read(&root.join(DATA).join("state.db"))?;
    let Adoption { packages, notes } = adopt(&kept, root).map_err(at)?;
    let mut config =
        TreeConfig::new(platform(root).map_err(at)?).map_err(|error| at(error.to_string()))?;
    // what a Treefile says of how the tree is kept, and never its platform
    let platform = config.platform;
    settings(&mut config);
    config.platform = platform;

    // what one that failed left is not built on
    let staging = root.join(STAGING);
    if staging.symlink_metadata().is_ok() {
        std::fs::remove_dir_all(&staging).map_err(|error| at(error.to_string()))?;
    }
    let made = (|| -> orbital::Result<()> {
        let staged = Orbital::at(&staging)
            .writable()
            .managed_repositories(repositories.to_vec())
            .init(&config)?;
        // by no transaction of this orbital: the old one installed them
        let by = TransactionId::now();
        let mut state = staged.tree().state()?;
        for package in &packages {
            state.record(&package.manifest, true, &by)?;
            if package.frozen {
                state.set_frozen(&package.manifest.header().package_name(), true)?;
            }
        }
        Ok(())
    })();
    if let Err(error) = made {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(at(error.to_string()));
    }
    Ok(Staged {
        root: root.to_path_buf(),
        _lock: lock,
        notes,
        packages: packages.len(),
        records: RepositoryRecords::new(),
    })
}

impl Staged {
    /// The tree that is staged, to be opened as any tree is: to refresh its
    /// repositories and fetch what an update needs, before the tree it is
    /// for is adopted.
    pub fn tree(&self) -> PathBuf {
        self.root.join(STAGING)
    }

    /// Make what was staged ready: refresh its repositories, and fetch into
    /// its cache what an update of everything needs, each archive verified.
    /// `open` is how the staged tree is opened, to which the caller adds what
    /// shows progress, and `remote` is what reaches outside to fetch.
    ///
    /// Returns how many archives were fetched. Nothing of the tree the
    /// upgrade is for is changed.
    ///
    /// # Errors
    ///
    /// A repository that cannot be refreshed, and what proposing the update
    /// and fetching give. An upgrade that stopped here would leave packages
    /// of the old orbital in a tree its programs can no longer read, so it
    /// is not gone on with: the caller abandons what was staged.
    pub fn make_ready(
        &self,
        open: impl FnOnce(Open) -> Open,
        remote: &dyn Remote,
    ) -> Result<usize> {
        let said = |error: orbital::Error| error.to_string();
        let mut staged = open(Orbital::at(self.tree()).writable())
            .open()
            .map_err(said)?;
        // where its repositories are was looked up before it was staged
        staged.tree().set_repository_records(self.records.clone());
        let report = staged.refresh().map_err(said)?;
        if let Some((repository, error)) = report.failures().next() {
            return Err(format!("failed to refresh {repository}: {error}"));
        }
        let proposal = staged.propose_update(&[]).map_err(said)?;
        let ids: Vec<orbital::Id> = proposal.fetch().iter().map(|one| one.id.clone()).collect();
        obtain(staged.tree(), remote, &ids, time::OffsetDateTime::now_utc()).map_err(said)?;
        Ok(ids.len())
    }

    /// Put what was staged in the place of what the old orbital had, which
    /// is kept as `.ops-v2`. Where the second rename fails, the first is
    /// undone, and the tree is the old orbital's as it was.
    pub fn adopt(self) -> Result<()> {
        let (old, kept, new) = (
            self.root.join(DATA),
            self.root.join(KEPT),
            self.root.join(STAGING).join(DATA),
        );
        let at = |why: std::io::Error| format!("{}: {why}", self.root.display());
        std::fs::rename(&old, &kept).map_err(at)?;
        if let Err(error) = std::fs::rename(&new, &old) {
            let _ = std::fs::rename(&kept, &old);
            return Err(at(error));
        }
        // which has nothing in it now
        let _ = std::fs::remove_dir(self.root.join(STAGING));
        Ok(())
    }

    /// Throw away what was staged: the tree is as the old orbital had it.
    pub fn abandon(self) -> Result<()> {
        std::fs::remove_dir_all(self.root.join(STAGING))
            .map_err(|error| format!("{}: {error}", self.root.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OLD_TREE: &str = "amends \"orbital:/tree.pkl\"\n\nos = \"linux\"\narch = \"arm64\"\n\n\
        repositories = new Listing<Repository> {\n  new {\n    \
        uri = \"https://old.example/repos/a.example/main#stable\"\n    priority = 0\n  }\n}\n";

    /// A tree as the old orbital left one: its state, what it kept beside
    /// it, and two of the files its packages installed.
    fn old_tree() -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join(DATA);
        std::fs::create_dir_all(data.join("cache")).unwrap();
        let state = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/v2/state-4096.db");
        std::fs::copy(state, data.join("state.db")).unwrap();
        std::fs::write(data.join("tree.pkl"), OLD_TREE).unwrap();
        std::fs::write(data.join("trust.db"), "old").unwrap();
        std::fs::write(data.join("cache/app@1.2.3.opkg"), "old").unwrap();
        std::fs::create_dir_all(root.path().join("bin")).unwrap();
        std::fs::write(root.path().join("bin/app"), "a".repeat(34)).unwrap();
        std::fs::write(root.path().join("bin/lib"), "b".repeat(34)).unwrap();
        root
    }

    fn repository() -> TrustEntry {
        TrustEntry::new(
            "https://new.example/ops/a.example/main".parse().unwrap(),
            ["stable".parse().unwrap()].into(),
        )
    }

    #[test]
    fn what_is_at_a_path_is_told_by_its_state() {
        let old = old_tree();
        assert_eq!(found(old.path()), Found::Old);
        assert_eq!(found(&old.path().join("bin")), Found::Neither);
        let new = tempfile::tempdir().unwrap();
        let config = TreeConfig::new("linux-arm64".parse().unwrap()).unwrap();
        drop(Orbital::at(new.path()).writable().init(&config).unwrap());
        assert_eq!(found(new.path()), Found::Current);
    }

    #[test]
    fn the_platform_is_read_from_the_old_configuration() {
        let old = old_tree();
        assert_eq!(platform(old.path()).unwrap().to_string(), "linux-arm64");
        let config = old.path().join(DATA).join("tree.pkl");
        std::fs::write(
            &config,
            "amends \"orbital:/tree.pkl\"\nos=\"darwin\"\n  arch =  \"arm64\" // m1\n",
        )
        .unwrap();
        assert_eq!(platform(old.path()).unwrap().to_string(), "darwin-arm64");
        // one this orbital has none of is said
        std::fs::write(&config, "os = \"darwin\"\narch = \"x8664\"\n").unwrap();
        assert!(platform(old.path()).is_err());
        std::fs::write(&config, "os = \"plan9\"\narch = \"arm64\"\n").unwrap();
        assert!(platform(old.path()).is_err());
        // and what it does not say is this machine's
        std::fs::write(&config, "amends \"orbital:/tree.pkl\"\n").unwrap();
        assert_eq!(platform(old.path()).ok(), Platform::current());
    }

    #[test]
    fn a_tree_is_staged_and_adopted_where_it_is() {
        let old = old_tree();
        let root = old.path();
        let state = std::fs::read(root.join(DATA).join("state.db")).unwrap();

        let staged = stage(root, &[repository()], |_| {}).unwrap();
        assert_eq!(staged.packages, 28);
        assert!(!staged.notes.is_empty());
        // staging changes nothing of the tree: it is the old orbital's still
        assert_eq!(found(root), Found::Old);
        assert_eq!(found(&staged.tree()), Found::Current);
        assert_eq!(
            std::fs::read(root.join(DATA).join("state.db")).unwrap(),
            state
        );

        staged.adopt().unwrap();
        // what the old orbital had is kept, whole
        assert_eq!(
            std::fs::read(root.join(KEPT).join("state.db")).unwrap(),
            state
        );
        assert!(root.join(KEPT).join("trust.db").is_file());
        assert!(root.join(KEPT).join("cache/app@1.2.3.opkg").is_file());
        assert!(!root.join(STAGING).exists());
        // and no file a package installed was touched
        assert_eq!(
            std::fs::read(root.join("bin/app")).unwrap(),
            "a".repeat(34).into_bytes()
        );

        // the tree is this orbital's: its platform, the repositories that
        // were given and not those it had, and what was installed
        assert_eq!(found(root), Found::Current);
        let orbital = Orbital::at(root).open().unwrap();
        assert_eq!(orbital.tree().config().platform.to_string(), "linux-arm64");
        let repositories = orbital.repositories().unwrap();
        assert_eq!(repositories.len(), 1);
        assert_eq!(
            repositories[0].address.to_string(),
            "https://new.example/ops/a.example/main"
        );
        let installed = orbital.installed().unwrap();
        assert_eq!(installed.len(), 28);
        assert!(installed.iter().all(|package| package.requested));
        let frozen: Vec<String> = installed
            .iter()
            .filter(|package| package.frozen)
            .map(|package| package.header().package_name().to_string())
            .collect();
        assert_eq!(frozen, ["a.example/lib", "a.example/tool"]);
        // and it knows whose each path is
        assert_eq!(
            orbital
                .owner_of(&root.join("bin/app"))
                .unwrap()
                .unwrap()
                .to_string(),
            "a.example/app"
        );
        let contents = orbital.contents(&"a.example/lib".parse().unwrap()).unwrap();
        assert!(contents.at(&"bin/lib".parse().unwrap()).is_some());
    }

    /// What is outside, as far as finding a repository by its short name
    /// goes: a publisher's records, and how often they were looked up.
    #[derive(Default)]
    struct Records {
        records: Vec<(&'static str, &'static str)>,
        down: bool,
        lookups: std::cell::Cell<usize>,
    }

    impl orbital::tree::TrustLookup for Records {
        fn trust(
            &self,
            _: &orbital::opki::Domain,
            _: Option<&orbital::opki::DomainTrust>,
        ) -> orbital::Result<orbital::opki::DomainTrust> {
            Err(std::io::Error::other("no trust is looked up here").into())
        }

        fn chain(
            &self,
            _: &orbital::opki::Domain,
            _: &orbital::opki::KeyId,
        ) -> orbital::Result<orbital::opki::DomainTrust> {
            Err(std::io::Error::other("no trust is looked up here").into())
        }

        fn repositories(
            &self,
            _: &orbital::opki::Domain,
        ) -> orbital::Result<Vec<orbital::opki::dns::Repo>> {
            self.lookups.set(self.lookups.get() + 1);
            if self.down {
                return Err(std::io::Error::other("the name servers cannot be reached").into());
            }
            Ok(self
                .records
                .iter()
                .map(|(name, uri)| orbital::opki::dns::Repo {
                    name: name.to_string(),
                    uri: uri.to_string(),
                })
                .collect())
        }
    }

    impl orbital::tree::Backends for Records {
        fn source(&self, _: &TrustEntry) -> orbital::Result<Box<dyn orbital::ostore::Source + '_>> {
            Err(std::io::Error::other("no store is opened here").into())
        }

        fn store(&self, _: &TrustEntry) -> orbital::Result<Box<dyn orbital::ostore::Store + '_>> {
            Err(std::io::Error::other("no store is opened here").into())
        }
    }

    impl orbital::tree::Fetcher for Records {
        fn fetch(&self, url: &str, _: &mut dyn std::io::Write) -> orbital::Result<()> {
            Err(orbital::Error::NoSuchPackage(url.to_string()))
        }
    }

    /// A Treefile that gives `a.example/main` by its short name.
    fn by_name() -> Treefile {
        Treefile::from_value(serde_json::json!({
            "repositories": [{"name": "a.example/main", "channels": ["stable"]}],
            "packages": [],
        }))
        .unwrap()
    }

    const FOUND_AT: &str = "https://new.example/ops/a.example/main";

    #[test]
    fn a_tree_is_upgraded_with_a_repository_given_by_its_short_name() {
        let old = old_tree();
        let root = old.path();
        let outside = Records {
            records: vec![
                ("other", "https://new.example/ops/a.example/other"),
                ("main", FOUND_AT),
            ],
            ..Default::default()
        };
        // where it is is found before anything is staged
        let (repositories, records) =
            repositories_of(&by_name(), &outside, Security::Default).unwrap();
        assert_eq!(repositories.len(), 1);
        assert!(repositories[0].shorthand);
        assert_eq!(repositories[0].address.to_string(), FOUND_AT);
        assert_eq!(found(root), Found::Old);
        assert!(!root.join(STAGING).exists());

        let mut staged = stage(root, &repositories, |_| {}).unwrap();
        staged.records = records;
        // what is staged is given the records, and looks nothing up again
        {
            let open = Orbital::at(staged.tree()).writable().open().unwrap();
            open.tree().set_repository_records(staged.records.clone());
            let held = open.repositories().unwrap().remove(0);
            let now = open.tree().located(&outside, &held).unwrap();
            assert_eq!(now.address.to_string(), FOUND_AT);
        }
        assert_eq!(outside.lookups.get(), 1);

        staged.adopt().unwrap();
        // the tree has the repository as one that was added by its name,
        // with where it was found, and no intent
        let orbital = Orbital::at(root).open().unwrap();
        let repositories = orbital.repositories().unwrap();
        assert_eq!(repositories.len(), 1);
        assert!(repositories[0].shorthand);
        assert_eq!(repositories[0].repository().to_string(), "a.example/main");
        assert_eq!(repositories[0].address.to_string(), FOUND_AT);
        assert!(orbital.intent().unwrap().is_none());
        assert_eq!(orbital.installed().unwrap().len(), 28);
    }

    #[test]
    fn a_repository_that_is_not_found_leaves_the_old_tree_as_it_was() {
        let old = old_tree();
        let root = old.path();
        let before = std::fs::read(root.join(DATA).join("state.db")).unwrap();
        let refused = |outside: Records, security: Security, code: &str| {
            let error = repositories_of(&by_name(), &outside, security).unwrap_err();
            assert_eq!(pelz::Code::code(&error), code);
            // nothing was staged, and nothing of the tree was touched
            assert_eq!(found(root), Found::Old);
            assert!(!root.join(STAGING).exists());
            assert!(!root.join(KEPT).exists());
            assert_eq!(
                std::fs::read(root.join(DATA).join("state.db")).unwrap(),
                before
            );
            outside.lookups.get()
        };
        let none = Records::default();
        assert_eq!(refused(none, Security::Default, "no-such-repository"), 1);
        let theirs = Records {
            records: vec![("main", "https://new.example/ops/b.example/main")],
            ..Default::default()
        };
        assert_eq!(refused(theirs, Security::Default, "invalid-repository"), 1);
        let down = Records {
            down: true,
            ..Default::default()
        };
        assert_eq!(refused(down, Security::Default, "trust-lookup"), 1);
        // and where nothing is looked up, nothing is
        let offline = Records {
            records: vec![("main", FOUND_AT)],
            ..Default::default()
        };
        assert_eq!(refused(offline, Security::Offline, "invalid-request"), 0);
    }

    #[test]
    fn what_was_staged_is_thrown_away_and_the_tree_is_as_it_was() {
        let old = old_tree();
        let root = old.path();
        let staged = stage(root, &[], |_| {}).unwrap();
        assert!(root.join(STAGING).is_dir());
        staged.abandon().unwrap();
        assert!(!root.join(STAGING).exists());
        assert!(!root.join(KEPT).exists());
        assert_eq!(found(root), Found::Old);
        // and it is staged again, over what one that failed left
        std::fs::create_dir_all(root.join(STAGING).join("left")).unwrap();
        stage(root, &[], |_| {}).unwrap().adopt().unwrap();
        assert_eq!(found(root), Found::Current);
    }

    #[test]
    fn a_tree_that_is_in_use_is_not_upgraded() {
        let old = old_tree();
        let root = old.path();
        // as an ops of the old orbital holds it while it changes the tree
        let held = std::fs::File::create(root.join(DATA).join(".lock")).unwrap();
        held.lock().unwrap();
        let why = stage(root, &[], |_| {}).unwrap_err();
        assert!(why.contains("in use by another ops"), "{why}");
        assert!(!root.join(STAGING).exists());
        drop(held);

        // And while it is being upgraded, it is held against the old
        // orbital. What held it is let go when it is dropped: but a test
        // beside this one that runs a program has, until the program is
        // run, a copy of everything that is open, which holds it a moment
        // longer. So it is tried until it is let go.
        let mut tries = 0;
        let staged = loop {
            match stage(root, &[], |_| {}) {
                Ok(staged) => break staged,
                Err(why) if why.contains("in use by another ops") && tries < 200 => {
                    tries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                Err(why) => panic!("{why}"),
            }
        };
        let other = std::fs::File::open(root.join(DATA).join(".lock")).unwrap();
        assert!(other.try_lock().is_err());
        staged.adopt().unwrap();
        // what was held is with what is kept of the old orbital, and the
        // tree is this orbital's to lock
        assert!(root.join(KEPT).join(".lock").is_file());
        assert!(Orbital::at(root).writable().open().is_ok());
    }

    #[test]
    fn what_cannot_be_upgraded_is_refused_and_nothing_is_left() {
        // a tree of this orbital, and what is no tree
        let new = tempfile::tempdir().unwrap();
        assert!(
            stage(new.path(), &[], |_| {})
                .unwrap_err()
                .contains("not a tree of the old orbital")
        );
        let config = TreeConfig::new("linux-arm64".parse().unwrap()).unwrap();
        drop(Orbital::at(new.path()).writable().init(&config).unwrap());
        assert!(
            stage(new.path(), &[], |_| {})
                .unwrap_err()
                .contains("this orbital already")
        );

        // one that was upgraded before, and what it was is still there
        let old = old_tree();
        std::fs::create_dir(old.path().join(KEPT)).unwrap();
        assert!(stage(old.path(), &[], |_| {}).unwrap_err().contains(KEPT));
        assert!(!old.path().join(STAGING).exists());

        // one with a package this orbital cannot record, and a platform it
        // has none of: nothing is staged
        let old = old_tree();
        std::fs::write(old.path().join(DATA).join("tree.pkl"), "os = \"plan9\"\n").unwrap();
        assert!(stage(old.path(), &[], |_| {}).is_err());
        assert!(!old.path().join(STAGING).exists());
        assert_eq!(found(old.path()), Found::Old);
    }

    /// A copy of a real tree, upgraded: the one `OPS_V2_TRIAL` names, which
    /// is changed. It reaches the repository `OPS_V2_REPOSITORY` names.
    #[test]
    #[ignore = "changes the tree OPS_V2_TRIAL names, and reaches a repository"]
    fn a_copy_of_a_real_tree_is_upgraded() {
        let root = PathBuf::from(std::env::var("OPS_V2_TRIAL").unwrap());
        let repository = TrustEntry::new(
            std::env::var("OPS_V2_REPOSITORY").unwrap().parse().unwrap(),
            ["stable".parse().unwrap()].into(),
        );
        let staged = stage(&root, &[repository], |_| {}).unwrap();
        println!(
            "staged {} packages, {} notes",
            staged.packages,
            staged.notes.len()
        );
        let online = orbital::engine::Online::new().unwrap();
        let fetched = match staged.make_ready(|open| open, &online) {
            Ok(fetched) => fetched,
            Err(why) => {
                staged.abandon().unwrap();
                panic!("not made ready, and abandoned: {why}");
            }
        };
        println!("fetched {fetched} archives");
        staged.adopt().unwrap();
        let mut orbital = Orbital::at(&root).writable().open().unwrap();
        let proposal = orbital.propose_update(&[]).unwrap();
        println!("to fetch now: {}", proposal.fetch().len());
        let applied = orbital.apply(&proposal).unwrap();
        for change in applied.changes() {
            println!(
                "{}: {} -> {}",
                change.name(),
                change.from().map(|v| v.to_string()).unwrap_or_default(),
                change.to().map(|v| v.to_string()).unwrap_or_default()
            );
        }
        for package in orbital.installed().unwrap() {
            println!("installed {}", package.id());
        }
    }
}
