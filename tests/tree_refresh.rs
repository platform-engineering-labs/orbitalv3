//! Refreshing a tree: the publishers' trust and the repositories' metadata,
//! against the rules in `Design.md`.

#![cfg(feature = "tree")]

use orbital::{
    Header, Id, Metadata as Extra, Platform,
    archive::Archive,
    build::{Builder, Contents},
    opki::{Algorithm, Domain, DomainTrust, PrivateKey, SigningKey, ca},
    repository::{Channel, MemoryStore, Metadata, Refresh, Repository, Source},
    tree::{Access, Refreshed, Remote, Security, Tree, TreeConfig, TrustEntry},
};
use pelz::Code;
use std::{
    collections::BTreeMap,
    fs::File,
    path::{Path, PathBuf},
};
use time::{Duration as Span, OffsetDateTime, macros::datetime};

const BUILT: &str = "20261221T093000Z";
const NOW: OffsetDateTime = datetime!(2026-12-22 00:00:00 UTC);

fn platform(text: &str) -> Platform {
    text.parse().unwrap()
}

fn stable() -> Channel {
    "stable".parse().unwrap()
}

/// A key that signs for `publisher`, and the trust that says so, fetched an
/// hour before `at` and good for an hour after it.
fn signer(publisher: &str, at: OffsetDateTime) -> (PrivateKey, DomainTrust) {
    let domain: Domain = publisher.parse().unwrap();
    let key = || PrivateKey::generate(Algorithm::Ed25519).unwrap();
    let (root_key, issuer_key, signer_key) = (key(), key(), key());
    let named = |name: &str| ca::Params::named(name).not_before(datetime!(2026-12-19 00:00:00 UTC));
    let root = ca::root(&domain, &root_key, named("root")).unwrap();
    let issuer = ca::issuer(
        &root,
        &root_key,
        &issuer_key.public_key_der(),
        named("issuer"),
    )
    .unwrap();
    let signer = ca::signer(
        &issuer,
        &issuer_key,
        &signer_key.public_key_der(),
        named("release"),
    )
    .unwrap();
    let trust = DomainTrust {
        domain: domain.clone(),
        authority: domain,
        roots: std::collections::BTreeSet::from([root.key_id()]),
        certs: vec![root, issuer, signer],
        fetched_at: at - Span::hours(1),
        expires_at: at + Span::hours(1),
    };
    (signer_key, trust)
}

/// Build the package `publisher/short` for `on` in `dir`, signed with `key`.
fn build(dir: &Path, publisher: &str, short: &str, on: &str, key: &PrivateKey) -> PathBuf {
    let (name, version) = short.split_once('@').unwrap();
    let id: Id = format!("{publisher}/{name}@{version}_{BUILT}")
        .parse()
        .unwrap();
    let on = platform(on);
    let header = Header {
        name: id.name.name,
        version: id.version,
        publisher: id.name.publisher,
        originator: None,
        license: None,
        arch: on.arch,
        os: on.os,
        summary: String::new(),
        description: String::new(),
        requirements: Vec::new(),
        metadata: Extra::new(),
    };
    let mut builder = Builder::new(header);
    let owner = || "root".parse().unwrap();
    builder
        .file(
            format!("bin/{name}").parse().unwrap(),
            owner(),
            owner(),
            "0755".parse().unwrap(),
            Contents::Bytes(format!("{name} {version}").into_bytes()),
        )
        .unwrap();
    let (_, path) = builder.write_into(dir).unwrap();
    let mut signed = Vec::new();
    Archive::open(File::open(&path).unwrap())
        .unwrap()
        .sign(key, datetime!(2026-12-21 10:00:00 UTC), &mut signed)
        .unwrap();
    std::fs::write(&path, signed).unwrap();
    path
}

/// What is outside the tree: the repositories, by `publisher/reponame`, and
/// what a lookup of each publisher finds.
#[derive(Default)]
struct Outside {
    stores: BTreeMap<String, MemoryStore>,
    trusts: BTreeMap<String, DomainTrust>,
    keys: BTreeMap<String, PrivateKey>,
    /// The publishers that were looked up, in order.
    lookups: Vec<String>,
    /// The repositories whose stores were asked for, in order.
    reached: Vec<String>,
    dir: Option<tempfile::TempDir>,
}

