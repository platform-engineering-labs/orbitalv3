//! Refreshing a tree: the publishers' trust and the repositories' metadata,
//! against the rules in `Design.md`.

#![cfg(feature = "tree")]

use orbital::{
    Header, Id, Metadata as Extra, Platform,
    archive::Archive,
    build::{Builder, Contents},
    opki::{Algorithm, Domain, DomainTrust, KeyId, PrivateKey, SigningKey, ca},
    ostore::{MemoryStore, Meta, ObjectKey, Size, Source, Store},
    repository::{Channel, Metadata, Refresh, Repository, RepositoryName},
    tree::{
        Access, Backends, Fetcher, RepositoryRefresh, Security, Tree, TreeConfig, TrustEntry,
        TrustLookup,
    },
};
use pelz::Code;
use std::{
    cell::RefCell,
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
    build_needing(dir, publisher, short, on, key, &[])
}

/// Build a package that needs the packages `needs` of its publisher, in any
/// version.
fn build_needing(
    dir: &Path,
    publisher: &str,
    short: &str,
    on: &str,
    key: &PrivateKey,
    needs: &[&str],
) -> PathBuf {
    build_with(dir, publisher, short, on, key, needs, &|_| {})
}

/// Build a package that has more: what `more` gives its builder, after the
/// program every package of the tests has.
fn build_with(
    dir: &Path,
    publisher: &str,
    short: &str,
    on: &str,
    key: &PrivateKey,
    needs: &[&str],
    more: &dyn Fn(&mut Builder),
) -> PathBuf {
    let (name, version) = short.split_once('@').unwrap();
    let id: Id = format!("{publisher}/{name}@{version}_{BUILT}")
        .parse()
        .unwrap();
    let on = platform(on);
    let header = Header {
        name: id.name().name.clone(),
        version: id.version().clone(),
        publisher: id.name().publisher.clone(),
        originator: None,
        license: None,
        arch: on.arch(),
        os: on.os(),
        summary: String::new(),
        description: String::new(),
        requirements: needs
            .iter()
            .map(|name| {
                let name = format!("{publisher}/{name}").parse().unwrap();
                orbital::Requirement::any(name, orbital::Method::Depends)
            })
            .collect(),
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
    more(&mut builder);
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
    lookups: RefCell<Vec<String>>,
    /// The publishers a signer's certificates were looked up of, in order.
    chains: RefCell<Vec<String>>,
    /// The repositories whose stores were asked for, in order.
    reached: RefCell<Vec<String>>,
    /// The files there are at URLs.
    at: BTreeMap<String, PathBuf>,
    dir: Option<tempfile::TempDir>,
    /// The records a publisher has of where its repositories are: each a
    /// name and a URI.
    records: BTreeMap<String, Vec<(String, String)>>,
    /// Whether the records cannot be looked up.
    records_down: std::cell::Cell<bool>,
    /// The publishers whose records were looked up, in order.
    record_lookups: RefCell<Vec<String>>,
    /// The repositories there are at addresses, which come before those
    /// there are by name.
    places: BTreeMap<String, MemoryStore>,
    /// The addresses whose stores were asked for, in order.
    reached_at: RefCell<Vec<String>>,
}

impl Outside {
    /// A publisher, with a repository `main` that has nothing in it.
    fn publisher(&mut self, publisher: &str) {
        let (key, trust) = signer(publisher, NOW);
        self.keys.insert(publisher.to_string(), key);
        self.trusts.insert(publisher.to_string(), trust);
        let store = MemoryStore::new();
        Repository::new(&store, format!("{publisher}/main").parse().unwrap())
            .init()
            .unwrap();
        self.stores.insert(format!("{publisher}/main"), store);
    }

    fn publish(&mut self, publisher: &str, short: &str, on: &str) {
        self.publish_needing(publisher, short, on, &[]);
    }

    fn publish_needing(&mut self, publisher: &str, short: &str, on: &str, needs: &[&str]) {
        let dir = self.dir.get_or_insert_with(|| tempfile::tempdir().unwrap());
        let key = &self.keys[publisher];
        let archive = build_needing(dir.path(), publisher, short, on, key, needs);
        let store = &self.stores[&format!("{publisher}/main")];
        Repository::new(store, format!("{publisher}/main").parse().unwrap())
            .publish(&[archive], &[stable()], 0)
            .unwrap();
    }
}

impl Outside {
    /// Publish a package that has more: see [`build_with`].
    fn publish_with(
        &mut self,
        publisher: &str,
        short: &str,
        on: &str,
        more: &dyn Fn(&mut Builder),
    ) {
        let dir = self.dir.get_or_insert_with(|| tempfile::tempdir().unwrap());
        let key = &self.keys[publisher];
        let archive = build_with(dir.path(), publisher, short, on, key, &[], more);
        let store = &self.stores[&format!("{publisher}/main")];
        Repository::new(store, format!("{publisher}/main").parse().unwrap())
            .publish(&[archive], &[stable()], 0)
            .unwrap();
    }
}

/// What a publisher has is found as it is in DNS: its roots by its name,
/// and the certificates of a key that signs by the key.
impl TrustLookup for Outside {
    fn trust(
        &self,
        publisher: &Domain,
        held: Option<&DomainTrust>,
    ) -> orbital::Result<DomainTrust> {
        self.lookups.borrow_mut().push(publisher.to_string());
        let Some(all) = self.trusts.get(publisher.as_str()) else {
            return Err(std::io::Error::other("the name servers cannot be reached").into());
        };
        let mut found = all.clone();
        found.certs.retain(|certificate| {
            let key = certificate.key_id();
            all.roots.contains(&key) || held.is_some_and(|held| held.cert(&key).is_some())
        });
        Ok(found)
    }

    fn chain(&self, publisher: &Domain, signer: &KeyId) -> orbital::Result<DomainTrust> {
        self.chains.borrow_mut().push(publisher.to_string());
        match self.trusts.get(publisher.as_str()) {
            Some(all) if all.cert(signer).is_some() => Ok(all.clone()),
            Some(_) => Err(orbital::opki::Error::CertificateNotFound {
                role: "signer",
                key_id: *signer,
            }
            .into()),
            None => Err(std::io::Error::other("the name servers cannot be reached").into()),
        }
    }

    fn repositories(&self, publisher: &Domain) -> orbital::Result<Vec<orbital::opki::dns::Repo>> {
        self.record_lookups.borrow_mut().push(publisher.to_string());
        if self.records_down.get() {
            return Err(std::io::Error::other("the name servers cannot be reached").into());
        }
        let records = self.records.get(publisher.as_str());
        Ok(records
            .into_iter()
            .flatten()
            .map(|(name, uri)| orbital::opki::dns::Repo {
                name: name.clone(),
                uri: uri.clone(),
            })
            .collect())
    }
}

impl Backends for Outside {
    fn source(&self, entry: &TrustEntry) -> orbital::Result<Box<dyn Source + '_>> {
        self.reached
            .borrow_mut()
            .push(entry.repository().to_string());
        self.reached_at
            .borrow_mut()
            .push(entry.address.uri().to_string());
        if let Some(store) = self.places.get(entry.address.uri()) {
            return Ok(Box::new(store));
        }
        match self.stores.get(&entry.repository().to_string()) {
            Some(store) => Ok(Box::new(store)),
            None => Err(orbital::Error::NoSuchRepository(
                entry.repository().to_string(),
            )),
        }
    }

    fn store(&self, entry: &TrustEntry) -> orbital::Result<Box<dyn Store + '_>> {
        let address = entry.publish.as_ref().unwrap_or(&entry.address);
        if let Some(store) = self.places.get(address.uri()) {
            return Ok(Box::new(store));
        }
        match self.stores.get(&entry.repository().to_string()) {
            Some(store) => Ok(Box::new(store)),
            None => Err(orbital::Error::NoSuchRepository(
                entry.repository().to_string(),
            )),
        }
    }
}

impl Fetcher for Outside {
    fn fetch(&self, url: &str, to: &mut dyn std::io::Write) -> orbital::Result<()> {
        match self.at.get(url) {
            Some(path) => Ok(to.write_all(&std::fs::read(path)?)?),
            None => Err(orbital::Error::NoSuchPackage(url.to_string())),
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
fn said(refreshed: &[RepositoryRefresh]) -> Vec<String> {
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
    let path = tree.metadata_path(&format!("{publisher}/main").parse().unwrap(), platform(on));
    let metadata = Metadata::open_read_only(&path).unwrap();
    let entries = metadata.entries(&[stable()]).unwrap();
    entries
        .iter()
        .map(|entry| {
            let version = entry.header().version.to_string();
            format!(
                "{}@{}",
                entry.header().name,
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

    let refreshed = tree.refresh(&outside, NOW).unwrap();
    assert_eq!(
        said(&refreshed),
        ["a.example/main: linux-arm64 changed, linux-all absent, all-all changed"]
    );
    assert_eq!(*outside.lookups.borrow(), ["a.example"]);
    // the certificates of the key that signed them were looked up, once:
    // what was found by the publisher's name had its roots and no more
    assert_eq!(*outside.chains.borrow(), ["a.example"]);
    assert_eq!(kept(&tree, "a.example", "linux-arm64"), ["lib@1.0.0"]);
    assert_eq!(kept(&tree, "a.example", "all-all"), ["tool@1.0.0"]);
    let snapshot = tree.snapshot(&publisher, NOW).unwrap().unwrap();
    assert_eq!(snapshot.trust.certs.len(), 3);
    assert_eq!(snapshot.trust.roots, outside.trusts["a.example"].roots);
    assert!(!snapshot.stale);

    // nothing changed, and the snapshot has not run out: nothing is looked up
    let refreshed = tree.refresh(&outside, NOW + Span::minutes(30)).unwrap();
    assert_eq!(
        said(&refreshed),
        ["a.example/main: linux-arm64 unchanged, linux-all absent, all-all unchanged"]
    );
    assert_eq!(*outside.lookups.borrow(), ["a.example"]);

    // once it has run out it is looked up again, and what is found is kept
    let later = NOW + Span::hours(2);
    assert!(tree.snapshot(&publisher, later).unwrap().unwrap().stale);
    let mut found = outside.trusts["a.example"].clone();
    (found.fetched_at, found.expires_at) = (later, later + Span::hours(1));
    outside
        .trusts
        .insert("a.example".to_string(), found.clone());
    outside.publish("a.example", "lib@2.0.0", "linux-arm64");
    let refreshed = tree.refresh(&outside, later).unwrap();
    assert_eq!(
        said(&refreshed),
        ["a.example/main: linux-arm64 changed, linux-all absent, all-all unchanged"]
    );
    assert_eq!(*outside.lookups.borrow(), ["a.example", "a.example"]);
    // what the snapshot had was looked up again with it, and no key anew
    assert_eq!(outside.chains.borrow().len(), 1);
    assert_eq!(
        kept(&tree, "a.example", "linux-arm64"),
        ["lib@1.0.0", "lib@2.0.0"]
    );
    let snapshot = tree.snapshot(&publisher, later).unwrap().unwrap();
    assert_eq!(snapshot.trust.expires_at, found.expires_at);
    assert_eq!(snapshot.trust.certs.len(), 3);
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
        .repository(&"d.example/main".parse().unwrap())
        .unwrap()
        .unwrap();
    unused.enabled = false;
    state.update_repository(&unused).unwrap();
    drop(state);

    let refreshed = tree.refresh(&outside, NOW).unwrap();
    assert_eq!(
        said(&refreshed),
        [
            "a.example/main: linux-arm64 changed, linux-all absent, all-all absent",
            "b.example/main: trust-lookup",
            "c.example/main: no-such-repository",
        ]
    );
    assert_eq!(
        *outside.lookups.borrow(),
        ["a.example", "b.example", "c.example"]
    );
    let Err(error) = &refreshed[1].platforms else {
        panic!()
    };
    // what to do about it is said apart from what went wrong
    assert!(!error.to_string().contains("offline"), "{error}");
    assert!(error.hint().unwrap().contains("`offline`"), "{error}");
    assert_eq!(kept(&tree, "a.example", "linux-arm64"), ["lib@1.0.0"]);
    // c's trust was found, and is kept
    assert!(
        tree.snapshot(&"c.example".parse().unwrap(), NOW)
            .unwrap()
            .is_some()
    );
}

#[test]
fn what_a_key_the_publisher_does_not_have_signed_is_left_out() {
    let dir = tempfile::tempdir().unwrap();
    let mut outside = Outside::default();
    outside.publisher("a.example");
    outside.publish("a.example", "lib@1.0.0", "linux-arm64");
    // a package signed with a key that is not the publisher's
    let (other, _) = signer("a.example", NOW);
    let forged = build(dir.path(), "a.example", "tool@1.0.0", "linux-arm64", &other);
    let store = &outside.stores["a.example/main"];
    Repository::new(store, "a.example/main".parse().unwrap())
        .publish(&[forged], &[stable()], 0)
        .unwrap();
    let mut tree = tree(dir.path(), Security::Default, &["a.example"]);

    let refreshed = tree.refresh(&outside, NOW).unwrap();
    let platforms = refreshed[0].platforms.as_ref().unwrap();
    let left_out: Vec<String> = platforms[0]
        .1
        .unverified
        .iter()
        .map(|one| one.id.name().to_string())
        .collect();
    assert_eq!(left_out, ["a.example/tool"]);
    assert_eq!(kept(&tree, "a.example", "linux-arm64"), ["lib@1.0.0"]);
    // both keys were asked for, and the one there is was found
    assert_eq!(outside.chains.borrow().len(), 2);
    let publisher: Domain = "a.example".parse().unwrap();
    let snapshot = tree.snapshot(&publisher, NOW).unwrap().unwrap();
    assert_eq!(snapshot.trust.certs.len(), 3);
}

#[test]
fn offline_nothing_is_looked_up() {
    let dir = tempfile::tempdir().unwrap();
    let mut outside = Outside::default();
    outside.publisher("a.example");
    outside.publish("a.example", "lib@1.0.0", "linux-arm64");
    let mut tree = tree(dir.path(), Security::Offline, &["a.example"]);

    // without a snapshot there is nothing to verify against
    let refreshed = tree.refresh(&outside, NOW).unwrap();
    assert_eq!(said(&refreshed), ["a.example/main: no-trust"]);

    // with one, it is used however old it is
    let mut old = outside.trusts["a.example"].clone();
    (old.fetched_at, old.expires_at) = (NOW - Span::days(90), NOW - Span::days(89));
    tree.state().unwrap().set_trust(&old).unwrap();
    let publisher: Domain = "a.example".parse().unwrap();
    assert!(tree.snapshot(&publisher, NOW).unwrap().unwrap().stale);
    let refreshed = tree.refresh(&outside, NOW).unwrap();
    assert_eq!(
        said(&refreshed),
        ["a.example/main: linux-arm64 changed, linux-all absent, all-all absent"]
    );
    assert_eq!(kept(&tree, "a.example", "linux-arm64"), ["lib@1.0.0"]);
    assert!(outside.lookups.borrow().is_empty());
    assert_eq!(tree.snapshot(&publisher, NOW).unwrap().unwrap().trust, old);
}

#[test]
fn how_keys_are_checked_is_said_for_what_is_opened() {
    let dir = tempfile::tempdir().unwrap();
    let mut outside = Outside::default();
    outside.publisher("a.example");
    outside.publish("a.example", "lib@1.0.0", "linux-arm64");
    let mut tree = tree(dir.path(), Security::Default, &["a.example"]);
    let publisher: Domain = "a.example".parse().unwrap();
    let mut old = outside.trusts["a.example"].clone();
    (old.fetched_at, old.expires_at) = (NOW - Span::days(90), NOW - Span::days(89));
    tree.state().unwrap().set_trust(&old).unwrap();

    // offline for a tree that is not: nothing is looked up, the snapshot
    // that has run out is used, and the configuration says what it said
    tree.set_security(Some(Security::Offline));
    assert_eq!(tree.security(), Security::Offline);
    assert_eq!(tree.config().security, Security::Default);
    let refreshed = tree.refresh(&outside, NOW).unwrap();
    assert_eq!(
        said(&refreshed),
        ["a.example/main: linux-arm64 changed, linux-all absent, all-all absent"]
    );
    assert!(outside.lookups.borrow().is_empty());
    assert_eq!(tree.snapshot(&publisher, NOW).unwrap().unwrap().trust, old);

    // and as the configuration says again: what has run out is looked up
    tree.set_security(None);
    assert_eq!(tree.security(), Security::Default);
    tree.refresh(&outside, NOW).unwrap();
    assert_eq!(*outside.lookups.borrow(), ["a.example"]);
    assert_ne!(tree.snapshot(&publisher, NOW).unwrap().unwrap().trust, old);
}

#[test]
fn a_tree_that_was_opened_to_read_is_not_refreshed() {
    let dir = tempfile::tempdir().unwrap();
    let mut outside = Outside::default();
    outside.publisher("a.example");
    drop(tree(dir.path(), Security::Default, &["a.example"]));
    let mut tree = Tree::open(&dir.path().join("tree"), Access::ReadOnly).unwrap();
    let error = tree.refresh(&outside, NOW).unwrap_err();
    assert_eq!(error.code(), "read-only");
    assert!(outside.lookups.borrow().is_empty());
}

/// Getting the packages a change installs, and installing them.
#[cfg(all(feature = "engine", unix))]
mod obtaining {
    use super::*;
    use orbital::{
        engine::{
            Change, Chooser, Dependents, Fetch, InstallTarget, Orbital, Treefile, View,
            foundation::{
                Archives, NO_BANNER, apply, available, contents, find_sudo, info, install_jobs,
                is_file, obtain, propose, propose_reversal, remove_jobs, resolve,
                resolve_installed, retry, status, sudo_command, update_jobs,
            },
        },
        solve::{Job, Policy},
        tree::{Event, Operation, Progress, Provided, Status},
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
        outside.publish_needing("a.example", "app@1.0.0", "linux-arm64", &["lib"]);
        let mut tree = tree(dir, Security::Default, &["a.example"]);
        tree.refresh(&outside, NOW).unwrap();
        outside.reached.borrow_mut().clear();
        if security == Security::Offline {
            // the tree is one that looks nothing up from here on
            let root = tree.root().to_path_buf();
            drop(tree);
            let mut config = TreeConfig::new(platform("linux-arm64")).unwrap();
            config.security = security;
            tree = Tree::open(&root, Access::Writable).unwrap();
            tree.set_config(&config).unwrap();
        }
        (outside, tree)
    }

    #[test]
    fn packages_are_fetched_verified_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let (mut outside, tree) = world(dir.path(), Security::Default);
        let ids = [id("tool@1.0.0"), id("lib@1.0.0")];

        let got = obtain(&tree, &outside, &ids, NOW).unwrap();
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
        assert_eq!(
            *outside.reached.borrow(),
            ["a.example/main", "a.example/main"]
        );

        // what is in the cache is not fetched again
        let again = obtain(&tree, &outside, &ids, NOW).unwrap();
        assert!(again.iter().all(|one| !one.fetched));
        assert_eq!(outside.reached.borrow().len(), 2);

        // nor is what the repository no longer has, if the cache has it
        outside.stores.remove("a.example/main");
        assert!(obtain(&tree, &outside, &ids, NOW).is_ok());
    }

    #[test]
    fn what_is_got_is_installed() {
        let dir = tempfile::tempdir().unwrap();
        let (outside, mut tree) = world(dir.path(), Security::Default);
        let ids = [id("lib@1.0.0"), id("tool@1.0.0")];
        let got = obtain(&tree, &outside, &ids, NOW).unwrap();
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
        let got = obtain(&tree, &outside, &lib, NOW).unwrap();
        let path = got[0].path.clone();

        // an archive in the cache that was changed is fetched again
        let mut bytes = std::fs::read(&path).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 0xff;
        std::fs::write(&path, &bytes).unwrap();
        let got = obtain(&tree, &outside, &lib, NOW).unwrap();
        assert!(got[0].fetched);

        // one that another key signed, under the same name, is not used:
        // with the repository gone there is nothing to take its place
        let (other, _) = signer("a.example", NOW);
        let forged = build(dir.path(), "a.example", "lib@1.0.0", "linux-arm64", &other);
        std::fs::copy(&forged, &path).unwrap();
        outside.stores.remove("a.example/main");
        let error = obtain(&tree, &outside, &lib, NOW).unwrap_err();
        assert_eq!(error.code(), "no-such-repository");
        assert!(!path.exists());

        // and what no repository lists is not to be had
        let error = obtain(&tree, &outside, &[id("lib@9.0.0")], NOW).unwrap_err();
        assert_eq!(error.code(), "no-such-package");
    }

    #[test]
    fn what_a_repository_swapped_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let (outside, tree) = world(dir.path(), Security::Default);
        // the archive is put in the repository again, built anew: it is not
        // the one the metadata listed when the tree was refreshed
        let store = &outside.stores["a.example/main"];
        let key = format!("linux-arm64/lib@1.0.0_{BUILT}-linux-arm64.opkg");
        let (other, _) = signer("a.example", NOW);
        let forged = build(dir.path(), "a.example", "lib@1.0.0", "linux-arm64", &other);
        Store::write(store, &key.parse().unwrap(), &forged, &Meta::none()).unwrap();
        // It has the header that was listed, so it is told apart by its
        // size, or where that happens to be the same, by its signature.
        let error = obtain(&tree, &outside, &[id("lib@1.0.0")], NOW).unwrap_err();
        assert!(
            ["invalid-archive", "no-valid-signature"].contains(&error.code()),
            "{error}"
        );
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
        obtain(&tree, &outside, &[id("lib@1.0.0")], later).unwrap();
        assert_eq!(*outside.lookups.borrow(), ["a.example", "a.example"]);

        // and where nothing is looked up, the snapshot the tree has is used
        let dir = tempfile::tempdir().unwrap();
        let (outside, tree) = world(dir.path(), Security::Offline);
        obtain(&tree, &outside, &[id("lib@1.0.0")], later).unwrap();
        assert_eq!(*outside.lookups.borrow(), ["a.example"]);
    }

    #[test]
    fn a_tree_that_was_opened_to_read_gets_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (outside, tree) = world(dir.path(), Security::Default);
        let root = tree.root().to_path_buf();
        drop(tree);
        let tree = Tree::open(&root, Access::ReadOnly).unwrap();
        let error = obtain(&tree, &outside, &[id("lib@1.0.0")], NOW).unwrap_err();
        assert_eq!(error.code(), "read-only");
        assert!(outside.reached.borrow().is_empty());
    }

    fn name(short: &str) -> orbital::PackageName {
        format!("a.example/{short}").parse().unwrap()
    }

    fn install(short: &str) -> Job {
        Job::Install(orbital::Requirement::any(
            name(short),
            orbital::Method::Depends,
        ))
    }

    fn remove(short: &str, dependents: bool) -> Job {
        Job::Remove {
            name: name(short),
            dependents: match dependents {
                true => Dependents::Remove,
                false => Dependents::Keep,
            },
        }
    }

    /// What is proposed, each operation written short: `+lib@1.0.0`,
    /// with `!` after one that is recorded as asked for, and `-lib@1.0.0`.
    fn written(operations: &[Operation]) -> Vec<String> {
        operations
            .iter()
            .map(|operation| {
                let version = operation.package.version().to_string();
                format!(
                    "{}{}@{}{}",
                    if operation.change.as_str() == "install" {
                        "+"
                    } else {
                        "-"
                    },
                    operation.package.name().name,
                    version.replace(&format!("_{BUILT}"), ""),
                    if operation.requested { "!" } else { "" }
                )
            })
            .collect()
    }

    fn size(outside: &Outside, short: &str, on: &str) -> u64 {
        let (name, version) = short.split_once('@').unwrap();
        let key = format!("{on}/{name}@{version}_{BUILT}-{on}.opkg");
        match outside.stores["a.example/main"]
            .size(&key.parse().unwrap())
            .unwrap()
        {
            Size::Known(bytes) => bytes,
            other => panic!("{other:?}"),
        }
    }

    fn installed(tree: &Tree) -> Vec<String> {
        let all = tree.state().unwrap().installed().unwrap();
        all.iter()
            .map(|package| {
                let version = package.header().version.to_string();
                format!(
                    "{}@{}{}",
                    package.header().name,
                    version.replace(&format!("_{BUILT}"), ""),
                    if package.requested { "!" } else { "" }
                )
            })
            .collect()
    }

    fn read(tree: &Tree, name: &str) -> Option<String> {
        std::fs::read_to_string(tree.root().join(name)).ok()
    }

    #[test]
    fn a_change_is_proposed_and_then_applied() {
        let dir = tempfile::tempdir().unwrap();
        let (outside, mut tree) = world(dir.path(), Security::Default);

        // what a package needs comes before it, and is not asked for
        let jobs = [install("app")];
        let proposal = propose(&tree, &jobs).unwrap();
        assert_eq!(
            written(proposal.operations()),
            ["+lib@1.0.0", "+app@1.0.0!"]
        );
        assert_eq!(
            proposal.fetch(),
            [
                Fetch {
                    id: id("lib@1.0.0"),
                    size: size(&outside, "lib@1.0.0", "linux-arm64")
                },
                Fetch {
                    id: id("app@1.0.0"),
                    size: size(&outside, "app@1.0.0", "linux-arm64")
                },
            ]
        );
        assert_eq!(proposal.reverses(), None);
        // proposing changes nothing
        assert!(installed(&tree).is_empty());
        assert!(tree.state().unwrap().transactions().unwrap().is_empty());

        let applied = apply(&mut tree, &outside, &proposal, NOW)
            .unwrap()
            .transaction
            .unwrap();
        assert_eq!(installed(&tree), ["app@1.0.0!", "lib@1.0.0"]);
        assert_eq!(read(&tree, "bin/app").as_deref(), Some("app 1.0.0"));
        assert_eq!(read(&tree, "bin/lib").as_deref(), Some("lib 1.0.0"));
        let transaction = tree
            .state()
            .unwrap()
            .transaction(&applied)
            .unwrap()
            .unwrap();
        assert_eq!(transaction.status, Status::Done);
        assert_eq!(transaction.jobs, jobs);

        // asked for again, there is nothing to do, and nothing is recorded
        let nothing = propose(&tree, &jobs).unwrap();
        assert!(nothing.is_empty() && nothing.fetch().is_empty());
        assert_eq!(
            apply(&mut tree, &outside, &nothing, NOW)
                .unwrap()
                .transaction,
            None
        );
        assert_eq!(tree.state().unwrap().transactions().unwrap().len(), 1);

        // what another needs is not removed alone, and with it goes first
        let error = propose(&tree, &[remove("lib", false)]).unwrap_err();
        assert_eq!(error.code(), "unsolvable");
        let both = propose(&tree, &[remove("lib", true)]).unwrap();
        // whether what is removed was asked for is filled in when it begins
        assert_eq!(written(both.operations()), ["-app@1.0.0", "-lib@1.0.0"]);
        assert!(both.fetch().is_empty());
        apply(&mut tree, &outside, &both, NOW)
            .unwrap()
            .transaction
            .unwrap();
        assert!(installed(&tree).is_empty());
        assert_eq!(read(&tree, "bin/app"), None);
    }

    #[test]
    fn a_package_is_updated_and_the_update_reversed() {
        let dir = tempfile::tempdir().unwrap();
        let (mut outside, mut tree) = world(dir.path(), Security::Default);
        let first = propose(&tree, &[install("app")]).unwrap();
        apply(&mut tree, &outside, &first, NOW)
            .unwrap()
            .transaction
            .unwrap();

        // nothing is newer: updating everything does nothing
        assert!(propose(&tree, &[Job::Upgrade]).unwrap().is_empty());

        outside.publish("a.example", "lib@2.0.0", "linux-arm64");
        // what the tree has not been told of by a refresh is not there
        assert!(propose(&tree, &[Job::Upgrade]).unwrap().is_empty());
        tree.refresh(&outside, NOW).unwrap();

        // installing something else leaves what is installed as it is
        let other = propose(&tree, &[install("tool")]).unwrap();
        assert_eq!(written(other.operations()), ["+tool@1.0.0!"]);

        // an update puts the newer in the place of the older, as it was
        for jobs in [vec![Job::Update(name("lib"))], vec![Job::Upgrade]] {
            let proposal = propose(&tree, &jobs).unwrap();
            assert_eq!(written(proposal.operations()), ["+lib@2.0.0", "-lib@1.0.0"]);
        }
        let update = propose(&tree, &[Job::Upgrade]).unwrap();
        let updated = apply(&mut tree, &outside, &update, NOW)
            .unwrap()
            .transaction
            .unwrap();
        assert_eq!(installed(&tree), ["app@1.0.0!", "lib@2.0.0"]);
        assert_eq!(read(&tree, "bin/lib").as_deref(), Some("lib 2.0.0"));

        // the one before it changed a package that was changed since, and is
        // not reversed until this one is
        let error = propose_reversal(&tree, &first_of(&tree)).unwrap_err();
        assert_eq!(error.code(), "not-reversible");

        // reversing it puts back the build there was, from the cache: the
        // repository is not asked, and need not have it any more
        outside.stores.remove("a.example/main");
        outside.reached.borrow_mut().clear();
        let back = propose_reversal(&tree, &updated).unwrap();
        assert_eq!(written(back.operations()), ["+lib@1.0.0", "-lib@2.0.0"]);
        assert_eq!(back.reverses(), Some(&updated));
        assert!(back.fetch().is_empty());
        let reversed = apply(&mut tree, &outside, &back, NOW)
            .unwrap()
            .transaction
            .unwrap();
        assert!(outside.reached.borrow().is_empty());
        assert_eq!(installed(&tree), ["app@1.0.0!", "lib@1.0.0"]);
        assert_eq!(read(&tree, "bin/lib").as_deref(), Some("lib 1.0.0"));
        let transaction = tree
            .state()
            .unwrap()
            .transaction(&reversed)
            .unwrap()
            .unwrap();
        assert_eq!(transaction.reverses, Some(updated));

        // and now the one before it can be: it takes out what it installed
        let all = propose_reversal(&tree, &first_of(&tree)).unwrap();
        assert_eq!(written(all.operations()), ["-app@1.0.0", "-lib@1.0.0"]);
    }

    /// The first transaction of a tree.
    fn first_of(tree: &Tree) -> orbital::tree::TransactionId {
        tree.state().unwrap().transactions().unwrap()[0].0
    }

    #[test]
    fn what_cannot_be_got_stops_a_change_before_it_begins() {
        let dir = tempfile::tempdir().unwrap();
        let (mut outside, mut tree) = world(dir.path(), Security::Default);
        let proposal = propose(&tree, &[install("app")]).unwrap();
        outside.stores.remove("a.example/main");
        let error = apply(&mut tree, &outside, &proposal, NOW).unwrap_err();
        assert_eq!(error.code(), "no-such-repository");
        assert!(tree.state().unwrap().transactions().unwrap().is_empty());
        assert_eq!(read(&tree, "bin/lib"), None);
    }

    #[test]
    fn a_transaction_that_did_not_finish_is_taken_up_again() {
        let dir = tempfile::tempdir().unwrap();
        let (outside, mut tree) = world(dir.path(), Security::Default);
        let proposal = propose(&tree, &[install("app")]).unwrap();
        // begun, and not done
        let ids = [id("lib@1.0.0"), id("app@1.0.0")];
        let got = obtain(&tree, &outside, &ids, NOW).unwrap();
        let transaction = "3NnzQ7g1lKPBDW6SDpUWZGSOIGd".parse().unwrap();
        tree.begin(
            &transaction,
            proposal.jobs(),
            proposal.policy(),
            None,
            proposal.operations(),
            &mut Archives::new(&got),
        )
        .unwrap();

        // nothing else is applied meanwhile
        let error = apply(&mut tree, &outside, &proposal, NOW).unwrap_err();
        assert_eq!(error.code(), "unfinished-transaction");

        // an archive that is gone from the cache is fetched again
        std::fs::remove_file(&got[0].path).unwrap();
        outside.reached.borrow_mut().clear();
        retry(&mut tree, &outside, &transaction, NOW).unwrap();
        assert_eq!(*outside.reached.borrow(), ["a.example/main"]);
        assert_eq!(installed(&tree), ["app@1.0.0!", "lib@1.0.0"]);
        assert_eq!(read(&tree, "bin/app").as_deref(), Some("app 1.0.0"));

        // and one that is done is not taken up
        let error = retry(&mut tree, &outside, &transaction, NOW).unwrap_err();
        assert_eq!(error.code(), "invalid-transaction");
        let unknown = "3NnzQ7hukquUC5KuGBoKjcxB2D9".parse().unwrap();
        let error = retry(&mut tree, &outside, &unknown, NOW).unwrap_err();
        assert_eq!(error.code(), "no-such-transaction");
    }

    fn versions(headers: &[Header]) -> Vec<String> {
        headers
            .iter()
            .map(|header| header.version.to_string().replace(&format!("_{BUILT}"), ""))
            .collect()
    }

    #[test]
    fn how_a_name_stands_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let (mut outside, mut tree) = world(dir.path(), Security::Default);

        // nothing is installed: there is what there is to install
        let lib = status(&tree, &name("lib")).unwrap();
        assert_eq!(lib.installed, None);
        assert_eq!(versions(&lib.candidates), ["1.0.0"]);
        assert_eq!(lib.update, None);
        let names: Vec<String> = available(&tree)
            .unwrap()
            .iter()
            .map(|one| one.name.to_string())
            .collect();
        assert_eq!(names, ["a.example/app", "a.example/lib", "a.example/tool"]);
        assert_eq!(
            info(&tree, &name("tool")).unwrap().id().unwrap(),
            id("tool@1.0.0")
        );
        assert_eq!(
            status(&tree, &name("nothing")).unwrap_err().code(),
            "no-such-package"
        );
        assert_eq!(
            info(&tree, &name("nothing")).unwrap_err().code(),
            "no-such-package"
        );
        assert_eq!(
            contents(&tree, &name("lib")).unwrap_err().code(),
            "not-installed"
        );

        let proposal = propose(&tree, &[install("app")]).unwrap();
        apply(&mut tree, &outside, &proposal, NOW)
            .unwrap()
            .transaction
            .unwrap();
        outside.publish("a.example", "lib@2.0.0", "linux-arm64");
        tree.refresh(&outside, NOW).unwrap();

        // what is installed, the candidates from the newest, and the update
        let lib = status(&tree, &name("lib")).unwrap();
        let held = lib.installed.unwrap();
        assert_eq!(held.id(), id("lib@1.0.0"));
        assert!(!held.requested && !held.frozen);
        assert_eq!(versions(&lib.candidates), ["2.0.0", "1.0.0"]);
        assert_eq!(lib.update, Some(id("lib@2.0.0")));
        let app = status(&tree, &name("app")).unwrap();
        assert!(app.installed.unwrap().requested);
        assert_eq!(app.update, None);
        assert_eq!(
            info(&tree, &name("lib")).unwrap().id().unwrap(),
            id("lib@1.0.0")
        );
        let paths: Vec<String> = contents(&tree, &name("app"))
            .unwrap()
            .contents()
            .filter_map(|action| action.path().map(ToString::to_string))
            .collect();
        assert_eq!(paths, ["bin/app"]);

        // a frozen package stays as it is, and has no update
        tree.state()
            .unwrap()
            .set_frozen(&name("lib"), true)
            .unwrap();
        let lib = status(&tree, &name("lib")).unwrap();
        assert!(lib.installed.unwrap().frozen);
        assert_eq!(lib.update, None);

        // and all of it is read from a tree that was opened to read
        let root = tree.root().to_path_buf();
        drop(tree);
        let tree = Tree::open(&root, Access::ReadOnly).unwrap();
        assert_eq!(available(&tree).unwrap().len(), 3);
        assert!(propose(&tree, &[install("tool")]).is_ok());
    }

    /// Somebody who chooses the package of a publisher, or none, and
    /// remembers what was offered.
    struct Picks {
        publisher: Option<&'static str>,
        offered: Vec<Vec<String>>,
    }

    impl Chooser for Picks {
        fn choose(
            &mut self,
            name: &orbital::Reference,
            candidates: &[orbital::PackageName],
        ) -> orbital::Result<Option<orbital::PackageName>> {
            self.offered
                .push(candidates.iter().map(ToString::to_string).collect());
            Ok(self
                .publisher
                .map(|publisher| format!("{publisher}/{}", name.name).parse().unwrap()))
        }
    }

    fn picks(publisher: Option<&'static str>) -> Picks {
        Picks {
            publisher,
            offered: Vec::new(),
        }
    }

    fn request(text: &str) -> orbital::Request {
        text.parse().unwrap()
    }

    /// A package by its name, with or without its publisher.
    fn named(text: &str) -> orbital::Reference {
        text.parse().unwrap()
    }

    /// A package that is asked to be installed by its name.
    fn package(text: &str) -> InstallTarget {
        InstallTarget::Package(request(text))
    }

    #[test]
    fn a_name_without_its_publisher_is_resolved() {
        let dir = tempfile::tempdir().unwrap();
        let (mut outside, mut tree) = world(dir.path(), Security::Default);
        // another publisher has a package called lib too
        outside.publisher("b.example");
        outside.publish("b.example", "lib@1.0.0", "linux-arm64");
        let address = "https://r.example/b.example/main".parse().unwrap();
        let entry = TrustEntry::new(address, [stable()].into());
        tree.state().unwrap().add_repository(&entry).unwrap();
        tree.refresh(&outside, NOW).unwrap();
        let code = |error: orbital::Error| error.code().to_string();

        // one package has the name: nobody is asked
        let mut nobody = picks(None);
        let tool = resolve(&tree, &named("tool"), Some(&mut nobody)).unwrap();
        assert_eq!(tool, name("tool"));
        assert!(nobody.offered.is_empty());
        // a name with its publisher is that package, whether there is one or not
        let said = resolve(&tree, &named("c.example/whatever"), None).unwrap();
        assert_eq!(said.to_string(), "c.example/whatever");
        assert_eq!(
            code(resolve(&tree, &named("nothing"), None).unwrap_err()),
            "no-such-package"
        );

        // more than one has it: somebody chooses, or it is not known which
        let error = resolve(&tree, &named("lib"), None).unwrap_err();
        assert!(error.to_string().contains("a.example/lib, b.example/lib"));
        assert_eq!(code(error), "ambiguous");
        let mut theirs = picks(Some("b.example"));
        let lib = resolve(&tree, &named("lib"), Some(&mut theirs)).unwrap();
        assert_eq!(lib.to_string(), "b.example/lib");
        assert_eq!(theirs.offered, [["a.example/lib", "b.example/lib"]]);
        for chooser in [picks(None), picks(Some("c.example"))] {
            let mut chooser = chooser;
            let error = resolve(&tree, &named("lib"), Some(&mut chooser)).unwrap_err();
            assert_eq!(code(error), "ambiguous");
        }

        // the jobs of what is asked for, with the version that was said
        let mut theirs = picks(Some("b.example"));
        let asked = [request("lib@1.0.0"), request("tool")];
        let jobs = install_jobs(&tree, &asked, Some(&mut theirs)).unwrap();
        assert_eq!(theirs.offered.len(), 1);
        let texts: Vec<String> = jobs
            .iter()
            .map(|job| match job {
                Job::Install(requirement) => requirement.to_json().unwrap(),
                other => format!("{other:?}"),
            })
            .collect();
        assert_eq!(
            texts,
            [
                r#"{"name":"b.example/lib","method":"depends","operator":"EQ","version":"1.0.0"}"#,
                r#"{"name":"a.example/tool","method":"depends","operator":"ANY"}"#,
            ]
        );
        let proposal = propose(&tree, &jobs).unwrap();
        apply(&mut tree, &outside, &proposal, NOW)
            .unwrap()
            .transaction
            .unwrap();
        assert_eq!(read(&tree, "bin/lib").as_deref(), Some("lib 1.0.0"));

        // what is installed of a name is what is removed or updated, and
        // nobody is asked though two publishers have the name
        let installed = resolve_installed(&tree, &named("lib"), None).unwrap();
        assert_eq!(installed.to_string(), "b.example/lib");
        assert_eq!(
            remove_jobs(&tree, &[named("lib")], Dependents::Remove, None).unwrap(),
            [Job::Remove {
                name: installed.clone(),
                dependents: Dependents::Remove
            }]
        );
        assert_eq!(
            update_jobs(&tree, &[named("lib")], None).unwrap(),
            [Job::Update(installed)]
        );
        // to update with no names is to update every installed package
        assert_eq!(update_jobs(&tree, &[], None).unwrap(), [Job::Upgrade]);
        assert_eq!(
            code(resolve_installed(&tree, &named("app"), None).unwrap_err()),
            "not-installed"
        );
        // what is installed of a name is removed or updated whatever
        // version it is: a name has no version to say
        assert!("lib@1.0.0".parse::<orbital::Reference>().is_err());
        // and to install the name is still to be asked which
        assert_eq!(
            code(resolve(&tree, &named("lib"), None).unwrap_err()),
            "ambiguous"
        );
    }

    fn entry(publisher: &str) -> TrustEntry {
        let address = format!("https://r.example/{publisher}/main");
        TrustEntry::new(address.parse().unwrap(), [stable()].into())
    }

    /// A publisher with packages, as [`world`] has it, and nothing more.
    fn publisher_only() -> Outside {
        let mut outside = Outside::default();
        outside.publisher("a.example");
        outside.publish("a.example", "lib@1.0.0", "linux-arm64");
        outside.publish("a.example", "tool@1.0.0", "all-all");
        outside.publish_needing("a.example", "app@1.0.0", "linux-arm64", &["lib"]);
        outside
    }

    fn now() -> OffsetDateTime {
        NOW
    }

    fn listed(orbital: &orbital::engine::Orbital) -> Vec<String> {
        let all = orbital.repositories().unwrap();
        all.iter()
            .map(|entry| entry.repository().to_string())
            .collect()
    }

    #[test]
    fn a_tree_is_looked_at_and_put_right() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("tree");
        let config = TreeConfig::new(platform("linux-arm64")).unwrap();
        let open = || {
            Orbital::at(root.clone())
                .remote(publisher_only())
                .clock(now)
        };
        let mut orbital = open()
            .initial_repositories(vec![entry("a.example")])
            .init(&config)
            .unwrap();
        orbital.refresh().unwrap();
        orbital.install(&[package("app")]).unwrap();
        // what was installed is as the tree says
        assert_eq!(orbital.verify(&[]).unwrap(), []);
        assert_eq!(orbital.repair(&[]).unwrap(), Default::default());

        // a file of each package is changed, and one is taken away
        let said = |issues: &[orbital::engine::Issue]| -> Vec<String> {
            issues
                .iter()
                .map(|issue| {
                    format!(
                        "{} {} {}",
                        issue.package.name,
                        issue.path,
                        issue.fault.code()
                    )
                })
                .collect()
        };
        let of_lib = orbital.contents(&named("lib")).unwrap();
        let lib_file = of_lib
            .contents()
            .find_map(|action| match action {
                orbital::Action::File(file) => Some(file.path.as_str().to_string()),
                _ => None,
            })
            .unwrap();
        std::fs::write(root.join("bin/app"), "something else").unwrap();
        std::fs::remove_file(root.join(&lib_file)).unwrap();
        let found = orbital.verify(&[]).unwrap();
        assert_eq!(
            said(&found),
            [
                "app bin/app size".to_string(),
                format!("lib {lib_file} missing")
            ]
        );
        // one package alone, by its name
        assert_eq!(
            said(&orbital.verify(&[named("app")]).unwrap()),
            ["app bin/app size"]
        );
        assert_eq!(
            orbital.verify(&[named("tool")]).unwrap_err().code(),
            "not-installed"
        );
        // the archives are not in the cache any more: they are fetched
        // again, and only what differs is written
        orbital.cache_clean().unwrap();
        fn archives(dir: &Path, found: &mut Vec<PathBuf>) {
            for entry in std::fs::read_dir(dir).into_iter().flatten() {
                let path = entry.unwrap().path();
                match path.is_dir() {
                    true => archives(&path, found),
                    false if path.extension().is_some_and(|ext| ext == "opkg") => found.push(path),
                    false => {}
                }
            }
        }
        let mut cached = Vec::new();
        archives(&orbital.tree().cache_dir(), &mut cached);
        assert!(!cached.is_empty());
        for archive in &cached {
            std::fs::remove_file(archive).unwrap();
        }
        let done = orbital.repair(&[named("app")]).unwrap();
        assert_eq!(done.unrepaired, []);
        assert_eq!(said(&done.repaired), ["app bin/app size"]);
        assert!(done.unrepaired.is_empty());
        assert_eq!(
            read(orbital.tree(), "bin/app").as_deref(),
            Some("app 1.0.0")
        );
        // the other package is as it was left
        assert_eq!(
            said(&orbital.verify(&[]).unwrap()),
            [format!("lib {lib_file} missing")]
        );
        let done = orbital.repair(&[]).unwrap();
        assert_eq!(said(&done.repaired), [format!("lib {lib_file} missing")]);
        assert_eq!(orbital.verify(&[]).unwrap(), []);
        // nothing of what is installed changed, so no transaction says it
        assert_eq!(orbital.transactions().unwrap().len(), 1);

        // a tree that was opened to read is looked at, and not put right
        std::fs::remove_file(root.join("bin/app")).unwrap();
        drop(orbital);
        let mut reader = open().open().unwrap();
        assert_eq!(said(&reader.verify(&[]).unwrap()), ["app bin/app missing"]);
        assert_eq!(reader.repair(&[]).unwrap_err().code(), "read-only");
    }

    #[test]
    fn orbital_is_opened_on_a_tree_and_changes_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("tree");
        let config = TreeConfig::new(platform("linux-arm64")).unwrap();
        let open = || {
            Orbital::at(root.clone())
                .remote(publisher_only())
                .clock(now)
        };

        // there is no tree yet, and one is made with the repositories given
        assert!(!open().ready());
        assert_eq!(open().open().unwrap_err().code(), "invalid-tree");
        let mut orbital = open()
            .initial_repositories(vec![entry("a.example")])
            .init(&config)
            .unwrap();
        assert!(open().ready());
        assert_eq!(orbital.path(), root);
        assert_eq!(listed(&orbital), ["a.example/main"]);

        // refreshed, and changed by what is asked for by name
        let refreshed = orbital.refresh().unwrap();
        assert!(refreshed[0].platforms.is_ok());
        let proposal = orbital.propose_install(&[package("app")]).unwrap();
        assert_eq!(
            written(proposal.operations()),
            ["+lib@1.0.0", "+app@1.0.0!"]
        );
        let installed = orbital
            .install(&[package("app")])
            .unwrap()
            .transaction
            .unwrap();
        assert_eq!(
            read(orbital.tree(), "bin/app").as_deref(),
            Some("app 1.0.0")
        );
        assert_eq!(
            orbital.install(&[package("app")]).unwrap().transaction,
            None
        );
        assert_eq!(orbital.transactions().unwrap().len(), 1);
        assert_eq!(
            orbital.transaction(&installed).unwrap().status,
            Status::Done
        );
        assert_eq!(orbital.unfinished().unwrap(), None);

        // what reads
        assert_eq!(orbital.installed().unwrap().len(), 2);
        assert_eq!(orbital.available().unwrap().len(), 3);
        assert!(orbital.status(&named("lib")).unwrap().installed.is_some());
        assert_eq!(orbital.info(&named("tool")).unwrap().name.as_str(), "tool");
        assert_eq!(
            orbital.contents(&named("app")).unwrap().contents().count(),
            1
        );

        // freezing, and the cache
        assert_eq!(orbital.freeze(&[named("lib")]).unwrap(), [true]);
        assert_eq!(orbital.freeze(&[named("lib")]).unwrap(), [false]);
        assert_eq!(orbital.update(&[]).unwrap().transaction, None);
        assert_eq!(orbital.thaw(&[named("lib")]).unwrap(), [true]);
        assert!(orbital.cache_clean().unwrap().removed.is_empty());

        // removed with what needs it, and that reversed
        let removed = orbital
            .remove(&[named("lib")], Dependents::Remove)
            .unwrap()
            .transaction
            .unwrap();
        assert!(orbital.installed().unwrap().is_empty());
        let back = orbital.propose_reversal(&removed).unwrap();
        orbital.apply(&back).unwrap().transaction.unwrap();
        assert_eq!(orbital.installed().unwrap().len(), 2);
        drop(orbital);

        // opened to read, it is read and not changed
        let mut reader = open().open().unwrap();
        assert_eq!(reader.installed().unwrap().len(), 2);
        assert_eq!(
            reader.install(&[package("tool")]).unwrap_err().code(),
            "read-only"
        );
        assert_eq!(
            reader.freeze(&[named("lib")]).unwrap_err().code(),
            "read-only"
        );
        assert_eq!(
            reader
                .add_repository(&entry("b.example"))
                .unwrap_err()
                .code(),
            "read-only"
        );
    }

