//! Cleaning and clearing a tree's cache, against the rules in `Design.md`.
//!
//! The cases are the cross-implementation test vectors. The expected result
//! of each is worked out by hand from the rules. After changing the cases,
//! regenerate the file:
//!
//!     cargo test --test tree_cache -- --ignored regenerate_vectors

#![cfg(feature = "tree")]

mod common;

use orbital::{
    Manifest, Platform,
    solve::Policy,
    tree::{Access, Operation, Tree, TreeConfig, TrustEntry},
};
use pelz::vectors::Layout;
use serde::{Deserialize, Serialize};
use std::path::Path;

const BUILT: &str = "20261221T093000Z";
/// What every file that a case puts in the cache holds: ten bytes.
const TEXT: &str = "0123456789";
const FIRST: &str = "3NnzQ7g1lKPBDW6SDpUWZGSOIGd";
const SECOND: &str = "3NnzQ7hukquUC5KuGBoKjcxB2D9";
const THIRD: &str = "3NnzQ7jnkquUC5KuGBoKjcxB2D9";

/// A transaction that was begun on the tree before its cache is cleaned.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Changed {
    id: String,
    /// Each `install <id> <platform>` or `remove <id>`.
    operations: Vec<String>,
    /// How many of the operations were done, from the first.
    done: usize,
    /// How it was left: `done`, `abandoned` or `open`.
    end: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Outcome {
    /// The files that were deleted, as what did it says, or the code of its
    /// error.
    removed: Vec<String>,
    /// How many bytes it says they were.
    bytes: u64,
    /// What is in the cache afterwards, in the order of the paths, with `/`
    /// after a directory.
    left: Vec<String>,
}

/// A tree for linux-arm64 is made, the transactions are done on its
/// database, and the files are put in its cache. Then the cache is cleaned
/// or cleared.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Case {
    name: String,
    /// The tree's `reversible`.
    reversible: u16,
    /// The addresses of the repositories in the trust list.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    repositories: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    transactions: Vec<Changed>,
    /// Paths in the cache, each a file of ten bytes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    files: Vec<String>,
    /// `clean` or `clear`.
    op: String,
    expect: Outcome,
}

/// The manifest of a package with nothing in it.
fn manifest(id: &str, platform: &str) -> Manifest {
    let (name, version) = id.split_once('@').unwrap();
    let (publisher, name) = name.split_once('/').unwrap();
    let (os, arch) = platform.split_once('-').unwrap();
    let text = format!(
        r#"{{"v":1,"name":"{name}","version":"{version}","publisher":"{publisher}","arch":"{arch}","os":"{os}","summary":"","description":"","requirements":[],"metadata":{{}},"actions":[]}}"#
    );
    Manifest::from_json(text.as_bytes()).unwrap()
}

fn listing(root: &Path, dir: &Path, lines: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let place = entry.unwrap().path();
        let path = place.strip_prefix(root).unwrap().to_str().unwrap();
        let path = path.replace(std::path::MAIN_SEPARATOR, "/");
        if place.is_dir() {
            listing(root, &place, lines);
            lines.push(format!("{path}/"));
        } else {
            lines.push(path);
        }
    }
}

impl Case {
    fn run(&self) -> Outcome {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("tree");
        let mut config = TreeConfig::new("linux-arm64".parse::<Platform>().unwrap()).unwrap();
        config.reversible = self.reversible;
        let mut tree = Tree::init(&root, &config).unwrap();
        let mut state = tree.state().unwrap();
        for address in &self.repositories {
            let channels = ["stable".parse().unwrap()].into();
            let entry = TrustEntry::new(address.parse().unwrap(), channels);
            state.add_repository(&entry).unwrap();
        }
        for changed in &self.transactions {
            let id = changed.id.parse().unwrap();
            let mut operations = Vec::new();
            let mut manifests = Vec::new();
            for text in &changed.operations {
                let words: Vec<&str> = text.split(' ').collect();
                if words[0] == "install" {
                    operations.push(Operation::install(words[1].parse().unwrap(), true));
                    manifests.push(Some(manifest(words[1], words[2])));
                } else {
                    operations.push(Operation::remove(words[1].parse().unwrap()));
                    manifests.push(None);
                }
            }
            state
                .begin(&id, &[], Policy::Updated, None, &operations)
                .unwrap();
            for (index, manifest) in manifests.iter().enumerate().take(changed.done) {
                state.complete(&id, index, manifest.as_ref()).unwrap();
            }
            match changed.end.as_str() {
                "done" => state.finish(&id).unwrap(),
                "abandoned" => state.abandon(&id).unwrap(),
                _ => {}
            }
        }
        drop(state);
        let cache = tree.cache_dir();
        for file in &self.files {
            let place = cache.join(file);
            std::fs::create_dir_all(place.parent().unwrap()).unwrap();
            std::fs::write(place, TEXT).unwrap();
        }
        let cleaned = match self.op.as_str() {
            "clean" => tree.cache_clean(),
            _ => tree.cache_clear(),
        };
        let (removed, bytes) = match cleaned {
            Ok(cleaned) => (cleaned.removed, cleaned.bytes),
            Err(error) => (vec![pelz::Code::code(&error).to_string()], 0),
        };
        let mut left = Vec::new();
        listing(&cache, &cache, &mut left);
        left.sort();
        Outcome {
            removed,
            bytes,
            left,
        }
    }
}

