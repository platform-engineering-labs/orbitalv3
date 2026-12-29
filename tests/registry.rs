//! The registry of a user's trees against the rules in `Design.md`.
//!
//! The cases are the cross-implementation test vectors. Each is done in a
//! directory of its own, in which the paths of its steps are. After changing
//! the cases, regenerate the file:
//!
//!     cargo test -- --ignored regenerate_vectors

#![cfg(all(feature = "tree", unix))]

mod common;

use orbital::tree::{Access, DATA_DIR, Registry, STATE_FILE, State};
use pelz::vectors::Layout;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// One thing that is done. A path is from the case's directory.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Step {
    /// - `mktree`: make a tree at `path`, with a program at `bin/ops` in it.
    /// - `rmtree`: delete what is at `path`.
    /// - `symlink`: make a symlink at `path` to `to`.
    /// - `run`: open the registry as a program at `path` does, or as one
    ///   that is in no tree does when there is no `path`.
    /// - `add`: register the tree at `path` as `name`, making the registry
    ///   if there is none.
    /// - `forget`, `switch`: of the tree `name`.
    /// - `resolve`: the tree a command acts on, named by `name`, or by
    ///   `path`, or not named.
    op: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
}

/// A tree as the registry lists it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Tree {
    name: String,
    path: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    current: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    missing: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Outcome {
    /// What each step gave: `ok`, or for `resolve` `ok` and the name of the
    /// tree, or an error code.
    steps: Vec<String>,
    /// The registry at the end, or nothing if there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    trees: Option<Vec<Tree>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Case {
    name: String,
    steps: Vec<Step>,
    expect: Outcome,
}

impl Step {
    fn run(&self, root: &Path, user: &Path) -> orbital::Result<String> {
        let at = |path: &Option<String>| root.join(path.as_deref().unwrap());
        let name = || -> orbital::Result<orbital::Name> { self.name.as_deref().unwrap().parse() };
        let registry = || -> orbital::Result<Registry> {
            Registry::open(user)?.ok_or_else(|| orbital::Error::NoTree("no registry".to_string()))
        };
        match self.op.as_str() {
            "mktree" => {
                let tree = at(&self.path);
                std::fs::create_dir_all(tree.join(DATA_DIR)).unwrap();
                // a tree is a directory that has a tree's database
                drop(State::open(&tree.join(DATA_DIR).join(STATE_FILE), Access::Writable).unwrap());
                std::fs::create_dir_all(tree.join("bin")).unwrap();
                std::fs::write(tree.join("bin/ops"), "").unwrap();
            }
            "rmtree" => std::fs::remove_dir_all(at(&self.path)).unwrap(),
            "symlink" => {
                let link = at(&self.path);
                std::fs::create_dir_all(link.parent().unwrap()).unwrap();
                std::os::unix::fs::symlink(at(&self.to), link).unwrap();
            }
            "run" => {
                let program = self.path.as_ref().map(|_| at(&self.path));
                Registry::open_or_adopt(user, program.as_deref())?;
            }
            "add" => Registry::open_or_create(user)?.add(&name()?, &at(&self.path))?,
            "forget" => {
                registry()?.forget(&name()?)?;
            }
            "switch" => registry()?.switch(&name()?)?,
            "resolve" => {
                let path = self.path.as_ref().map(|_| at(&self.path));
                let named = match (&self.name, &path) {
                    (Some(name), _) => Some(name.clone()),
                    (None, Some(path)) => Some(path.to_str().unwrap().to_string()),
                    (None, None) => None,
                };
                let tree = registry()?.resolve(named.as_deref())?;
                return Ok(format!("ok {}", tree.name));
            }
            other => panic!("unknown step {other}"),
        }
        Ok("ok".to_string())
    }
}