impl Outside {
    /// A publisher, with a repository `main` that has nothing in it.
    fn publisher(&mut self, publisher: &str) {
        let (key, trust) = signer(publisher, NOW);
        self.keys.insert(publisher.to_string(), key);
        self.trusts.insert(publisher.to_string(), trust);
        let store = MemoryStore::new();
        Repository::new(&store, publisher.parse().unwrap(), "main".parse().unwrap())
            .init()
            .unwrap();
        self.stores.insert(format!("{publisher}/main"), store);
    }

    fn publish(&mut self, publisher: &str, short: &str, on: &str) {
        let dir = self.dir.get_or_insert_with(|| tempfile::tempdir().unwrap());
        let archive = build(dir.path(), publisher, short, on, &self.keys[publisher]);
        let store = &self.stores[&format!("{publisher}/main")];
        Repository::new(store, publisher.parse().unwrap(), "main".parse().unwrap())
            .publish(&[archive], &[stable()], 0)
            .unwrap();
    }
}

impl Remote for Outside {
    fn trust(&mut self, publisher: &Domain) -> orbital::Result<DomainTrust> {
        self.lookups.push(publisher.to_string());
        self.trusts
            .get(publisher.as_str())
            .cloned()
            .ok_or_else(|| std::io::Error::other("the name servers cannot be reached").into())
    }

    fn source(&mut self, entry: &TrustEntry) -> orbital::Result<Box<dyn Source + '_>> {
        self.reached.push(entry.repository());
        match self.stores.get(&entry.repository()) {
            Some(store) => Ok(Box::new(store)),
            None => Err(orbital::Error::NoSuchRepository(entry.repository())),
        }
    }
}

/// A tree for linux-arm64 with the repositories `main` of `publishers` in
/// its trust list.
fn tree(dir: &Path, security: Security, publishers: &[&str]) -> Tree {
    let mut config = TreeConfig::new(platform("linux-arm64")).unwrap();
    config.security = security;
    let tree = Tree::init(&dir.join("tree"), &config).unwrap();
    let mut state = tree.state().unwrap();
    for publisher in publishers {
        let address = format!("https://r.example/{publisher}/main");
        let entry = TrustEntry::new(address.parse().unwrap(), [stable()].into());
        state.add_repository(&entry).unwrap();
    }
    tree
}

/// What a refresh gave, a line for a repository: its name, and then how
/// each platform's metadata stands, or the code of its error.
fn said(refreshed: &[Refreshed]) -> Vec<String> {
    refreshed
        .iter()
        .map(|one| {
            let gave = match &one.platforms {
                Ok(platforms) => platforms
                    .iter()
                    .map(|(platform, refreshed)| {
                        assert!(refreshed.unverified.is_empty());
                        let state = match refreshed.state {
                            Refresh::Changed => "changed",
                            Refresh::Unchanged => "unchanged",
                            Refresh::Absent => "absent",
                        };
                        format!("{platform} {state}")
                    })
                    .collect::<Vec<_>>()
                    .join(", "),
                Err(error) => error.code().to_string(),
            };
            format!("{}: {gave}", one.repository)
        })
        .collect()
}

/// The packages in the copy of metadata the tree keeps, written short.
fn kept(tree: &Tree, publisher: &str, on: &str) -> Vec<String> {
    let path = tree.metadata_path(
        &publisher.parse().unwrap(),
        &"main".parse().unwrap(),
        platform(on),
    );
    let metadata = Metadata::open_read_only(&path).unwrap();
    let entries = metadata.entries(&[stable()]).unwrap();
    entries
        .iter()
        .map(|entry| {
            let version = entry.header.version.to_string();
            format!(
                "{}@{}",
                entry.header.name,
                version.replace(&format!("_{BUILT}"), "")
            )
        })
        .collect()
}

