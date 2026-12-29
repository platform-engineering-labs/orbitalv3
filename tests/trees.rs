//! Opening a tree against the rules in `Design.md`.
//!
//! Who may change a tree is in the cross-implementation test vectors. After
//! changing the cases, regenerate the file:
//!
//!     cargo test -- --ignored regenerate_vectors

#![cfg(all(feature = "tree", unix))]

mod common;

use orbital::tree::{Access, Tree, TreeConfig, may_write};
use pelz::vectors::Layout;
use serde::{Deserialize, Serialize};
use std::{os::unix::fs::PermissionsExt, path::Path, sync::mpsc, time::Duration};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Case {
    name: String,
    /// The user who owns the tree, and the user who would change it, each by
    /// number: root is 0.
    owner: u32,
    user: u32,
    /// `ok`, or an error code.
    expect: String,
}

impl Case {
    fn run(&self) -> String {
        match may_write(Path::new("/opt/pel"), self.owner, self.user) {
            Ok(()) => "ok".to_string(),
            Err(error) => pelz::Code::code(&error).to_string(),
        }
    }
}

fn case(name: &str, owner: u32, user: u32, expect: &str) -> Case {
    Case {
        name: name.to_string(),
        owner,
        user,
        expect: expect.to_string(),
    }
}

fn cases() -> Vec<Case> {
    vec![
        case("a-users-own-tree", 501, 501, "ok"),
        case("roots-tree-as-root", 0, 0, "ok"),
        // the one that running again as root answers
        case("roots-tree-as-a-user", 0, 501, "privileged"),
        case("another-users-tree", 502, 501, "not-owner"),
        // what root wrote in it, its owner could not change afterwards
        case("a-users-tree-as-root", 501, 0, "not-owner"),
    ]
}

vector_tests!("testdata/vectors/tree_access.json", Layout::Pretty);

fn config() -> TreeConfig {
    TreeConfig::new("linux-arm64".parse().unwrap()).unwrap()
}

fn code<T>(result: orbital::Result<T>) -> &'static str {
    match result {
        Ok(_) => "ok",
        Err(error) => pelz::Code::code(&error),
    }
}

#[test]
fn a_tree_is_made_with_what_everybody_may_read() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("opt/pel");
    let tree = Tree::init(&root, &config()).unwrap();
    assert_eq!(tree.access(), Access::Writable);
    assert_eq!(tree.config(), &config());
    assert_eq!(tree.root(), root);
    assert!(!tree.is_privileged().unwrap());
    drop(tree);

    let mode = |path: &str| {
        let about = std::fs::metadata(root.join(path)).unwrap();
        about.permissions().mode() & 0o777
    };
    assert_eq!(mode(".ops"), 0o755);
    assert_eq!(mode(".ops/cache"), 0o755);
    assert_eq!(mode(".ops/.lock"), 0o644);
    let mut made: Vec<String> = std::fs::read_dir(root.join(".ops"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    made.sort();
    assert_eq!(mode(".ops/state.db"), 0o644);
    assert_eq!(made, [".lock", "cache", "state.db"]);

    // a tree is made once
    assert_eq!(code(Tree::init(&root, &config())), "tree-exists");
    // and where there is something that is not one, it is not made over it
    let other = dir.path().join("other");
    std::fs::create_dir_all(other.join(".ops")).unwrap();
    assert_eq!(code(Tree::init(&other, &config())), "tree-exists");
    // a directory that is there and has other things in it is made a tree
    let full = dir.path().join("full");
    std::fs::create_dir_all(full.join("bin")).unwrap();
    Tree::init(&full, &config()).unwrap();
    assert!(full.join("bin").is_dir());
}

#[test]
fn a_tree_is_opened_to_read_or_to_change() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("tree");
    assert_eq!(code(Tree::open(&root, Access::ReadOnly)), "invalid-tree");
    assert_eq!(code(Tree::open(&root, Access::Writable)), "invalid-tree");
    drop(Tree::init(&root, &config()).unwrap());

    let reader = Tree::open(&root, Access::ReadOnly).unwrap();
    assert_eq!(reader.access(), Access::ReadOnly);
    assert_eq!(reader.state_path(), root.join(".ops/state.db"));
    assert_eq!(reader.cache_dir(), root.join(".ops/cache"));
    // any number read at once, and while a change is made
    let writer = Tree::open(&root, Access::Writable).unwrap();
    let another = Tree::open(&root, Access::ReadOnly).unwrap();
    drop((reader, writer, another));

    // a configuration that is not one a tree may have is said, to read and
    // to change
    let set = |name: &str, kind: &str, value: &str| {
        let mut state =
            orbital::tree::State::open(&root.join(".ops/state.db"), Access::Writable).unwrap();
        let setting = orbital::tree::Setting {
            name: name.to_string(),
            kind: kind.to_string(),
            value: value.to_string(),
        };
        state.set(orbital::tree::TREE, &setting).unwrap();
    };
    set("security", "String", "none");
    assert_eq!(code(Tree::open(&root, Access::ReadOnly)), "invalid-tree");
    assert_eq!(code(Tree::open(&root, Access::Writable)), "invalid-tree");
    // and the lock was given up
    set("security", "String", "offline");
    let opened = Tree::open(&root, Access::Writable).unwrap();
    assert_eq!(opened.config().security, orbital::tree::Security::Offline);
    drop(opened);

    // A tree that does not say what it is is one as a new tree is: for this
    // machine, where it is one a tree may be for. Read, it is not written;
    // opened to be changed, it says so from then on.
    let said = || -> Vec<String> {
        let state =
            orbital::tree::State::open(&root.join(".ops/state.db"), Access::ReadOnly).unwrap();
        let all = state.config(orbital::tree::TREE).unwrap();
        all.iter()
            .map(|one| format!("{}={}", one.name, one.value))
            .collect()
    };
    orbital::tree::State::open(&root.join(".ops/state.db"), Access::Writable)
        .unwrap()
        .set_config(orbital::tree::TREE, &[])
        .unwrap();
    if let Some(machine) = orbital::Platform::current() {
        let reader = Tree::open(&root, Access::ReadOnly).unwrap();
        assert_eq!(*reader.config(), TreeConfig::new(machine).unwrap());
        drop(reader);
        assert_eq!(said(), [] as [String; 0]);
        drop(Tree::open(&root, Access::Writable).unwrap());
        assert_eq!(
            said(),
            [
                format!("arch={}", machine.arch()),
                format!("os={}", machine.os()),
                "reversible=5".to_string(),
                "security=default".to_string()
            ]
        );
    }
    // a directory with no database of a tree's is no tree, whatever else
    // it has
    let other = dir.path().join("not");
    std::fs::create_dir_all(other.join(".ops")).unwrap();
    std::fs::write(other.join(".ops/state.db"), "not a database").unwrap();
    std::fs::write(other.join(".ops/tree.pkl"), "").unwrap();
    assert_eq!(code(Tree::open(&other, Access::ReadOnly)), "invalid-tree");
}