impl Case {
    fn run(&self) -> Outcome {
        let dir = tempfile::tempdir().unwrap();
        // the directory as it is, since a tree is found through symlinks
        let root = dir.path().canonicalize().unwrap();
        let user = root.join("home/.config/orbital");
        let steps = self
            .steps
            .iter()
            .map(|step| {
                step.run(&root, &user)
                    .unwrap_or_else(|error| pelz::Code::code(&error).to_string())
            })
            .collect();
        let trees = Registry::open(&user).unwrap().map(|registry| {
            let listed = registry.list().unwrap();
            listed
                .into_iter()
                .map(|listed| Tree {
                    name: listed.tree.name.to_string(),
                    path: listed
                        .tree
                        .path
                        .strip_prefix(&root)
                        .unwrap()
                        .to_str()
                        .unwrap()
                        .to_string(),
                    current: listed.current,
                    missing: listed.missing,
                })
                .collect()
        });
        Outcome { steps, trees }
    }
}

// --- writing a case ---

fn step(op: &str, path: Option<&str>, name: Option<&str>) -> Step {
    Step {
        op: op.to_string(),
        path: path.map(str::to_string),
        to: None,
        name: name.map(str::to_string),
    }
}

fn mktree(path: &str) -> Step {
    step("mktree", Some(path), None)
}

fn rmtree(path: &str) -> Step {
    step("rmtree", Some(path), None)
}

fn symlink(path: &str, to: &str) -> Step {
    Step {
        to: Some(to.to_string()),
        ..step("symlink", Some(path), None)
    }
}

/// A program at `path` is run.
fn run(path: &str) -> Step {
    step("run", Some(path), None)
}

/// A program that is in no tree is run.
fn run_alone() -> Step {
    step("run", None, None)
}

fn add(name: &str, path: &str) -> Step {
    step("add", Some(path), Some(name))
}

fn forget(name: &str) -> Step {
    step("forget", None, Some(name))
}

fn switch(name: &str) -> Step {
    step("switch", None, Some(name))
}

fn resolve() -> Step {
    step("resolve", None, None)
}

fn resolve_name(name: &str) -> Step {
    step("resolve", None, Some(name))
}

fn resolve_path(path: &str) -> Step {
    step("resolve", Some(path), None)
}

fn tree(name: &str, path: &str) -> Tree {
    Tree {
        name: name.to_string(),
        path: path.to_string(),
        current: false,
        missing: false,
    }
}

fn current(name: &str, path: &str) -> Tree {
    Tree {
        current: true,
        ..tree(name, path)
    }
}

fn missing(mut tree: Tree) -> Tree {
    tree.missing = true;
    tree
}

fn case(name: &str, steps: Vec<Step>, gave: &[&str], trees: Option<Vec<Tree>>) -> Case {
    Case {
        name: name.to_string(),
        steps,
        expect: Outcome {
            steps: gave.iter().map(ToString::to_string).collect(),
            trees,
        },
    }
}