#[test]
fn a_refresh_brings_the_trust_and_the_metadata() {
    let dir = tempfile::tempdir().unwrap();
    let mut outside = Outside::default();
    outside.publisher("a.example");
    outside.publish("a.example", "lib@1.0.0", "linux-arm64");
    outside.publish("a.example", "tool@1.0.0", "all-all");
    let mut tree = tree(dir.path(), Security::Default, &["a.example"]);
    let publisher: Domain = "a.example".parse().unwrap();
    assert!(tree.snapshot(&publisher, NOW).unwrap().is_none());

    let refreshed = tree.refresh(&mut outside, NOW).unwrap();
    assert_eq!(
        said(&refreshed),
        ["a.example/main: linux-arm64 changed, linux-all absent, all-all changed"]
    );
    assert_eq!(outside.lookups, ["a.example"]);
    assert_eq!(kept(&tree, "a.example", "linux-arm64"), ["lib@1.0.0"]);
    assert_eq!(kept(&tree, "a.example", "all-all"), ["tool@1.0.0"]);
    let snapshot = tree.snapshot(&publisher, NOW).unwrap().unwrap();
    assert_eq!(snapshot.trust, outside.trusts["a.example"]);
    assert!(!snapshot.stale);

    // nothing changed, and the snapshot has not run out: nothing is looked up
    let refreshed = tree.refresh(&mut outside, NOW + Span::minutes(30)).unwrap();
    assert_eq!(
        said(&refreshed),
        ["a.example/main: linux-arm64 unchanged, linux-all absent, all-all unchanged"]
    );
    assert_eq!(outside.lookups, ["a.example"]);

    // once it has run out it is looked up again, and what is found is kept
    let later = NOW + Span::hours(2);
    assert!(tree.snapshot(&publisher, later).unwrap().unwrap().stale);
    let mut found = outside.trusts["a.example"].clone();
    (found.fetched_at, found.expires_at) = (later, later + Span::hours(1));
    outside
        .trusts
        .insert("a.example".to_string(), found.clone());
    outside.publish("a.example", "lib@2.0.0", "linux-arm64");
    let refreshed = tree.refresh(&mut outside, later).unwrap();
    assert_eq!(
        said(&refreshed),
        ["a.example/main: linux-arm64 changed, linux-all absent, all-all unchanged"]
    );
    assert_eq!(outside.lookups, ["a.example", "a.example"]);
    assert_eq!(
        kept(&tree, "a.example", "linux-arm64"),
        ["lib@1.0.0", "lib@2.0.0"]
    );
    let snapshot = tree.snapshot(&publisher, later).unwrap().unwrap();
    assert_eq!(snapshot.trust, found);
    assert!(!snapshot.stale);
}

#[test]
fn a_repository_that_cannot_be_refreshed_does_not_stop_the_others() {
    let dir = tempfile::tempdir().unwrap();
    let mut outside = Outside::default();
    for publisher in ["a.example", "b.example", "c.example", "d.example"] {
        outside.publisher(publisher);
        outside.publish(publisher, "lib@1.0.0", "linux-arm64");
    }
    // b's trust cannot be looked up, and c's repository is not there
    outside.trusts.remove("b.example");
    outside.stores.remove("c.example/main");
    let mut tree = tree(
        dir.path(),
        Security::Default,
        &["a.example", "b.example", "c.example", "d.example"],
    );
    // and one that is not used is not refreshed
    let mut state = tree.state().unwrap();
    let mut unused = state
        .repository(&"d.example".parse().unwrap(), &"main".parse().unwrap())
        .unwrap()
        .unwrap();
    unused.enabled = false;
    state.update_repository(&unused).unwrap();
    drop(state);

    let refreshed = tree.refresh(&mut outside, NOW).unwrap();
    assert_eq!(
        said(&refreshed),
        [
            "a.example/main: linux-arm64 changed, linux-all absent, all-all absent",
            "b.example/main: trust-lookup",
            "c.example/main: no-such-repository",
        ]
    );
    assert_eq!(outside.lookups, ["a.example", "b.example", "c.example"]);
    let Err(error) = &refreshed[1].platforms else {
        panic!()
    };
    assert!(error.to_string().contains("`offline`"), "{error}");
    assert_eq!(kept(&tree, "a.example", "linux-arm64"), ["lib@1.0.0"]);
    // c's trust was found, and is kept
    assert!(
        tree.snapshot(&"c.example".parse().unwrap(), NOW)
            .unwrap()
            .is_some()
    );
}

#[test]
fn offline_nothing_is_looked_up() {
    let dir = tempfile::tempdir().unwrap();
    let mut outside = Outside::default();
    outside.publisher("a.example");
    outside.publish("a.example", "lib@1.0.0", "linux-arm64");
    let mut tree = tree(dir.path(), Security::Offline, &["a.example"]);

    // without a snapshot there is nothing to verify against
    let refreshed = tree.refresh(&mut outside, NOW).unwrap();
    assert_eq!(said(&refreshed), ["a.example/main: no-trust"]);

    // with one, it is used however old it is
    let mut old = outside.trusts["a.example"].clone();
    (old.fetched_at, old.expires_at) = (NOW - Span::days(90), NOW - Span::days(89));
    tree.state().unwrap().set_trust(&old).unwrap();
    let publisher: Domain = "a.example".parse().unwrap();
    assert!(tree.snapshot(&publisher, NOW).unwrap().unwrap().stale);
    let refreshed = tree.refresh(&mut outside, NOW).unwrap();
    assert_eq!(
        said(&refreshed),
        ["a.example/main: linux-arm64 changed, linux-all absent, all-all absent"]
    );
    assert_eq!(kept(&tree, "a.example", "linux-arm64"), ["lib@1.0.0"]);
    assert!(outside.lookups.is_empty());
    assert_eq!(tree.snapshot(&publisher, NOW).unwrap().unwrap().trust, old);
}