    /// A Treefile for linux-arm64 with the repository of `a.example`, the
    /// packages `packages`, and `more`.
    fn treefile(dir: &Path, packages: &[&str], more: &str) -> Treefile {
        let listed: String = packages
            .iter()
            .map(|package| format!("  \"a.example/{package}\"\n"))
            .collect();
        let text = format!(
            "amends \"orbital:/treefile.pkl\"\n\nos = \"linux\"\narch = \"arm64\"\n{more}\
             repositories {{\n  new {{\n    address = \"https://r.example/a.example/main\"\n    \
             channels {{ \"stable\" }}\n  }}\n}}\npackages {{\n{listed}}}\n"
        );
        let path = dir.join("Treefile");
        std::fs::write(&path, text).unwrap();
        Treefile::load(&path).unwrap()
    }

    /// What is outside, for more than one opening of a tree.
    pub(super) struct Shared(pub(super) std::rc::Rc<Outside>);

    impl TrustLookup for Shared {
        fn trust(
            &self,
            publisher: &Domain,
            held: Option<&DomainTrust>,
        ) -> orbital::Result<DomainTrust> {
            self.0.trust(publisher, held)
        }

        fn chain(&self, publisher: &Domain, signer: &KeyId) -> orbital::Result<DomainTrust> {
            self.0.chain(publisher, signer)
        }

        fn repositories(
            &self,
            publisher: &Domain,
        ) -> orbital::Result<Vec<orbital::opki::dns::Repo>> {
            self.0.repositories(publisher)
        }
    }

    impl Backends for Shared {
        fn source(&self, entry: &TrustEntry) -> orbital::Result<Box<dyn Source + '_>> {
            self.0.source(entry)
        }