fn cases() -> Vec<Case> {
    vec![
        // --- the first run ---
        case(
            "the-first-run-adopts-the-tree-it-is-in",
            vec![mktree("opt/pel"), run("opt/pel/bin/ops"), resolve()],
            &["ok", "ok", "ok default"],
            Some(vec![current("default", "opt/pel")]),
        ),
        case(
            "a-program-found-through-a-symlink-is-in-its-tree",
            vec![
                mktree("opt/pel"),
                symlink("usr/local/bin/ops", "opt/pel/bin/ops"),
                run("usr/local/bin/ops"),
            ],
            &["ok", "ok", "ok"],
            Some(vec![current("default", "opt/pel")]),
        ),
        case(
            "a-program-in-no-tree-makes-no-registry",
            vec![run_alone(), resolve()],
            &["no-tree", "no-tree"],
            None,
        ),
        case(
            "a-program-beside-a-tree-is-not-in-it",
            // in the tree's root, and not in its bin
            vec![mktree("opt/pel"), run("opt/pel/.ops/state.db")],
            &["ok", "no-tree"],
            None,
        ),
        case(
            "a-program-in-a-bin-that-is-in-no-tree",
            vec![
                mktree("opt/pel"),
                symlink("opt/other/bin/ops", "opt/pel/.ops/state.db"),
                rmtree("opt/pel/.ops"),
                run("opt/pel/bin/ops"),
            ],
            &["ok", "ok", "ok", "no-tree"],
            None,
        ),
        case(
            "only-the-first-run-adopts",
            vec![
                mktree("opt/pel"),
                mktree("opt/other"),
                run("opt/pel/bin/ops"),
                // run from a tree the registry does not have: it is not
                // taken in, and is not what a command acts on
                run("opt/other/bin/ops"),
                resolve(),
                resolve_path("opt/other"),
            ],
            &["ok", "ok", "ok", "ok", "ok default", "no-such-tree"],
            Some(vec![current("default", "opt/pel")]),
        ),
        // --- registering ---
        case(
            "a-tree-is-registered-and-not-made-current",
            vec![
                mktree("a"),
                add("work", "a"),
                resolve(),
                resolve_name("work"),
            ],
            &["ok", "ok", "no-tree", "ok work"],
            Some(vec![tree("work", "a")]),
        ),
        case(
            "what-is-not-a-tree-is-not-registered",
            vec![add("work", "a")],
            &["invalid-tree"],
            Some(vec![]),
        ),
        case(
            "a-name-is-registered-once",
            vec![mktree("a"), mktree("b"), add("work", "a"), add("work", "b")],
            &["ok", "ok", "ok", "tree-exists"],
            Some(vec![tree("work", "a")]),
        ),
        case(
            "a-path-is-registered-once",
            vec![
                mktree("a"),
                add("work", "a"),
                add("again", "a"),
                // the same path, written another way
                add("again", "a/../a/."),
            ],
            &["ok", "ok", "tree-exists", "tree-exists"],
            Some(vec![tree("work", "a")]),
        ),
        case(
            "a-name-follows-the-rules-of-a-name",
            vec![mktree("a"), add("Work", "a")],
            &["ok", "invalid-name"],
            Some(vec![]),
        ),
        case(
            "trees-are-listed-by-name",
            vec![
                mktree("a"),
                mktree("b"),
                mktree("c"),
                add("zeta", "a"),
                add("alpha", "b"),
                add("mid", "c"),
            ],
            &["ok", "ok", "ok", "ok", "ok", "ok"],
            Some(vec![
                tree("alpha", "b"),
                tree("mid", "c"),
                tree("zeta", "a"),
            ]),
        ),
        // --- which is current ---
        case(
            "switching",
            vec![
                mktree("a"),
                mktree("b"),
                add("one", "a"),
                add("two", "b"),
                switch("one"),
                resolve(),
                switch("two"),
                resolve(),
                switch("three"),
            ],
            &[
                "ok",
                "ok",
                "ok",
                "ok",
                "ok",
                "ok one",
                "ok",
                "ok two",
                "no-such-tree",
            ],
            Some(vec![tree("one", "a"), current("two", "b")]),
        ),
        case(
            "a-command-acts-on-the-tree-that-is-named",
            vec![
                mktree("a"),
                mktree("b"),
                add("one", "a"),
                add("two", "b"),
                switch("one"),
                resolve_name("two"),
                resolve_path("b"),
                resolve_name("three"),
                resolve_name("Not A Name"),
            ],
            &[
                "ok",
                "ok",
                "ok",
                "ok",
                "ok",
                "ok two",
                "ok two",
                "no-such-tree",
                "no-such-tree",
            ],
            Some(vec![current("one", "a"), tree("two", "b")]),
        ),
        // --- forgetting ---
        case(
            "a-tree-is-forgotten-and-its-files-stay",
            vec![
                mktree("a"),
                mktree("b"),
                add("one", "a"),
                add("two", "b"),
                switch("one"),
                forget("two"),
                forget("two"),
                // it is there still, and is registered again
                add("back", "b"),
            ],
            &["ok", "ok", "ok", "ok", "ok", "ok", "no-such-tree", "ok"],
            Some(vec![tree("back", "b"), current("one", "a")]),
        ),
        case(
            "the-current-tree-is-not-forgotten-while-it-is-the-only-one",
            vec![
                mktree("a"),
                add("one", "a"),
                switch("one"),
                forget("one"),
                resolve(),
            ],
            &["ok", "ok", "ok", "invalid-request", "ok one"],
            Some(vec![current("one", "a")]),
        ),
        case(
            "the-only-tree-is-forgotten-while-it-is-not-current",
            vec![mktree("a"), add("one", "a"), forget("one"), resolve()],
            &["ok", "ok", "ok", "no-tree"],
            Some(vec![]),
        ),
        case(
            "forgetting-the-current-tree-makes-the-first-of-the-rest-current",
            vec![
                mktree("a"),
                mktree("b"),
                mktree("c"),
                add("one", "a"),
                add("two", "b"),
                add("three", "c"),
                switch("two"),
                forget("two"),
                resolve(),
            ],
            &["ok", "ok", "ok", "ok", "ok", "ok", "ok", "ok", "ok one"],
            Some(vec![current("one", "a"), tree("three", "c")]),
        ),
        case(
            "the-first-of-the-rest-that-is-there-is-made-current",
            vec![
                mktree("a"),
                mktree("b"),
                mktree("c"),
                add("one", "a"),
                add("two", "b"),
                add("three", "c"),
                switch("two"),
                rmtree("a"),
                forget("two"),
                resolve(),
            ],
            &[
                "ok", "ok", "ok", "ok", "ok", "ok", "ok", "ok", "ok", "ok three",
            ],
            Some(vec![missing(tree("one", "a")), current("three", "c")]),
        ),
        case(
            "with-none-of-the-rest-there-no-tree-is-current",
            vec![
                mktree("a"),
                mktree("b"),
                add("one", "a"),
                add("two", "b"),
                switch("two"),
                rmtree("a"),
                forget("two"),
                resolve(),
            ],
            &["ok", "ok", "ok", "ok", "ok", "ok", "ok", "no-tree"],
            Some(vec![missing(tree("one", "a"))]),
        ),
        // --- a tree that is gone ---
        case(
            "a-tree-that-is-gone-stays-and-is-not-acted-on",
            vec![
                mktree("a"),
                mktree("b"),
                add("one", "a"),
                add("two", "b"),
                switch("one"),
                rmtree("a"),
                rmtree("b"),
                resolve(),
                resolve_name("two"),
                switch("two"),
            ],
            &[
                "ok",
                "ok",
                "ok",
                "ok",
                "ok",
                "ok",
                "ok",
                "invalid-tree",
                "invalid-tree",
                "invalid-tree",
            ],
            Some(vec![
                missing(current("one", "a")),
                missing(tree("two", "b")),
            ]),
        ),
        case(
            "a-tree-that-is-gone-is-forgotten-or-comes-back",
            vec![
                mktree("a"),
                mktree("b"),
                add("one", "a"),
                add("two", "b"),
                rmtree("a"),
                rmtree("b"),
                forget("one"),
                mktree("b"),
                resolve_name("two"),
            ],
            &["ok", "ok", "ok", "ok", "ok", "ok", "ok", "ok", "ok two"],
            Some(vec![tree("two", "b")]),
        ),
    ]
}

vector_tests!("testdata/vectors/registry.json", Layout::Pretty);

#[test]
fn the_users_directory_is_the_users_alone() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let user = dir.path().join("config/orbital");
    Registry::open_or_create(&user).unwrap();
    let mode = std::fs::metadata(&user).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
    // a file that is not a registry is not taken for one
    let other = dir.path().join("other");
    std::fs::create_dir(&other).unwrap();
    std::fs::write(
        other.join("trees.db"),
        "not a database, and long enough to be read",
    )
    .unwrap();
    let error = Registry::open(&other).err().unwrap();
    assert_eq!(pelz::Code::code(&error), "invalid-tree");
}