#[test]
fn a_tree_that_was_opened_to_read_is_not_refreshed() {
    let dir = tempfile::tempdir().unwrap();
    let mut outside = Outside::default();
    outside.publisher("a.example");
    drop(tree(dir.path(), Security::Default, &["a.example"]));
    let mut tree = Tree::open(&dir.path().join("tree"), Access::ReadOnly).unwrap();
    let error = tree.refresh(&mut outside, NOW).unwrap_err();
    assert_eq!(error.code(), "read-only");
    assert!(outside.lookups.is_empty());
}

/// Getting the packages a change installs, and installing them.
#[cfg(all(feature = "engine", unix))]
mod obtaining {
    use super::*;
    use orbital::{
        engine::{Archives, obtain},
        solve::Policy,
        tree::Operation,
    };

    fn id(short: &str) -> Id {
        let (name, version) = short.split_once('@').unwrap();
        format!("a.example/{name}@{version}_{BUILT}")
            .parse()
            .unwrap()
    }

    /// A publisher with two packages, and a tree that was refreshed.
    fn world(dir: &Path, security: Security) -> (Outside, Tree) {
        let mut outside = Outside::default();
        outside.publisher("a.example");
        outside.publish("a.example", "lib@1.0.0", "linux-arm64");
        outside.publish("a.example", "tool@1.0.0", "all-all");
        let mut tree = tree(dir, Security::Default, &["a.example"]);
        tree.refresh(&mut outside, NOW).unwrap();
        outside.reached.clear();
        if security == Security::Offline {
            // the tree is one that looks nothing up from here on
            let root = tree.root().to_path_buf();
            drop(tree);
            let mut config = TreeConfig::new(platform("linux-arm64")).unwrap();
            config.security = security;
            std::fs::write(root.join(".ops/tree.pkl"), config.to_pkl()).unwrap();
            tree = Tree::open(&root, Access::Writable).unwrap();
        }
        (outside, tree)
    }

    #[test]
    fn packages_are_fetched_verified_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let (mut outside, tree) = world(dir.path(), Security::Default);
        let ids = [id("tool@1.0.0"), id("lib@1.0.0")];

        let got = obtain(&tree, &mut outside, &ids, NOW).unwrap();
        let cache = tree.cache_dir().join("packages/a.example");
        assert_eq!(
            got.iter()
                .map(|one| (one.id.clone(), one.path.clone(), one.fetched))
                .collect::<Vec<_>>(),
            [
                (
                    ids[0].clone(),
                    cache.join(format!("tool@1.0.0_{BUILT}-all-all.opkg")),
                    true
                ),
                (
                    ids[1].clone(),
                    cache.join(format!("lib@1.0.0_{BUILT}-linux-arm64.opkg")),
                    true
                ),
            ]
        );
        assert_eq!(outside.reached, ["a.example/main", "a.example/main"]);

        // what is in the cache is not fetched again
        let again = obtain(&tree, &mut outside, &ids, NOW).unwrap();
        assert!(again.iter().all(|one| !one.fetched));
        assert_eq!(outside.reached.len(), 2);