        fn store(&self, entry: &TrustEntry) -> orbital::Result<Box<dyn Store + '_>> {
            self.0.store(entry)
        }
    }

    impl Fetcher for Shared {
        fn fetch(&self, url: &str, to: &mut dyn std::io::Write) -> orbital::Result<()> {
            self.0.fetch(url, to)
        }
    }

    /// A Treefile that takes properties, with `more` among them.
    fn with_properties(dir: &Path, more: &str) -> PathBuf {
        let text = format!(
            r##"extends "orbital:/treefile.pkl"

properties: Given

class Given {{
  /// The channel to install from.
  channel: "stable"|"beta" = "stable"

  /// What is no String, Int, Float or Boolean, and is given no value.
  labels: Listing<String> = new {{ "one" }}

  /// How much of the tree's priority it has. A type by another name, with
  /// no default to tell it by.
  priority: UInt32?

  /// Whether the tool is installed too.
  tool: Boolean = false

  /// How many transactions can be reversed.
  history: UInt16 = 5

  /// The version of the app. Left out, the newest.
  @Flag {{ name = "app-version" }}
  appVersion: String(matches(Regex(#"\d+\.\d+\.\d+"#)))?

  /// What the private repository is fetched with.
  @Sensitive {{}}
  token: String?
{more}}}

os = "linux"
arch = "arm64"
history = properties.history

repositories {{
  new {{
    address = "https://r.example/a.example/main"
    channels {{ properties.channel }}
    when (properties.token != null) {{ fetchCredential = "token" }}
  }}
}}

packages {{
  "a.example/app" + (if (properties.appVersion != null) "@\(properties.appVersion)" else "")
  when (properties.tool) {{ "a.example/tool" }}
}}
"##
        );
        let path = dir.join("Treefile");
        std::fs::write(&path, text).unwrap();
        path
    }

    #[test]
    fn a_treefile_is_given_properties_and_the_tree_keeps_them() {
        use orbital::engine::PropertyKind;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("tree");
        let outside = std::rc::Rc::new(publisher_only());
        let open = || {
            let remote = Box::new(Shared(outside.clone()));
            Orbital::at(root.clone()).remote(remote).clock(now)
        };
        let given = |pairs: &[(&str, &str)]| -> std::collections::BTreeMap<String, String> {
            pairs
                .iter()
                .map(|(name, value)| (name.to_string(), value.to_string()))
                .collect()
        };
        let path = with_properties(dir.path(), "");

        // what it takes: each by the name it is given by, in their order
        let properties = Treefile::properties(&path).unwrap();
        let said: Vec<(&str, &str, PropertyKind, Option<&str>, bool)> = properties
            .iter()
            .map(|one| {
                (
                    one.name.as_str(),
                    one.member.as_str(),
                    one.kind,
                    one.default.as_deref(),
                    one.sensitive,
                )
            })
            .collect();
        assert_eq!(
            said,
            [
                (
                    "app-version",
                    "appVersion",
                    PropertyKind::String,
                    None,
                    false
                ),
                (
                    "channel",
                    "channel",
                    PropertyKind::String,
                    Some("stable"),
                    false
                ),
                ("history", "history", PropertyKind::Int, Some("5"), false),
                (
                    "labels",
                    "labels",
                    PropertyKind::Other,
                    Some("[\"one\"]"),
                    false
                ),
                ("priority", "priority", PropertyKind::Int, None, false),
                ("token", "token", PropertyKind::String, None, true),
                ("tool", "tool", PropertyKind::Boolean, Some("false"), false),
            ]
        );
        assert_eq!(
            properties[1].about.as_deref(),
            Some("The channel to install from.")
        );
        // one that amends, and declares none, takes none
        let plain = tempfile::tempdir().unwrap();
        treefile(plain.path(), &["app"], "");
        assert_eq!(
            Treefile::properties(&plain.path().join("Treefile")).unwrap(),
            []
        );

        // and so does one that does not amend the schema at all, which is a
        // Treefile still
        let bare = tempfile::tempdir().unwrap();
        let bare_path = bare.path().join("Treefile");
        std::fs::write(
            &bare_path,
            "os = \"linux\"\narch = \"arm64\"\npackages = new Listing { \"a.example/app\" }\n",
        )
        .unwrap();
        assert_eq!(Treefile::properties(&bare_path).unwrap(), []);
        let bare = Treefile::resolve(&bare_path, &[], &given(&[])).unwrap();
        assert_eq!(bare.file.packages.len(), 1);
        assert!(bare.given.is_empty() && bare.resolved.is_empty());
        assert_eq!(
            Treefile::load_with(&bare_path, &given(&[("channel", "beta")]))
                .unwrap_err()
                .code(),
            "invalid-treefile"
        );

        // what is asked: a Treefile, or none, with values
        let asked =
            |path: Option<&Path>, pairs: &[(&str, &str)], forget: bool| orbital::engine::Asked {
                files: path
                    .into_iter()
                    .map(orbital::engine::TreefileAt::at)
                    .collect(),
                layer: false,
                given: given(pairs),
                forget,
            };
        let apply = |path: Option<&Path>, pairs: &[(&str, &str)], forget: bool| {
            open()
                .with_intent(&asked(path, pairs, forget))
                .map(|(orbital, outcome)| (orbital, outcome.intent.said.clone(), outcome))
        };
        let packages = |file: &Treefile| -> Vec<String> {
            file.packages.iter().map(ToString::to_string).collect()
        };
        let settings = |all: &[orbital::tree::Setting]| -> Vec<String> {
            all.iter()
                .map(|one| format!("{}:{}={}", one.name, one.kind, one.value))
                .collect()
        };
        let kept = |orbital: &Orbital| settings(&orbital.properties().unwrap());
        let came_to = |orbital: &Orbital| settings(&orbital.intent().unwrap().unwrap().properties);

        // with nothing given it is its defaults, and the tree keeps
        // nothing: but what each property came to is in its intent
        let (orbital, file, _) = apply(Some(&path), &[], false).unwrap();
        assert_eq!(packages(&file), ["a.example/app"]);
        assert_eq!(file.history, Some(5));
        assert_eq!(kept(&orbital), [] as [String; 0]);
        assert_eq!(
            came_to(&orbital),
            [
                "channel:String=stable",
                "history:Int=5",
                "labels:other=[\"one\"]",
                "tool:Boolean=false"
            ]
        );
        drop(orbital);

        // what is given is what it says, and is kept: but for what is
        // sensitive, which is used and not kept
        let (orbital, file, _) = apply(
            Some(&path),
            &[
                ("channel", "beta"),
                ("tool", "true"),
                ("history", "9"),
                ("app-version", "1.0.0"),
                ("token", "s3cr3t"),
            ],
            false,
        )
        .unwrap();
        assert_eq!(packages(&file), ["a.example/app@1.0.0", "a.example/tool"]);
        assert_eq!(file.history, Some(9));
        assert_eq!(
            file.repositories[0].fetch_credential.as_deref(),
            Some("token")
        );
        assert_eq!(
            kept(&orbital),
            [
                "app-version:String=1.0.0",
                "channel:String=beta",
                "history:Int=9",
                "tool:Boolean=true"
            ]
        );
        assert_eq!(
            came_to(&orbital),
            [
                "app-version:String=1.0.0",
                "channel:String=beta",
                "history:Int=9",
                "labels:other=[\"one\"]",
                "tool:Boolean=true"
            ]
        );
        assert_eq!(orbital.tree().config().history, 9);
        drop(orbital);

        // given nothing the next time, it is what the tree kept: and one
        // that is given takes the place of the one that was kept
        let (orbital, file, _) = apply(Some(&path), &[("tool", "false")], false).unwrap();
        assert_eq!(packages(&file), ["a.example/app@1.0.0"]);
        assert_eq!(file.history, Some(9));
        // the token was not kept, so the repository has none now
        assert_eq!(file.repositories[0].fetch_credential, None);
        assert_eq!(
            kept(&orbital),
            [
                "app-version:String=1.0.0",
                "channel:String=beta",
                "history:Int=9",
                "tool:Boolean=false"
            ]
        );
        // to see what applying would do keeps nothing
        let seen = orbital
            .plan_intent(&asked(Some(&path), &[("history", "2")], false))
            .unwrap();
        assert_eq!(seen.intent.said.history, Some(2));
        assert_eq!(kept(&orbital)[2], "history:Int=9");
        assert_eq!(orbital.intent().unwrap().unwrap().said.history, Some(9));
        drop(orbital);

        // The tree has its intent, and the Treefile it is from as it was
        // written: with none given, the tree is made what its intent says,
        // and nothing is evaluated.
        let (orbital, file, outcome) = apply(None, &[], false).unwrap();
        assert!(outcome.as_recorded);
        assert_eq!(outcome.change, Change::Exactly);
        assert_eq!(packages(&file), ["a.example/app@1.0.0"]);
        let layers = &outcome.intent.layers;
        assert_eq!(layers.len(), 1);
        assert_eq!(
            (layers[0].mode.as_str(), layers[0].replayable),
            ("exact", true)
        );
        assert_eq!(layers[0].origin, path.display().to_string());
        assert_eq!(layers[0].applied, "2026-12-22T00:00:00Z");
        assert_eq!(layers[0].source, std::fs::read_to_string(&path).unwrap());
        assert!(!root.join(".ops/Treefile").exists());
        // With none given and a value, the Treefile the intent is from is
        // evaluated again with it: to see what that would do
        let seen = orbital
            .plan_intent(&asked(None, &[("tool", "true")], false))
            .unwrap();
        assert!(!seen.as_recorded);
        assert_eq!(
            packages(&seen.intent.said),
            ["a.example/app@1.0.0", "a.example/tool"]
        );
        assert_eq!(packages(&orbital.intent().unwrap().unwrap().said).len(), 1);
        drop(orbital);
        // and to do it, which is the intent from then on
        let (orbital, file, _) = apply(None, &[("tool", "true")], false).unwrap();
        assert_eq!(packages(&file), ["a.example/app@1.0.0", "a.example/tool"]);
        assert_eq!(kept(&orbital)[3], "tool:Boolean=true");
        assert_eq!(orbital.intent().unwrap().unwrap().said, file);
        drop(orbital);
        // a name that is no property of a Treefile of the intent is refused
        assert_eq!(
            apply(None, &[("chanel", "beta")], false)
                .unwrap_err()
                .code(),
            "invalid-treefile"
        );
        // where there is no tree there is no intent to apply
        let nowhere = dir.path().join("nowhere");
        let error = Orbital::at(nowhere.clone())
            .with_intent(&asked(None, &[], false))
            .unwrap_err();
        assert_eq!(error.code(), "no-intent");
        assert!(!nowhere.exists());

        // a value that will not do is refused by the Treefile's own types,
        // and the tree is as it was
        for (name, value, code) in [
            ("channel", "nightly", "pkl"),
            ("history", "70000", "pkl"),
            ("app-version", "latest", "pkl"),
            // nothing that is given is evaluated
            ("history", "1 + 1", "invalid-treefile"),
            ("tool", "read(\"env:HOME\") != null", "invalid-treefile"),
            ("tool", "maybe", "invalid-treefile"),
            ("chanel", "beta", "invalid-treefile"),
            // one that is none of the four is given no value
            ("labels", "two", "invalid-treefile"),
            ("priority", "-1", "pkl"),
        ] {
            let error = apply(Some(&path), &[(name, value)], false).unwrap_err();
            assert_eq!(error.code(), code, "{name}={value}: {error}");
        }
        // and a string is a string, whatever is in it
        let odd = "a \"quoted\" \\(1 + 1) \\ and\nmore";
        let file = Treefile::load_with(
            &with_properties(plain.path(), "  note: String = \"\"\n"),
            &given(&[("note", odd)]),
        );
        assert!(file.is_ok(), "{file:?}");

        // with what was kept forgotten, it is its defaults again
        let (orbital, file, _) = apply(Some(&path), &[], true).unwrap();
        assert_eq!(packages(&file), ["a.example/app"]);
        assert_eq!(kept(&orbital), [] as [String; 0]);
        drop(orbital);

        // what was kept for a property the Treefile has no more is not
        // used, and is not kept again
        apply(Some(&path), &[("channel", "beta"), ("tool", "true")], false).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::write(
            &path,
            text.replace(
                "  /// Whether the tool is installed too.\n  tool: Boolean = false\n",
                "",
            )
            .replace("  when (properties.tool) { \"a.example/tool\" }\n", ""),
        )
        .unwrap();
        let (orbital, file, _) = apply(Some(&path), &[], false).unwrap();
        assert_eq!(packages(&file), ["a.example/app"]);
        assert_eq!(kept(&orbital), ["channel:String=beta"]);
        drop(orbital);

        // A Treefile that imports a file beside it is the tree's intent as
        // any is, and is applied again as it was recorded. But it cannot be
        // evaluated again from what the tree has of it, so it is given no
        // other values without the Treefile itself.
        let beside = tempfile::tempdir().unwrap();
        std::fs::write(
            beside.path().join("names.pkl"),
            "names = new Listing { \"a.example/app\" }\n",
        )
        .unwrap();
        let importing = beside.path().join("Treefile");
        std::fs::write(
            &importing,
            "amends \"orbital:/treefile.pkl\"\nimport \"names.pkl\"\n\nos = \"linux\"\narch = \"arm64\"\n\
             repositories {\n  new {\n    address = \"https://r.example/a.example/main\"\n    \
             channels { \"stable\" }\n  }\n}\npackages = names.names\n",
        )
        .unwrap();
        let (orbital, file, outcome) = apply(Some(&importing), &[], false).unwrap();
        assert_eq!(packages(&file), ["a.example/app"]);
        assert!(!outcome.intent.layers[0].replayable);
        drop(orbital);
        let (orbital, file, _) = apply(None, &[], false).unwrap();
        assert_eq!(packages(&file), ["a.example/app"]);
        drop(orbital);
        assert_eq!(apply(None, &[], true).unwrap_err().code(), "not-replayable");

        // and one that takes none leaves the tree keeping none
        let plain_path = plain.path().join("Treefile");
        treefile(plain.path(), &["app"], "");
        let (mut orbital, _, _) = apply(Some(&plain_path), &[], false).unwrap();
        assert_eq!(kept(&orbital), [] as [String; 0]);
        assert_eq!(
            apply(Some(&plain_path), &[("channel", "beta")], false)
                .unwrap_err()
                .code(),
            "invalid-treefile"
        );
        // An intent that is cleared is none, and the tree is as it was
        // otherwise.
        assert!(orbital.clear_intent().unwrap());
        assert!(!orbital.clear_intent().unwrap());
        assert_eq!(orbital.intent().unwrap(), None);
        assert_eq!(orbital.repositories().unwrap().len(), 1);
        drop(orbital);
        assert_eq!(apply(None, &[], false).unwrap_err().code(), "no-intent");
    }

    /// A Treefile that is laid over a tree's intent adds to the tree and
    /// to its intent, and takes nothing away: and the intent, applied with
    /// no Treefile, is what the tree is made to be exactly.
    #[test]
    fn a_treefile_is_laid_over_the_intent_of_a_tree() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("tree");
        let outside = std::rc::Rc::new(publisher_only());
        let open = || {
            let remote = Box::new(Shared(outside.clone()));
            Orbital::at(root.clone()).remote(remote).clock(now)
        };
        let asked = |files: &[&Path], layer: bool| orbital::engine::Asked {
            files: files
                .iter()
                .map(|path| orbital::engine::TreefileAt::at(*path))
                .collect(),
            layer,
            ..Default::default()
        };
        let write = |name: &str, text: &str| -> PathBuf {
            let path = dir.path().join(name);
            std::fs::write(&path, text).unwrap();
            path
        };
        let packages = |file: &Treefile| -> Vec<String> {
            file.packages.iter().map(ToString::to_string).collect()
        };
        treefile(dir.path(), &["lib"], "history = 7\n");
        let base = dir.path().join("Treefile");

        // the first, applied exactly: the tree is what it says
        let (mut orbital, outcome) = open().with_intent(&asked(&[&base], false)).unwrap();
        assert_eq!(outcome.change, Change::Exactly);
        orbital.refresh().unwrap();
        let proposal = orbital.propose_outcome(&outcome).unwrap();
        orbital.apply(&proposal).unwrap();
        assert_eq!(installed(orbital.tree()), ["lib@1.0.0!"]);
        // and something installed by hand, which is no part of the intent
        orbital
            .install(&[InstallTarget::Package("a.example/tool".parse().unwrap())])
            .unwrap();
        orbital
            .add_repository(&TrustEntry::new(
                "https://r.example/a.example/hand".parse().unwrap(),
                ["stable".parse().unwrap()].into(),
            ))
            .unwrap();
        drop(orbital);

        // Two laid over it, in order: what they say is added, the later
        // holds where both say, and what they do not say is as it was.
        let app = write(
            "App",
            "amends \"orbital:/treefile.pkl\"\n\nhistory = 3\npackages {\n  \"a.example/app\"\n}\n",
        );
        let last = write(
            "Last",
            "amends \"orbital:/treefile.pkl\"\n\nhistory = 4\nrepositories {\n  new {\n    \
             address = \"https://r.example/a.example/main\"\n    channels { \"stable\" }\n    \
             priority = 2\n  }\n}\n",
        );
        let (mut orbital, outcome) = open().with_intent(&asked(&[&app, &last], true)).unwrap();
        let Change::Adding(over) = &outcome.change else {
            panic!("{:?}", outcome.change);
        };
        assert_eq!(packages(over), ["a.example/app"]);
        assert_eq!(over.history, Some(4));
        assert_eq!(
            packages(&outcome.intent.said),
            ["a.example/lib", "a.example/app"]
        );
        assert_eq!(outcome.intent.said.history, Some(4));
        let modes: Vec<&str> = outcome
            .intent
            .layers
            .iter()
            .map(|layer| layer.mode.as_str())
            .collect();
        assert_eq!(modes, ["exact", "layer", "layer"]);
        // the tree is given what they say: its own repositories stay, and
        // the one that was said again is as it is said now
        assert_eq!(orbital.tree().config().history, 4);
        assert_eq!(listed(&orbital), ["a.example/hand", "a.example/main"]);
        let main = &orbital.repositories().unwrap();
        assert!(main.iter().any(|entry| entry.priority == 2));
        // and nothing is removed for not being listed
        let proposal = orbital.propose_outcome(&outcome).unwrap();
        assert_eq!(written(proposal.operations()), ["+app@1.0.0!"]);
        orbital.apply(&proposal).unwrap();
        assert_eq!(
            installed(orbital.tree()),
            ["app@1.0.0!", "lib@1.0.0!", "tool@1.0.0!"]
        );
        // to see what one more would do records nothing
        let seen = orbital.plan_intent(&asked(&[&app], true)).unwrap();
        assert_eq!(seen.intent.layers.len(), 4);
        assert_eq!(orbital.intent().unwrap().unwrap().layers.len(), 3);
        drop(orbital);
        // One that is laid over itself is there once, however often: but
        // laid over another it is there again, since it is what holds then.
        for _ in 0..2 {
            let (orbital, outcome) = open().with_intent(&asked(&[&last], true)).unwrap();
            assert_eq!(outcome.intent.layers.len(), 3);
            assert_eq!(outcome.intent.layers[0].mode, "exact");
            assert!(
                orbital
                    .propose_outcome(&outcome)
                    .unwrap()
                    .operations()
                    .is_empty()
            );
        }
        let seen = open()
            .open()
            .unwrap()
            .plan_intent(&asked(&[&app, &app, &last, &last], true))
            .unwrap();
        assert_eq!(seen.intent.layers.len(), 5);

        // The intent, applied with no Treefile, is what the tree is made
        // exactly: what was installed and added by hand is taken away.
        let (mut orbital, outcome) = open().with_intent(&asked(&[], false)).unwrap();
        assert!(outcome.as_recorded);
        assert_eq!(listed(&orbital), ["a.example/main"]);
        let proposal = orbital.propose_outcome(&outcome).unwrap();
        assert_eq!(written(proposal.operations()), ["-tool@1.0.0"]);
        orbital.apply(&proposal).unwrap();
        drop(orbital);

        // one laid over a tree for another platform is refused, and
        // nothing is recorded
        let other = write(
            "Other",
            "amends \"orbital:/treefile.pkl\"\n\nos = \"darwin\"\n",
        );
        assert_eq!(
            open()
                .with_intent(&asked(&[&other], true))
                .unwrap_err()
                .code(),
            "invalid-platform"
        );
        assert_eq!(
            open()
                .open()
                .unwrap()
                .intent()
                .unwrap()
                .unwrap()
                .layers
                .len(),
            3
        );
        // A Treefile that is applied exactly is the whole of the intent
        // again, in the place of all of it.
        let (orbital, outcome) = open().with_intent(&asked(&[&app], false)).unwrap();
        assert_eq!(packages(&outcome.intent.said), ["a.example/app"]);
        assert_eq!(outcome.intent.layers.len(), 1);
        assert_eq!(listed(&orbital), [] as [&str; 0]);

        // laid over no tree, one makes the tree, and is its intent
        let fresh = dir.path().join("fresh");
        let (orbital, outcome) = Orbital::at(fresh.clone())
            .remote(Box::new(Shared(outside.clone())))
            .clock(now)
            .with_intent(&asked(&[&base], true))
            .unwrap();
        assert_eq!(outcome.intent.layers[0].mode, "layer");
        assert_eq!(listed(&orbital), ["a.example/main"]);
        assert_eq!(orbital.tree().config().history, 7);
    }

    /// What a Treefile tells a tree, by namespace, is what the tree is
    /// told: a namespace a Treefile says is its own, and one that none says
    /// is left as it is. What the machine is is found, and is not set.
    #[test]
    fn what_a_treefile_tells_a_tree_is_in_its_namespaces() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("tree");
        let outside = std::rc::Rc::new(publisher_only());
        let open = || {
            let remote = Box::new(Shared(outside.clone()));
            Orbital::at(root.clone()).remote(remote).clock(now)
        };
        let write = |name: &str, config: &str| -> PathBuf {
            let path = dir.path().join(name);
            let text = format!(
                "amends \"orbital:/treefile.pkl\"\n\nos = \"linux\"\narch = \"arm64\"\n\nconfig {{\n{config}}}\n"
            );
            std::fs::write(&path, text).unwrap();
            path
        };
        let apply = |files: &[&Path], layer: bool| {
            let asked = orbital::engine::Asked {
                files: files
                    .iter()
                    .map(|path| orbital::engine::TreefileAt::at(*path))
                    .collect(),
                layer,
                ..Default::default()
            };
            open().with_intent(&asked).unwrap().0
        };
        // what the tree was told, but for what it is and what the machine is
        let told = |orbital: &Orbital| -> Vec<String> {
            orbital
                .settings()
                .unwrap()
                .into_iter()
                .filter(|(namespace, _)| namespace != "tree" && namespace != "sys")
                .map(|(namespace, one)| {
                    format!("{namespace}.{}:{}={}", one.name, one.kind, one.value)
                })
                .collect()
        };
        let setting = |name: &str, value: &str| orbital::tree::Setting {
            name: name.to_string(),
            kind: "String".to_string(),
            value: value.to_string(),
        };

        let base = write(
            "Base",
            "  [\"app\"] {\n    port = 8443\n    hostnames { \"a.example\" }\n  }\n  [\"logging\"] { level = \"warn\" }\n",
        );
        let mut orbital = apply(&[&base], false);
        assert_eq!(
            told(&orbital),
            [
                "app.hostnames:other=[\"a.example\"]",
                "app.port:Int=8443",
                "logging.level:String=warn"
            ]
        );
        // set by hand: in a namespace no Treefile says, and in one that one
        // does
        orbital.set("mine", &setting("note", "kept")).unwrap();
        orbital.set("app", &setting("port", "changed")).unwrap();
        orbital.set("app", &setting("more", "by hand")).unwrap();
        drop(orbital);

        // laid over: what it says is added, and is in the place of what
        // was said of the same name. What was set by hand in the namespace
        // stays, since nothing is taken away.
        let over = write(
            "Over",
            "  [\"app\"] { port = 9000 }\n  [\"cache\"] { size = 64 }\n",
        );
        let orbital = apply(&[&over], true);
        assert_eq!(
            told(&orbital),
            [
                "app.hostnames:other=[\"a.example\"]",
                "app.more:String=by hand",
                "app.port:Int=9000",
                "cache.size:Int=64",
                "logging.level:String=warn",
                "mine.note:String=kept"
            ]
        );
        drop(orbital);

        // The intent again, exactly: each namespace it says is what it
        // says, so what was set by hand in one is gone. The one that no
        // Treefile says is as it was.
        let orbital = apply(&[], false);
        assert_eq!(
            told(&orbital),
            [
                "app.hostnames:other=[\"a.example\"]",
                "app.port:Int=9000",
                "cache.size:Int=64",
                "logging.level:String=warn",
                "mine.note:String=kept"
            ]
        );
        drop(orbital);

        // A Treefile that says fewer: the namespaces the intent said and
        // says no more are left with nothing.
        let fewer = write("Fewer", "  [\"app\"] { port = 1 }\n");
        let mut orbital = apply(&[&fewer], false);
        assert_eq!(told(&orbital), ["app.port:Int=1", "mine.note:String=kept"]);

        // what the machine is is there to be read, and is not set
        let all = orbital.settings().unwrap();
        let machine: Vec<&str> = all
            .iter()
            .filter(|(namespace, _)| namespace == "sys")
            .map(|(_, one)| one.name.as_str())
            .collect();
        for name in [
            "arch",
            "cores",
            "cores_usable",
            "hostname",
            "memory",
            "memory_usable",
            "os",
            "os_version",
        ] {
            assert!(machine.contains(&name), "{name}: {machine:?}");
        }
        assert_eq!(
            orbital
                .set("sys", &setting("cores", "99"))
                .unwrap_err()
                .code(),
            "invalid-tree"
        );
        assert_eq!(
            orbital.unset("sys", "cores").unwrap_err().code(),
            "invalid-tree"
        );
        // and what was kept under its name by an older orbital is not it
        let cores = all
            .iter()
            .find(|(namespace, one)| namespace == "sys" && one.name == "cores");
        assert!(cores.unwrap().1.value.parse::<u64>().unwrap() >= 1);
        // a Treefile does not say the tree's own namespaces
        let bad = write("Bad", "  [\"sys\"] { cores = 99 }\n");
        let asked = orbital::engine::Asked {
            files: vec![orbital::engine::TreefileAt::at(&bad)],
            ..Default::default()
        };
        drop(orbital);
        assert_eq!(
            open().with_intent(&asked).unwrap_err().code(),
            "invalid-treefile"
        );
    }

    /// A package with templates, which are files of it: one that writes
    /// what the tree was told, and one that writes what the machine is.
    fn with_templates(outside: &mut Outside, short: &str, server: &str) {
        let server = server.to_string();
        outside.publish_with("a.example", short, "linux-arm64", &move |builder| {
            let owner = || "root".parse().unwrap();
            let file = |builder: &mut Builder, path: &str, text: &str| {
                builder
                    .file(
                        path.parse().unwrap(),
                        owner(),
                        owner(),
                        "0644".parse().unwrap(),
                        Contents::Bytes(text.as_bytes().to_vec()),
                    )
                    .unwrap();
            };
            let template = |builder: &mut Builder, name: &str, path: &str, source: &str, mode: &str| {
                builder
                    .template(
                        path.parse().unwrap(),
                        owner(),
                        owner(),
                        mode.parse().unwrap(),
                        name.to_string(),
                        source.parse().unwrap(),
                    )
                    .unwrap();
            };
            file(builder, "share/conf/server.conf.otpl", &server);
            file(
                builder,
                "share/conf/machine.otpl",
                "<%= pkg.publisher %>/<%= pkg.name %> <%= pkg.version %> on <%= tree.os %>-<%= tree.arch %>\n\
                 cores <%= sys.cores_usable %> of <%= sys.cores %>, in <%= tree.root %>\n",
            );
            template(builder, "server.conf", "etc/conf/server.conf", "share/conf/server.conf.otpl", "0640");
            template(builder, "machine", "etc/conf/machine", "share/conf/machine.otpl", "0644");
        });
    }

    /// A tree is configured: the templates of its packages are evaluated
    /// with what the tree was told, and what they come to is written, is
    /// the package's, and goes when the package does.
    #[test]
    fn a_tree_is_configured_and_what_is_written_is_its_packages() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("tree");
        let mut outside = publisher_only();
        with_templates(
            &mut outside,
            "conf@1.0.0",
            "listen <%= cfg.app.port %>;\n<% for (host in cfg.app.hostnames) { %>\nserver_name <%= host %>;\n<% } %>\nchannel <%= tree.properties.channel ?? \"none\" %>\n",
        );
        let outside = std::rc::Rc::new(outside);
        let open = || {
            let remote = Box::new(Shared(outside.clone()));
            Orbital::at(root.clone()).remote(remote).clock(now)
        };
        let write = |name: &str, text: &str| -> PathBuf {
            let path = dir.path().join(name);
            std::fs::write(&path, text).unwrap();
            path
        };
        let treefile = |packages: &str, config: &str| {
            write(
                "Treefile",
                &format!(
                    "extends \"orbital:/treefile.pkl\"\n\nproperties: Given\nclass Given {{\n  channel: String? = \"stable\"\n}}\n\n\
                     os = \"linux\"\narch = \"arm64\"\n\
                     repositories {{\n  new {{\n    address = \"https://r.example/a.example/main\"\n    channels {{ \"stable\" }}\n  }}\n}}\n\
                     packages {{\n{packages}}}\nconfig {{\n{config}}}\n"
                ),
            )
        };
        let apply = |path: &Path| {
            let asked = orbital::engine::Asked {
                files: vec![orbital::engine::TreefileAt::at(path)],
                ..Default::default()
            };
            let (mut orbital, outcome) = open().with_intent(&asked).unwrap();
            orbital.refresh().unwrap();
            let proposal = orbital.propose_outcome(&outcome).unwrap();
            orbital.apply(&proposal).unwrap();
            orbital
        };
        let said = |written: &[orbital::engine::Written]| -> Vec<String> {
            written
                .iter()
                .map(|one| format!("{} {} {} {}", one.package, one.name, one.path, one.changed))
                .collect()
        };
        let read = |path: &str| std::fs::read_to_string(root.join(path)).ok();

        // Applied, the base is built: the templates are in the tree, as the
        // files they are, and nothing is written from them.
        let file = treefile(
            "  \"a.example/conf\"\n  \"a.example/app\"\n",
            "  [\"app\"] {\n    port = 8443\n    hostnames { \"a.example\"; \"b.example\" }\n  }\n",
        );
        let mut orbital = apply(&file);
        assert!(read("share/conf/server.conf.otpl").is_some());
        assert_eq!(read("etc/conf/server.conf"), None);
        assert_eq!(orbital.tree().state().unwrap().rendered().unwrap(), []);

        // to see what configuring would write writes nothing
        let would = orbital.plan_configure(&[]).unwrap();
        assert_eq!(
            said(&would),
            [
                "a.example/conf machine etc/conf/machine true",
                "a.example/conf server.conf etc/conf/server.conf true"
            ]
        );
        assert_eq!(read("etc/conf/server.conf"), None);

        // Configured, each is written where it says, with what the tree
        // was told, the package, the tree and the machine.
        let written = orbital.configure(&[]).unwrap();
        assert_eq!(said(&written), said(&would));
        assert_eq!(
            read("etc/conf/server.conf").unwrap(),
            "listen 8443;\nserver_name a.example;\nserver_name b.example;\nchannel stable\n"
        );
        let machine = read("etc/conf/machine").unwrap();
        assert!(
            machine.starts_with("a.example/conf 1.0.0 on linux-arm64\ncores "),
            "{machine}"
        );
        assert!(
            machine.ends_with(&format!(", in {}\n", root.display())),
            "{machine}"
        );
        // with the mode its template says, without what only root gives
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &str| {
            std::fs::metadata(root.join(path))
                .unwrap()
                .permissions()
                .mode()
                & 0o7777
        };
        assert_eq!(mode("etc/conf/server.conf"), 0o640);
        assert_eq!(mode("etc/conf/machine"), 0o644);
        // and it is recorded, with what it is
        let recorded = orbital.tree().state().unwrap().rendered().unwrap();
        let rows: Vec<String> = recorded
            .iter()
            .map(|one| format!("{} {} {}", one.path, one.package, one.name))
            .collect();
        assert_eq!(
            rows,
            [
                "etc/conf/machine a.example/conf machine",
                "etc/conf/server.conf a.example/conf server.conf"
            ]
        );
        assert_eq!(
            recorded[1].digest,
            orbital::opki::Digest::of(read("etc/conf/server.conf").unwrap().as_bytes())
        );
        assert_eq!(orbital.tree().rendered_faults().unwrap(), []);

        // again, and nothing is not as it is to be: by a name, the one
        let again = orbital.configure(&[named("conf")]).unwrap();
        assert!(again.iter().all(|one| !one.changed), "{again:?}");
        // a package with no template has nothing to configure
        assert_eq!(orbital.configure(&[named("app")]).unwrap(), []);
        assert_eq!(
            orbital.configure(&[named("nothing")]).unwrap_err().code(),
            "not-installed"
        );

        // What was changed by hand, and what is gone, is found: and is
        // written over when the tree is configured.
        std::fs::write(root.join("etc/conf/server.conf"), "by hand\n").unwrap();
        std::fs::remove_file(root.join("etc/conf/machine")).unwrap();
        let faults: Vec<String> = orbital
            .tree()
            .rendered_faults()
            .unwrap()
            .iter()
            .map(|(was, fault)| format!("{} {fault:?}", was.path))
            .collect();
        assert_eq!(
            faults,
            ["etc/conf/machine Missing", "etc/conf/server.conf Contents"]
        );
        // verifying the tree says so, for the package and by its name
        let found = |orbital: &Orbital, names: &[orbital::Reference]| -> Vec<String> {
            orbital
                .verify(names)
                .unwrap()
                .iter()
                .map(|issue| {
                    format!(
                        "{} {} {} {}",
                        issue.package,
                        issue.path,
                        issue.kind.map_or("-", |kind| kind.as_str()),
                        issue.fault.code()
                    )
                })
                .collect()
        };
        let wrong = [
            "a.example/conf etc/conf/machine template missing",
            "a.example/conf etc/conf/server.conf template contents",
        ];
        assert_eq!(found(&orbital, &[]), wrong);
        assert_eq!(found(&orbital, &[named("conf")]), wrong);
        assert_eq!(found(&orbital, &[named("app")]), [] as [&str; 0]);
        // and repairing it writes them again, from their templates
        let repaired = orbital.repair(&[]).unwrap();
        assert_eq!(repaired.unrepaired, []);
        assert_eq!(repaired.repaired.len(), 2);
        assert_eq!(found(&orbital, &[]), [] as [&str; 0]);
        // a template that is gone is put back from its package first, and
        // what it writes is then written
        std::fs::remove_file(root.join("share/conf/machine.otpl")).unwrap();
        std::fs::remove_file(root.join("etc/conf/machine")).unwrap();
        assert_eq!(orbital.configure(&[]).unwrap_err().code(), "invalid-tree");
        let repaired = orbital.repair(&[]).unwrap();
        assert_eq!(repaired.unrepaired, []);
        assert!(read("etc/conf/machine").is_some());
        assert!(read("share/conf/machine.otpl").is_some());
        assert!(
            read("etc/conf/server.conf")
                .unwrap()
                .starts_with("listen 8443;")
        );
        assert_eq!(orbital.tree().rendered_faults().unwrap(), []);

        // What the tree is told changes what is written, when it is
        // configured again and not before.
        orbital
            .set(
                "app",
                &orbital::tree::Setting {
                    name: "port".to_string(),
                    kind: "Int".to_string(),
                    value: "9000".to_string(),
                },
            )
            .unwrap();
        assert!(
            read("etc/conf/server.conf")
                .unwrap()
                .starts_with("listen 8443;")
        );
        let written = orbital.configure(&[]).unwrap();
        assert_eq!(
            said(&written),
            [
                "a.example/conf machine etc/conf/machine false",
                "a.example/conf server.conf etc/conf/server.conf true"
            ]
        );
        assert!(
            read("etc/conf/server.conf")
                .unwrap()
                .starts_with("listen 9000;")
        );

        // One template that cannot be evaluated writes nothing: the tree
        // is as it was, and which template it is and where is said.
        orbital.unset("app", "hostnames").unwrap();
        orbital
            .set(
                "app",
                &orbital::tree::Setting {
                    name: "port".to_string(),
                    kind: "Int".to_string(),
                    value: "1".to_string(),
                },
            )
            .unwrap();
        let before = read("etc/conf/server.conf");
        let error = orbital.configure(&[]).unwrap_err();
        assert_eq!(error.code(), "pkl");
        let why = error.to_string();
        assert!(
            why.contains("share/conf/server.conf.otpl of a.example/conf"),
            "{why}"
        );
        assert!(why.contains("(line 2)"), "{why}");
        assert_eq!(read("etc/conf/server.conf"), before);
        assert_eq!(orbital.plan_configure(&[]).unwrap_err().code(), "pkl");
        // What would stop a file being written is found before any is
        // written: so the tree is as it was, and what is recorded of it is
        // what is there.
        orbital
            .set(
                "app",
                &orbital::tree::Setting {
                    name: "hostnames".to_string(),
                    kind: "other".to_string(),
                    value: "[]".to_string(),
                },
            )
            .unwrap();
        let recorded = orbital.tree().state().unwrap().rendered().unwrap();
        let was = read("etc/conf/machine");
        std::fs::remove_file(root.join("etc/conf/server.conf")).unwrap();
        std::fs::create_dir(root.join("etc/conf/server.conf")).unwrap();
        let error = orbital.configure(&[]).unwrap_err();
        assert_eq!(error.code(), "invalid-tree");
        assert!(
            error.to_string().contains("a directory is there"),
            "{error}"
        );
        assert_eq!(read("etc/conf/machine"), was);
        assert_eq!(
            orbital.tree().state().unwrap().rendered().unwrap(),
            recorded
        );
        std::fs::remove_dir(root.join("etc/conf/server.conf")).unwrap();
        // and with it out of the way, it is written
        orbital.configure(&[]).unwrap();
        assert!(
            read("etc/conf/server.conf")
                .unwrap()
                .starts_with("listen 1;")
        );
        // a tree that was opened to read is not configured
        drop(orbital);
        let reader = open().open().unwrap();
        assert_eq!(reader.plan_configure(&[named("app")]).unwrap(), []);
        drop(reader);

        // What a template wrote goes when its package does, and so does
        // what is recorded of it.
        let file = treefile("  \"a.example/app\"\n", "");
        let orbital = apply(&file);
        assert_eq!(read("etc/conf/server.conf"), None);
        assert_eq!(read("etc/conf/machine"), None);
        assert_eq!(read("share/conf/server.conf.otpl"), None);
        assert_eq!(orbital.tree().state().unwrap().rendered().unwrap(), []);
    }

    /// The path a template writes is its package's from when the package
    /// is installed: no other package has it, a version that has a file
    /// there keeps its file, and what was written is known for the
    /// package's through a version that replaces it.
    #[test]
    fn the_path_a_template_writes_is_its_packages_own() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("tree");
        let mut outside = publisher_only();
        with_templates(&mut outside, "conf@1.0.0", "listen <%= pkg.version %>;\n");
        // a version that has a file where the one before wrote, and writes
        // the other still
        outside.publish_with("a.example", "conf@2.0.0", "linux-arm64", &|builder| {
            let owner = || "root".parse().unwrap();
            for (path, text) in [
                ("etc/conf/server.conf", "a file of the package\n"),
                (
                    "share/conf/machine.otpl",
                    "<%= pkg.name %> <%= pkg.version %>\n",
                ),
            ] {
                builder
                    .file(
                        path.parse().unwrap(),
                        owner(),
                        owner(),
                        "0644".parse().unwrap(),
                        Contents::Bytes(text.as_bytes().to_vec()),
                    )
                    .unwrap();
            }
            builder
                .template(
                    "etc/conf/machine".parse().unwrap(),
                    owner(),
                    owner(),
                    "0644".parse().unwrap(),
                    "machine".to_string(),
                    "share/conf/machine.otpl".parse().unwrap(),
                )
                .unwrap();
        });
        // and a package of another's that has a file where a template writes
        outside.publish_with("a.example", "grab@1.0.0", "linux-arm64", &|builder| {
            let owner = || "root".parse().unwrap();
            builder
                .file(
                    "etc/conf/machine".parse().unwrap(),
                    owner(),
                    owner(),
                    "0644".parse().unwrap(),
                    Contents::Bytes(b"another's\n".to_vec()),
                )
                .unwrap();
        });
        let outside = std::rc::Rc::new(outside);
        let open = || {
            let remote = Box::new(Shared(outside.clone()));
            Orbital::at(root.clone()).remote(remote).clock(now)
        };
        let read = |path: &str| std::fs::read_to_string(root.join(path)).ok();
        let package =
            |short: &str| InstallTarget::Package(format!("a.example/{short}").parse().unwrap());

        let file = treefile(dir.path(), &[], "");
        let mut orbital = open().with_treefile(&file).unwrap();
        orbital.refresh().unwrap();
        orbital.install(&[package("conf@1.0.0")]).unwrap();
        // whose the path is is known before anything is written there
        let whose: Vec<String> = orbital
            .tree()
            .state()
            .unwrap()
            .owners(&"etc/conf/machine".parse().unwrap())
            .unwrap()
            .iter()
            .map(|(name, kind)| format!("{name} {kind}"))
            .collect();
        assert_eq!(whose, ["a.example/conf template"]);
        // and another package that has a file there is not installed,
        // written or not
        assert_eq!(
            orbital.install(&[package("grab")]).unwrap_err().code(),
            "clash"
        );
        orbital.configure(&[]).unwrap();
        assert_eq!(
            orbital.install(&[package("grab")]).unwrap_err().code(),
            "clash"
        );
        assert_eq!(
            read("etc/conf/server.conf").as_deref(),
            Some("listen 1.0.0;\n")
        );
        assert_eq!(
            read("etc/conf/machine").unwrap().lines().next(),
            Some("a.example/conf 1.0.0 on linux-arm64")
        );

        // A version that has a file where the one before wrote keeps its
        // file. What the one before wrote where this one writes still is
        // there, as it was written, and is recorded of this one.
        orbital.update(&[named("conf")]).unwrap();
        assert_eq!(
            read("etc/conf/server.conf").as_deref(),
            Some("a file of the package\n")
        );
        assert_eq!(
            read("etc/conf/machine").unwrap().lines().next(),
            Some("a.example/conf 1.0.0 on linux-arm64")
        );
        let recorded: Vec<String> = orbital
            .tree()
            .state()
            .unwrap()
            .rendered()
            .unwrap()
            .iter()
            .map(|one| format!("{} {} {}", one.path, one.package, one.name))
            .collect();
        assert_eq!(recorded, ["etc/conf/machine a.example/conf machine"]);
        assert_eq!(orbital.verify(&[]).unwrap(), []);
        // configured, it is this version's
        orbital.configure(&[]).unwrap();
        assert_eq!(read("etc/conf/machine").as_deref(), Some("conf 2.0.0\n"));
        assert_eq!(
            read("etc/conf/server.conf").as_deref(),
            Some("a file of the package\n")
        );

        // And what was written goes with the package, though the package
        // was replaced since it was written and has not been configured.
        orbital.install(&[package("conf@1.0.0")]).unwrap();
        assert!(read("etc/conf/machine").is_some());
        orbital.remove(&[named("conf")], Dependents::Keep).unwrap();
        assert_eq!(read("etc/conf/machine"), None);
        assert_eq!(read("etc/conf/server.conf"), None);
        assert_eq!(orbital.tree().state().unwrap().rendered().unwrap(), []);
        // and the path is another's to have
        orbital.install(&[package("grab")]).unwrap();
        assert_eq!(read("etc/conf/machine").as_deref(), Some("another's\n"));
    }

    /// A tree has templates of its own, which its Treefile says: one in the
    /// place of a package's of the same name, and one beside them. They are
    /// part of its intent, and are written when it is configured.
    #[test]
    fn a_tree_has_templates_of_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("tree");
        let mut outside = publisher_only();
        with_templates(
            &mut outside,
            "conf@1.0.0",
            "the package's, for <%= cfg.app.port %>\n",
        );
        outside.publish_with("a.example", "grab@1.0.0", "linux-arm64", &|builder| {
            let owner = || "root".parse().unwrap();
            builder
                .file(
                    "etc/conf/limits".parse().unwrap(),
                    owner(),
                    owner(),
                    "0644".parse().unwrap(),
                    Contents::Bytes(b"another's\n".to_vec()),
                )
                .unwrap();
        });
        let outside = std::rc::Rc::new(outside);
        let open = || {
            let remote = Box::new(Shared(outside.clone()));
            Orbital::at(root.clone()).remote(remote).clock(now)
        };
        let read = |path: &str| std::fs::read_to_string(root.join(path)).ok();
        // a Treefile with a property, what the tree is told, and templates
        let write = |name: &str, templates: &str| -> PathBuf {
            let path = dir.path().join(name);
            let text = format!(
                "extends \"orbital:/treefile.pkl\"\n\nproperties: Given\nclass Given {{\n  port: UInt16 = 8080\n}}\n\n\
                 os = \"linux\"\narch = \"arm64\"\n\
                 repositories {{\n  new {{\n    address = \"https://r.example/a.example/main\"\n    channels {{ \"stable\" }}\n  }}\n}}\n\
                 packages {{\n  \"a.example/conf\"\n}}\n\
                 config {{\n  [\"app\"] {{ port = properties.port }}\n}}\n\
                 templates {{\n{templates}}}\n"
            );
            std::fs::write(&path, text).unwrap();
            path
        };
        let asked = |files: &[&Path], layer: bool, given: &[(&str, &str)]| orbital::engine::Asked {
            files: files
                .iter()
                .map(|path| orbital::engine::TreefileAt::at(*path))
                .collect(),
            layer,
            given: given
                .iter()
                .map(|(name, value)| (name.to_string(), value.to_string()))
                .collect(),
            forget: false,
        };
        let apply = |asked: &orbital::engine::Asked| {
            let (mut orbital, outcome) = open().with_intent(asked).unwrap();
            orbital.refresh().unwrap();
            let proposal = orbital.propose_outcome(&outcome).unwrap();
            orbital.apply(&proposal).unwrap();
            (orbital, outcome)
        };

        // One in the place of the package's, given by where its file is,
        // which is beside the Treefile: and one of the tree's alone, which
        // says where it is written.
        std::fs::create_dir(dir.path().join("templates")).unwrap();
        std::fs::write(
            dir.path().join("templates/server.conf.otpl"),
            "the tree's, for <%= cfg.app.port %> on <%= tree.properties.port %>\n",
        )
        .unwrap();
        let file = write(
            "Treefile",
            "  new {\n    package = \"a.example/conf\"\n    name = \"server.conf\"\n    source = \"templates/server.conf.otpl\"\n    mode = 0o600\n  }\n  \
             new {\n    package = \"a.example/conf\"\n    name = \"limits\"\n    path = \"etc/conf/limits\"\n    text = \"\"\"\n      cores <%= sys.cores_usable %>\n      \"\"\"\n  }\n  \
             new {\n    package = \"a.example/absent\"\n    name = \"x\"\n    path = \"etc/x\"\n    text = \"x\"\n  }\n",
        );
        let (mut orbital, outcome) = apply(&asked(&[&file], false, &[]));
        // they are the intent's, with their text: and the file that was
        // named is kept with the Treefile, which is evaluated again so
        let templates: Vec<String> = outcome
            .intent
            .said
            .templates
            .iter()
            .map(|one| format!("{} {}", one.package, one.name))
            .collect();
        assert_eq!(
            templates,
            [
                "a.example/absent x",
                "a.example/conf limits",
                "a.example/conf server.conf"
            ]
        );
        let layer = &outcome.intent.layers[0];
        assert!(layer.replayable);
        assert_eq!(layer.files.len(), 1);
        assert_eq!(layer.files[0].0, "templates/server.conf.otpl");
        assert_eq!(orbital.intent().unwrap().unwrap(), outcome.intent);
        // applying wrote nothing of them
        assert_eq!(read("etc/conf/server.conf"), None);

        // Configured: the tree's is written in the place of the package's,
        // where the package says and as the tree says, and the tree's own
        // where it says. The package's other is the package's still.
        let written: Vec<String> = orbital
            .configure(&[])
            .unwrap()
            .iter()
            .map(|one| format!("{} {}", one.name, one.path))
            .collect();
        assert_eq!(
            written,
            [
                "limits etc/conf/limits",
                "machine etc/conf/machine",
                "server.conf etc/conf/server.conf"
            ]
        );
        assert_eq!(
            read("etc/conf/server.conf").as_deref(),
            Some("the tree's, for 8080 on 8080\n")
        );
        assert!(read("etc/conf/limits").unwrap().starts_with("cores "));
        assert!(
            read("etc/conf/machine")
                .unwrap()
                .starts_with("a.example/conf 1.0.0")
        );
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &str| {
            std::fs::metadata(root.join(path))
                .unwrap()
                .permissions()
                .mode()
                & 0o7777
        };
        assert_eq!(mode("etc/conf/server.conf"), 0o600);
        assert_eq!(mode("etc/conf/limits"), 0o644);
        // where the tree's own wrote is the package's, and no other's
        let grab = InstallTarget::Package("a.example/grab".parse().unwrap());
        assert_eq!(
            orbital
                .install(std::slice::from_ref(&grab))
                .unwrap_err()
                .code(),
            "clash"
        );

        // What is written out of the intent says them, with their text,
        // and applied it is the same intent.
        let intent = orbital.intent().unwrap().unwrap();
        let shown = dir.path().join("Shown");
        std::fs::write(&shown, intent.said.to_pkl(&intent.properties)).unwrap();
        let same = orbital.plan_intent(&asked(&[&shown], false, &[])).unwrap();
        assert_eq!(same.intent.said, intent.said);
        drop(orbital);

        // With the file that was named gone from beside the Treefile, the
        // Treefile is evaluated again all the same, from what the tree
        // kept: and a property that is given changes what is written.
        std::fs::remove_dir_all(dir.path().join("templates")).unwrap();
        let (mut orbital, outcome) = apply(&asked(&[], false, &[("port", "9000")]));
        assert!(!outcome.as_recorded);
        orbital.configure(&[]).unwrap();
        assert_eq!(
            read("etc/conf/server.conf").as_deref(),
            Some("the tree's, for 9000 on 9000\n")
        );
        drop(orbital);

        // Laid over: one of the same package and name is in the place of
        // the one that was said, whole.
        let over = write(
            "Over",
            "  new {\n    package = \"a.example/conf\"\n    name = \"limits\"\n    path = \"etc/conf/bounds\"\n    text = \"laid over\\n\"\n  }\n",
        );
        let (mut orbital, _) = apply(&asked(&[&over], true, &[]));
        orbital.configure(&[]).unwrap();
        assert_eq!(read("etc/conf/bounds").as_deref(), Some("laid over\n"));
        // what it wrote before and writes no more is gone: and what the
        // property was given is what it is still
        assert_eq!(read("etc/conf/limits"), None);
        assert_eq!(
            read("etc/conf/server.conf").as_deref(),
            Some("the tree's, for 9000 on 9000\n")
        );
        // and the path it left is another's to have
        orbital.install(&[grab]).unwrap();
        drop(orbital);

        // A Treefile that says none: the package's own are written, and
        // what the tree's wrote is gone.
        let plain = write("Plain", "");
        let (mut orbital, _) = apply(&asked(&[&plain], false, &[]));
        orbital.configure(&[]).unwrap();
        assert_eq!(
            read("etc/conf/server.conf").as_deref(),
            Some("the package's, for 9000\n")
        );
        assert_eq!(read("etc/conf/bounds"), None);
        assert_eq!(mode("etc/conf/server.conf"), 0o640);
        drop(orbital);

        // What a Treefile may not say of one
        for (templates, code) in [
            // neither its text nor where it is, and both
            (
                "  new { package = \"a.example/conf\"; name = \"x\" }\n",
                "invalid-treefile",
            ),
            (
                "  new { package = \"a.example/conf\"; name = \"x\"; text = \"a\"; source = \"b\" }\n",
                "invalid-treefile",
            ),
            // a file that is not beside the Treefile, and one that is not there
            (
                "  new { package = \"a.example/conf\"; name = \"x\"; source = \"../x.otpl\" }\n",
                "invalid-treefile",
            ),
            (
                "  new { package = \"a.example/conf\"; name = \"x\"; source = \"/etc/hosts\" }\n",
                "invalid-treefile",
            ),
            (
                "  new { package = \"a.example/conf\"; name = \"x\"; source = \"none.otpl\" }\n",
                "invalid-treefile",
            ),
            // a package without its publisher, a name that is none, and one twice
            (
                "  new { package = \"conf\"; name = \"x\"; text = \"a\" }\n",
                "invalid-treefile",
            ),
            (
                "  new { package = \"a.example/conf\"; name = \"a name\"; text = \"a\" }\n",
                "invalid-treefile",
            ),
            (
                "  new { package = \"a.example/conf\"; name = \"x\"; text = \"a\" }\n  new { package = \"a.example/conf\"; name = \"x\"; text = \"b\" }\n",
                "invalid-treefile",
            ),
        ] {
            let bad = write("Bad", templates);
            let error = open().with_intent(&asked(&[&bad], false, &[])).unwrap_err();
            assert_eq!(error.code(), code, "{templates}: {error}");
        }
        // A template of the tree's own does not write over what its
        // package has, nor where another of the package's templates
        // writes: found before anything is written or recorded.
        for (path, said) in [
            ("bin/conf", "its package has a File at bin/conf"),
            ("share/conf/machine.otpl", "its package has a File"),
            ("bin/conf/beneath", "its package has a File at bin/conf"),
            ("share/conf", "its package has a File at share/conf/"),
            ("etc/conf/machine", "two templates of its package write it"),
        ] {
            let over = write(
                "Over",
                &format!(
                    "  new {{ package = \"a.example/conf\"; name = \"mine\"; path = \"{path}\"; text = \"mine\" }}\n"
                ),
            );
            let (mut orbital, _) = apply(&asked(&[&over], false, &[]));
            let recorded = orbital.tree().state().unwrap().rendered().unwrap();
            let error = orbital.configure(&[]).unwrap_err();
            assert_eq!(error.code(), "invalid-tree", "{path}: {error}");
            assert!(error.to_string().contains(said), "{path}: {error}");
            assert_eq!(read("bin/conf").as_deref(), Some("conf 1.0.0"), "{path}");
            assert_eq!(
                orbital.tree().state().unwrap().rendered().unwrap(),
                recorded
            );
            assert_eq!(orbital.verify(&[]).unwrap(), [], "{path}");
        }
        // A symbolic link above where one is written is not followed:
        // where it leads may be outside the tree.
        let elsewhere = dir.path().join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        std::os::unix::fs::symlink(&elsewhere, root.join("out")).unwrap();
        let through = write(
            "Through",
            "  new { package = \"a.example/conf\"; name = \"mine\"; path = \"out/escaped\"; text = \"mine\" }\n",
        );
        let (mut orbital, _) = apply(&asked(&[&through], false, &[]));
        let error = orbital.configure(&[]).unwrap_err();
        assert_eq!(error.code(), "invalid-tree", "{error}");
        assert!(error.to_string().contains("is a symbolic link"), "{error}");
        assert!(!elsewhere.join("escaped").exists());
        std::fs::remove_file(root.join("out")).unwrap();
        // the tree is one's at a time: it is let go before it is opened again
        drop(orbital);

        // Two packages' templates do not write one path: found of them
        // together, before either is written.
        let none = write("None", "");
        let (mut orbital, _) = apply(&asked(&[&none], false, &[]));
        orbital.configure(&[]).unwrap();
        drop(orbital);
        let shared = write(
            "Shared",
            "  new { package = \"a.example/conf\"; name = \"mine\"; path = \"etc/shared\"; text = \"conf's\" }\n  \
             new { package = \"a.example/grab\"; name = \"mine\"; path = \"etc/shared\"; text = \"grab's\" }\n",
        );
        let (mut orbital, _) = apply(&asked(&[&shared], false, &[]));
        orbital
            .install(&[InstallTarget::Package("a.example/grab".parse().unwrap())])
            .unwrap();
        let recorded = orbital.tree().state().unwrap().rendered().unwrap();
        let error = orbital.configure(&[]).unwrap_err();
        assert_eq!(error.code(), "invalid-tree", "{error}");
        assert!(error.to_string().contains("both write it"), "{error}");
        assert_eq!(read("etc/shared"), None);
        assert_eq!(
            orbital.tree().state().unwrap().rendered().unwrap(),
            recorded
        );
        drop(orbital);

        // It does not set the bits that make what is written run as its
        // owner.
        let high = write(
            "High",
            "  new { package = \"a.example/conf\"; name = \"x\"; path = \"etc/x\"; text = \"a\"; mode = 0o4755 }\n",
        );
        assert_eq!(
            open()
                .with_intent(&asked(&[&high], false, &[]))
                .unwrap_err()
                .code(),
            "pkl"
        );
        // A file that is recorded of a Treefile at a place that is not
        // beside it is not written: a database is not taken at its word.
        let mut intent = open().open().unwrap().intent().unwrap().unwrap();
        for outside in ["../escaped", "/tmp/escaped", "a/../../escaped", ""] {
            intent.layers[0].files = vec![(outside.to_string(), "text".to_string())];
            let error = orbital::engine::intent::properties_of(&intent).unwrap_err();
            assert_eq!(error.code(), "invalid-tree", "{outside:?}: {error}");
        }

        // One of the tree's alone that does not say where it is written is
        // found when the tree is configured, since which the package has
        // is known then.
        let nowhere = write(
            "Nowhere",
            "  new { package = \"a.example/conf\"; name = \"nowhere\"; text = \"a\" }\n",
        );
        let (mut orbital, _) = apply(&asked(&[&nowhere], false, &[]));
        let error = orbital.configure(&[]).unwrap_err();
        assert_eq!(error.code(), "invalid-treefile");
        assert!(error.to_string().contains("nowhere"), "{error}");
    }

    /// A property that is marked for it is given when a tree is configured:
    /// the tree's Treefiles are evaluated again, and only what the tree is
    /// told and its templates are taken of what they then say.
    #[test]
    fn a_property_is_given_when_a_tree_is_configured() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("tree");
        let mut outside = publisher_only();
        with_templates(
            &mut outside,
            "conf@1.0.0",
            "listen <%= cfg.app.port %>; # <%= tree.properties.port %>\n",
        );
        let outside = std::rc::Rc::new(outside);
        let open = || {
            let remote = Box::new(Shared(outside.clone()));
            Orbital::at(root.clone()).remote(remote).clock(now)
        };
        let read = |path: &str| std::fs::read_to_string(root.join(path)).ok();
        let given = |pairs: &[(&str, &str)]| -> std::collections::BTreeMap<String, String> {
            pairs
                .iter()
                .map(|(name, value)| (name.to_string(), value.to_string()))
                .collect()
        };
        let file = dir.path().join("Treefile");
        std::fs::write(
            &file,
            "extends \"orbital:/treefile.pkl\"\n\nproperties: Given\nclass Given {\n  \
             channel: \"stable\"|\"beta\" = \"stable\"\n  \
             @Runtime {}\n  port: UInt16 = 8080\n  \
             @Runtime {}\n  tool: Boolean = false\n}\n\n\
             os = \"linux\"\narch = \"arm64\"\n\
             repositories {\n  new {\n    address = \"https://r.example/a.example/main\"\n    channels { properties.channel }\n  }\n}\n\
             packages {\n  \"a.example/conf\"\n  when (properties.tool) { \"a.example/tool\" }\n}\n\
             config {\n  [\"app\"] { port = properties.port }\n}\n",
        )
        .unwrap();
        // which of them are given when it is configured is said of them
        let marked: Vec<String> = Treefile::properties(&file)
            .unwrap()
            .iter()
            .map(|one| format!("{}:{}", one.name, one.runtime))
            .collect();
        assert_eq!(marked, ["channel:false", "port:true", "tool:true"]);

        let asked = orbital::engine::Asked {
            files: vec![orbital::engine::TreefileAt::at(&file)],
            ..Default::default()
        };
        let (mut orbital, outcome) = open().with_intent(&asked).unwrap();
        orbital.refresh().unwrap();
        let proposal = orbital.propose_outcome(&outcome).unwrap();
        orbital.apply(&proposal).unwrap();
        orbital.configure(&[]).unwrap();
        assert_eq!(
            read("etc/conf/server.conf").as_deref(),
            Some("listen 8080; # 8080\n")
        );
        let before = orbital.intent().unwrap().unwrap();

        // to see what one would do records nothing, and writes nothing
        let would = orbital
            .plan_configure_given(&[], &given(&[("port", "9000")]))
            .unwrap();
        assert!(
            would
                .iter()
                .any(|one| one.name == "server.conf" && one.changed)
        );
        assert_eq!(orbital.intent().unwrap().unwrap(), before);
        assert_eq!(
            read("etc/conf/server.conf").as_deref(),
            Some("listen 8080; # 8080\n")
        );

        // Given, it is what the tree is told, what the property came to,
        // and what is kept of what was given: and what is written.
        orbital
            .configure_given(&[], &given(&[("port", "9000")]))
            .unwrap();
        assert_eq!(
            read("etc/conf/server.conf").as_deref(),
            Some("listen 9000; # 9000\n")
        );
        let told = |orbital: &Orbital| -> Vec<String> {
            orbital
                .settings()
                .unwrap()
                .into_iter()
                .filter(|(namespace, _)| namespace == "app" || namespace == "properties")
                .map(|(namespace, one)| format!("{namespace}.{}={}", one.name, one.value))
                .collect()
        };
        assert_eq!(told(&orbital), ["app.port=9000", "properties.port=9000"]);
        let after = orbital.intent().unwrap().unwrap();
        assert_eq!(after.said.packages, before.said.packages);
        assert_eq!(after.layers, before.layers);
        assert!(
            after
                .properties
                .iter()
                .any(|one| one.name == "port" && one.value == "9000")
        );
        // configured again with none given, it is what was given
        orbital.configure(&[]).unwrap();
        assert_eq!(
            read("etc/conf/server.conf").as_deref(),
            Some("listen 9000; # 9000\n")
        );

        // What is not given when a tree is configured is refused: a
        // property that is not marked, a name that is none, a value that
        // will not do, and one that would change more than what the tree
        // is told. Nothing is recorded or written of any.
        for (name, value, code, said) in [
            ("channel", "beta", "invalid-treefile", "not marked @Runtime"),
            ("prot", "1", "invalid-treefile", "no property prot"),
            ("port", "70000", "pkl", "port"),
            ("port", "1 + 1", "invalid-treefile", "port"),
            (
                "tool",
                "true",
                "invalid-treefile",
                "would change the packages",
            ),
        ] {
            let error = orbital
                .configure_given(&[], &given(&[(name, value)]))
                .unwrap_err();
            assert_eq!(error.code(), code, "{name}={value}: {error}");
            assert!(error.to_string().contains(said), "{name}={value}: {error}");
            assert_eq!(
                orbital
                    .plan_configure_given(&[], &given(&[(name, value)]))
                    .unwrap_err()
                    .code(),
                code
            );
        }
        assert_eq!(orbital.intent().unwrap().unwrap(), after);
        assert_eq!(told(&orbital), ["app.port=9000", "properties.port=9000"]);
        assert_eq!(
            read("etc/conf/server.conf").as_deref(),
            Some("listen 9000; # 9000\n")
        );

        // Where what is written cannot be, nothing is recorded of what was
        // given either: the tree is as it was.
        std::fs::remove_file(root.join("etc/conf/server.conf")).unwrap();
        std::fs::create_dir(root.join("etc/conf/server.conf")).unwrap();
        let error = orbital
            .configure_given(&[], &given(&[("port", "7000")]))
            .unwrap_err();
        assert_eq!(error.code(), "invalid-tree");
        assert_eq!(orbital.intent().unwrap().unwrap(), after);
        assert_eq!(told(&orbital), ["app.port=9000", "properties.port=9000"]);
        std::fs::remove_dir(root.join("etc/conf/server.conf")).unwrap();
        orbital.configure(&[]).unwrap();

        // applying gives every property still, and what was given when it
        // was configured is what it has where it is given nothing
        let asked = orbital::engine::Asked {
            files: vec![orbital::engine::TreefileAt::at(&file)],
            given: given(&[("tool", "true")]),
            ..Default::default()
        };
        drop(orbital);
        let (mut orbital, outcome) = open().with_intent(&asked).unwrap();
        assert_eq!(outcome.intent.said.packages.len(), 2);
        assert_eq!(told(&orbital)[0], "app.port=9000");

        // with no intent there is no property to give
        assert!(orbital.clear_intent().unwrap());
        assert_eq!(
            orbital
                .configure_given(&[], &given(&[("port", "1")]))
                .unwrap_err()
                .code(),
            "no-intent"
        );
    }

    #[test]
    fn a_treefile_makes_a_tree_and_makes_it_be_what_it_says() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("tree");
        let outside = std::rc::Rc::new(publisher_only());
        let open = || {
            let remote = Box::new(Shared(outside.clone()));
            Orbital::at(root.clone()).remote(remote).clock(now)
        };

        // there is no tree, and one is made with what the file says
        let file = treefile(dir.path(), &["app"], "");
        let mut orbital = open().with_treefile(&file).unwrap();
        assert_eq!(listed(&orbital), ["a.example/main"]);
        assert_eq!(orbital.tree().config().platform, platform("linux-arm64"));
        assert!(orbital.installed().unwrap().is_empty());
        let made = orbital.apply_treefile(&file).unwrap().transaction.unwrap();
        assert_eq!(installed(orbital.tree()), ["app@1.0.0!", "lib@1.0.0"]);
        // again, and there is nothing to do
        assert_eq!(orbital.apply_treefile(&file).unwrap().transaction, None);
        drop(orbital);

        // another file: what it lists that is missing comes, what it does
        // not list and nothing needs goes, and what stays is asked for as
        // the file has it
        let file = treefile(dir.path(), &["tool", "lib"], "history = 2\n");
        let mut orbital = open().with_treefile(&file).unwrap();
        assert_eq!(orbital.tree().config().history, 2);
        let proposal = orbital.propose_treefile(&file).unwrap();
        assert_eq!(
            written(proposal.operations()),
            ["+tool@1.0.0!", "-app@1.0.0"]
        );
        assert_eq!(
            proposal.jobs(),
            [install("tool"), install("lib"), remove("app", false)]
        );
        assert_eq!(installed(orbital.tree()), ["app@1.0.0!", "lib@1.0.0"]);
        let changed = orbital.apply(&proposal).unwrap().transaction.unwrap();
        assert_eq!(installed(orbital.tree()), ["lib@1.0.0!", "tool@1.0.0!"]);
        assert_eq!(read(orbital.tree(), "bin/app"), None);
        drop(orbital);
        // the configuration was written, and is what the tree is opened with
        let reader = open().open().unwrap();
        assert_eq!(reader.tree().config().history, 2);
        // what a Treefile did is a transaction, and is reversed as one
        assert_eq!(reader.transactions().unwrap().len(), 2);
        assert!(made < changed);
        drop(reader);

        // only what is asked for changes: nothing is installed or removed,
        // and what is installed is recorded as the file has it
        let file = treefile(dir.path(), &["tool"], "history = 2\n");
        let mut orbital = open().with_treefile(&file).unwrap();
        orbital.freeze(&[named("lib")]).unwrap();
        // a frozen package that the file does not want stops it
        assert_eq!(
            orbital.propose_treefile(&file).unwrap_err().code(),
            "frozen"
        );
        orbital.thaw(&[named("lib")]).unwrap();
        orbital.apply_treefile(&file).unwrap().transaction.unwrap();
        assert_eq!(installed(orbital.tree()), ["tool@1.0.0!"]);
        let file = treefile(dir.path(), &["tool", "lib"], "history = 2\n");
        orbital.apply_treefile(&file).unwrap().transaction.unwrap();
        let file = treefile(dir.path(), &["tool", "app"], "history = 2\n");
        let proposal = orbital.propose_treefile(&file).unwrap();
        assert_eq!(written(proposal.operations()), ["+app@1.0.0!"]);
        orbital.apply(&proposal).unwrap().transaction.unwrap();
        // lib stays, since app needs it, and is no longer asked for
        assert_eq!(
            installed(orbital.tree()),
            ["app@1.0.0!", "lib@1.0.0", "tool@1.0.0!"]
        );
        drop(orbital);

        // a file for another platform is not this tree's
        let path = dir.path().join("Treefile");
        std::fs::write(
            &path,
            "amends \"orbital:/treefile.pkl\"\n\nos = \"darwin\"\n",
        )
        .unwrap();
        let other = Treefile::load(&path).unwrap();
        assert_eq!(
            open().with_treefile(&other).unwrap_err().code(),
            "invalid-platform"
        );

        // a file that says nothing of the platform is of the tree's own,
        // and one with no repositories and no packages leaves none
        std::fs::write(&path, "amends \"orbital:/treefile.pkl\"\n").unwrap();
        let nothing = Treefile::load(&path).unwrap();
        let mut orbital = open().with_treefile(&nothing).unwrap();
        assert!(listed(&orbital).is_empty());
        assert_eq!(orbital.tree().config().history, 5);
        let proposal = orbital.propose_treefile(&nothing).unwrap();
        assert_eq!(
            written(proposal.operations()),
            ["-tool@1.0.0", "-app@1.0.0", "-lib@1.0.0"]
        );
        orbital.apply(&proposal).unwrap().transaction.unwrap();
        assert!(orbital.installed().unwrap().is_empty());
    }

    /// What was said of what was done, each event as a line.
    struct Heard(std::rc::Rc<RefCell<Vec<String>>>);

    impl Progress for Heard {
        fn event(&mut self, event: &Event<'_>) {
            let short = |id: &Id| {
                let version = id.version().to_string();
                format!(
                    "{}@{}",
                    id.name().name,
                    version.replace(&format!("_{BUILT}"), "")
                )
            };
            let line = match event {
                Event::Refreshing { repository } => format!("refreshing {repository}"),
                Event::Refreshed(refreshed) => format!(
                    "refreshed {} {}",
                    refreshed.repository,
                    match &refreshed.platforms {
                        Ok(_) => "ok",
                        Err(error) => error.code(),
                    }
                ),
                Event::Cached { id } => format!("cached {}", short(id)),
                Event::Fetching { id, fetched, size } => {
                    let how = match *fetched {
                        0 => "none",
                        all if all == *size => "all",
                        _ => "some",
                    };
                    format!("fetching {} {how}", short(id))
                }
                Event::Verified { id } => format!("verified {}", short(id)),
                Event::Doing {
                    operation,
                    place,
                    of,
                } => format!(
                    "doing {} {place}/{of}",
                    written(std::slice::from_ref(operation))[0]
                ),
                Event::Done {
                    operation,
                    place,
                    of,
                } => format!(
                    "done {} {place}/{of}",
                    written(std::slice::from_ref(operation))[0]
                ),
                _ => "something else".to_string(),
            };
            self.0.borrow_mut().push(line);
        }
    }

    #[test]
    fn what_is_done_to_a_tree_is_said_as_it_is_done() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("tree");
        let heard = std::rc::Rc::new(RefCell::new(Vec::new()));
        let mut orbital = Orbital::at(root)
            .remote(publisher_only())
            .clock(now)
            .progress(Heard(heard.clone()))
            .with_treefile(&treefile(dir.path(), &["app"], ""))
            .unwrap();
        let take = || std::mem::take(&mut *heard.borrow_mut());
        assert!(take().is_empty());

        // a refresh, the packages fetched, and the transaction
        orbital
            .apply_treefile(&treefile(dir.path(), &["app"], ""))
            .unwrap()
            .transaction
            .unwrap();
        assert_eq!(
            take(),
            [
                "refreshing a.example/main",
                "refreshed a.example/main ok",
                "fetching lib@1.0.0 none",
                "fetching lib@1.0.0 all",
                "verified lib@1.0.0",
                "fetching app@1.0.0 none",
                "fetching app@1.0.0 all",
                "verified app@1.0.0",
                "doing +lib@1.0.0 1/2",
                "done +lib@1.0.0 1/2",
                "doing +app@1.0.0! 2/2",
                "done +app@1.0.0! 2/2",
            ]
        );

        // what is removed, and then what is in the cache already
        orbital
            .remove(&[named("lib")], Dependents::Remove)
            .unwrap()
            .transaction
            .unwrap();
        assert_eq!(
            take(),
            [
                "doing -app@1.0.0! 1/2",
                "done -app@1.0.0! 1/2",
                "doing -lib@1.0.0 2/2",
                "done -lib@1.0.0 2/2",
            ]
        );
        orbital
            .install(&[package("lib")])
            .unwrap()
            .transaction
            .unwrap();
        assert_eq!(
            take(),
            [
                "cached lib@1.0.0",
                "doing +lib@1.0.0! 1/1",
                "done +lib@1.0.0! 1/1"
            ]
        );
        // a repository that cannot be refreshed is said too
        let mut entry = entry("b.example");
        entry.priority = 1;
        orbital.add_repository(&entry).unwrap();
        orbital.refresh().unwrap();
        assert_eq!(
            take(),
            [
                "refreshing a.example/main",
                "refreshed a.example/main ok",
                "refreshing b.example/main",
                "refreshed b.example/main trust-lookup",
            ]
        );
    }

    #[test]
    fn a_package_that_is_given_as_a_file_is_installed_with_what_it_needs() {
        let dir = tempfile::tempdir().unwrap();
        let files = dir.path().join("files");
        std::fs::create_dir(&files).unwrap();
        let mut outside = publisher_only();
        // a publisher with no repository in the tree's trust list
        outside.publisher("c.example");
        let ours = &outside.keys["a.example"];
        let theirs = &outside.keys["c.example"];
        let extra = build_needing(
            &files,
            "a.example",
            "extra@1.0.0",
            "all-all",
            ours,
            &["lib"],
        );
        let other = build(&files, "c.example", "other@1.0.0", "linux-arm64", theirs);
        let mac = build(&files, "a.example", "mac@1.0.0", "darwin-arm64", ours);
        // one that says it is a.example's, and that a.example did not sign
        let forged = build(&files, "a.example", "forged@1.0.0", "all-all", theirs);
        let url = "https://dl.example/builds/other.opkg";
        outside.at.insert(url.to_string(), other.clone());

        let mut orbital = Orbital::at(dir.path().join("tree"))
            .remote(outside)
            .initial_repositories(vec![entry("a.example")])
            .clock(now)
            .init(&TreeConfig::new(platform("linux-arm64")).unwrap())
            .unwrap();
        orbital.refresh().unwrap();

        // what is a file, what is at a URL, and what is a name
        let target = |text: &str| text.parse::<InstallTarget>().unwrap();
        assert_eq!(
            target("./extra.opkg"),
            InstallTarget::File("./extra.opkg".into())
        );
        assert_eq!(target(url), InstallTarget::Url(url.to_string()));
        assert_eq!(
            target("file:///tmp/x"),
            InstallTarget::File("/tmp/x".into())
        );
        assert_eq!(
            target("a.example/extra@1.0.0"),
            package("a.example/extra@1.0.0")
        );
        assert_eq!(
            "file://elsewhere/x"
                .parse::<InstallTarget>()
                .unwrap_err()
                .code(),
            "invalid-request"
        );
        assert!(is_file("./extra.opkg") && is_file(url) && !is_file("extra@1.0.0"));

        // a file is installed with a package that is asked for by name, in
        // one: it joins what there is, and what it needs comes from the
        // repository
        let targets = [InstallTarget::File(extra.clone()), package("tool")];
        let proposal = orbital.propose_install(&targets).unwrap();
        assert_eq!(
            written(proposal.operations()),
            ["+lib@1.0.0", "+extra@1.0.0!", "+tool@1.0.0!"]
        );
        // what was given is not fetched
        let fetched: Vec<_> = proposal
            .fetch()
            .iter()
            .map(|f| f.id.name().name.to_string())
            .collect();
        assert_eq!(fetched, ["lib", "tool"]);
        orbital.apply(&proposal).unwrap().transaction.unwrap();
        assert_eq!(
            read(orbital.tree(), "bin/extra").as_deref(),
            Some("extra 1.0.0")
        );
        // it is kept in the cache as any package is, so it can be put back
        let removed = orbital
            .remove(&[named("extra")], Dependents::Keep)
            .unwrap()
            .transaction
            .unwrap();
        std::fs::remove_file(&extra).unwrap();
        let back = orbital.propose_reversal(&removed).unwrap();
        assert!(back.fetch().is_empty());
        orbital.apply(&back).unwrap().transaction.unwrap();
        assert!(read(orbital.tree(), "bin/extra").is_some());

        // one at a URL, of a publisher that has no repository in the trust
        // list: it is fetched, and verified against that publisher's trust
        orbital
            .install(&[target(url)])
            .unwrap()
            .transaction
            .unwrap();
        assert_eq!(
            read(orbital.tree(), "bin/other").as_deref(),
            Some("other 1.0.0")
        );

        // what does not run on what the tree is for is refused, given as a
        // file URL
        let given = target(&format!("file://{}", mac.display()));
        assert_eq!(given, InstallTarget::File(mac.clone()));
        assert_eq!(
            orbital.install(&[given]).unwrap_err().code(),
            "invalid-platform"
        );

        // what its publisher did not sign is not installed, and the file is
        // left as it is
        let error = orbital
            .install(&[InstallTarget::File(forged.clone())])
            .unwrap_err();
        assert_eq!(error.code(), "no-valid-signature");
        assert!(forged.is_file());
        assert_eq!(read(orbital.tree(), "bin/forged"), None);

        // what is not there, and what is not a package
        let mut codes = Vec::new();
        for target in [
            InstallTarget::File("missing.opkg".into()),
            InstallTarget::Url("https://dl.example/none.opkg".to_string()),
        ] {
            codes.push(orbital.propose_install(&[target]).unwrap_err().code());
        }
        assert_eq!(codes, ["io", "no-such-package"]);
        let junk = files.join("junk.opkg");
        std::fs::write(&junk, "not a package").unwrap();
        assert_eq!(
            orbital
                .propose_install(&[InstallTarget::File(junk)])
                .unwrap_err()
                .code(),
            "invalid-archive"
        );
    }

    /// What a repository lists, each package as `name@version platform
    /// channels`.
    fn listing(listed: &[orbital::engine::Listed]) -> Vec<String> {
        listed
            .iter()
            .map(|one| {
                let version = one.entry.header().version.to_string();
                let channels: Vec<String> =
                    one.entry.channels.iter().map(ToString::to_string).collect();
                format!(
                    "{}@{} {} {}",
                    one.entry.header().name,
                    version.replace(&format!("_{BUILT}"), ""),
                    one.platform,
                    channels.join(",")
                )
            })
            .collect()
    }

    #[test]
    fn a_repository_of_the_trust_list_is_read_and_changed_by_its_name() {
        let dir = tempfile::tempdir().unwrap();
        let mut outside = publisher_only();
        outside.publisher("b.example");
        outside.publish("a.example", "mac@1.0.0", "darwin-arm64");
        let ours = &outside.keys["a.example"];
        let new = build(dir.path(), "a.example", "new@2.0.0", "linux-arm64", ours);
        // a repository that the trust list has, and that is not made yet
        outside
            .stores
            .insert("a.example/next".to_string(), MemoryStore::new());

        let mut next = entry("a.example");
        next.address = "https://r.example/a.example/next".parse().unwrap();
        next.priority = 1;
        let mut orbital = Orbital::at(dir.path().join("tree"))
            .remote(outside)
            .initial_repositories(vec![entry("a.example"), entry("b.example"), next])
            .clock(now)
            .init(&TreeConfig::new(platform("linux-arm64")).unwrap())
            .unwrap();
        orbital.refresh().unwrap();

        // a repository is named by its publisher and its name, and not by
        // its name alone
        let named = |text: &str| text.parse::<RepositoryName>();
        assert_eq!(named("main").unwrap_err().code(), "invalid-repository");
        assert_eq!(
            named("Not A Name").unwrap_err().code(),
            "invalid-repository"
        );
        let main = named("a.example/main").unwrap();
        assert_eq!(main.to_string(), "a.example/main");
        let absent = named("c.example/main").unwrap();
        assert_eq!(
            orbital.repository(&absent).err().unwrap().code(),
            "no-such-repository"
        );

        // had once, it is read and changed
        let repository = orbital.repository(&main).unwrap();
        assert_eq!(repository.name(), main);
        assert_eq!(repository.entry().priority, 0);

        // what the tree takes from it, and everything it has
        assert_eq!(
            listing(&repository.contents(View::Subscribed).unwrap()),
            [
                "app@1.0.0 linux-arm64 stable",
                "lib@1.0.0 linux-arm64 stable",
                "tool@1.0.0 all-all stable"
            ]
        );
        let all = || listing(&repository.contents(View::All).unwrap());
        assert_eq!(
            all(),
            [
                "tool@1.0.0 all-all stable",
                "mac@1.0.0 darwin-arm64 stable",
                "app@1.0.0 linux-arm64 stable",
                "lib@1.0.0 linux-arm64 stable",
            ]
        );

        // published to, with a channel added and taken away, and yanked
        let dev: Channel = "dev".parse().unwrap();
        let published = repository
            .publish(std::slice::from_ref(&new), std::slice::from_ref(&dev))
            .unwrap();
        assert_eq!(published[0].added.len(), 1);
        let id = published[0].added[0].clone();
        assert!(all().contains(&"new@2.0.0 linux-arm64 dev".to_string()));
        repository.add_to_channel(&id, &stable()).unwrap();
        assert!(all().contains(&"new@2.0.0 linux-arm64 dev,stable".to_string()));
        repository.remove_from_channel(&id, &dev).unwrap();
        assert!(all().contains(&"new@2.0.0 linux-arm64 stable".to_string()));
        // what there is to keep it in order with
        assert!(
            repository
                .check(platform("linux-arm64"))
                .unwrap()
                .missing
                .is_empty()
        );
        assert!(repository.prune().unwrap().iter().all(|one| !one.changed));
        assert!(repository.repair().unwrap().iter().all(|one| !one.changed));
        // what changes it is done to the platforms that are said, and one
        // that does not have the package has nothing to yank
        let elsewhere = orbital
            .repository(&main)
            .unwrap()
            .on(&[platform("linux-x8664")]);
        assert_eq!(elsewhere.yank(&id).unwrap_err().code(), "no-such-package");
        let here = orbital
            .repository(&main)
            .unwrap()
            .on(&[platform("linux-arm64")]);
        assert_eq!(here.yank(&id).unwrap().len(), 1);
        assert_eq!(all().len(), 4);
        // the trust the tree has of the publisher is read through it
        let publisher: Domain = "a.example".parse().unwrap();
        assert!(orbital.snapshot(&publisher).unwrap().is_some());

        // one that is not made yet is made where its entry says, published
        // to, and emptied
        let next = orbital
            .repository(&named("a.example/next").unwrap())
            .unwrap();
        assert!(next.contents(View::Subscribed).unwrap().is_empty());
        assert_eq!(
            next.publish(std::slice::from_ref(&new), &[stable()])
                .unwrap_err()
                .code(),
            "no-such-repository"
        );
        next.init().unwrap();
        assert_eq!(next.init().unwrap_err().code(), "repository-exists");
        next.publish(&[new], &[stable()]).unwrap();
        assert_eq!(
            listing(&next.contents(View::All).unwrap()),
            ["new@2.0.0 linux-arm64 stable"]
        );
        next.reset().unwrap();
        assert!(next.contents(View::All).unwrap().is_empty());
    }

    #[test]
    fn a_package_is_fetched_without_being_installed_and_an_archive_checked() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("tree");
        let mut outside = publisher_only();
        outside.publisher("c.example");
        outside.publish("a.example", "app@2.0.0", "linux-arm64");
        outside.publish("a.example", "mac@1.0.0", "darwin-arm64");
        let theirs = &outside.keys["c.example"];
        let forged = build(dir.path(), "a.example", "forged@1.0.0", "all-all", theirs);
        let outside = std::rc::Rc::new(outside);
        let open = || {
            let remote = Box::new(Shared(outside.clone()));
            Orbital::at(root.clone()).remote(remote).clock(now)
        };
        drop(
            open()
                .initial_repositories(vec![entry("a.example")])
                .init(&TreeConfig::new(platform("linux-arm64")).unwrap())
                .unwrap(),
        );

        // on a tree that was opened to read, and never refreshed
        let orbital = open().open().unwrap();
        let to = dir.path().join("fetched");
        let names = |paths: &[PathBuf]| -> Vec<String> {
            paths
                .iter()
                .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
                .collect()
        };
        // the newest, and a version that is asked for
        let got = orbital
            .fetch(
                &[request("a.example/app"), request("a.example/app@1.0.0")],
                None,
                &to,
            )
            .unwrap();
        assert_eq!(
            names(&got),
            [
                format!("app@2.0.0_{BUILT}-linux-arm64.opkg"),
                format!("app@1.0.0_{BUILT}-linux-arm64.opkg")
            ]
        );
        assert!(got.iter().all(|path| path.is_file()));
        // nothing was installed, and nothing of the tree was changed
        assert!(orbital.installed().unwrap().is_empty());
        assert!(orbital.available().unwrap().is_empty());

        // for a platform the tree is not for
        let got = orbital
            .fetch(
                &[request("a.example/mac")],
                Some(platform("darwin-arm64")),
                &to,
            )
            .unwrap();
        assert_eq!(
            names(&got),
            [format!("mac@1.0.0_{BUILT}-darwin-arm64.opkg")]
        );
        assert_eq!(
            orbital
                .fetch(&[request("a.example/mac")], None, &to)
                .unwrap_err()
                .code(),
            "no-such-package"
        );

        // an archive that is in no tree is checked against its publisher
        assert_eq!(
            orbital.verify_archive(&got[0]).unwrap().name().to_string(),
            "a.example/mac"
        );
        assert_eq!(
            orbital.verify_archive(&forged).unwrap_err().code(),
            "no-valid-signature"
        );
        assert_eq!(
            orbital
                .verify_archive(&dir.path().join("none.opkg"))
                .unwrap_err()
                .code(),
            "io"
        );
    }

    #[test]
    fn a_tree_is_destroyed_and_one_is_made_over_another() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("tree");
        let outside = std::rc::Rc::new(publisher_only());
        let open = || {
            let remote = Box::new(Shared(outside.clone()));
            Orbital::at(root.clone()).remote(remote).clock(now)
        };
        // a tree that is made begins with the repository of a.example
        let making = || open().initial_repositories(vec![entry("a.example")]);
        let config = TreeConfig::new(platform("linux-arm64")).unwrap();
        let mut orbital = making().init(&config).unwrap();
        orbital.refresh().unwrap();
        orbital
            .install(&[package("app")])
            .unwrap()
            .transaction
            .unwrap();
        // something in the tree that no package put there
        std::fs::write(root.join("bin/mine"), "mine").unwrap();
        drop(orbital);

        // a tree is not made over another unless that is asked for
        assert_eq!(making().init(&config).unwrap_err().code(), "tree-exists");
        let mut orbital = making().force().init(&config).unwrap();
        assert!(orbital.installed().unwrap().is_empty());
        assert_eq!(read(orbital.tree(), "bin/app"), None);
        assert_eq!(read(orbital.tree(), "bin/mine").as_deref(), Some("mine"));

        // destroyed: what packages put there goes, and what did not stays
        orbital.refresh().unwrap();
        orbital
            .install(&[package("tool")])
            .unwrap()
            .transaction
            .unwrap();
        orbital.destroy().unwrap();
        assert!(!open().ready());
        assert!(!root.join(".ops").exists());
        assert!(!root.join("bin/tool").exists());
        assert!(root.join("bin/mine").is_file());

        // a tree that has nothing else in it goes with its directory
        let other = dir.path().join("other");
        let empty = Orbital::at(other.clone())
            .remote(publisher_only())
            .init(&config)
            .unwrap();
        empty.destroy().unwrap();
        assert!(!other.exists());

        // with everything in it, when that is asked for: what no package
        // put there goes too
        let orbital = making().init(&config).unwrap();
        assert!(root.join("bin/mine").is_file());
        orbital.purge().unwrap();
        assert!(!root.exists());

        // a tree that the registry has is forgotten there when it is
        // destroyed
        let kept = dir.path().join("registry");
        let name: orbital::Name = "mine".parse().unwrap();
        let other: orbital::Name = "other".parse().unwrap();
        let second = dir.path().join("second");
        drop(
            Orbital::at(second.clone())
                .remote(publisher_only())
                .init(&config)
                .unwrap(),
        );
        let listed = |kept: &Path| -> (usize, Option<String>) {
            let registry = orbital::tree::Registry::open(kept).unwrap().unwrap();
            let current = registry.current().unwrap();
            (
                registry.list().unwrap().len(),
                current.map(|tree| tree.name.to_string()),
            )
        };
        let mut registry = orbital::tree::Registry::open_or_create(&kept).unwrap();

        // the current tree that is the only one is not destroyed, and
        // nothing of it is deleted
        let orbital = making().registry(&kept).init(&config).unwrap();
        registry.add(&name, &root).unwrap();
        registry.switch(&name).unwrap();
        let current = Orbital::current().remote(publisher_only()).registry(&kept);
        assert_eq!(
            current.root().unwrap(),
            std::fs::canonicalize(&root).unwrap()
        );
        assert_eq!(orbital.destroy().unwrap_err().code(), "invalid-request");
        assert!(open().ready());
        assert_eq!(listed(&kept), (1, Some("mine".to_string())));

        // with another, it is destroyed and forgotten, and the first of the
        // rest is the current tree
        registry.add(&other, &second).unwrap();
        for whole in [false, true] {
            let orbital = open().registry(&kept).writable().open().unwrap();
            match whole {
                true => orbital.purge().unwrap(),
                false => orbital.destroy().unwrap(),
            }
            assert!(!open().ready());
            assert_eq!(listed(&kept), (1, Some("other".to_string())));
            // and one that is not the current tree is destroyed as it is
            drop(making().init(&config).unwrap());
            registry.add(&name, &root).unwrap();
            let orbital = open().registry(&kept).writable().open().unwrap();
            orbital.destroy().unwrap();
            assert_eq!(listed(&kept), (1, Some("other".to_string())));
            drop(making().init(&config).unwrap());
            registry.add(&name, &root).unwrap();
            registry.switch(&name).unwrap();
        }
        drop(registry);
        open().writable().open().unwrap().purge().unwrap();

        // one that was opened to read is not destroyed
        drop(making().init(&config).unwrap());
        assert_eq!(
            open().open().unwrap().purge().unwrap_err().code(),
            "read-only"
        );
        assert_eq!(
            open().open().unwrap().destroy().unwrap_err().code(),
            "read-only"
        );
    }

    #[test]
    fn a_tree_that_may_not_be_destroyed_is_not_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        let (root, second) = (dir.path().join("tree"), dir.path().join("second"));
        let kept = dir.path().join("registry");
        let config = TreeConfig::new(platform("linux-arm64")).unwrap();
        let open = |root: &Path| {
            Orbital::at(root.to_path_buf())
                .remote(publisher_only())
                .registry(&kept)
        };
        drop(open(&root).init(&config).unwrap());
        drop(open(&second).init(&config).unwrap());
        let (mine, other): (orbital::Name, orbital::Name) =
            ("mine".parse().unwrap(), "other".parse().unwrap());
        let mut registry = orbital::tree::Registry::open_or_create(&kept).unwrap();
        registry.add(&mine, &root).unwrap();
        registry.add(&other, &second).unwrap();
        registry.switch(&other).unwrap();
        let stands = |registry: &orbital::tree::Registry| {
            let current = registry
                .current()
                .unwrap()
                .map(|tree| tree.name.to_string());
            (registry.list().unwrap().len(), current)
        };

        // opened to read, neither the one that is current nor the one that
        // is not is destroyed, and the registry is as it was
        for which in [&root, &second] {
            for whole in [false, true] {
                let reader = open(which).open().unwrap();
                let refused = match whole {
                    true => reader.purge(),
                    false => reader.destroy(),
                };
                assert_eq!(refused.unwrap_err().code(), "read-only");
                assert!(open(which).ready());
                assert_eq!(stands(&registry), (2, Some("other".to_string())));
            }
        }
    }

    #[test]
    fn the_repositories_a_tree_begins_with_are_not_given_to_one_that_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("tree");
        let mut outside = publisher_only();
        outside.publisher("b.example");
        let outside = std::rc::Rc::new(outside);
        let open = || {
            let remote = Box::new(Shared(outside.clone()));
            Orbital::at(root.clone()).remote(remote).clock(now)
        };
        let config = TreeConfig::new(platform("linux-arm64")).unwrap();
        let mut orbital = open()
            .initial_repositories(vec![entry("a.example")])
            .init(&config)
            .unwrap();
        orbital.refresh().unwrap();
        // the user adds one
        orbital.add_repository(&entry("b.example")).unwrap();
        let snapshot = |orbital: &orbital::engine::Orbital| {
            let publisher: Domain = "a.example".parse().unwrap();
            orbital.tree().snapshot(&publisher, NOW).unwrap().is_some()
        };
        assert!(snapshot(&orbital));
        drop(orbital);

        // a tree that is there does not begin: what one begins with is
        // refused, opened to read or to be changed, and is not taken for
        // its trust list
        let refused = open().initial_repositories(vec![entry("c.example")]).open();
        assert_eq!(refused.unwrap_err().code(), "invalid-request");
        let refused = open()
            .writable()
            .initial_repositories(vec![entry("c.example")])
            .open();
        let error = refused.unwrap_err();
        assert_eq!(error.code(), "invalid-request");
        assert_eq!(
            error.to_string(),
            "the repositories a tree begins with: the tree is already there, and its trust list \
             is not made to be them: give the repositories for this open, or change the trust list"
        );
        // none at all asks nothing
        drop(open().initial_repositories(vec![]).open().unwrap());

        // the list is as it was, opened to read or to be changed, and so
        // is the snapshot of its publisher
        let reader = open().open().unwrap();
        assert_eq!(listed(&reader), ["a.example/main", "b.example/main"]);
        assert!(snapshot(&reader));
        drop(reader);
        let orbital = open().writable().open().unwrap();
        assert_eq!(listed(&orbital), ["a.example/main", "b.example/main"]);
    }

    #[test]
    fn a_treefile_that_a_program_made_is_looked_at_before_it_is_used() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("tree");
        let outside = std::rc::Rc::new(publisher_only());
        let open = || {
            let remote = Box::new(Shared(outside.clone()));
            Orbital::at(root.clone()).remote(remote).clock(now)
        };
        let good = treefile(dir.path(), &["app"], "");
        let mut orbital = open().with_treefile(&good).unwrap();
        orbital.apply_treefile(&good).unwrap().transaction.unwrap();
        assert_eq!(installed(orbital.tree()), ["app@1.0.0!", "lib@1.0.0"]);

        // one that lists a package without its publisher: it is not left
        // out, which would remove what is installed
        let mut made = good.clone();
        made.packages = vec![request("app")];
        assert_eq!(made.validate().unwrap_err().code(), "invalid-treefile");
        assert_eq!(made.requirements().unwrap_err().code(), "invalid-treefile");
        assert_eq!(
            orbital.propose_treefile(&made).unwrap_err().code(),
            "invalid-treefile"
        );
        assert_eq!(
            orbital.apply_treefile(&made).unwrap_err().code(),
            "invalid-treefile"
        );
        drop(orbital);
        assert_eq!(
            open().with_treefile(&made).unwrap_err().code(),
            "invalid-treefile"
        );

        // one that tells the tree what a Treefile may not: a namespace of
        // the tree's own, one that is none, a name that is none, and a
        // name twice
        let told = |namespace: &str, names: &[&str]| {
            let mut made = good.clone();
            let settings = names
                .iter()
                .map(|name| orbital::tree::Setting {
                    name: name.to_string(),
                    kind: "String".to_string(),
                    value: "x".to_string(),
                })
                .collect();
            made.config.insert(namespace.to_string(), settings);
            made
        };
        assert!(
            told("app", &["port", "log-level", "a.b"])
                .validate()
                .is_ok()
        );
        for made in [
            told("tree", &["history"]),
            told("properties", &["channel"]),
            told("sys", &["cores"]),
            told("a.b", &["c"]),
            told("", &["c"]),
            told("app", &["a name"]),
            told("app", &[""]),
            told("app", &["port", "port"]),
        ] {
            assert_eq!(made.validate().unwrap_err().code(), "invalid-treefile");
            assert_eq!(
                open().with_treefile(&made).unwrap_err().code(),
                "invalid-treefile"
            );
        }

        // and one whose repositories are not ones: the tree's are as they
        // were
        let mut made = good.clone();
        made.repositories[0].channels.clear();
        assert_eq!(
            open().with_treefile(&made).unwrap_err().code(),
            "invalid-channel"
        );
        let mut made = good.clone();
        made.repositories.push(made.repositories[0].clone());
        assert_eq!(
            open().with_treefile(&made).unwrap_err().code(),
            "invalid-treefile"
        );
        let reader = open().open().unwrap();
        assert_eq!(listed(&reader), ["a.example/main"]);
        assert_eq!(installed(reader.tree()), ["app@1.0.0!", "lib@1.0.0"]);
    }

    #[test]
    fn two_packages_are_not_fetched_to_one_file() {
        let dir = tempfile::tempdir().unwrap();
        let mut outside = publisher_only();
        outside.publisher("b.example");
        outside.publish("b.example", "tool@1.0.0", "all-all");
        let orbital = Orbital::at(dir.path().join("tree"))
            .remote(outside)
            .initial_repositories(vec![entry("a.example"), entry("b.example")])
            .clock(now)
            .init(&TreeConfig::new(platform("linux-arm64")).unwrap())
            .unwrap();

        // a tool of each publisher, of one version, built at one time, for
        // one platform: their archives have one name
        let to = dir.path().join("fetched");
        let both = [request("a.example/tool"), request("b.example/tool")];
        let error = orbital.fetch(&both, None, &to).unwrap_err();
        assert_eq!(error.code(), "invalid-request");
        // nothing was written
        assert!(!to.exists());

        // one, and then the other where the first is: it is not written
        // over
        let got = orbital.fetch(&both[..1], None, &to).unwrap();
        let first = std::fs::read(&got[0]).unwrap();
        let error = orbital.fetch(&both[1..], None, &to).unwrap_err();
        assert_eq!(error.code(), "invalid-request");
        assert_eq!(std::fs::read(&got[0]).unwrap(), first);
        // the same again is the same file, and to another directory is well
        assert_eq!(orbital.fetch(&both[..1], None, &to).unwrap(), got);
        let other = dir.path().join("other");
        assert!(orbital.fetch(&both[1..], None, &other).unwrap()[0].is_file());
    }

    #[test]
    fn a_tree_is_opened_and_read_with_nothing_to_reach_outside_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("tree");
        let config = TreeConfig::new(platform("linux-arm64")).unwrap();
        // made and changed with what reaches outside it given
        let mut orbital = Orbital::at(&root)
            .remote(publisher_only())
            .initial_repositories(vec![entry("a.example")])
            .clock(now)
            .init(&config)
            .unwrap();
        orbital.refresh().unwrap();
        orbital
            .install(&[package("app")])
            .unwrap()
            .transaction
            .unwrap();
        drop(orbital);

        // and then opened with none: what only reads the tree needs none
        let orbital = Orbital::at(&root).open().unwrap();
        assert_eq!(orbital.path(), root);
        assert_eq!(orbital.installed().unwrap().len(), 2);
        assert_eq!(orbital.available().unwrap().len(), 3);
        assert_eq!(listed(&orbital), ["a.example/main"]);
        assert_eq!(orbital.transactions().unwrap().len(), 1);
        assert!(orbital.status(&named("lib")).unwrap().installed.is_some());
        let main: RepositoryName = "a.example/main".parse().unwrap();
        let repository = orbital.repository(&main).unwrap();
        assert_eq!(repository.contents(View::Subscribed).unwrap().len(), 3);
        // and where this was built without what reaches outside, what has
        // to reach outside says so
        #[cfg(not(feature = "dns"))]
        assert_eq!(
            repository
                .check(platform("linux-arm64"))
                .unwrap_err()
                .code(),
            "invalid-request"
        );
    }

    #[test]
    fn a_proposal_says_what_would_change_and_applying_it_what_did() {
        let dir = tempfile::tempdir().unwrap();
        let file = treefile(dir.path(), &["app"], "");
        let mut orbital = Orbital::at(dir.path().join("tree"))
            .remote(publisher_only())
            .clock(now)
            .with_treefile(&file)
            .unwrap();
        orbital.refresh().unwrap();

        // packages are installed, and none that stays is recorded anew
        let proposal = orbital.propose_treefile(&file).unwrap();
        assert!(!proposal.is_empty() && !proposal.is_noop());
        assert!(proposal.marks().is_empty());
        let applied = orbital.apply(&proposal).unwrap();
        assert!(applied.transaction.is_some() && applied.marked.is_empty());
        assert!(!applied.is_noop());

        // the same again changes nothing at all
        let again = orbital.propose_treefile(&file).unwrap();
        assert!(again.is_empty() && again.is_noop());
        let applied = orbital.apply(&again).unwrap();
        assert!(applied.is_noop());
        assert_eq!(orbital.transactions().unwrap().len(), 1);

        // a file that lists what was only needed: no package is installed
        // or removed, and yet something would change, which is said
        let both = treefile(dir.path(), &["app", "lib"], "");
        let proposal = orbital.propose_treefile(&both).unwrap();
        assert!(proposal.is_empty() && !proposal.is_noop());
        let marks: Vec<String> = proposal
            .marks()
            .iter()
            .map(|mark| format!("{} {}", mark.name, mark.requested))
            .collect();
        assert_eq!(marks, ["a.example/lib true"]);
        let applied = orbital.apply(&proposal).unwrap();
        assert_eq!(applied.transaction, None);
        assert_eq!(applied.marked, proposal.marks());
        assert!(!applied.is_noop());
        assert_eq!(installed(orbital.tree()), ["app@1.0.0!", "lib@1.0.0!"]);
        assert_eq!(orbital.transactions().unwrap().len(), 1);

        // one that is asked for by name says no such thing
        let named = orbital.propose_install(&[package("tool")]).unwrap();
        assert!(named.marks().is_empty() && !named.is_noop());
        let there = orbital.propose_install(&[package("app")]).unwrap();
        assert!(there.is_noop());
    }

    #[test]
    fn a_refresh_says_whether_it_was_whole() {
        let dir = tempfile::tempdir().unwrap();
        let mut orbital = Orbital::at(dir.path().join("tree"))
            .remote(publisher_only())
            .initial_repositories(vec![entry("a.example")])
            .clock(now)
            .init(&TreeConfig::new(platform("linux-arm64")).unwrap())
            .unwrap();
        let report = orbital.refresh().unwrap();
        assert!(report.is_complete());
        assert_eq!(report.failures().count(), 0);
        assert_eq!(report.unverified().count(), 0);
        assert_eq!(report.repositories().len(), 1);

        // a repository that cannot be refreshed does not stop the other,
        // and the refresh says that it was not whole, and why
        let mut unreachable = entry("b.example");
        unreachable.priority = 1;
        orbital.add_repository(&unreachable).unwrap();
        let report = orbital.refresh().unwrap();
        assert!(!report.is_complete());
        let failures: Vec<String> = report
            .failures()
            .map(|(repository, error)| format!("{repository} {}", error.code()))
            .collect();
        assert_eq!(failures, ["b.example/main trust-lookup"]);
        assert_eq!(report.repositories().len(), 2);
        assert!(report[0].platforms.is_ok());
    }

    /// What looks up trust, counting what it is asked: a program's own, in
    /// the place of the standard one.
    struct Counting(std::rc::Rc<Outside>, std::rc::Rc<std::cell::Cell<usize>>);

    impl TrustLookup for Counting {
        fn trust(
            &self,
            publisher: &Domain,
            held: Option<&DomainTrust>,
        ) -> orbital::Result<DomainTrust> {
            self.1.set(self.1.get() + 1);
            self.0.trust(publisher, held)
        }

        fn chain(&self, publisher: &Domain, signer: &KeyId) -> orbital::Result<DomainTrust> {
            self.1.set(self.1.get() + 1);
            self.0.chain(publisher, signer)
        }
    }

    #[test]
    fn what_reaches_outside_is_put_together_from_parts() {
        let dir = tempfile::tempdir().unwrap();
        let outside = std::rc::Rc::new(publisher_only());
        let asked = std::rc::Rc::new(std::cell::Cell::new(0));
        // a program's own lookup of trust, with the stores and the fetching
        // that there were
        let remote = Provided {
            trust: Counting(outside.clone(), asked.clone()),
            backends: Shared(outside.clone()),
            fetcher: Shared(outside.clone()),
        };
        let mut orbital = Orbital::at(dir.path().join("tree"))
            .remote(remote)
            .initial_repositories(vec![entry("a.example")])
            .clock(now)
            .init(&TreeConfig::new(platform("linux-arm64")).unwrap())
            .unwrap();
        assert!(orbital.refresh().unwrap().is_complete());
        orbital.install(&[package("app")]).unwrap();
        assert_eq!(installed(orbital.tree()), ["app@1.0.0!", "lib@1.0.0"]);
        // the trust was looked up through the program's own
        assert!(asked.get() > 0);
        // and the repositories were reached through the others
        assert!(!outside.reached.borrow().is_empty());
    }

    /// A repository that is in no store: what is asked of it is asked as
    /// operations, as it would be of a server, and written down here.
    struct Served(
        std::rc::Rc<Outside>,
        std::rc::Rc<std::cell::RefCell<Vec<String>>>,
    );

    impl Backends for Served {
        fn source(&self, entry: &TrustEntry) -> orbital::Result<Box<dyn Source + '_>> {
            self.0.source(entry)
        }

        fn store(&self, entry: &TrustEntry) -> orbital::Result<Box<dyn Store + '_>> {
            Err(orbital::Error::InvalidRepository(format!(
                "{} is in no store",
                entry.repository()
            )))
        }

        fn operations(
            &self,
            entry: &TrustEntry,
        ) -> orbital::Result<Box<dyn orbital::repository::Operations + '_>> {
            Ok(Box::new(Asked(entry.repository(), self.1.clone())))
        }
    }

    struct Asked(RepositoryName, std::rc::Rc<std::cell::RefCell<Vec<String>>>);

    impl Asked {
        fn note<T: Default>(&self, what: String) -> orbital::Result<T> {
            self.1.borrow_mut().push(format!("{} {what}", self.0));
            Ok(T::default())
        }
    }

    impl orbital::repository::Operations for Asked {
        fn init(&self) -> orbital::Result<()> {
            self.note("init".into())
        }

        fn reset(&self) -> orbital::Result<()> {
            self.note("reset".into())
        }

        fn publish(
            &self,
            archives: &[std::path::PathBuf],
            channels: &[Channel],
            prune: u32,
        ) -> orbital::Result<Vec<orbital::repository::Published>> {
            self.note(format!(
                "publish {} to {} keeping {prune}",
                archives.len(),
                channels[0]
            ))
        }

        fn yank(
            &self,
            id: &Id,
            _: Option<&[Platform]>,
        ) -> orbital::Result<Vec<orbital::repository::Changed>> {
            self.note(format!("yank {id}"))
        }

        fn add_to_channel(
            &self,
            id: &Id,
            channel: &Channel,
            _: Option<&[Platform]>,
        ) -> orbital::Result<Vec<orbital::repository::Changed>> {
            self.note(format!("add {id} to {channel}"))
        }

        fn remove_from_channel(
            &self,
            id: &Id,
            channel: &Channel,
            _: Option<&[Platform]>,
        ) -> orbital::Result<Vec<orbital::repository::Changed>> {
            self.note(format!("remove {id} from {channel}"))
        }

        fn prune(
            &self,
            count: u32,
            _: Option<&[Platform]>,
        ) -> orbital::Result<Vec<orbital::repository::Changed>> {
            self.note(format!("prune to {count}"))
        }

        fn check(&self, platform: Platform) -> orbital::Result<orbital::repository::Check> {
            self.1
                .borrow_mut()
                .push(format!("{} check {platform}", self.0));
            Ok(orbital::repository::Check {
                unlisted: Vec::new(),
                missing: Vec::new(),
            })
        }

        fn repair(
            &self,
            _: Option<&[Platform]>,
        ) -> orbital::Result<Vec<orbital::repository::Changed>> {
            self.note("repair".into())
        }

        fn gc(
            &self,
            platform: Platform,
            _: std::time::SystemTime,
        ) -> orbital::Result<Vec<ObjectKey>> {
            self.note(format!("gc {platform}"))
        }
    }

    #[test]
    fn a_repository_that_is_in_no_store_is_changed_by_operations() {
        let dir = tempfile::tempdir().unwrap();
        let outside = std::rc::Rc::new(publisher_only());
        let asked = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let remote = Provided {
            trust: Shared(outside.clone()),
            backends: Served(outside.clone(), asked.clone()),
            fetcher: Shared(outside.clone()),
        };
        let mut orbital = Orbital::at(dir.path().join("tree"))
            .remote(remote)
            .initial_repositories(vec![entry("a.example")])
            .clock(now)
            .init(&TreeConfig::new(platform("linux-arm64")).unwrap())
            .unwrap();
        // it is read as any repository is: from the copies a tree keeps
        assert!(orbital.refresh().unwrap().is_complete());
        orbital.install(&[package("app")]).unwrap();
        assert_eq!(installed(orbital.tree()), ["app@1.0.0!", "lib@1.0.0"]);

        // and changed by what it is asked, with no store reached
        let main: RepositoryName = "a.example/main".parse().unwrap();
        let repository = orbital.repository(&main).unwrap();
        let lib = id("lib@1.0.0");
        let edge: Channel = "edge".parse().unwrap();
        repository.add_to_channel(&lib, &edge).unwrap();
        repository.remove_from_channel(&lib, &edge).unwrap();
        repository.yank(&lib).unwrap();
        repository.repair().unwrap();
        repository.check(platform("linux-arm64")).unwrap();
        assert_eq!(
            *asked.borrow(),
            [
                format!("a.example/main add {lib} to edge"),
                format!("a.example/main remove {lib} from edge"),
                format!("a.example/main yank {lib}"),
                "a.example/main repair".to_string(),
                "a.example/main check linux-arm64".to_string(),
            ]
        );
    }

    #[test]
    fn what_is_kept_in_the_cache_is_read_by_everybody() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let mut orbital = Orbital::at(dir.path().join("tree"))
            .remote(publisher_only())
            .initial_repositories(vec![entry("a.example")])
            .clock(now)
            .init(&TreeConfig::new(platform("linux-arm64")).unwrap())
            .unwrap();
        orbital.refresh().unwrap();
        orbital.install(&[package("app")]).unwrap();

        // the copies of metadata, what says which they are, and the
        // archives: whoever reads the tree reads them, whoever made them
        fn walk(dir: &std::path::Path, seen: &mut usize) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let entry = entry.unwrap();
                let mode = entry.metadata().unwrap().permissions().mode() & 0o777;
                if entry.file_type().unwrap().is_dir() {
                    assert_eq!(mode & 0o755, 0o755, "{}", entry.path().display());
                    walk(&entry.path(), seen);
                } else {
                    assert_eq!(mode, 0o644, "{}", entry.path().display());
                    *seen += 1;
                }
            }
        }
        let mut seen = 0;
        walk(&orbital.tree().cache_dir(), &mut seen);
        assert!(seen >= 4, "{seen} files");
    }

    #[test]
    fn a_tree_that_is_there_is_not_destroyed_for_one_that_cannot_be_made() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("tree");
        let config = TreeConfig::new(platform("linux-arm64")).unwrap();
        drop(Orbital::at(&root).clock(now).init(&config).unwrap());

        // a configuration that was changed to what no tree is for
        let mut every = config;
        every.platform = Platform::ALL;
        let made = Orbital::at(&root).clock(now).force().init(&every);
        assert_eq!(made.err().unwrap().code(), "invalid-platform");
        // what was there is there still
        assert!(orbital::tree::is_tree(&root));
        assert_eq!(
            Tree::init(&root.join("other"), &every).unwrap_err().code(),
            "invalid-platform"
        );
        assert!(!root.join("other").exists());
    }

    #[test]
    fn a_tree_is_not_made_with_repositories_it_cannot_have() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("tree");
        // the same repository twice: nothing is made, and nothing is left
        let made = Orbital::at(&root)
            .remote(publisher_only())
            .initial_repositories(vec![entry("a.example"), entry("a.example")])
            .clock(now)
            .init(&TreeConfig::new(platform("linux-arm64")).unwrap());
        assert_eq!(made.err().unwrap().code(), "invalid-repository");
        assert!(!root.exists());
    }

    #[test]
    fn a_repository_with_nothing_left_in_it_is_listed_as_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut orbital = Orbital::at(dir.path().join("tree"))
            .remote(publisher_only())
            .initial_repositories(vec![entry("a.example")])
            .clock(now)
            .init(&TreeConfig::new(platform("linux-arm64")).unwrap())
            .unwrap();
        orbital.refresh().unwrap();
        let main: RepositoryName = "a.example/main".parse().unwrap();
        let repository = orbital.repository(&main).unwrap();
        let listed = repository.contents(View::All).unwrap();
        assert!(!listed.is_empty());
        // every platform's metadata is left there, with no package in it
        for one in &listed {
            repository.yank(&one.entry.id()).unwrap();
        }
        assert!(repository.contents(View::All).unwrap().is_empty());
    }

    #[test]
    fn the_program_is_run_again_under_sudo_as_it_was_run() {
        let dir = tempfile::tempdir().unwrap();
        // a sudo that is named is the one, if it is there
        let named = dir.path().join("sudo");
        assert_eq!(find_sudo(Some(&named)), None);
        std::fs::write(&named, "").unwrap();
        assert_eq!(find_sudo(Some(&named)), Some(named.clone()));

        let arguments = ["install".into(), "a b".into()];
        let command = sudo_command(&named, Path::new("/opt/pel/bin/ops"), &arguments);
        assert_eq!(command.get_program(), named.as_os_str());
        let given: Vec<String> = command
            .get_args()
            .map(|argument| argument.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            given,
            [
                &format!("{NO_BANNER}=true"),
                "/opt/pel/bin/ops",
                "install",
                "a b"
            ]
        );
        // nothing of the environment is set for it but that
        assert_eq!(command.get_envs().count(), 0);
    }
}