#[test]
fn a_tree_has_one_change_at_a_time() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("tree");
    let first = Tree::init(&root, &config()).unwrap();

    let (opened, wait) = mpsc::channel();
    let path = root.clone();
    let second = std::thread::spawn(move || {
        let tree = Tree::open(&path, Access::Writable).unwrap();
        opened.send(()).unwrap();
        drop(tree);
    });
    // the second waits for as long as the first is open
    assert!(wait.recv_timeout(Duration::from_millis(300)).is_err());
    drop(first);
    wait.recv_timeout(Duration::from_secs(10)).unwrap();
    second.join().unwrap();
    // the file the lock is on stays
    assert!(root.join(".ops/.lock").is_file());
}

#[test]
fn a_user_stays_who_they_are() {
    // not root, so nothing is become, whoever owns the tree
    if unsafe_euid() == 0 {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    assert!(!orbital::tree::become_owner(dir.path()).unwrap());
    assert!(!orbital::tree::become_owner(Path::new("/")).unwrap());
    assert_eq!(
        code(orbital::tree::become_owner(&dir.path().join("none"))),
        "io"
    );
}

fn unsafe_euid() -> u32 {
    use std::os::unix::fs::MetadataExt;
    // who owns a file this process just made is who the process is
    let file = tempfile::NamedTempFile::new().unwrap();
    file.as_file().metadata().unwrap().uid()
}

/// Run as root, by the workflow, which has sudo: root on a user's tree
/// becomes the tree's owner, and what it then writes is the owner's.
///
///     sudo -E <the test program> --ignored root_becomes_the_owner
#[test]
#[ignore = "is run as root"]
fn root_becomes_the_owner_of_a_users_tree() {
    use std::os::unix::fs::MetadataExt;
    assert_eq!(unsafe_euid(), 0, "this is run as root");
    let owner: u32 = std::env::var("SUDO_UID").unwrap().parse().unwrap();
    let group: u32 = std::env::var("SUDO_GID").unwrap().parse().unwrap();
    assert_ne!(owner, 0);

    // a tree that root owns is root's to change, and nothing is become
    let dir = tempfile::tempdir().unwrap();
    let roots = dir.path().join("roots");
    drop(Tree::init(&roots, &config()).unwrap());
    assert!(!orbital::tree::become_owner(&roots).unwrap());
    assert!(
        Tree::open(&roots, Access::Writable)
            .unwrap()
            .is_privileged()
            .unwrap()
    );

    // a user's tree, made here as root and given to the user
    let users = dir.path().join("users");
    drop(Tree::init(&users, &config()).unwrap());
    let give = |path: &Path| {
        std::os::unix::fs::chown(path, Some(owner), Some(group)).unwrap();
    };
    for path in [
        dir.path(),
        &users,
        &users.join(".ops"),
        &users.join(".ops/cache"),
    ] {
        give(path);
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    give(&users.join(".ops/.lock"));
    give(&users.join(".ops/state.db"));
    // root does not change it as root
    assert_eq!(code(Tree::open(&users, Access::Writable)), "not-owner");

    assert!(orbital::tree::become_owner(&users).unwrap());
    assert_eq!(unsafe_euid(), owner);
    // and now changes it as its owner, and what it writes is the owner's
    let tree = Tree::open(&users, Access::Writable).unwrap();
    let written = tree.cache_dir().join("written");
    std::fs::write(&written, "by the owner").unwrap();
    let about = std::fs::metadata(&written).unwrap();
    assert_eq!((about.uid(), about.gid()), (owner, group));
    // it is not root for anything else either
    assert_eq!(code(Tree::open(&roots, Access::Writable)), "privileged");
    assert!(!orbital::tree::become_owner(&roots).unwrap());
    drop(tree);
    // the directory is root's to clean up, and this is not root: leave it
    std::mem::forget(dir);
}