        // nor is what the repository no longer has, if the cache has it
        outside.stores.remove("a.example/main");
        assert!(obtain(&tree, &mut outside, &ids, NOW).is_ok());
    }

    #[test]
    fn what_is_got_is_installed() {
        let dir = tempfile::tempdir().unwrap();
        let (mut outside, mut tree) = world(dir.path(), Security::Default);
        let ids = [id("lib@1.0.0"), id("tool@1.0.0")];
        let got = obtain(&tree, &mut outside, &ids, NOW).unwrap();
        let mut archives = Archives::new(&got);
        let transaction = "3NnzQ7g1lKPBDW6SDpUWZGSOIGd".parse().unwrap();
        let operations: Vec<Operation> = ids
            .iter()
            .map(|id| Operation::install(id.clone(), true))
            .collect();
        tree.begin(
            &transaction,
            &[],
            Policy::Updated,
            None,
            &operations,
            &mut archives,
        )
        .unwrap();
        tree.resume(&transaction, &mut archives).unwrap();
        let read = |name: &str| std::fs::read_to_string(tree.root().join(name)).unwrap();
        assert_eq!(read("bin/lib"), "lib 1.0.0");
        assert_eq!(read("bin/tool"), "tool 1.0.0");
        assert_eq!(tree.state().unwrap().installed().unwrap().len(), 2);
    }

    #[test]
    fn what_does_not_verify_is_not_kept() {
        let dir = tempfile::tempdir().unwrap();
        let (mut outside, tree) = world(dir.path(), Security::Default);
        let lib = [id("lib@1.0.0")];
        let got = obtain(&tree, &mut outside, &lib, NOW).unwrap();
        let path = got[0].path.clone();

        // an archive in the cache that was changed is fetched again
        let mut bytes = std::fs::read(&path).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 0xff;
        std::fs::write(&path, &bytes).unwrap();
        let got = obtain(&tree, &mut outside, &lib, NOW).unwrap();
        assert!(got[0].fetched);

        // one that another key signed, under the same name, is not used:
        // with the repository gone there is nothing to take its place
        let (other, _) = signer("a.example", NOW);
        let forged = build(dir.path(), "a.example", "lib@1.0.0", "linux-arm64", &other);
        std::fs::copy(&forged, &path).unwrap();
        outside.stores.remove("a.example/main");
        let error = obtain(&tree, &mut outside, &lib, NOW).unwrap_err();
        assert_eq!(error.code(), "no-such-repository");
        assert!(!path.exists());

        // and what no repository lists is not to be had
        let error = obtain(&tree, &mut outside, &[id("lib@9.0.0")], NOW).unwrap_err();
        assert_eq!(error.code(), "no-such-package");
    }

    #[test]
    fn what_a_repository_swapped_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let (mut outside, tree) = world(dir.path(), Security::Default);
        // the archive is put in the repository again, built anew: it is not
        // the one the metadata listed when the tree was refreshed
        let store = &outside.stores["a.example/main"];
        let key = format!("linux-arm64/lib@1.0.0_{BUILT}-linux-arm64.opkg");
        let (other, _) = signer("a.example", NOW);
        let forged = build(dir.path(), "a.example", "lib@1.0.0", "linux-arm64", &other);
        orbital::repository::Store::write(store, &key, &forged).unwrap();
        let error = obtain(&tree, &mut outside, &[id("lib@1.0.0")], NOW).unwrap_err();
        assert_eq!(error.code(), "invalid-archive");
        let cache = tree.cache_dir().join("packages/a.example");
        let left: Vec<_> = std::fs::read_dir(&cache).unwrap().collect();
        assert!(left.is_empty(), "{left:?}");
    }

    #[test]
    fn the_trust_is_looked_up_again_when_it_has_run_out() {
        let dir = tempfile::tempdir().unwrap();
        let (mut outside, tree) = world(dir.path(), Security::Default);
        let later = NOW + Span::hours(2);
        let mut found = outside.trusts["a.example"].clone();
        (found.fetched_at, found.expires_at) = (later, later + Span::hours(1));
        outside.trusts.insert("a.example".to_string(), found);
        obtain(&tree, &mut outside, &[id("lib@1.0.0")], later).unwrap();
        assert_eq!(outside.lookups, ["a.example", "a.example"]);

        // and where nothing is looked up, the snapshot the tree has is used
        let dir = tempfile::tempdir().unwrap();
        let (mut outside, tree) = world(dir.path(), Security::Offline);
        obtain(&tree, &mut outside, &[id("lib@1.0.0")], later).unwrap();
        assert_eq!(outside.lookups, ["a.example"]);
    }

    #[test]
    fn a_tree_that_was_opened_to_read_gets_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (mut outside, tree) = world(dir.path(), Security::Default);
        let root = tree.root().to_path_buf();
        drop(tree);
        let tree = Tree::open(&root, Access::ReadOnly).unwrap();
        let error = obtain(&tree, &mut outside, &[id("lib@1.0.0")], NOW).unwrap_err();
        assert_eq!(error.code(), "read-only");
        assert!(outside.reached.is_empty());
    }
}