/// What is outside a tree as it really is, with DNS answered from memory in
/// the records opki publishes, and a repository in a directory.
#[cfg(all(feature = "dns", unix))]
mod online {
    use super::*;
    use orbital::{
        engine::{
            Online,
            foundation::{apply, propose},
        },
        opki::dns::{Lookup, TxtAnswer, TxtRrset, desired_records},
        ostore::FsStore,
        solve::Job,
    };
    use std::{future::Future, pin::Pin, sync::Mutex};

    /// A zone: the record sets there are, and the names that were asked.
    struct Zone {
        sets: BTreeMap<String, TxtRrset>,
        asked: Mutex<Vec<String>>,
    }

    impl Lookup for Zone {
        fn txt<'a>(
            &'a self,
            name: &'a str,
        ) -> Pin<Box<dyn Future<Output = orbital::opki::Result<TxtAnswer>> + Send + 'a>> {
            Box::pin(async move {
                self.asked.lock().unwrap().push(name.to_string());
                Ok(match self.sets.get(name) {
                    Some(set) => TxtAnswer::Records {
                        values: set.values.clone(),
                        ttl: set.ttl,
                    },
                    None => TxtAnswer::Absent { ttl: 300 },
                })
            })
        }
    }

    #[test]
    fn a_tree_is_refreshed_and_changed_from_dns_and_a_directory() {
        let dir = tempfile::tempdir().unwrap();
        let publisher: Domain = "a.example".parse().unwrap();
        let (key, trust) = signer("a.example", NOW);
        // the publisher's records, as opki publishes them
        let records = desired_records(&publisher, &trust.certs, 300, 255).unwrap();
        let zone = Zone {
            sets: records
                .into_iter()
                .map(|set| (set.name.clone(), set))
                .collect(),
            asked: Mutex::new(Vec::new()),
        };
        // and its repository, in a directory
        let root = dir.path().join("repos/a.example/main");
        let store = FsStore::new(&root);
        let repository = Repository::new(
            &store,
            RepositoryName::new(publisher.clone(), "main".parse().unwrap()),
        );
        repository.init().unwrap();
        let archive = build(dir.path(), "a.example", "lib@1.0.0", "linux-arm64", &key);
        repository.publish(&[archive], &[stable()], 0).unwrap();

        let config = TreeConfig::new(platform("linux-arm64")).unwrap();
        let mut tree = Tree::init(&dir.path().join("tree"), &config).unwrap();
        let mut state = tree.state().unwrap();
        for address in [
            format!("file://{}", root.display()),
            // a publisher that has nothing in DNS
            format!("file://{}/repos/b.example/main", dir.path().display()),
        ] {
            let entry = TrustEntry::new(address.parse().unwrap(), [stable()].into());
            state.add_repository(&entry).unwrap();
        }
        drop(state);

        let online = Online::with_lookup(zone).unwrap();
        let now = OffsetDateTime::now_utc();
        let refreshed = tree.refresh(&online, now).unwrap();
        assert_eq!(
            said(&refreshed),
            [
                "a.example/main: linux-arm64 changed, linux-all absent, all-all absent",
                "b.example/main: trust-lookup",
            ]
        );
        // the roots by the publisher's name, and then the key that signed
        let snapshot = tree.snapshot(&publisher, now).unwrap().unwrap();
        assert_eq!(snapshot.trust.roots, trust.roots);
        assert_eq!(snapshot.trust.certs.len(), 3);
        assert!(!snapshot.stale);
        assert_eq!(kept(&tree, "a.example", "linux-arm64"), ["lib@1.0.0"]);

        // a second refresh looks nothing up: the snapshot has not run out
        let asked = online_asked(&online);
        tree.refresh(&online, now).unwrap();
        // but for the publisher that has nothing, which is tried again
        let again: Vec<String> = online_asked(&online)[asked.len()..].to_vec();
        assert!(
            again.iter().all(|name| name.contains("b.example")),
            "{again:?}"
        );

        let name = "a.example/lib".parse().unwrap();
        let jobs = [Job::Install(orbital::Requirement::any(
            name,
            orbital::Method::Depends,
        ))];
        let proposal = propose(&tree, &jobs).unwrap();
        apply(&mut tree, &online, &proposal, now)
            .unwrap()
            .transaction
            .unwrap();
        let text = std::fs::read_to_string(tree.root().join("bin/lib")).unwrap();
        assert_eq!(text, "lib 1.0.0");
        // the repository was reached two refreshes and a fetch over, with
        // the one client that was made for it
        assert_eq!(online.clients(), 1);
    }

    fn online_asked(online: &Online<Zone>) -> Vec<String> {
        online.lookup().asked.lock().unwrap().clone()
    }
}