// --- writing a case ---

fn id(short: &str) -> String {
    let (name, version) = short.split_once('@').unwrap();
    format!("a.example/{name}@{version}_{BUILT}")
}

/// The path in the cache of an archive: `lib@1.0.0 linux-arm64`.
fn archive(short: &str, platform: &str) -> String {
    let (name, version) = short.split_once('@').unwrap();
    format!("packages/a.example/{name}@{version}_{BUILT}-{platform}.opkg")
}

fn install(short: &str) -> String {
    format!("install {} linux-arm64", id(short))
}

fn remove(short: &str) -> String {
    format!("remove {}", id(short))
}

fn changed(id: &str, operations: &[String], done: usize, end: &str) -> Changed {
    Changed {
        id: id.to_string(),
        operations: operations.to_vec(),
        done,
        end: end.to_string(),
    }
}

fn done(id: &str, operations: &[String]) -> Changed {
    changed(id, operations, operations.len(), "done")
}

struct Given {
    reversible: u16,
    repositories: Vec<&'static str>,
    transactions: Vec<Changed>,
    files: Vec<String>,
    op: &'static str,
}

fn given(reversible: u16, transactions: Vec<Changed>, files: &[&String]) -> Given {
    Given {
        reversible,
        repositories: Vec::new(),
        transactions,
        files: files.iter().map(|file| (*file).clone()).collect(),
        op: "clean",
    }
}

/// A case: what is given, and the files that are deleted. What is left is
/// the other files, and the directories they are in.
fn case(name: &str, given: Given, removed: &[&String]) -> Case {
    let removed: Vec<String> = removed.iter().map(|file| (*file).clone()).collect();
    let mut sorted = removed.clone();
    sorted.sort();
    let mut left = std::collections::BTreeSet::new();
    for file in given.files.iter().filter(|file| !removed.contains(file)) {
        left.insert(file.clone());
        let mut above = file.as_str();
        while let Some((dir, _)) = above.rsplit_once('/') {
            left.insert(format!("{dir}/"));
            above = dir;
        }
    }
    Case {
        name: name.to_string(),
        reversible: given.reversible,
        repositories: given.repositories.iter().map(ToString::to_string).collect(),
        transactions: given.transactions,
        files: given.files,
        op: given.op.to_string(),
        expect: Outcome {
            bytes: 10 * sorted.len() as u64,
            removed: sorted,
            left: left.into_iter().collect(),
        },
    }
}