/// What a program that embeds the library asks of a tree: the releases of a
/// package, whose a file is, a version that is named, finding packages by
/// what they are, what a change did, and a tree that is opened with
/// everything given.
#[cfg(all(feature = "engine", unix))]
mod embedding {
    use super::*;
    use orbital::{
        PackageName, Reference, Version,
        engine::{Dependents, InstallTarget, Open, Orbital, PackageChange, Query, Standing, View},
    };

    /// The build times of what is published here, the oldest first.
    const T1: &str = "20261219T093000Z";
    const T2: &str = "20261220T093000Z";

    /// What a package that is published says of itself.
    #[derive(Default)]
    struct Says<'a> {
        summary: &'a str,
        description: &'a str,
        /// Its metadata in the namespace `formae`.
        tags: &'a [(&'a str, &'a str)],
    }

    /// Publish `short`, like `app@1.0.0`, built at `time`, in `channel` of
    /// the repository `main` of `a.example`. It has one file, `bin/<name>`,
    /// that says the name and the version with its build time.
    fn put(outside: &mut Outside, short: &str, time: &str, channel: &str, says: &Says) {
        let (name, version) = short.split_once('@').unwrap();
        let id: Id = format!("a.example/{name}@{version}_{time}")
            .parse()
            .unwrap();
        let mut metadata = Extra::new();
        if !says.tags.is_empty() {
            let tags = says.tags.iter();
            metadata.insert(
                "formae".to_string(),
                tags.map(|(key, value)| (key.to_string(), value.to_string()))
                    .collect(),
            );
        }
        let header = Header {
            name: id.name().name.clone(),
            version: id.version().clone(),
            publisher: id.name().publisher.clone(),
            originator: None,
            license: None,
            arch: "arm64".parse().unwrap(),
            os: "linux".parse().unwrap(),
            summary: says.summary.to_string(),
            description: says.description.to_string(),
            requirements: Vec::new(),
            metadata,
        };
        let mut builder = Builder::new(header);
        let owner = || "root".parse().unwrap();
        builder
            .file(
                format!("bin/{name}").parse().unwrap(),
                owner(),
                owner(),
                "0755".parse().unwrap(),
                Contents::Bytes(format!("{name} {version} {time}").into_bytes()),
            )
            .unwrap();
        let dir = outside
            .dir
            .get_or_insert_with(|| tempfile::tempdir().unwrap());
        let (_, path) = builder.write_into(dir.path()).unwrap();
        let mut signed = Vec::new();
        Archive::open(File::open(&path).unwrap())
            .unwrap()
            .sign(
                &outside.keys["a.example"],
                datetime!(2026-12-21 10:00:00 UTC),
                &mut signed,
            )
            .unwrap();
        std::fs::write(&path, signed).unwrap();
        Repository::new(
            &outside.stores["a.example/main"],
            "a.example/main".parse().unwrap(),
        )
        .publish(&[path], &[channel.parse().unwrap()], 0)
        .unwrap();
    }

    /// A publisher with three builds of `app` in two releases, a plugin, and
    /// a package that is in the channel `beta` alone.
    fn outside() -> Outside {
        let mut outside = Outside::default();
        outside.publisher("a.example");
        let app = Says {
            summary: "The application",
            ..Says::default()
        };
        put(&mut outside, "app@1.0.0", T1, "stable", &app);
        put(&mut outside, "app@1.0.0", T2, "stable", &app);
        put(&mut outside, "app@2.0.0", T1, "stable", &app);
        let plugin = Says {
            summary: "Manages AWS resources",
            description: "A plugin for the application.",
            tags: &[("kind", "plugin"), ("api", "2")],
        };
        put(&mut outside, "aws@1.0.0", T1, "stable", &plugin);
        let other = Says {
            summary: "Manages Azure resources",
            tags: &[("kind", "plugin"), ("api", "1")],
            ..Says::default()
        };
        put(&mut outside, "azure@1.0.0", T1, "stable", &other);
        put(&mut outside, "next@1.0.0", T1, "beta", &Says::default());
        outside
    }

    fn now() -> OffsetDateTime {
        NOW
    }

    fn entry() -> TrustEntry {
        let address = "https://r.example/a.example/main";
        TrustEntry::new(address.parse().unwrap(), [stable()].into())
    }

    fn config() -> TreeConfig {
        TreeConfig::new(platform("linux-arm64")).unwrap()
    }

    /// What is outside, which is the same each time a tree is opened.
    type World = std::rc::Rc<Outside>;

    fn world() -> World {
        std::rc::Rc::new(outside())
    }

    fn open_in(world: &World, root: &Path) -> Open {
        let remote = super::obtaining::Shared(world.clone());
        Orbital::at(root).remote(remote).clock(now)
    }

    /// A tree with the repository of `a.example`, refreshed.
    fn made(root: &Path) -> Orbital {
        made_in(&world(), root)
    }

    fn made_in(world: &World, root: &Path) -> Orbital {
        let mut orbital = open_in(world, root)
            .initial_repositories(vec![entry()])
            .init(&config())
            .unwrap();
        orbital.refresh().unwrap();
        orbital
    }

    fn named(short: &str) -> Reference {
        format!("a.example/{short}").parse().unwrap()
    }

    fn name(short: &str) -> PackageName {
        format!("a.example/{short}").parse().unwrap()
    }

    fn target(short: &str) -> InstallTarget {
        InstallTarget::Package(format!("a.example/{short}").parse().unwrap())
    }

    fn version(text: &str) -> Version {
        text.parse().unwrap()
    }

    /// What is installed, each written `name@version`, with its build time.
    fn installed(orbital: &Orbital) -> Vec<String> {
        let all = orbital.installed().unwrap();
        all.iter()
            .map(|package| format!("{}@{}", package.header().name, package.header().version))
            .collect()
    }

    /// Changes, each written `name from to`, with `-` for none.
    fn said(changes: &[PackageChange]) -> Vec<String> {
        let version = |version: Option<&Version>| match version {
            Some(version) => version.to_string(),
            None => "-".to_string(),
        };
        changes
            .iter()
            .map(|change| {
                format!(
                    "{} {} {}",
                    change.name().name,
                    version(change.from()),
                    version(change.to())
                )
            })
            .collect()
    }

    #[test]
    fn the_releases_of_a_package_are_read_from_a_tree() {
        let dir = tempfile::tempdir().unwrap();
        let mut orbital = made(&dir.path().join("tree"));

        // nothing is installed: two releases, the newest first, and the
        // builds of one release together
        let releases = orbital.releases(&named("app")).unwrap();
        assert_eq!(releases.name(), &name("app"));
        let listed: Vec<(String, usize, Option<Standing>)> = releases
            .iter()
            .map(|release| {
                (
                    release.version().to_string(),
                    release.builds().len(),
                    release.standing(),
                )
            })
            .collect();
        assert_eq!(
            listed,
            [
                ("2.0.0".to_string(), 1, None),
                ("1.0.0".to_string(), 2, None)
            ]
        );
        assert_eq!(releases.as_slice()[1].built_at().to_string(), T2);
        assert!(releases.installed().is_none() && releases.installed_build().is_none());
        assert!(releases.update().is_none() && releases.update_build().is_none());
        // a name without its publisher is resolved, as for how a name stands
        let short = orbital.releases(&"app".parse().unwrap()).unwrap();
        assert_eq!(short, releases);

        // the older build of the older release is installed
        orbital
            .install(&[target(&format!("app@1.0.0_{T1}"))])
            .unwrap();
        let releases = orbital.releases(&named("app")).unwrap();
        let installed = releases.installed().unwrap();
        assert_eq!(installed.version(), &version("1.0.0"));
        assert_eq!(installed.standing(), Some(Standing::Installed));
        assert_eq!(
            releases.installed_build().unwrap().header().version,
            version(&format!("1.0.0_{T1}"))
        );
        assert_eq!(releases.newest().unwrap().version(), &version("2.0.0"));
        assert_eq!(releases.newest().unwrap().standing(), Some(Standing::Newer));
        assert_eq!(releases.update().unwrap().version(), &version("2.0.0"));
        assert_eq!(
            releases.update_build().unwrap().to_string(),
            format!("a.example/app@2.0.0_{T1}")
        );
        // it is what how the name stands says
        assert_eq!(
            orbital.status(&named("app")).unwrap().update.as_ref(),
            releases.update_build()
        );
        // a version that is typed is looked for before it is installed
        assert!(releases.find(&version("2.0.0")).is_some());
        assert!(releases.find(&version("3.0.0")).is_none());
        assert_eq!(
            releases
                .newest_at_least(&version("1.5.0"))
                .unwrap()
                .version(),
            &version("2.0.0")
        );

        // frozen, it has no update
        orbital.freeze(&[named("app")]).unwrap();
        let releases = orbital.releases(&named("app")).unwrap();
        assert!(releases.installed_build().unwrap().frozen);
        assert!(releases.update().is_none());

        // nothing of the name
        let error = orbital.releases(&named("missing")).unwrap_err();
        assert_eq!(error.code(), "no-such-package");
        let error = orbital.releases(&"missing".parse().unwrap()).unwrap_err();
        assert_eq!(error.code(), "no-such-package");
    }

    #[test]
    fn a_file_is_the_package_that_installed_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("tree");
        let mut orbital = made(&root);
        orbital.install(&[target("app"), target("aws")]).unwrap();

        assert_eq!(
            orbital.owner_of(&root.join("bin/app")).unwrap(),
            Some(name("app"))
        );
        assert_eq!(
            orbital.owner_of(&root.join("bin/aws")).unwrap(),
            Some(name("aws"))
        );
        // by a symlink to it, from outside the tree and from inside it
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(root.join("bin/app"), &link).unwrap();
        assert_eq!(orbital.owner_of(&link).unwrap(), Some(name("app")));
        let inside = root.join("bin/alias");
        std::os::unix::fs::symlink("aws", &inside).unwrap();
        assert_eq!(orbital.owner_of(&inside).unwrap(), Some(name("aws")));

        // a directory is no package's, nor is a file no package put there,
        // nor one that is not in the tree
        assert_eq!(orbital.owner_of(&root.join("bin")).unwrap(), None);
        std::fs::write(root.join("bin/stray"), "stray").unwrap();
        assert_eq!(orbital.owner_of(&root.join("bin/stray")).unwrap(), None);
        let elsewhere = dir.path().join("elsewhere");
        std::fs::write(&elsewhere, "elsewhere").unwrap();
        assert_eq!(orbital.owner_of(&elsewhere).unwrap(), None);
        // and what is not there cannot be followed
        let error = orbital.owner_of(&root.join("bin/missing")).unwrap_err();
        assert_eq!(error.code(), "io");

        // the program that runs this test is in no tree
        assert_eq!(orbital.own_package().unwrap(), None);

        // once the package is removed, its file is nobody's
        orbital.remove(&[named("aws")], Dependents::Keep).unwrap();
        assert_eq!(orbital.owner_of(&inside).ok().flatten(), None);
    }

    #[test]
    fn a_version_that_is_named_is_installed_whether_newer_or_older() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("tree");
        let mut orbital = made(&root);
        let read = |name: &str| std::fs::read_to_string(root.join(name)).unwrap();

        // with no version, the best there is
        let proposal = orbital.propose_install(&[target("app")]).unwrap();
        assert_eq!(said(&proposal.changes()), [format!("app - 2.0.0_{T1}")]);
        assert!(proposal.changes()[0].is_install());
        let applied = orbital.apply(&proposal).unwrap();
        assert_eq!(applied.changes(), proposal.changes());
        assert_eq!(installed(&orbital), [format!("app@2.0.0_{T1}")]);

        // an update names no version, and moves nothing to an older one
        let update = orbital.propose_update(&[named("app")]).unwrap();
        assert!(update.is_empty() && update.changes().is_empty());
        let updated = orbital.update(&[]).unwrap();
        assert!(updated.is_noop() && updated.changes().is_empty());
        assert_eq!(installed(&orbital), [format!("app@2.0.0_{T1}")]);

        // an older release that is named takes the place of the newer one:
        // its preferred build, which is the one that was built last
        let proposal = orbital.propose_install(&[target("app@1.0.0")]).unwrap();
        assert_eq!(
            said(&proposal.changes()),
            [format!("app 2.0.0_{T1} 1.0.0_{T2}")]
        );
        let change = &proposal.changes()[0];
        assert!(change.is_change() && !change.is_install() && !change.is_removal());
        // proposing changes nothing
        assert_eq!(installed(&orbital), [format!("app@2.0.0_{T1}")]);
        let applied = orbital.install(&[target("app@1.0.0")]).unwrap();
        assert!(applied.transaction.is_some());
        assert_eq!(applied.changes(), proposal.changes());
        assert_eq!(installed(&orbital), [format!("app@1.0.0_{T2}")]);
        assert_eq!(read("bin/app"), format!("app 1.0.0 {T2}"));
        // it is still asked for
        assert!(orbital.installed().unwrap()[0].requested);

        // an older build of the same release that is named, exactly it
        let exact = format!("app@1.0.0_{T1}");
        let applied = orbital.install(&[target(&exact)]).unwrap();
        assert_eq!(
            said(&applied.changes()),
            [format!("app 1.0.0_{T2} 1.0.0_{T1}")]
        );
        assert!(applied.changes()[0].is_change());
        assert_eq!(installed(&orbital), [exact.as_str()]);
        assert_eq!(read("bin/app"), format!("app 1.0.0 {T1}"));
        // named again, there is nothing to do
        assert!(orbital.install(&[target(&exact)]).unwrap().is_noop());
        // the release it is a build of is installed already, so naming the
        // release is nothing to do either
        assert!(orbital.install(&[target("app@1.0.0")]).unwrap().is_noop());

        // a newer release that is named
        let applied = orbital.install(&[target("app@2.0.0")]).unwrap();
        assert_eq!(
            said(&applied.changes()),
            [format!("app 1.0.0_{T1} 2.0.0_{T1}")]
        );
        assert_eq!(read("bin/app"), format!("app 2.0.0 {T1}"));

        // down again, and this time an update brings it back up
        orbital.install(&[target("app@1.0.0")]).unwrap();
        let applied = orbital.update(&[named("app")]).unwrap();
        assert_eq!(
            said(&applied.changes()),
            [format!("app 1.0.0_{T2} 2.0.0_{T1}")]
        );

        // a frozen package stays as it is, whatever version is named
        orbital.freeze(&[named("app")]).unwrap();
        let error = orbital.install(&[target("app@1.0.0")]).unwrap_err();
        assert_eq!(error.code(), "unsolvable");
        orbital.thaw(&[named("app")]).unwrap();
        // and a version there is not is not installed
        let error = orbital.install(&[target("app@3.0.0")]).unwrap_err();
        assert_eq!(error.code(), "unsolvable");
        assert_eq!(installed(&orbital), [format!("app@2.0.0_{T1}")]);

        // what a removal did, and what reversing it did
        let applied = orbital.remove(&[named("app")], Dependents::Keep).unwrap();
        assert_eq!(said(&applied.changes()), [format!("app 2.0.0_{T1} -")]);
        assert!(applied.changes()[0].is_removal());
        let back = orbital
            .propose_reversal(&applied.transaction.unwrap())
            .unwrap();
        assert_eq!(said(&back.changes()), [format!("app - 2.0.0_{T1}")]);
        assert_eq!(orbital.apply(&back).unwrap().changes(), back.changes());

        // several packages are in the order of their names
        let applied = orbital.install(&[target("azure"), target("aws")]).unwrap();
        assert_eq!(
            said(&applied.changes()),
            [format!("aws - 1.0.0_{T1}"), format!("azure - 1.0.0_{T1}")]
        );
    }

    #[test]
    fn packages_are_found_by_what_they_are() {
        let dir = tempfile::tempdir().unwrap();
        let mut orbital = made(&dir.path().join("tree"));
        let names = |orbital: &Orbital, query: &Query| -> Vec<String> {
            let found = orbital.search(query).unwrap();
            found
                .iter()
                .map(|releases| releases.name().name.to_string())
                .collect()
        };

        // everything, in the order of the names: what is in another channel
        // is not there to find
        assert_eq!(names(&orbital, &Query::new()), ["app", "aws", "azure"]);
        let plugins = Query::new().metadata("formae", "kind", &["plugin"]);
        assert_eq!(names(&orbital, &plugins), ["aws", "azure"]);
        let second = plugins.clone().metadata("formae", "api", &["2", "3"]);
        assert_eq!(names(&orbital, &second), ["aws"]);
        assert_eq!(names(&orbital, &plugins.clone().text("AZURE")), ["azure"]);
        assert_eq!(
            names(&orbital, &Query::new().text("resources")),
            ["aws", "azure"]
        );
        assert_eq!(names(&orbital, &Query::new().text("a plugin for")), ["aws"]);
        assert_eq!(
            names(&orbital, &Query::new().text("a.example/app")),
            ["app"]
        );
        assert!(names(&orbital, &Query::new().text("nothing has this")).is_empty());
        // each is its releases
        let found = orbital.search(&Query::new().text("application")).unwrap();
        assert_eq!(found[0].as_slice().len(), 2);
        assert!(found[0].installed().is_none());

        // nothing is installed yet
        assert!(
            orbital
                .installed_matching(&Query::new())
                .unwrap()
                .is_empty()
        );
        orbital.install(&[target("app"), target("azure")]).unwrap();
        let held = |query: &Query| -> Vec<String> {
            let found = orbital.installed_matching(query).unwrap();
            found
                .iter()
                .map(|package| package.header().name.to_string())
                .collect()
        };
        assert_eq!(held(&Query::new()), ["app", "azure"]);
        assert_eq!(held(&plugins), ["azure"]);
        assert!(held(&second).is_empty());
        assert_eq!(held(&Query::new().text("the APPLICATION")), ["app"]);
        // and what is found says what is installed of it
        let found = orbital.search(&plugins).unwrap();
        assert!(found[0].installed().is_none());
        assert!(found[1].installed().is_some());
    }

    #[test]
    fn every_repository_is_read_in_the_channels_that_are_given() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("tree");
        let world = world();
        let open = |root: &Path| open_in(&world, root);
        drop(made_in(&world, &root));
        let beta: Channel = "beta".parse().unwrap();
        let stored = vec![entry()];
        let listed = |orbital: &Orbital, view: View| -> Vec<String> {
            let repository = orbital.repository(&"a.example/main".parse().unwrap());
            let contents = repository.unwrap().contents(view).unwrap();
            let mut names: Vec<String> = contents
                .iter()
                .map(|listed| listed.entry.header().name.to_string())
                .collect();
            names.dedup();
            names
        };

        // as the trust list has it, what is in `beta` alone is not there
        let orbital = open(&root).open().unwrap();
        let error = orbital.status(&named("next")).unwrap_err();
        assert_eq!(error.code(), "no-such-package");
        assert_eq!(
            orbital.releases(&named("next")).unwrap_err().code(),
            "no-such-package"
        );
        assert_eq!(orbital.search(&Query::new()).unwrap().len(), 3);
        assert_eq!(listed(&orbital, View::Subscribed), ["app", "aws", "azure"]);
        drop(orbital);

        // read in `beta`, it is, and what is in `stable` alone is not:
        // nothing was refreshed for this
        let orbital = open(&root)
            .channels(std::slice::from_ref(&beta))
            .open()
            .unwrap();
        assert!(orbital.status(&named("next")).unwrap().installed.is_none());
        assert_eq!(
            orbital.releases(&named("next")).unwrap().as_slice().len(),
            1
        );
        assert_eq!(
            orbital
                .info(&"next".parse().unwrap())
                .unwrap()
                .name
                .as_str(),
            "next"
        );
        assert_eq!(
            orbital.status(&named("app")).unwrap_err().code(),
            "no-such-package"
        );
        assert_eq!(orbital.available().unwrap().len(), 1);
        let found = orbital.search(&Query::new()).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name(), &name("next"));
        assert_eq!(listed(&orbital, View::Subscribed), ["next"]);
        // everything a repository has is everything, as it was
        assert_eq!(listed(&orbital, View::All), ["app", "aws", "azure", "next"]);
        // the entry is the trust list's own, and so is the trust list
        let repository = orbital.repository(&"a.example/main".parse().unwrap());
        assert_eq!(repository.unwrap().entry(), &stored[0]);
        assert_eq!(orbital.repositories().unwrap(), stored);
        // fetching without installing reads in them too
        let to = dir.path().join("fetched");
        let fetched = orbital.fetch(&["a.example/next".parse().unwrap()], None, &to);
        assert_eq!(fetched.unwrap().len(), 1);
        let error = orbital.fetch(&["a.example/app".parse().unwrap()], None, &to);
        assert_eq!(error.unwrap_err().code(), "no-such-package");
        drop(orbital);

        // in both, and a change takes what is in either
        let both = [stable(), beta.clone()];
        let mut orbital = open(&root).channels(&both).writable().open().unwrap();
        assert_eq!(orbital.search(&Query::new()).unwrap().len(), 4);
        let applied = orbital.install(&[target("next"), target("app")]).unwrap();
        assert_eq!(applied.changes().len(), 2);
        assert_eq!(
            installed(&orbital),
            [format!("app@2.0.0_{T1}"), format!("next@1.0.0_{T1}")]
        );
        // a refresh is as it was, and nothing was written of the channels
        orbital.refresh().unwrap();
        assert_eq!(orbital.repositories().unwrap(), stored);
        drop(orbital);

        // opened without them, the trust list is as it was stored, and what
        // was installed from `beta` stays though nothing has it to install
        let orbital = open(&root).open().unwrap();
        assert_eq!(orbital.repositories().unwrap(), stored);
        let releases = orbital.releases(&named("next")).unwrap();
        assert!(releases.installed().is_some() && releases.update().is_none());
        assert_eq!(listed(&orbital, View::Subscribed), ["app", "aws", "azure"]);
        drop(orbital);

        // no channels at all is refused when the tree is opened, and when
        // one is made
        let error = open(&root).channels(&[]).open().unwrap_err();
        assert_eq!(error.code(), "invalid-channel");
        assert_eq!(
            error.to_string(),
            "invalid channel: no channels were given to read the repositories in: at least one is required"
        );
        let other = dir.path().join("other");
        let error = open(&other).channels(&[]).init(&config()).unwrap_err();
        assert_eq!(error.code(), "invalid-channel");
        assert!(!other.exists());
        // a tree that is made with them has the trust list it was given
        let orbital = open(&other)
            .channels(&[beta])
            .initial_repositories(vec![entry()])
            .init(&config())
            .unwrap();
        assert_eq!(orbital.repositories().unwrap(), stored);
    }

    /// An update does not move a package back, though the installed build
    /// is one that no repository the tree reads has and all there is to
    /// install is older. A version that is named does. See "Which answer is
    /// best" in `Design.md`.
    #[test]
    fn an_update_keeps_what_is_newer_than_all_there_is() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("tree");
        let mut outside = outside();
        put(&mut outside, "next@2.0.0", T1, "beta", &Says::default());
        put(&mut outside, "next@0.9.0", T2, "stable", &Says::default());
        let world: World = std::rc::Rc::new(outside);
        drop(made_in(&world, &root));
        let beta: Channel = "beta".parse().unwrap();

        // installed from `beta`, where it is the best there is
        let mut orbital = open_in(&world, &root)
            .channels(&[beta])
            .writable()
            .open()
            .unwrap();
        orbital.install(&[target("next")]).unwrap();
        assert_eq!(installed(&orbital), [format!("next@2.0.0_{T1}")]);
        // read in `beta`, there is nothing to update to
        assert!(orbital.update(&[]).unwrap().is_noop());
        drop(orbital);

        // read in `stable`, as the trust list has it, no repository has the
        // installed build, and what one has is older: there is no update,
        // and an update of the package, or of everything, changes nothing
        let mut orbital = open_in(&world, &root).writable().open().unwrap();
        let releases = orbital.releases(&named("next")).unwrap();
        assert!(releases.update().is_none());
        assert!(releases.update_build().is_none());
        assert_eq!(
            releases.as_slice()[1].standing(),
            Some(Standing::Older),
            "the older release is listed"
        );
        assert!(orbital.update(&[named("next")]).unwrap().is_noop());
        assert!(orbital.update(&[]).unwrap().is_noop());
        assert_eq!(installed(&orbital), [format!("next@2.0.0_{T1}")]);
        // the older version is installed by naming it
        let applied = orbital.install(&[target("next@0.9.0")]).unwrap();
        assert_eq!(
            said(&applied.changes()),
            [format!("next 2.0.0_{T1} 0.9.0_{T2}")]
        );
    }
}

/// A repository that was added by its short name: where it is is found by
/// its publisher's records each time the tree is opened and reaches it.
mod short_names {
    use super::*;
    use orbital::{
        repository::Address,
        tree::{Event, Progress},
    };
    use std::rc::Rc;

    const ONE: &str = "https://one.example/repos/a.example/main";
    const TWO: &str = "https://two.example/a.example/main";

    fn name(text: &str) -> RepositoryName {
        text.parse().unwrap()
    }

    impl Outside {
        /// A repository at an address, with packages of its publisher.
        fn place(&mut self, uri: &str, packages: &[&str]) {
            let address: Address = uri.parse().unwrap();
            let publisher = address.publisher().to_string();
            if !self.keys.contains_key(&publisher) {
                let (key, trust) = signer(&publisher, NOW);
                self.keys.insert(publisher.clone(), key);
                self.trusts.insert(publisher.clone(), trust);
            }
            let store = MemoryStore::new();
            let repository = Repository::new(&store, address.repository());
            repository.init().unwrap();
            let dir = self.dir.get_or_insert_with(|| tempfile::tempdir().unwrap());
            for short in packages {
                let archive = build(
                    dir.path(),
                    &publisher,
                    short,
                    "linux-arm64",
                    &self.keys[&publisher],
                );
                repository.publish(&[archive], &[stable()], 0).unwrap();
            }
            self.places.insert(uri.to_string(), store);
        }