fn cases() -> Vec<Case> {
    let s = |text: &str| text.to_string();
    let lib = archive("lib@1.0.0", "linux-arm64");
    let lib_old = archive("lib@0.9.0", "linux-arm64");
    let lib_elsewhere = archive("lib@1.0.0", "linux-x8664");
    let tool = archive("tool@1.0.0", "all-all");
    let other = s("packages/b.example/lib@1.0.0_20261221T093000Z-linux-arm64.opkg");
    let (a, b, c) = (
        archive("a@1.0.0", "linux-arm64"),
        archive("b@1.0.0", "all-all"),
        archive("c@1.0.0", "linux-arm64"),
    );
    // three packages are installed, and then two of them removed, one at a time
    let three = || {
        vec![
            done(
                FIRST,
                &[
                    install("a@1.0.0"),
                    format!("install {} all-all", id("b@1.0.0")),
                    install("c@1.0.0"),
                ],
            ),
            done(SECOND, &[remove("a@1.0.0")]),
            done(THIRD, &[remove("b@1.0.0")]),
        ]
    };
    let listed = |mut given: Given| {
        given.repositories = vec!["https://r.example/a.example/main"];
        given
    };
    let clear = |mut given: Given| {
        given.op = "clear";
        given
    };
    let meta = |rest: &str| format!("metadata/{rest}");
    let (main, main_tag, main_any, main_os) = (
        meta("a.example/main/linux-arm64.db"),
        meta("a.example/main/linux-arm64.db.tag"),
        meta("a.example/main/all-all.db"),
        meta("a.example/main/linux-all.db.tag"),
    );
    let (main_mac, gone, gone_tag, others) = (
        meta("a.example/main/darwin-arm64.db"),
        meta("a.example/old/linux-arm64.db"),
        meta("a.example/old/linux-arm64.db.tag"),
        meta("b.example/main/linux-arm64.db"),
    );
    let (stray, staged, deep, apart) = (
        s("stray"),
        s("packages/.tmpAbC123"),
        s("packages/a.example/sub/deep/file"),
        s("other/thing"),
    );
    vec![
        case(
            "the-archives-of-what-is-installed-are-kept",
            given(
                5,
                vec![done(
                    FIRST,
                    &[
                        install("lib@1.0.0"),
                        format!("install {} all-all", id("tool@1.0.0")),
                    ],
                )],
                &[&lib, &lib_old, &lib_elsewhere, &tool, &other],
            ),
            // another version, another platform's, and another publisher's
            &[&lib_old, &lib_elsewhere, &other],
        ),
        case(
            "what-the-last-transactions-removed-is-kept",
            given(2, three(), &[&a, &b, &c]),
            &[],
        ),
        case(
            "and-not-what-one-before-them-removed",
            given(1, three(), &[&a, &b, &c]),
            &[&a],
        ),
        case(
            "with-none-reversible-only-what-is-installed-is-kept",
            given(0, three(), &[&a, &b, &c]),
            &[&a, &b],
        ),
        case(
            "what-was-removed-is-kept-for-any-platform-the-tree-takes",
            given(
                5,
                three(),
                &[
                    &archive("a@1.0.0", "linux-all"),
                    &archive("a@1.0.0", "all-all"),
                    &archive("a@1.0.0", "darwin-arm64"),
                    &archive("a@2.0.0", "linux-arm64"),
                ],
            ),
            &[
                &archive("a@1.0.0", "darwin-arm64"),
                &archive("a@2.0.0", "linux-arm64"),
            ],
        ),
        case(
            "every-package-of-an-open-transaction-is-kept",
            given(
                0,
                vec![changed(
                    FIRST,
                    &[install("a@1.0.0"), install("c@1.0.0")],
                    1,
                    "open",
                )],
                &[&a, &c, &lib],
            ),
            &[&lib],
        ),
        case(
            "one-that-was-abandoned-is-one-of-the-last",
            given(
                1,
                vec![
                    done(FIRST, &[install("a@1.0.0"), install("c@1.0.0")]),
                    changed(
                        SECOND,
                        &[remove("a@1.0.0"), remove("c@1.0.0")],
                        1,
                        "abandoned",
                    ),
                ],
                &[&a, &c, &lib],
            ),
            // a was removed by it, and c is still installed
            &[&lib],
        ),
        case(
            "the-metadata-of-the-repositories-in-the-trust-list-is-kept",
            listed(given(
                5,
                Vec::new(),
                &[
                    &main, &main_tag, &main_any, &main_os, &main_mac, &gone, &gone_tag, &others,
                ],
            )),
            // another platform's, and of repositories that are not listed
            &[&main_mac, &gone, &gone_tag, &others],
        ),
        case(
            "whatever-else-is-in-the-cache-goes",
            listed(given(
                5,
                Vec::new(),
                &[&stray, &staged, &deep, &apart, &main],
            )),
            &[&stray, &staged, &deep, &apart],
        ),
        case("a-cache-with-nothing-in-it", given(5, three(), &[]), &[]),
        case(
            "clearing-keeps-nothing",
            clear(listed(given(
                5,
                vec![changed(
                    FIRST,
                    &[install("a@1.0.0"), install("c@1.0.0")],
                    1,
                    "open",
                )],
                &[&a, &c, &main, &main_tag, &stray],
            ))),
            &[&a, &c, &main, &main_tag, &stray],
        ),
    ]
}

vector_tests!("testdata/vectors/tree_cache.json", Layout::Pretty);

#[test]
fn a_tree_that_was_opened_to_read_keeps_its_cache() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("tree");
    let config = TreeConfig::new("linux-arm64".parse::<Platform>().unwrap()).unwrap();
    let made = Tree::init(&root, &config).unwrap();
    let file = made.cache_dir().join("stray");
    std::fs::write(&file, TEXT).unwrap();
    drop(made);
    let mut tree = Tree::open(&root, Access::ReadOnly).unwrap();
    let code = |error: orbital::Error| pelz::Code::code(&error).to_string();
    assert_eq!(code(tree.cache_clean().unwrap_err()), "read-only");
    assert_eq!(code(tree.cache_clear().unwrap_err()), "read-only");
    assert!(file.exists());
}

#[test]
fn where_things_are_in_a_cache() {
    let dir = tempfile::tempdir().unwrap();
    let config = TreeConfig::new("linux-arm64".parse::<Platform>().unwrap()).unwrap();
    let tree = Tree::init(&dir.path().join("tree"), &config).unwrap();
    let cache = tree.cache_dir();
    let header = manifest(&id("lib@1.0.0"), "all-all").header().clone();
    assert_eq!(
        tree.archive_path(&header),
        cache.join(archive("lib@1.0.0", "all-all"))
    );
    assert_eq!(
        tree.metadata_path(
            &orbital::repository::RepositoryName::new(
                header.publisher.clone(),
                "main".parse().unwrap()
            ),
            config.platform,
        ),
        cache.join("metadata/a.example/main/linux-arm64.db")
    );
}