        /// The records of a publisher: each a name and where it is.
        fn records(&mut self, publisher: &str, records: &[(&str, &str)]) {
            let records = records
                .iter()
                .map(|(name, uri)| (name.to_string(), uri.to_string()))
                .collect();
            self.records.insert(publisher.to_string(), records);
        }
    }

    /// Add repositories to a tree by their short names, as `ops repo add`
    /// does: where each is is found, and is the last place it was found.
    fn add(tree: &Tree, outside: &Outside, names: &[&str]) {
        let mut state = tree.state().unwrap();
        for short in names {
            let address = tree.resolve(outside, &name(short)).unwrap();
            let entry = TrustEntry::named(address, [stable()].into());
            state.add_repository(&entry).unwrap();
        }
    }

    fn empty(dir: &Path) -> Tree {
        tree(dir, Security::Default, &[])
    }

    /// The tree, opened again: another run.
    fn again(tree: Tree) -> Tree {
        let root = tree.root().to_path_buf();
        drop(tree);
        Tree::open(&root, Access::Writable).unwrap()
    }

    fn entry(tree: &Tree, short: &str) -> TrustEntry {
        tree.state()
            .unwrap()
            .repository(&name(short))
            .unwrap()
            .unwrap()
    }

    /// What was said to have moved.
    #[derive(Clone, Default)]
    struct Heard(Rc<RefCell<Vec<String>>>);

    impl Progress for Heard {
        fn event(&mut self, event: &Event<'_>) {
            if let Event::Moved {
                repository,
                from,
                to,
            } = event
            {
                self.0
                    .borrow_mut()
                    .push(format!("{repository} is now at {to}, it was at {from}"));
            }
        }
    }

    fn listed(tree: &Tree, short: &str) -> Vec<String> {
        let path = tree.metadata_path(&name(short), platform("linux-arm64"));
        let metadata = Metadata::open_read_only(&path).unwrap();
        let entries = metadata.entries(&[stable()]).unwrap();
        entries
            .iter()
            .map(|entry| entry.header().name.to_string())
            .collect()
    }

    #[test]
    fn a_repository_is_added_by_its_short_name_and_refreshed() {
        let dir = tempfile::tempdir().unwrap();
        let mut outside = Outside::default();
        outside.place(ONE, &["lib@1.0.0"]);
        outside.records("a.example", &[("other", TWO), ("main", ONE)]);
        let mut tree = empty(dir.path());
        add(&tree, &outside, &["a.example/main"]);
        let added = entry(&tree, "a.example/main");
        assert!(added.shorthand);
        assert_eq!(added.address.uri(), ONE);

        let refreshed = tree.refresh(&outside, NOW).unwrap();
        assert_eq!(
            said(&refreshed),
            ["a.example/main: linux-arm64 changed, linux-all absent, all-all absent"]
        );
        assert_eq!(listed(&tree, "a.example/main"), ["lib"]);
        assert_eq!(*outside.reached_at.borrow(), [ONE]);
        // while the tree is open its publisher's records are looked up once
        tree.refresh(&outside, NOW).unwrap();
        assert_eq!(*outside.record_lookups.borrow(), ["a.example"]);
        // and each time it is opened and reaches the repository, again
        let mut tree = again(tree);
        tree.refresh(&outside, NOW).unwrap();
        assert_eq!(*outside.record_lookups.borrow(), ["a.example", "a.example"]);
    }

    #[test]
    fn a_name_that_has_no_record_or_a_bad_one_is_not_added() {
        let dir = tempfile::tempdir().unwrap();
        let mut outside = Outside::default();
        outside.records(
            "a.example",
            &[
                ("theirs", "https://one.example/b.example/theirs"),
                ("renamed", "https://one.example/a.example/other"),
                ("nowhere", "ftp://one.example/a.example/nowhere"),
            ],
        );
        let tree = empty(dir.path());
        let code = |short: &str| tree.resolve(&outside, &name(short)).unwrap_err().code();
        assert_eq!(code("a.example/main"), "no-such-repository");
        assert_eq!(code("a.example/theirs"), "invalid-repository");
        assert_eq!(code("a.example/renamed"), "invalid-repository");
        assert_eq!(code("a.example/nowhere"), "invalid-repository");
        // a publisher with no records at all has no repository of the name
        assert_eq!(code("b.example/main"), "no-such-repository");
        outside.records_down.set(true);
        assert_eq!(code("c.example/main"), "trust-lookup");
    }

    #[test]
    fn a_repository_that_moves_is_followed_and_read_whole() {
        let dir = tempfile::tempdir().unwrap();
        let mut outside = Outside::default();
        outside.place(ONE, &["lib@1.0.0"]);
        // the new place has been written as many times as the old, so that
        // its metadata is the same version to a store that counts writes
        outside.place(TWO, &["tool@1.0.0"]);
        outside.records("a.example", &[("main", ONE)]);
        let mut tree = empty(dir.path());
        add(&tree, &outside, &["a.example/main"]);
        tree.refresh(&outside, NOW).unwrap();
        assert_eq!(listed(&tree, "a.example/main"), ["lib"]);

        outside.records("a.example", &[("main", TWO)]);
        let mut tree = again(tree);
        let heard = Heard::default();
        tree.set_progress(Some(Box::new(heard.clone())));
        let refreshed = tree.refresh(&outside, NOW).unwrap();
        // what the copy was a version of is forgotten: it is read whole
        assert_eq!(
            said(&refreshed),
            ["a.example/main: linux-arm64 changed, linux-all absent, all-all absent"]
        );
        assert_eq!(listed(&tree, "a.example/main"), ["tool"]);
        assert_eq!(outside.reached_at.borrow().last().unwrap(), TWO);
        let said_once = [format!("a.example/main is now at {TWO}, it was at {ONE}")];
        assert_eq!(*heard.0.borrow(), said_once);
        let kept = entry(&tree, "a.example/main");
        assert!(kept.shorthand);
        assert_eq!(kept.address.uri(), TWO);

        // it is said once: not again while the tree is open, nor after
        tree.refresh(&outside, NOW).unwrap();
        let mut tree = again(tree);
        tree.set_progress(Some(Box::new(heard.clone())));
        let refreshed = tree.refresh(&outside, NOW).unwrap();
        assert_eq!(
            said(&refreshed),
            ["a.example/main: linux-arm64 unchanged, linux-all absent, all-all absent"]
        );
        assert_eq!(*heard.0.borrow(), said_once);
    }

    #[test]
    fn a_tree_that_is_read_follows_a_move_and_keeps_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut outside = Outside::default();
        outside.place(ONE, &["lib@1.0.0"]);
        outside.place(TWO, &["tool@1.0.0"]);
        outside.records("a.example", &[("main", ONE)]);
        let mut tree = empty(dir.path());
        add(&tree, &outside, &["a.example/main"]);
        tree.refresh(&outside, NOW).unwrap();
        let root = tree.root().to_path_buf();
        drop(tree);

        outside.records("a.example", &[("main", TWO)]);
        let tree = Tree::open(&root, Access::ReadOnly).unwrap();
        let held = entry(&tree, "a.example/main");
        let now = tree.located(&outside, &held).unwrap();
        assert_eq!(now.address.uri(), TWO);
        assert_eq!(entry(&tree, "a.example/main").address.uri(), ONE);
    }

    #[test]
    fn a_record_that_is_withdrawn_leaves_the_entry_and_what_is_cached() {
        let dir = tempfile::tempdir().unwrap();
        let mut outside = Outside::default();
        outside.publisher("b.example");
        outside.publish("b.example", "lib@1.0.0", "linux-arm64");
        outside.place(ONE, &["lib@1.0.0"]);
        outside.records("a.example", &[("main", ONE)]);
        let mut tree = tree(dir.path(), Security::Default, &["b.example"]);
        add(&tree, &outside, &["a.example/main"]);
        tree.refresh(&outside, NOW).unwrap();

        outside.records("a.example", &[]);
        let mut tree = again(tree);
        outside.reached_at.borrow_mut().clear();
        let refreshed = tree.refresh(&outside, NOW).unwrap();
        // it is not refreshed, and the other is
        assert_eq!(
            said(&refreshed),
            [
                "a.example/main: no-such-repository",
                "b.example/main: linux-arm64 unchanged, linux-all absent, all-all absent"
            ]
        );
        // nothing was read from where it was
        assert!(!outside.reached_at.borrow().contains(&ONE.to_string()));
        // the entry stays, with where it was last found, and so does what
        // the tree has of it
        let kept = entry(&tree, "a.example/main");
        assert!(kept.shorthand);
        assert_eq!(kept.address.uri(), ONE);
        assert_eq!(listed(&tree, "a.example/main"), ["lib"]);
        // so it can be taken out of the tree
        let removed = tree
            .state()
            .unwrap()
            .remove_repository(&name("a.example/main"));
        assert_eq!(removed.unwrap().address.uri(), ONE);
    }

    #[test]
    fn a_record_that_comes_to_point_at_another_repository_is_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let mut outside = Outside::default();
        outside.place(ONE, &["lib@1.0.0"]);
        let theirs = "https://two.example/b.example/main";
        outside.place(theirs, &["lib@1.0.0"]);
        outside.records("a.example", &[("main", ONE)]);
        let mut tree = empty(dir.path());
        add(&tree, &outside, &["a.example/main"]);
        tree.refresh(&outside, NOW).unwrap();

        outside.records("a.example", &[("main", theirs)]);
        let mut tree = again(tree);
        outside.reached_at.borrow_mut().clear();
        let refreshed = tree.refresh(&outside, NOW).unwrap();
        assert_eq!(said(&refreshed), ["a.example/main: invalid-repository"]);
        assert!(outside.reached_at.borrow().is_empty());
        assert_eq!(entry(&tree, "a.example/main").address.uri(), ONE);
    }

    #[test]
    fn records_that_cannot_be_looked_up_stop_that_repository_alone() {
        let dir = tempfile::tempdir().unwrap();
        let mut outside = Outside::default();
        outside.publisher("b.example");
        outside.publish("b.example", "lib@1.0.0", "linux-arm64");
        outside.place(ONE, &["lib@1.0.0"]);
        outside.records("a.example", &[("main", ONE)]);
        let mut tree = tree(dir.path(), Security::Default, &["b.example"]);
        add(&tree, &outside, &["a.example/main"]);
        tree.refresh(&outside, NOW).unwrap();

        outside.records_down.set(true);
        let mut tree = again(tree);
        outside.reached_at.borrow_mut().clear();
        let refreshed = tree.refresh(&outside, NOW).unwrap();
        assert_eq!(
            said(&refreshed),
            [
                "a.example/main: trust-lookup",
                "b.example/main: linux-arm64 unchanged, linux-all absent, all-all absent"
            ]
        );
        // it is not read from where it was last found
        assert!(!outside.reached_at.borrow().contains(&ONE.to_string()));
        assert_eq!(entry(&tree, "a.example/main").address.uri(), ONE);
        assert_eq!(listed(&tree, "a.example/main"), ["lib"]);
    }

    #[test]
    fn offline_nothing_is_looked_up_and_it_is_where_it_was_last_found() {
        let dir = tempfile::tempdir().unwrap();
        let mut outside = Outside::default();
        outside.place(ONE, &["lib@1.0.0"]);
        outside.place(TWO, &["tool@1.0.0"]);
        outside.records("a.example", &[("main", ONE)]);
        let mut tree = empty(dir.path());
        add(&tree, &outside, &["a.example/main"]);
        tree.refresh(&outside, NOW).unwrap();
        let root = tree.root().to_path_buf();
        drop(tree);

        // it has moved, and the records cannot be looked up either
        outside.records("a.example", &[("main", TWO)]);
        outside.records_down.set(true);
        outside.record_lookups.borrow_mut().clear();
        outside.reached_at.borrow_mut().clear();
        let mut tree = Tree::open(&root, Access::Writable).unwrap();
        tree.set_security(Some(Security::Offline));
        let refreshed = tree.refresh(&outside, NOW).unwrap();
        assert_eq!(
            said(&refreshed),
            ["a.example/main: linux-arm64 unchanged, linux-all absent, all-all absent"]
        );
        assert!(outside.record_lookups.borrow().is_empty());
        assert_eq!(*outside.reached_at.borrow(), [ONE]);
        assert_eq!(entry(&tree, "a.example/main").address.uri(), ONE);
    }

    #[test]
    fn a_repository_that_was_added_by_its_address_is_never_looked_up() {
        let dir = tempfile::tempdir().unwrap();
        let mut outside = Outside::default();
        outside.publisher("a.example");
        outside.publish("a.example", "lib@1.0.0", "linux-arm64");
        // its publisher has a record of it, which says another place
        outside.place(TWO, &["tool@1.0.0"]);
        outside.records("a.example", &[("main", TWO)]);
        let mut tree = tree(dir.path(), Security::Default, &["a.example"]);
        let held = entry(&tree, "a.example/main");
        assert!(!held.shorthand);
        tree.refresh(&outside, NOW).unwrap();
        assert_eq!(tree.located(&outside, &held).unwrap(), held);
        assert!(outside.record_lookups.borrow().is_empty());
        assert_eq!(kept(&tree, "a.example", "linux-arm64"), ["lib@1.0.0"]);
        assert_eq!(entry(&tree, "a.example/main"), held);
    }

    #[test]
    fn two_repositories_of_a_publisher_are_one_lookup() {
        let dir = tempfile::tempdir().unwrap();
        let mut outside = Outside::default();
        let dev = "https://one.example/repos/a.example/dev";
        outside.place(ONE, &["lib@1.0.0"]);
        outside.place(dev, &["tool@1.0.0"]);
        outside.records("a.example", &[("main", ONE), ("dev", dev)]);
        let tree = empty(dir.path());
        // adding both is one lookup too
        add(&tree, &outside, &["a.example/main", "a.example/dev"]);
        assert_eq!(*outside.record_lookups.borrow(), ["a.example"]);

        let mut tree = again(tree);
        let refreshed = tree.refresh(&outside, NOW).unwrap();
        assert_eq!(
            said(&refreshed),
            [
                "a.example/dev: linux-arm64 changed, linux-all absent, all-all absent",
                "a.example/main: linux-arm64 changed, linux-all absent, all-all absent"
            ]
        );
        assert_eq!(*outside.record_lookups.borrow(), ["a.example", "a.example"]);
    }

    /// What else opens a repository's store finds it as a refresh does.
    #[cfg(all(feature = "engine", unix))]
    mod reached {
        use super::*;
        use orbital::engine::{Orbital, View, foundation::obtain};

        fn world(dir: &Path) -> (Outside, std::path::PathBuf) {
            let mut outside = Outside::default();
            outside.place(ONE, &["lib@1.0.0"]);
            outside.place(TWO, &[]);
            outside.records("a.example", &[("main", ONE)]);
            let mut tree = empty(dir);
            add(&tree, &outside, &["a.example/main"]);
            tree.refresh(&outside, NOW).unwrap();
            let root = tree.root().to_path_buf();
            (outside, root)
        }

        /// Everything that was at one place, at the other.
        fn carry(outside: &mut Outside) {
            let old = outside.places.remove(ONE).unwrap();
            outside.places.insert(TWO.to_string(), old);
            outside.records("a.example", &[("main", TWO)]);
        }

        #[test]
        fn an_archive_is_fetched_from_where_the_repository_is_now() {
            let dir = tempfile::tempdir().unwrap();
            let (mut outside, root) = world(dir.path());
            carry(&mut outside);
            outside.reached_at.borrow_mut().clear();
            let tree = Tree::open(&root, Access::Writable).unwrap();
            let id: Id = format!("a.example/lib@1.0.0_{BUILT}").parse().unwrap();
            let got = obtain(&tree, &outside, std::slice::from_ref(&id), NOW).unwrap();
            assert!(got[0].fetched);
            assert_eq!(*outside.reached_at.borrow(), [TWO]);
            // and the tree keeps where it is
            assert_eq!(entry(&tree, "a.example/main").address.uri(), TWO);
            // what is in the cache is had with nothing looked up
            let tree = again(tree);
            outside.record_lookups.borrow_mut().clear();
            let got = obtain(&tree, &outside, &[id], NOW).unwrap();
            assert!(!got[0].fetched);
            assert!(outside.record_lookups.borrow().is_empty());
        }

        #[test]
        fn what_a_repository_has_is_read_and_published_where_it_is_now() {
            let dir = tempfile::tempdir().unwrap();
            let (mut outside, root) = world(dir.path());
            carry(&mut outside);
            let key = &outside.keys["a.example"];
            let archive = build(dir.path(), "a.example", "tool@1.0.0", "linux-arm64", key);
            let outside = Rc::new(outside);
            let remote = Box::new(super::super::obtaining::Shared(outside.clone()));
            let orbital = Orbital::at(root.clone())
                .remote(remote)
                .clock(|| NOW)
                .open()
                .unwrap();
            let repository = orbital.repository(&name("a.example/main")).unwrap();
            let all = repository.contents(View::All).unwrap();
            assert_eq!(all.len(), 1);
            assert_eq!(outside.reached_at.borrow().last().unwrap(), TWO);
            repository.publish(&[archive], &[stable()]).unwrap();
            assert_eq!(repository.contents(View::All).unwrap().len(), 2);
            // the tree was opened to read, and keeps nothing
            assert_eq!(
                *outside.record_lookups.borrow().last().unwrap(),
                "a.example"
            );
            assert_eq!(
                orbital.repositories().unwrap()[0].address.uri(),
                ONE,
                "a tree that is read is not changed"
            );
            // by its short name it is found, and not with `offline`
            let found = orbital.resolve_repository(&name("a.example/main"));
            assert_eq!(found.unwrap().uri(), TWO);
            drop(orbital);
            let remote = Box::new(super::super::obtaining::Shared(outside.clone()));
            let offline = Orbital::at(root)
                .remote(remote)
                .security(Security::Offline)
                .open()
                .unwrap();
            let refused = offline.resolve_repository(&name("a.example/main"));
            assert_eq!(refused.unwrap_err().code(), "invalid-request");
        }
    }

    /// A Treefile gives a repository by its short name.
    #[cfg(all(feature = "engine", unix))]
    mod in_a_treefile {
        use super::super::obtaining::Shared;
        use super::*;
        use orbital::engine::{Asked, Open, Orbital, TreefileAt};
        use std::path::PathBuf;

        const BY_NAME: &str = "repositories {\n  new {\n    name = \"a.example/main\"\n    channels { \"stable\" }\n  }\n}\n";
        const BY_ADDRESS: &str = "repositories {\n  new {\n    address = \"https://r.example/a.example/main\"\n    channels { \"stable\" }\n  }\n}\n";

        /// A publisher whose repository `main` is found at [`ONE`].
        fn world() -> Outside {
            let mut outside = Outside::default();
            outside.publisher("a.example");
            outside.publish("a.example", "lib@1.0.0", "linux-arm64");
            outside.records("a.example", &[("main", ONE)]);
            outside
        }

        fn write(dir: &Path, name: &str, body: &str) -> PathBuf {
            let path = dir.join(name);
            let text = format!(
                "amends \"orbital:/treefile.pkl\"\n\nos = \"linux\"\narch = \"arm64\"\n{body}"
            );
            std::fs::write(&path, text).unwrap();
            path
        }

        fn asked(files: &[&Path]) -> Asked {
            Asked {
                files: files.iter().map(TreefileAt::at).collect(),
                ..Default::default()
            }
        }

        fn open(outside: &Rc<Outside>, root: &Path) -> Open {
            Orbital::at(root.to_path_buf())
                .remote(Box::new(Shared(outside.clone())))
                .clock(|| NOW)
        }

        fn entries(orbital: &Orbital) -> Vec<String> {
            let all = orbital.repositories().unwrap();
            all.iter()
                .map(|entry| {
                    let by = match entry.shorthand {
                        true => "name",
                        false => "address",
                    };
                    format!("{} {} by {by}", entry.repository(), entry.address)
                })
                .collect()
        }

        #[test]
        fn a_tree_is_made_with_a_repository_given_by_its_short_name() {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().join("tree");
            let outside = Rc::new(world());
            let file = write(
                dir.path(),
                "Treefile",
                &format!("{BY_NAME}packages {{ \"a.example/lib\" }}\n"),
            );
            let (mut orbital, outcome) =
                open(&outside, &root).with_intent(&asked(&[&file])).unwrap();
            // the entry is as one that was added by its short name is
            assert_eq!(entries(&orbital), [format!("a.example/main {ONE} by name")]);
            // the intent has it by its name, and is written back so
            let said = &orbital.intent().unwrap().unwrap().said;
            assert!(said.repositories.is_empty());
            assert_eq!(said.named[0].name, name("a.example/main"));
            let written = said.to_pkl(&[]);
            assert!(written.contains("name = \"a.example/main\""), "{written}");
            assert!(!written.contains(ONE), "{written}");
            // and its packages are installed from where it was found
            orbital.refresh().unwrap();
            let proposal = orbital.propose_outcome(&outcome).unwrap();
            orbital.apply(&proposal).unwrap();
            assert_eq!(orbital.installed().unwrap().len(), 1);
            assert_eq!(outside.reached_at.borrow().last().unwrap(), ONE);
            // its publisher's records were looked up once for all of that
            assert_eq!(*outside.record_lookups.borrow(), ["a.example"]);

            // what was written is a Treefile that says the same
            drop(orbital);
            let again = dir.path().join("Written");
            std::fs::write(&again, written).unwrap();
            let before = outcome.intent.said.clone();
            let (_, outcome) = open(&outside, &root)
                .with_intent(&asked(&[&again]))
                .unwrap();
            assert_eq!(outcome.intent.said, before);
        }

        #[test]
        fn a_repository_that_moves_is_followed_and_the_treefile_says_what_it_said() {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().join("tree");
            let mut outside = world();
            let file = write(dir.path(), "Treefile", BY_NAME);
            let before = {
                let shared = Rc::new(outside);
                let (mut orbital, outcome) =
                    open(&shared, &root).with_intent(&asked(&[&file])).unwrap();
                orbital.refresh().unwrap();
                drop(orbital);
                outside = Rc::try_unwrap(shared).ok().unwrap();
                outcome.intent
            };
            outside.records("a.example", &[("main", TWO)]);
            outside.record_lookups.borrow_mut().clear();
            let outside = Rc::new(outside);
            let heard = Heard::default();

            // applied again with no Treefile, the intent is as it was, and
            // nothing is looked up to make the tree be it
            let (mut orbital, outcome) = open(&outside, &root)
                .progress(heard.clone())
                .with_intent(&Asked::default())
                .unwrap();
            assert!(outcome.as_recorded);
            assert_eq!(outcome.intent.said, before.said);
            assert!(outside.record_lookups.borrow().is_empty());
            assert_eq!(entries(&orbital), [format!("a.example/main {ONE} by name")]);
            // and the tree follows when it reaches the repository
            orbital.refresh().unwrap();
            assert_eq!(entries(&orbital), [format!("a.example/main {TWO} by name")]);
            assert_eq!(
                *heard.0.borrow(),
                [format!("a.example/main is now at {TWO}, it was at {ONE}")]
            );
            drop(orbital);

            // the same Treefile, given again, says what it said
            let (orbital, outcome) = open(&outside, &root).with_intent(&asked(&[&file])).unwrap();
            assert_eq!(outcome.intent.said, before.said);
            assert_eq!(orbital.intent().unwrap().unwrap().said, before.said);
            assert_eq!(entries(&orbital), [format!("a.example/main {TWO} by name")]);
        }

        #[test]
        fn a_treefile_changes_how_a_repository_is_given() {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().join("tree");
            let outside = Rc::new(world());
            let by_address = write(dir.path(), "ByAddress", BY_ADDRESS);
            let by_name = write(dir.path(), "ByName", BY_NAME);
            let at = "https://r.example/a.example/main";
            let apply = |file: &Path| {
                let (orbital, _) = open(&outside, &root).with_intent(&asked(&[file])).unwrap();
                entries(&orbital)
            };
            assert_eq!(
                apply(&by_address),
                [format!("a.example/main {at} by address")]
            );
            assert!(outside.record_lookups.borrow().is_empty());
            assert_eq!(apply(&by_name), [format!("a.example/main {ONE} by name")]);
            assert_eq!(
                apply(&by_address),
                [format!("a.example/main {at} by address")]
            );
            // laid over the intent, it is changed the same
            let layer = |file: &Path| {
                let asked = Asked {
                    layer: true,
                    ..asked(&[file])
                };
                let (orbital, _) = open(&outside, &root).with_intent(&asked).unwrap();
                let said = orbital.intent().unwrap().unwrap().said;
                (entries(&orbital), said.repositories.len(), said.named.len())
            };
            assert_eq!(
                layer(&by_name),
                (vec![format!("a.example/main {ONE} by name")], 0, 1)
            );
            assert_eq!(
                layer(&by_address),
                (vec![format!("a.example/main {at} by address")], 1, 0)
            );
        }

        #[test]
        fn a_repository_that_is_not_found_leaves_everything_as_it_was() {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().join("tree");
            let by_name = write(dir.path(), "ByName", &format!("history = 9\n{BY_NAME}"));
            let by_address = write(dir.path(), "ByAddress", BY_ADDRESS);
            let refused = |outside: Outside, code: &str| {
                let outside = Rc::new(outside);
                // no tree is made
                let fresh = dir.path().join(format!("fresh-{code}"));
                let error = open(&outside, &fresh)
                    .with_intent(&asked(&[&by_name]))
                    .unwrap_err();
                assert_eq!(error.code(), code);
                assert!(!fresh.exists(), "{code}: a tree was made");
                // and a tree that is there is as it was: its trust list,
                // what it is, and its intent
                let (orbital, _) = open(&outside, &root)
                    .with_intent(&asked(&[&by_address]))
                    .unwrap();
                let before = (
                    entries(&orbital),
                    orbital.intent().unwrap(),
                    *orbital.tree().config(),
                );
                drop(orbital);
                let error = open(&outside, &root)
                    .with_intent(&asked(&[&by_name]))
                    .unwrap_err();
                assert_eq!(error.code(), code);
                let layered = Asked {
                    layer: true,
                    ..asked(&[&by_name])
                };
                let error = open(&outside, &root).with_intent(&layered).unwrap_err();
                assert_eq!(error.code(), code);
                let orbital = open(&outside, &root).open().unwrap();
                let after = (
                    entries(&orbital),
                    orbital.intent().unwrap(),
                    *orbital.tree().config(),
                );
                assert_eq!(after, before, "{code}");
            };
            let mut outside = world();
            outside.records("a.example", &[]);
            refused(outside, "no-such-repository");
            let mut outside = world();
            outside.records(
                "a.example",
                &[("main", "https://one.example/b.example/main")],
            );
            refused(outside, "invalid-repository");
            let outside = world();
            outside.records_down.set(true);
            refused(outside, "trust-lookup");
        }

        #[test]
        fn offline_a_repository_the_tree_has_by_its_name_is_not_looked_up() {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().join("tree");
            let outside = Rc::new(world());
            let by_name = write(dir.path(), "ByName", BY_NAME);
            let offline = write(
                dir.path(),
                "Offline",
                &format!("security = \"offline\"\n{BY_NAME}"),
            );
            // one the tree does not have by its name is not found offline,
            // said of the tree or in the Treefile: and no tree is made
            for (file, said) in [(&by_name, Some(Security::Offline)), (&offline, None)] {
                let fresh = dir.path().join("fresh");
                let mut open = open(&outside, &fresh);
                if let Some(said) = said {
                    open = open.security(said);
                }
                let error = open.with_intent(&asked(&[file])).unwrap_err();
                assert_eq!(error.code(), "invalid-request");
                assert!(!fresh.exists());
            }
            assert!(outside.record_lookups.borrow().is_empty());

            // one the tree has by its name already is as it was last found
            let (orbital, _) = open(&outside, &root)
                .with_intent(&asked(&[&by_name]))
                .unwrap();
            drop(orbital);
            outside.record_lookups.borrow_mut().clear();
            outside.records_down.set(true);
            let (orbital, _) = open(&outside, &root)
                .with_intent(&asked(&[&offline]))
                .unwrap();
            assert_eq!(entries(&orbital), [format!("a.example/main {ONE} by name")]);
            assert_eq!(orbital.tree().config().security, Security::Offline);
            assert!(outside.record_lookups.borrow().is_empty());
        }

        /// What is given when a tree is configured is held to the intent,
        /// which has the repository by its name: where the repository is
        /// is nothing to it.
        #[test]
        fn what_is_given_when_a_tree_is_configured_is_as_it_was() {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().join("tree");
            let mut outside = world();
            let file = dir.path().join("Treefile");
            std::fs::write(
                &file,
                "extends \"orbital:/treefile.pkl\"\n\nproperties: Given\nclass Given {\n  \
                 @Runtime {}\n  port: UInt16 = 8080\n}\n\n\
                 os = \"linux\"\narch = \"arm64\"\n\
                 repositories {\n  new {\n    name = \"a.example/main\"\n    channels { \"stable\" }\n  }\n}\n\
                 packages { \"a.example/lib\" }\n\
                 config {\n  [\"app\"] { port = properties.port }\n}\n",
            )
            .unwrap();
            {
                let shared = Rc::new(outside);
                let (mut orbital, outcome) =
                    open(&shared, &root).with_intent(&asked(&[&file])).unwrap();
                orbital.refresh().unwrap();
                let proposal = orbital.propose_outcome(&outcome).unwrap();
                orbital.apply(&proposal).unwrap();
                drop(orbital);
                outside = Rc::try_unwrap(shared).ok().unwrap();
            }
            // the repository has moved, and cannot be looked up either
            outside.records("a.example", &[("main", TWO)]);
            outside.records_down.set(true);
            outside.record_lookups.borrow_mut().clear();
            let outside = Rc::new(outside);
            let mut orbital = open(&outside, &root).writable().open().unwrap();
            let given = [("port".to_string(), "9000".to_string())].into();
            orbital.configure_given(&[], &given).unwrap();
            let told: Vec<String> = orbital
                .settings()
                .unwrap()
                .into_iter()
                .filter(|(namespace, _)| namespace == "app")
                .map(|(_, one)| format!("{}={}", one.name, one.value))
                .collect();
            assert_eq!(told, ["port=9000"]);
            assert!(outside.record_lookups.borrow().is_empty());
            assert_eq!(entries(&orbital), [format!("a.example/main {ONE} by name")]);
        }
    }
}

/// The repositories of a tree that are given for what is opened: see
/// "Orbital on a tree" in `Design.md`.
#[cfg(all(feature = "engine", unix))]
mod given {
    use super::*;
    use orbital::{
        PackageName, Reference,
        engine::{InstallTarget, NamedRepository, Open, Orbital, Query, Treefile, View},
        repository::Address,
        tree::{Event, Progress},
    };
    use std::rc::Rc;

    const ONE: &str = "https://one.example/repos/c.example/main";
    const TWO: &str = "https://two.example/c.example/main";

    fn now() -> OffsetDateTime {
        NOW
    }

    fn config() -> TreeConfig {
        TreeConfig::new(platform("linux-arm64")).unwrap()
    }

    fn entry(publisher: &str) -> TrustEntry {
        let address = format!("https://r.example/{publisher}/main");
        TrustEntry::new(address.parse().unwrap(), [stable()].into())
    }

    fn named(text: &str) -> Reference {
        text.parse().unwrap()
    }

    fn target(text: &str) -> InstallTarget {
        InstallTarget::Package(text.parse().unwrap())
    }

    fn open_in(world: &Rc<Outside>, root: &Path) -> Open {
        let remote = super::obtaining::Shared(world.clone());
        Orbital::at(root).remote(remote).clock(now)
    }

    /// Publish a package of `publisher` to its repository `main`, in
    /// `channel`.
    fn put(outside: &Outside, dir: &Path, publisher: &str, short: &str, channel: &str) {
        let archive = build(
            dir,
            publisher,
            short,
            "linux-arm64",
            &outside.keys[publisher],
        );
        let store = &outside.stores[&format!("{publisher}/main")];
        Repository::new(store, format!("{publisher}/main").parse().unwrap())
            .publish(&[archive], &[channel.parse().unwrap()], 0)
            .unwrap();
    }

    /// The trust list as the tree's database has it, every column of every
    /// row: what is compared to say that it was not touched.
    fn stored(root: &Path) -> Vec<String> {
        let path = root.join(".ops").join("state.db");
        let conn = rusqlite::Connection::open(path).unwrap();
        let mut rows = Vec::new();
        for table in ["repository", "repository_channel"] {
            let mut statement = conn.prepare(&format!("SELECT * FROM {table}")).unwrap();
            let columns = statement.column_count();
            let mut found = statement.query([]).unwrap();
            while let Some(row) = found.next().unwrap() {
                let values: Vec<String> = (0..columns)
                    .map(|at| format!("{:?}", row.get_ref(at).unwrap()))
                    .collect();
                rows.push(format!("{table}: {}", values.join(" | ")));
            }
        }
        rows
    }

    /// The names of what there is to install and is not installed.
    fn to_install(orbital: &Orbital) -> Vec<String> {
        let found = orbital.search(&Query::new()).unwrap();
        found
            .iter()
            .filter(|releases| releases.installed().is_none())
            .map(|releases| releases.name().to_string())
            .collect()
    }

    fn installed(orbital: &Orbital) -> Vec<String> {
        let all = orbital.installed().unwrap();
        all.iter()
            .map(|package| {
                let version = package.header().version.to_string();
                format!(
                    "{}@{}",
                    package.header().name,
                    version.replace(&format!("_{BUILT}"), "")
                )
            })
            .collect()
    }

    /// Two publishers: `a.example`, whose repository the tree's trust list
    /// has, and `b.example`, whose repository is given for what is opened.
    fn world(dir: &Path) -> Rc<Outside> {
        let mut outside = Outside::default();
        outside.publisher("a.example");
        outside.publisher("b.example");
        put(&outside, dir, "a.example", "app@1.0.0", "stable");
        put(&outside, dir, "b.example", "tool@1.0.0", "stable");
        put(&outside, dir, "b.example", "lib@1.0.0", "stable");
        put(&outside, dir, "b.example", "next@1.0.0", "beta");
        Rc::new(outside)
    }

    #[test]
    fn the_repositories_of_what_is_opened_are_all_it_has_and_are_not_stored() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("tree");
        let world = world(dir.path());
        let open = |root: &Path| open_in(&world, root);
        // a tree whose trust list has the repository of a.example
        let mut orbital = open(&root)
            .initial_repositories(vec![entry("a.example")])
            .init(&config())
            .unwrap();
        orbital.refresh().unwrap();
        drop(orbital);
        let before = stored(&root);
        assert_eq!(before.len(), 2);
        let given = vec![entry("b.example")];
        let b: RepositoryName = "b.example/main".parse().unwrap();
        let a: RepositoryName = "a.example/main".parse().unwrap();

        // opened to be changed with the repository of b.example: it is all
        // the tree has, and a refresh refreshes it
        let mut orbital = open(&root)
            .writable()
            .repositories(given.clone())
            .open()
            .unwrap();
        assert_eq!(orbital.repositories().unwrap(), given);
        assert_eq!(to_install(&orbital), Vec::<String>::new());
        world.reached.borrow_mut().clear();
        let refreshed = orbital.refresh().unwrap();
        assert_eq!(
            said(&refreshed),
            ["b.example/main: linux-arm64 changed, linux-all absent, all-all absent"]
        );
        assert_eq!(*world.reached.borrow(), ["b.example/main"]);
        // what only the trust list's repository has is not found, though
        // the tree has its metadata, and what only the given one has is
        assert_eq!(to_install(&orbital), ["b.example/lib", "b.example/tool"]);
        let error = orbital.status(&named("a.example/app")).unwrap_err();
        assert_eq!(error.code(), "no-such-package");
        let error = orbital.install(&[target("a.example/app")]).unwrap_err();
        assert_eq!(error.code(), "unsolvable");
        assert_eq!(
            orbital.repository(&a).unwrap_err().code(),
            "no-such-repository"
        );
        let repository = orbital.repository(&b).unwrap();
        assert_eq!(repository.entry(), &given[0]);
        assert_eq!(repository.contents(View::Subscribed).unwrap().len(), 2);
        orbital.install(&[target("b.example/tool")]).unwrap();
        assert_eq!(installed(&orbital), ["tool@1.0.0"]);
        // the trust list is not changed through it
        for error in [
            orbital.add_repository(&entry("c.example")).unwrap_err(),
            orbital.update_repository(&entry("a.example")).unwrap_err(),
            orbital.remove_repository(&a).unwrap_err(),
        ] {
            assert_eq!(error.code(), "invalid-request");
        }
        // cleaning the cache keeps what is the trust list's and what is
        // this open's
        assert!(orbital.cache_clean().unwrap().removed.is_empty());
        drop(orbital);
        // the trust list is as it was, and what was kept is in the cache
        assert_eq!(stored(&root), before);
        let kept = root.join(".ops/cache/metadata/b.example/main");
        assert_eq!(
            std::fs::read_to_string(kept.join("address")).unwrap(),
            "https://r.example/b.example/main\n"
        );
        assert!(kept.join("linux-arm64.db").is_file());

        // opened to read with the same repositories, later: what the
        // refresh brought is there, and nothing is reached
        world.reached.borrow_mut().clear();
        world.lookups.borrow_mut().clear();
        let orbital = open(&root).repositories(given.clone()).open().unwrap();
        assert_eq!(to_install(&orbital), ["b.example/lib"]);
        assert!(
            orbital
                .status(&named("b.example/tool"))
                .unwrap()
                .installed
                .is_some()
        );
        assert!(world.reached.borrow().is_empty() && world.lookups.borrow().is_empty());
        drop(orbital);

        // opened with none given, the tree's repositories are its trust
        // list as before; what was installed from the given one is listed
        // and verified, though nothing has it to install
        let orbital = open(&root).open().unwrap();
        assert_eq!(orbital.repositories().unwrap(), [entry("a.example")]);
        assert_eq!(to_install(&orbital), ["a.example/app"]);
        assert_eq!(installed(&orbital), ["tool@1.0.0"]);
        let releases = orbital.releases(&named("b.example/tool")).unwrap();
        assert!(releases.installed().is_some() && releases.update().is_none());
        assert!(orbital.verify(&[]).unwrap().is_empty());
        assert!(
            orbital
                .verify(&[named("b.example/tool")])
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            orbital.repository(&b).unwrap_err().code(),
            "no-such-repository"
        );
        drop(orbital);

        // an empty list is no repository at all
        let mut orbital = open(&root).writable().repositories(vec![]).open().unwrap();
        assert!(orbital.repositories().unwrap().is_empty());
        assert!(to_install(&orbital).is_empty());
        assert!(orbital.refresh().unwrap().repositories().is_empty());
        assert_eq!(installed(&orbital), ["tool@1.0.0"]);
        drop(orbital);

        // the channels of what is opened are read in the place of the
        // given entry's
        let beta: Channel = "beta".parse().unwrap();
        let orbital = open(&root)
            .repositories(given.clone())
            .channels(&[beta])
            .open()
            .unwrap();
        assert_eq!(to_install(&orbital), ["b.example/next"]);
        assert_eq!(orbital.repositories().unwrap(), given);
        drop(orbital);

        // a later run that gives it again updates what came from it
        put(&world, dir.path(), "b.example", "tool@2.0.0", "stable");
        let mut orbital = open(&root)
            .writable()
            .repositories(given.clone())
            .open()
            .unwrap();
        orbital.refresh().unwrap();
        let applied = orbital.update(&[]).unwrap();
        assert_eq!(applied.changes().len(), 1);
        assert_eq!(installed(&orbital), ["tool@2.0.0"]);
        drop(orbital);
        // and one that does not leaves it, listed and verified
        let mut orbital = open(&root).writable().open().unwrap();
        orbital.refresh().unwrap();
        assert!(orbital.update(&[]).unwrap().is_noop());
        assert_eq!(installed(&orbital), ["tool@2.0.0"]);
        assert!(orbital.verify(&[]).unwrap().is_empty());
        // cleaning the cache there deletes what was kept of the given one:
        // it is cache
        let cleaned = orbital.cache_clean().unwrap().removed;
        assert!(cleaned.contains(&"metadata/b.example/main/address".to_string()));
        assert!(cleaned.contains(&"metadata/b.example/main/linux-arm64.db".to_string()));
        assert!(!cleaned.iter().any(|path| path.contains("a.example")));
        drop(orbital);
        assert_eq!(stored(&root), before);
    }

    #[test]
    fn repositories_are_not_given_twice_or_with_a_treefile() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("tree");
        let world = world(dir.path());
        let open = |root: &Path| open_in(&world, root);
        // a tree is made with what it begins with, and is opened with what
        // was given: the two are not one
        let orbital = open(&root)
            .initial_repositories(vec![entry("a.example")])
            .repositories(vec![entry("b.example")])
            .init(&config())
            .unwrap();
        assert_eq!(orbital.repositories().unwrap(), [entry("b.example")]);
        drop(orbital);
        let before = stored(&root);
        let orbital = open(&root).open().unwrap();
        assert_eq!(orbital.repositories().unwrap(), [entry("a.example")]);
        drop(orbital);

        // a Treefile sets the trust list, and is not applied with them
        let error = open(&root)
            .repositories(vec![])
            .with_treefile(&Treefile::empty())
            .unwrap_err();
        assert_eq!(error.code(), "invalid-request");
        // one that is given twice, or that may not be an entry, is refused
        let twice = vec![entry("b.example"), entry("b.example")];
        let error = open(&root).repositories(twice).open().unwrap_err();
        assert_eq!(error.code(), "invalid-repository");
        let by_name = NamedRepository::new("b.example/main".parse().unwrap(), [stable()].into());
        let error = open(&root)
            .repositories(vec![entry("b.example")])
            .named_repositories(vec![by_name])
            .open()
            .unwrap_err();
        assert_eq!(error.code(), "invalid-repository");
        let mut bad = entry("b.example");
        bad.channels.clear();
        let error = open(&root)
            .repositories(vec![bad.clone()])
            .open()
            .unwrap_err();
        assert_eq!(error.code(), "invalid-channel");
        // and no tree is made with one
        let other = dir.path().join("other");
        let error = open(&other).repositories(vec![bad]).init(&config());
        assert_eq!(error.unwrap_err().code(), "invalid-channel");
        assert!(!other.exists());
        assert_eq!(stored(&root), before);
    }

    /// What was said to have moved.
    #[derive(Clone, Default)]
    struct Heard(Rc<RefCell<Vec<String>>>);

    impl Progress for Heard {
        fn event(&mut self, event: &Event<'_>) {
            if let Event::Moved {
                repository,
                from,
                to,
            } = event
            {
                self.0
                    .borrow_mut()
                    .push(format!("{repository} is now at {to}, it was at {from}"));
            }
        }
    }

    /// A repository at an address, with packages of `c.example`.
    fn place(outside: &mut Outside, dir: &Path, uri: &str, packages: &[&str]) {
        let address: Address = uri.parse().unwrap();
        if !outside.keys.contains_key("c.example") {
            let (key, trust) = signer("c.example", NOW);
            outside.keys.insert("c.example".to_string(), key);
            outside.trusts.insert("c.example".to_string(), trust);
        }
        let store = MemoryStore::new();
        let repository = Repository::new(&store, address.repository());
        repository.init().unwrap();
        for short in packages {
            let key = &outside.keys["c.example"];
            let archive = build(dir, "c.example", short, "linux-arm64", key);
            repository.publish(&[archive], &[stable()], 0).unwrap();
        }
        outside.places.insert(uri.to_string(), store);
    }

    fn records(outside: &mut Outside, uri: &str) {
        let records = vec![("main".to_string(), uri.to_string())];
        outside.records.insert("c.example".to_string(), records);
    }

    #[test]
    fn one_that_is_given_by_its_short_name_is_found_and_where_it_is_is_cached() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("tree");
        let mut outside = Outside::default();
        outside.publisher("a.example");
        place(&mut outside, dir.path(), ONE, &["lib@1.0.0"]);
        place(&mut outside, dir.path(), TWO, &["lib@1.0.0", "tool@1.0.0"]);
        records(&mut outside, ONE);
        let world = Rc::new(outside);
        let c: RepositoryName = "c.example/main".parse().unwrap();
        let by_name = || vec![NamedRepository::new(c.clone(), [stable()].into())];
        let main: PackageName = "c.example/lib".parse().unwrap();

        // a tree whose trust list has another repository
        let orbital = open_in(&world, &root)
            .initial_repositories(vec![entry("a.example")])
            .init(&config())
            .unwrap();
        drop(orbital);
        let before = stored(&root);

        // with `offline` nothing is looked up, and the tree has kept
        // nothing of it yet
        let error = open_in(&world, &root)
            .security(Security::Offline)
            .named_repositories(by_name())
            .open()
            .unwrap_err();
        assert_eq!(error.code(), "invalid-request");
        assert!(world.record_lookups.borrow().is_empty());

        // it is found when the tree is opened, and once
        let mut orbital = open_in(&world, &root)
            .writable()
            .named_repositories(by_name())
            .open()
            .unwrap();
        assert_eq!(*world.record_lookups.borrow(), ["c.example"]);
        let has = orbital.repositories().unwrap();
        assert_eq!(has.len(), 1);
        assert!(has[0].shorthand);
        assert_eq!(has[0].address.uri(), ONE);
        orbital.refresh().unwrap();
        assert_eq!(*world.reached_at.borrow(), [ONE]);
        assert_eq!(*world.record_lookups.borrow(), ["c.example"]);
        orbital.install(&[target("c.example/lib")]).unwrap();
        assert_eq!(orbital.tree().last_reached(&c).unwrap().uri(), ONE);
        drop(orbital);
        // nothing of it is in the trust list: where it is is in the cache
        assert_eq!(stored(&root), before);
        let kept = root.join(".ops/cache/metadata/c.example/main/address");
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), format!("{ONE}\n"));

        // it has moved, and the records cannot be looked up: with
        // `offline`, a later run finds it where it was last, and what the
        // refresh brought
        let mut outside = Rc::try_unwrap(world).ok().unwrap();
        records(&mut outside, TWO);
        outside.records_down.set(true);
        outside.record_lookups.borrow_mut().clear();
        outside.reached_at.borrow_mut().clear();
        let world = Rc::new(outside);
        let orbital = open_in(&world, &root)
            .security(Security::Offline)
            .named_repositories(by_name())
            .open()
            .unwrap();
        assert_eq!(orbital.repositories().unwrap()[0].address.uri(), ONE);
        let status = orbital.status(&named("c.example/lib")).unwrap();
        assert_eq!(status.installed.unwrap().header().package_name(), main);
        assert!(world.record_lookups.borrow().is_empty());
        assert!(world.reached_at.borrow().is_empty());
        drop(orbital);
        // and without `offline`, opening looks nothing up either: what
        // reaches it does, and a refresh that cannot says so
        let mut orbital = open_in(&world, &root)
            .writable()
            .named_repositories(by_name())
            .open()
            .unwrap();
        assert!(world.record_lookups.borrow().is_empty());
        let refreshed = orbital.refresh().unwrap();
        assert_eq!(said(&refreshed), ["c.example/main: trust-lookup"]);
        drop(orbital);

        // the records are back: the move is followed and said, the
        // metadata is read whole from the new place, and where it is now
        // is kept in the cache, with nothing written to the trust list
        world.records_down.set(false);
        world.record_lookups.borrow_mut().clear();
        world.reached_at.borrow_mut().clear();
        let heard = Heard::default();
        let mut orbital = open_in(&world, &root)
            .writable()
            .progress(heard.clone())
            .named_repositories(by_name())
            .open()
            .unwrap();
        let refreshed = orbital.refresh().unwrap();
        assert_eq!(
            said(&refreshed),
            ["c.example/main: linux-arm64 changed, linux-all absent, all-all absent"]
        );
        assert_eq!(*world.reached_at.borrow(), [TWO]);
        assert_eq!(
            *heard.0.borrow(),
            [format!("c.example/main is now at {TWO}, it was at {ONE}")]
        );
        assert_eq!(orbital.repositories().unwrap()[0].address.uri(), TWO);
        assert!(orbital.status(&named("c.example/tool")).is_ok());
        drop(orbital);
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), format!("{TWO}\n"));
        assert_eq!(stored(&root), before);

        // an entry that says it was added by its short name is where the
        // cache says it was last reached, whatever address it was given
        let stale = TrustEntry::named(ONE.parse().unwrap(), [stable()].into());
        let orbital = open_in(&world, &root)
            .repositories(vec![stale])
            .open()
            .unwrap();
        assert_eq!(orbital.repositories().unwrap()[0].address.uri(), TWO);
        drop(orbital);

        // a tree that is made with one has it found before it is made
        let other = dir.path().join("other");
        let gone = vec![NamedRepository::new(
            "c.example/gone".parse().unwrap(),
            [stable()].into(),
        )];
        let error = open_in(&world, &other)
            .named_repositories(gone)
            .init(&config())
            .unwrap_err();
        assert_eq!(error.code(), "no-such-repository");
        assert!(!other.exists());
        let orbital = open_in(&world, &other)
            .named_repositories(by_name())
            .init(&config())
            .unwrap();
        assert_eq!(orbital.repositories().unwrap()[0].address.uri(), TWO);
        assert!(stored(&other).is_empty());
    }
}
