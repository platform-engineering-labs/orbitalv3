//! A repository in a store: publishing, channels, yanking, pruning, collecting
//! garbage, refreshing and fetching, and two publishers at once.

#![cfg(feature = "repository")]

use orbital::{
    Header, Id, Metadata as Extra, Platform,
    archive::Archive,
    build::Builder,
    opki::{Algorithm, DomainTrust, PrivateKey, SigningKey, VerifyPolicy, ca},
    repository::{
        Channel, FsStore, Got, MARKER, MemoryStore, Metadata, Object, ObjectKey, Prefix, Refresh,
        Repository, Size, Source, Store, Tag, When, Wrote,
    },
};
use pelz::Code;
use std::{
    cell::Cell,
    fs::File,
    io::Write,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};
use time::{Duration as Span, OffsetDateTime, macros::datetime};

/// A key of a store.
fn k(text: &str) -> ObjectKey {
    text.parse().unwrap()
}

/// How keys begin, to list them by.
fn p(text: &str) -> Prefix {
    text.parse().unwrap()
}

const BUILT: &str = "20261221T093000Z";

fn id(short: &str) -> Id {
    let (name, version) = short.split_once('@').unwrap();
    format!("a.example/{name}@{version}_{BUILT}")
        .parse()
        .unwrap()
}

fn platform(text: &str) -> Platform {
    text.parse().unwrap()
}

fn channels(names: &[&str]) -> Vec<Channel> {
    names.iter().map(|name| name.parse().unwrap()).collect()
}

/// Build the package `short` for `on` in `dir`, signed unless `key` is none.
fn build(dir: &Path, short: &str, on: &str, key: Option<&PrivateKey>) -> PathBuf {
    let id = id(short);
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
        requirements: Vec::new(),
        metadata: Extra::new(),
    };
    let (_, path) = Builder::new(header).write_into(dir).unwrap();
    if let Some(key) = key {
        let mut signed = Vec::new();
        Archive::open(File::open(&path).unwrap())
            .unwrap()
            .sign(key, datetime!(2026-12-21 10:00:00 UTC), &mut signed)
            .unwrap();
        std::fs::write(&path, signed).unwrap();
    }
    path
}

/// When the tests are run, as far as verifying goes.
const NOW: OffsetDateTime = datetime!(2026-12-22 00:00:00 UTC);

fn policy() -> VerifyPolicy {
    VerifyPolicy::at(NOW)
}

/// A key that signs for `a.example`, and the trust that says so.
fn signer() -> (PrivateKey, DomainTrust) {
    let domain: orbital::opki::Domain = "a.example".parse().unwrap();
    let key = || PrivateKey::generate(Algorithm::Ed25519).unwrap();
    let (root_key, issuer_key, signer_key) = (key(), key(), key());
    let at = |name: &str| ca::Params::named(name).not_before(datetime!(2026-12-19 00:00:00 UTC));
    let root = ca::root(&domain, &root_key, at("root")).unwrap();
    let issuer = ca::issuer(&root, &root_key, &issuer_key.public_key_der(), at("issuer")).unwrap();
    let signer = ca::signer(
        &issuer,
        &issuer_key,
        &signer_key.public_key_der(),
        at("release"),
    )
    .unwrap();
    let trust = DomainTrust {
        domain: domain.clone(),
        authority: domain,
        roots: std::collections::BTreeSet::from([root.key_id()]),
        certs: vec![root, issuer, signer],
        fetched_at: NOW - Span::hours(1),
        expires_at: NOW + Span::hours(1),
    };
    (signer_key, trust)
}

/// What a test works with: a key and the trust it signs under, a directory
/// to build in, and a repository in memory that has been initialised.
struct World {
    key: PrivateKey,
    trust: DomainTrust,
    dir: tempfile::TempDir,
    store: MemoryStore,
}

impl World {
    fn new() -> World {
        let (key, trust) = signer();
        let world = World {
            key,
            trust,
            dir: tempfile::tempdir().unwrap(),
            store: MemoryStore::new(),
        };
        world.repo().init().unwrap();
        world
    }

    fn repo(&self) -> Repository<&MemoryStore> {
        repository(&self.store)
    }

    /// Delete the archives that nothing lists, however new: what is done
    /// to them once they have been unlisted for long enough.
    fn sweep(&self) {
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
        for on in ["linux-arm64", "darwin-arm64", "all-all"] {
            self.repo().gc(platform(on), later).unwrap();
        }
    }

    fn build(&self, short: &str, on: &str) -> PathBuf {
        build(self.dir.path(), short, on, Some(&self.key))
    }

    fn publish(&self, shorts: &[&str], on: &str, to: &[&str], prune: u32) {
        let archives: Vec<PathBuf> = shorts.iter().map(|short| self.build(short, on)).collect();
        self.repo()
            .publish(&archives, &channels(to), prune)
            .unwrap();
    }

    /// Refresh the copy at `kept`, with nothing left unverified.
    fn refresh(&self, on: &str, kept: &Path) -> Refresh {
        let refreshed = self
            .repo()
            .refresh(platform(on), kept, &self.trust, &policy())
            .unwrap();
        assert!(
            refreshed.unverified.is_empty(),
            "{:?}",
            refreshed.unverified
        );
        refreshed.state
    }

    /// Refresh the copy at `kept`, and say how many packages were left out.
    fn refresh_all(&self, on: &str, kept: &Path) -> usize {
        let refreshed = self
            .repo()
            .refresh(platform(on), kept, &self.trust, &policy())
            .unwrap();
        refreshed.unverified.len()
    }

    /// The keys the store has, without the marker.
    fn keys(&self) -> Vec<String> {
        keys(&self.store)
    }

    /// What reading `from` of a platform gives, after a refresh: each
    /// package written short with its channels.
    fn read(&self, on: &str, from: &[&str]) -> Vec<String> {
        let kept = self.dir.path().join(format!("cache/{on}.db"));
        if self.refresh(on, &kept) == Refresh::Absent {
            return Vec::new();
        }
        let metadata = Metadata::open_read_only(&kept).unwrap();
        let entries = metadata.entries(&channels(from)).unwrap();
        entries
            .iter()
            .map(|entry| {
                let held: Vec<&str> = entry.channels.iter().map(Channel::as_str).collect();
                format!(
                    "{}@{} {}",
                    entry.header.name,
                    entry
                        .header
                        .version
                        .to_string()
                        .replace(&format!("_{BUILT}"), ""),
                    held.join(",")
                )
            })
            .collect()
    }
}

fn repository<S>(store: S) -> Repository<S> {
    Repository::new(store, "a.example".parse().unwrap(), "main".parse().unwrap())
}

fn keys(store: &impl Store) -> Vec<String> {
    let listed = store.list(&p("")).unwrap();
    listed
        .into_iter()
        .map(|object| object.key.replace(&format!("_{BUILT}"), ""))
        .filter(|key| key != MARKER)
        .collect()
}

#[test]
fn a_repository_is_initialised_before_it_is_used() {
    let world = World::new();
    let bare = MemoryStore::new();
    let repo = repository(&bare);
    assert!(!repo.exists().unwrap());
    let archive = world.build("app@1.0.0", "linux-arm64");
    let error = repo.publish(std::slice::from_ref(&archive), &channels(&["stable"]), 0);
    assert_eq!(error.unwrap_err().code(), "no-such-repository");
    let kept = world.dir.path().join("kept.db");
    let error = repo
        .refresh(platform("linux-arm64"), &kept, &world.trust, &policy())
        .unwrap_err();
    assert_eq!(error.code(), "no-such-repository");
    assert_eq!(
        repo.yank(&id("app@1.0.0"), None).unwrap_err().code(),
        "no-such-repository"
    );
    assert!(bare.list(&p("")).unwrap().is_empty());

    repo.init().unwrap();
    assert!(repo.exists().unwrap());
    assert_eq!(bare.size(&ObjectKey::marker()).unwrap(), Size::Known(0));
    repo.publish(&[archive], &channels(&["stable"]), 0).unwrap();
    assert_eq!(
        keys(&bare),
        [
            "linux-arm64/app@1.0.0-linux-arm64.opkg",
            "linux-arm64/metadata.db.zst"
        ]
    );

    // a repository that is there is not made again, and nothing of it is
    // deleted: emptying it is asked for apart
    assert_eq!(repo.init().unwrap_err().code(), "repository-exists");
    assert_eq!(keys(&bare).len(), 2);
    repo.reset().unwrap();
    assert!(keys(&bare).is_empty());
    assert!(repo.exists().unwrap());
    repo.publish(
        &[world.build("app@1.0.0", "linux-arm64")],
        &channels(&["stable"]),
        0,
    )
    .unwrap();
}

#[test]
fn a_store_that_is_no_repository_is_left_as_it_is() {
    let world = World::new();
    let theirs = MemoryStore::new();
    let other = world.dir.path().join("somebody-elses");
    std::fs::write(&other, "not ours").unwrap();
    theirs.write(&k("backups/2026.tar"), &other).unwrap();
    let repo = repository(&theirs);

    // one is not made over what is in it, and it is not emptied either
    assert_eq!(repo.init().unwrap_err().code(), "invalid-repository");
    assert_eq!(repo.reset().unwrap_err().code(), "no-such-repository");
    assert_eq!(keys(&theirs), ["backups/2026.tar"]);
    assert!(!repo.exists().unwrap());
}

#[test]
fn packages_are_published_by_platform() {
    let world = World::new();
    let archives = [
        world.build("app@1.0.0", "linux-arm64"),
        world.build("app@1.0.0", "darwin-arm64"),
        world.build("lib@2.0.0", "all-all"),
        world.build("app@2.0.0", "linux-arm64"),
    ];
    let published = world
        .repo()
        .publish(&archives, &channels(&["stable"]), 0)
        .unwrap();
    let summary: Vec<(String, Vec<Id>)> = published
        .iter()
        .map(|platform| (platform.platform.to_string(), platform.added.clone()))
        .collect();
    assert_eq!(
        summary,
        [
            ("all-all".to_string(), vec![id("lib@2.0.0")]),
            ("darwin-arm64".to_string(), vec![id("app@1.0.0")]),
            (
                "linux-arm64".to_string(),
                vec![id("app@1.0.0"), id("app@2.0.0")]
            ),
        ]
    );
    assert_eq!(
        world.keys(),
        [
            "all-all/lib@2.0.0-all-all.opkg",
            "all-all/metadata.db.zst",
            "darwin-arm64/app@1.0.0-darwin-arm64.opkg",
            "darwin-arm64/metadata.db.zst",
            "linux-arm64/app@1.0.0-linux-arm64.opkg",
            "linux-arm64/app@2.0.0-linux-arm64.opkg",
            "linux-arm64/metadata.db.zst",
        ]
    );
    assert_eq!(
        world.read(&k("linux-arm64"), &["stable"]),
        ["app@1.0.0 stable", "app@2.0.0 stable"]
    );
    assert_eq!(world.read(&k("all-all"), &["stable"]), ["lib@2.0.0 stable"]);
    assert!(world.read(&k("linux-x8664"), &["stable"]).is_empty());

    // publishing what is there again says so, and puts it in a new channel
    let again = world
        .repo()
        .publish(&archives[..1], &channels(&["dev"]), 0)
        .unwrap();
    assert_eq!(again[0].had, [id("app@1.0.0")]);
    assert!(again[0].added.is_empty());
    assert_eq!(
        world.read(&k("linux-arm64"), &["dev"]),
        ["app@1.0.0 dev,stable"]
    );
}

#[test]
fn what_cannot_be_published_changes_nothing() {
    let world = World::new();
    world.publish(&["app@1.0.0"], "linux-arm64", &["stable"], 0);
    let before = world.keys();

    let unsigned = build(world.dir.path(), "lib@1.0.0", "linux-arm64", None);
    let error = world.repo().publish(&[unsigned], &channels(&["stable"]), 0);
    assert_eq!(error.unwrap_err().code(), "no-signature");

    let archive = world.build("lib@1.0.0", "linux-arm64");
    let error = world.repo().publish(std::slice::from_ref(&archive), &[], 0);
    assert_eq!(error.unwrap_err().code(), "invalid-channel");

    let other: Repository<&MemoryStore> = Repository::new(
        &world.store,
        "b.example".parse().unwrap(),
        "main".parse().unwrap(),
    );
    let error = other.publish(&[archive], &channels(&["stable"]), 0);
    assert_eq!(error.unwrap_err().code(), "invalid-metadata");

    // a package under the id of another, which the second archive is
    let good = world.build("tool@1.0.0", "linux-arm64");
    let scratch = tempfile::tempdir().unwrap();
    let mut changed = Header::from_json(
        Archive::open(File::open(world.build("app@1.0.0", "linux-arm64")).unwrap())
            .unwrap()
            .manifest()
            .header()
            .to_json()
            .unwrap()
            .as_bytes(),
    )
    .unwrap();
    changed.summary = "not the same".to_string();
    let (_, path) = Builder::new(changed).write_into(scratch.path()).unwrap();
    let mut signed = Vec::new();
    Archive::open(File::open(&path).unwrap())
        .unwrap()
        .sign(&world.key, datetime!(2026-12-21 10:00:00 UTC), &mut signed)
        .unwrap();
    std::fs::write(&path, signed).unwrap();
    let error = world
        .repo()
        .publish(&[good, path], &channels(&["stable"]), 0);
    assert_eq!(error.unwrap_err().code(), "conflict");

    assert_eq!(world.keys(), before);
    assert_eq!(
        world.read(&k("linux-arm64"), &["stable"]),
        ["app@1.0.0 stable"]
    );
}

#[test]
fn pruning_deletes_the_archives_of_what_it_removes() {
    let world = World::new();
    world.publish(&["app@1.0.0", "app@2.0.0"], "linux-arm64", &["stable"], 0);
    world.publish(&["app@3.0.0"], "linux-arm64", &["stable"], 2);
    // what was pruned is not listed, and its archive is there until it has
    // been unlisted for long enough
    assert_eq!(world.read(&k("linux-arm64"), &["stable"]).len(), 2);
    assert_eq!(world.keys().len(), 4);
    world.sweep();
    assert_eq!(
        world.keys(),
        [
            "linux-arm64/app@2.0.0-linux-arm64.opkg",
            "linux-arm64/app@3.0.0-linux-arm64.opkg",
            "linux-arm64/metadata.db.zst",
        ]
    );

    // one that is older than what is kept is published and pruned at once
    let old = world.build("app@1.5.0", "linux-arm64");
    let published = world
        .repo()
        .publish(&[old], &channels(&["stable"]), 2)
        .unwrap();
    assert!(published[0].added.is_empty());
    assert_eq!(published[0].removed, [id("app@1.5.0")]);
    assert_eq!(world.keys().len(), 3);

    world.publish(&["app@1.0.0", "app@2.0.0"], "darwin-arm64", &["stable"], 0);
    let pruned = world.repo().prune(1, None).unwrap();
    let removed: Vec<(String, Vec<Id>)> = pruned
        .iter()
        .map(|changed| (changed.platform.to_string(), changed.removed.clone()))
        .collect();
    assert_eq!(
        removed,
        [
            ("darwin-arm64".to_string(), vec![id("app@1.0.0")]),
            ("linux-arm64".to_string(), vec![id("app@2.0.0")]),
        ]
    );
    assert!(pruned.iter().all(|changed| changed.changed));
    world.sweep();
    assert_eq!(
        world.keys(),
        [
            "darwin-arm64/app@2.0.0-darwin-arm64.opkg",
            "darwin-arm64/metadata.db.zst",
            "linux-arm64/app@3.0.0-linux-arm64.opkg",
            "linux-arm64/metadata.db.zst",
        ]
    );
}

#[test]
fn channels_and_yanking_are_for_every_platform_or_the_ones_named() {
    let world = World::new();
    world.publish(&["app@1.0.0"], "linux-arm64", &["dev"], 0);
    world.publish(&["app@1.0.0", "lib@1.0.0"], "darwin-arm64", &["dev"], 0);
    let repo = world.repo();
    let stable = &channels(&["stable"])[0];
    let dev = &channels(&["dev"])[0];
    let app = id("app@1.0.0");

    // on one platform
    let linux = [platform("linux-arm64")];
    repo.add_to_channel(&app, stable, Some(&linux)).unwrap();
    assert_eq!(
        world.read(&k("linux-arm64"), &["stable"]),
        ["app@1.0.0 dev,stable"]
    );
    assert!(world.read(&k("darwin-arm64"), &["stable"]).is_empty());

    // on every platform that has it
    let changed = repo.add_to_channel(&app, stable, None).unwrap();
    assert_eq!(changed.len(), 2);
    assert_eq!(
        world.read(&k("darwin-arm64"), &["stable"]),
        ["app@1.0.0 dev,stable"]
    );

    // lib is on one platform only
    assert_eq!(
        repo.add_to_channel(&id("lib@1.0.0"), stable, None)
            .unwrap()
            .len(),
        1
    );
    let error = repo.add_to_channel(&id("lib@1.0.0"), stable, Some(&linux));
    assert_eq!(error.unwrap_err().code(), "no-such-package");
    let error = repo.add_to_channel(&id("lib@9.0.0"), stable, None);
    assert_eq!(error.unwrap_err().code(), "no-such-package");
    let none = [platform("linux-x8664")];
    let error = repo.yank(&app, Some(&none));
    assert_eq!(error.unwrap_err().code(), "no-such-package");

    // nothing is published to no channel, and that is said of no package too
    let error = repo.publish(&[], &[], 0);
    assert_eq!(error.unwrap_err().code(), "invalid-channel");

    // taken from one channel it stays, and from its last it goes
    let taken = repo.remove_from_channel(&app, dev, None).unwrap();
    assert!(taken[0].changed);
    assert_eq!(
        world.read(&k("linux-arm64"), &["dev", "stable"]),
        ["app@1.0.0 stable"]
    );
    // from a channel it is not in, nothing is changed and nothing written
    let again = repo.remove_from_channel(&app, dev, None).unwrap();
    assert!(!again[0].changed);
    assert!(again[0].removed.is_empty());
    let changed = repo
        .remove_from_channel(&app, stable, Some(&linux))
        .unwrap();
    assert_eq!(changed[0].removed, std::slice::from_ref(&app));
    world.sweep();
    assert_eq!(
        world
            .keys()
            .iter()
            .filter(|key| key.starts_with("linux-arm64/app"))
            .count(),
        0
    );

    // yanked from the platform that still has it, and not published again
    let changed = repo.yank(&app, None).unwrap();
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].platform, platform("darwin-arm64"));
    assert_eq!(
        world.keys(),
        [
            "darwin-arm64/lib@1.0.0-darwin-arm64.opkg",
            "darwin-arm64/metadata.db.zst",
            "linux-arm64/metadata.db.zst",
        ]
    );
    let again = world.build("app@1.0.0", "darwin-arm64");
    let error = repo.publish(&[again], &channels(&["dev"]), 0);
    assert_eq!(error.unwrap_err().code(), "yanked");
    assert_eq!(world.keys().len(), 3);
    // on linux it was taken from its channels, which leaves no record
    world.publish(&["app@1.0.0"], "linux-arm64", &["dev"], 0);
    assert_eq!(world.read(&k("linux-arm64"), &["dev"]), ["app@1.0.0 dev"]);
}

#[test]
fn gc_deletes_old_archives_that_are_not_listed() {
    let world = World::new();
    world.publish(&["app@1.0.0"], "linux-arm64", &["stable"], 0);
    let stray = world.build("app@2.0.0", "linux-arm64");
    for name in ["old", "new"] {
        let key = format!("linux-arm64/{name}@1.0.0_{BUILT}-linux-arm64.opkg");
        world.store.write(&k(&key), &stray).unwrap();
    }
    let now = SystemTime::now();
    let day = Duration::from_secs(86_400);
    world.store.set_modified(
        &k(&format!("linux-arm64/old@1.0.0_{BUILT}-linux-arm64.opkg")),
        now - 2 * day,
    );
    world.store.set_modified(
        &k(&format!("linux-arm64/app@1.0.0_{BUILT}-linux-arm64.opkg")),
        now - 2 * day,
    );
    world
        .store
        .set_modified(&k("linux-arm64/metadata.db.zst"), now - 2 * day);

    let deleted = world.repo().gc(platform("linux-arm64"), now - day).unwrap();
    assert_eq!(
        deleted,
        [format!("linux-arm64/old@1.0.0_{BUILT}-linux-arm64.opkg")]
    );
    assert_eq!(
        world.keys(),
        [
            "linux-arm64/app@1.0.0-linux-arm64.opkg",
            "linux-arm64/metadata.db.zst",
            "linux-arm64/new@1.0.0-linux-arm64.opkg",
        ]
    );
    // a platform with no metadata lists nothing
    assert!(
        world
            .repo()
            .gc(platform("all-all"), now)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_refresh_fetches_only_what_changed() {
    let world = World::new();
    let repo = world.repo();
    let linux = platform("linux-arm64");
    let kept = world.dir.path().join("cache/linux-arm64.db");

    assert_eq!(world.refresh("linux-arm64", &kept), Refresh::Absent);
    assert!(!kept.exists());

    world.publish(&["app@1.0.0"], "linux-arm64", &["stable"], 0);
    assert_eq!(world.refresh("linux-arm64", &kept), Refresh::Changed);
    assert_eq!(world.refresh("linux-arm64", &kept), Refresh::Unchanged);
    world.publish(&["app@2.0.0"], "linux-arm64", &["stable"], 0);
    assert_eq!(world.refresh("linux-arm64", &kept), Refresh::Changed);
    let metadata = Metadata::open_read_only(&kept).unwrap();
    assert_eq!(metadata.len().unwrap(), 2);
    drop(metadata);

    // a copy that was lost is fetched again, whatever the tag says
    std::fs::remove_file(&kept).unwrap();
    assert_eq!(world.refresh("linux-arm64", &kept), Refresh::Changed);

    // metadata of another repository does not take the place of what is kept
    let other_store = MemoryStore::new();
    let other: Repository<&MemoryStore> = Repository::new(
        &other_store,
        "a.example".parse().unwrap(),
        "other".parse().unwrap(),
    );
    other.init().unwrap();
    other
        .publish(
            &[world.build("app@9.0.0", "linux-arm64")],
            &channels(&["stable"]),
            0,
        )
        .unwrap();
    let packed = world.dir.path().join("other.zst");
    let mut out = File::create(&packed).unwrap();
    other_store
        .read_versioned(&k("linux-arm64/metadata.db.zst"), None, &mut out)
        .unwrap();
    out.flush().unwrap();
    world
        .store
        .write(&k("linux-arm64/metadata.db.zst"), &packed)
        .unwrap();
    assert_eq!(
        repo.refresh(linux, &kept, &world.trust, &policy())
            .unwrap_err()
            .code(),
        "invalid-metadata"
    );
    assert_eq!(Metadata::open_read_only(&kept).unwrap().len().unwrap(), 2);

    // and neither does what is not metadata at all
    let junk = world.dir.path().join("junk");
    std::fs::write(&junk, b"not zstd").unwrap();
    world
        .store
        .write(&k("linux-arm64/metadata.db.zst"), &junk)
        .unwrap();
    assert_eq!(
        repo.refresh(linux, &kept, &world.trust, &policy())
            .unwrap_err()
            .code(),
        "invalid-metadata"
    );

    // when a platform's metadata goes, so does the copy
    world
        .store
        .delete(&k("linux-arm64/metadata.db.zst"))
        .unwrap();
    assert_eq!(world.refresh("linux-arm64", &kept), Refresh::Absent);
    assert!(!kept.exists());
}

#[test]
fn a_package_is_fetched_and_is_the_one_listed() {
    let world = World::new();
    let repo = world.repo();
    let archive = world.build("app@1.0.0", "linux-arm64");
    repo.publish(std::slice::from_ref(&archive), &channels(&["stable"]), 0)
        .unwrap();
    world.publish(&["lib@1.0.0"], "linux-arm64", &["stable"], 0);
    let kept = world.dir.path().join("cache/linux-arm64.db");
    world.refresh("linux-arm64", &kept);
    let metadata = Metadata::open_read_only(&kept).unwrap();
    let app = metadata.get(&id("app@1.0.0")).unwrap().unwrap();
    let lib = metadata.get(&id("lib@1.0.0")).unwrap().unwrap();

    let into = world.dir.path().join("packages");
    let fetched = repo.fetch(&app, &into).unwrap();
    assert_eq!(
        std::fs::read(&fetched).unwrap(),
        std::fs::read(&archive).unwrap()
    );
    assert_eq!(
        fetched.file_name().unwrap().to_str().unwrap(),
        format!("app@1.0.0_{BUILT}-linux-arm64.opkg")
    );
    // one that is there is not fetched again: the store no longer has it
    let key = format!("linux-arm64/app@1.0.0_{BUILT}-linux-arm64.opkg");
    world.store.delete(&k(&key)).unwrap();
    assert_eq!(repo.fetch(&app, &into).unwrap(), fetched);
    // one that is there and is not the package is
    std::fs::write(&fetched, b"something else").unwrap();
    assert_eq!(
        repo.fetch(&app, &into).unwrap_err().code(),
        "no-such-package"
    );

    // what the repository has under a package's key is another package
    let lib_key = format!("linux-arm64/lib@1.0.0_{BUILT}-linux-arm64.opkg");
    world.store.write(&k(&lib_key), &archive).unwrap();
    assert_eq!(
        repo.fetch(&lib, &into).unwrap_err().code(),
        "invalid-archive"
    );
    assert!(
        !into
            .join(format!("lib@1.0.0_{BUILT}-linux-arm64.opkg"))
            .exists()
    );
}

/// A store in which another publisher gets in first: before each of the
/// first `races` writes of metadata on a condition, `other` is run.
struct Raced<'a> {
    inner: &'a MemoryStore,
    races: Cell<usize>,
    other: &'a dyn Fn(usize),
}

impl Source for Raced<'_> {
    fn read_versioned(
        &self,
        key: &ObjectKey,
        known: Option<&Tag>,
        to: &mut dyn Write,
    ) -> orbital::Result<orbital::repository::Got> {
        self.inner.read_versioned(key, known, to)
    }

    fn read(&self, key: &ObjectKey, to: &mut dyn Write) -> orbital::Result<bool> {
        self.inner.read(key, to)
    }

    fn size(&self, key: &ObjectKey) -> orbital::Result<Size> {
        self.inner.size(key)
    }
}

impl Store for Raced<'_> {
    fn write(&self, key: &ObjectKey, from: &Path) -> orbital::Result<()> {
        self.inner.write(key, from)
    }

    fn write_if(&self, key: &ObjectKey, from: &Path, when: &When) -> orbital::Result<Wrote> {
        if self.races.get() > 0 {
            self.races.set(self.races.get() - 1);
            (self.other)(self.races.get());
        }
        self.inner.write_if(key, from, when)
    }

    fn delete(&self, key: &ObjectKey) -> orbital::Result<()> {
        self.inner.delete(key)
    }

    fn list(&self, prefix: &Prefix) -> orbital::Result<Vec<Object>> {
        self.inner.list(prefix)
    }
}

#[test]
fn a_publisher_that_loses_a_race_does_its_work_over() {
    let world = World::new();
    world.publish(&["app@1.0.0"], "linux-arm64", &["stable"], 0);
    let theirs = world.build("lib@1.0.0", "linux-arm64");
    let other = |_: usize| {
        world
            .repo()
            .publish(std::slice::from_ref(&theirs), &channels(&["dev"]), 0)
            .unwrap();
    };
    let raced = Raced {
        inner: &world.store,
        races: Cell::new(1),
        other: &other,
    };
    let ours = world.build("app@2.0.0", "linux-arm64");
    let published = repository(&raced)
        .publish(&[ours], &channels(&["stable"]), 0)
        .unwrap();
    assert_eq!(published[0].added, [id("app@2.0.0")]);
    // nothing of either publisher is lost
    assert_eq!(
        world.read(&k("linux-arm64"), &["dev", "stable"]),
        ["app@1.0.0 stable", "app@2.0.0 stable", "lib@1.0.0 dev"]
    );

    // the first metadata of a platform is raced for too
    let first = world.build("app@1.0.0", "darwin-arm64");
    let other = |_: usize| {
        world
            .repo()
            .publish(std::slice::from_ref(&first), &channels(&["dev"]), 0)
            .unwrap();
    };
    let raced = Raced {
        inner: &world.store,
        races: Cell::new(1),
        other: &other,
    };
    let ours = world.build("lib@1.0.0", "darwin-arm64");
    repository(&raced)
        .publish(&[ours], &channels(&["stable"]), 0)
        .unwrap();
    assert_eq!(
        world.read(&k("darwin-arm64"), &["dev", "stable"]),
        ["app@1.0.0 dev", "lib@1.0.0 stable"]
    );

    // a yank that is raced yanks what the other publisher left
    let other = |_: usize| {
        world.publish(&["tool@1.0.0"], "linux-arm64", &["dev"], 0);
    };
    let raced = Raced {
        inner: &world.store,
        races: Cell::new(1),
        other: &other,
    };
    repository(&raced).yank(&id("app@1.0.0"), None).unwrap();
    assert_eq!(
        world.read(&k("linux-arm64"), &["dev", "stable"]),
        ["app@2.0.0 stable", "lib@1.0.0 dev", "tool@1.0.0 dev"]
    );
}

#[test]
fn a_publisher_that_always_loses_gives_up() {
    let world = World::new();
    world.publish(&["app@1.0.0"], "linux-arm64", &["stable"], 0);
    let other = |turn: usize| {
        world.publish(&[&format!("lib@{turn}.0.0")], "linux-arm64", &["dev"], 0);
    };
    let raced = Raced {
        inner: &world.store,
        races: Cell::new(100),
        other: &other,
    };
    let ours = world.build("app@2.0.0", "linux-arm64");
    let error = repository(&raced)
        .publish(&[ours], &channels(&["stable"]), 0)
        .unwrap_err();
    assert_eq!(error.code(), "busy");
    // five tries, and the repository reads as the others left it
    assert_eq!(raced.races.get(), 95);
    assert_eq!(
        world.read(&k("linux-arm64"), &["stable"]),
        ["app@1.0.0 stable"]
    );
    assert_eq!(world.read(&k("linux-arm64"), &["dev"]).len(), 5);
}

/// What every store does.
fn a_store(store: &impl Store, dir: &Path) {
    let file = |name: &str, contents: &str| {
        let path = dir.join(name);
        std::fs::write(&path, contents).unwrap();
        path
    };
    let read = |key: &str, known: Option<&Tag>| {
        let mut out = Vec::new();
        let got = store.read_versioned(&k(key), known, &mut out).unwrap();
        (got, String::from_utf8(out).unwrap())
    };
    use orbital::repository::Got;

    assert_eq!(read("a/one", None), (Got::Missing, String::new()));
    assert_eq!(store.size(&k("a/one")).unwrap(), Size::Missing);
    store.delete(&k("a/one")).unwrap();

    // a plain write and a plain read, with no version
    store.write(&k("a/one"), &file("1", "first")).unwrap();
    let mut plain = Vec::new();
    assert!(store.read(&k("a/one"), &mut plain).unwrap());
    assert_eq!(plain, b"first");
    assert!(!store.read(&k("a/none"), &mut plain).unwrap());
    let (got, contents) = read("a/one", None);
    let Got::Found(Some(first)) = got else {
        panic!("{got:?}")
    };
    assert_eq!(contents, "first");
    assert_eq!(read("a/one", Some(&first)), (Got::Unchanged, String::new()));
    assert_eq!(store.size(&k("a/one")).unwrap(), Size::Known(5));

    // written only if it is absent, or as it was read
    assert_eq!(
        store
            .write_if(&k("a/one"), &file("2", "second"), &When::Absent)
            .unwrap(),
        Wrote::Conflict
    );
    let stale = Tag("stale".to_string());
    assert_eq!(
        store
            .write_if(&k("a/one"), &file("2", "second"), &When::Is(stale))
            .unwrap(),
        Wrote::Conflict
    );
    assert_eq!(read("a/one", None).1, "first");
    assert_eq!(
        store
            .write_if(&k("a/one"), &file("2", "second"), &When::Is(first.clone()))
            .unwrap(),
        Wrote::Written
    );
    // which version it then is is read, and not said by the write
    let Got::Found(Some(second)) = read("a/one", None).0 else {
        panic!()
    };
    assert_ne!(first, second);
    assert_eq!(
        read("a/one", Some(&first)),
        (Got::Found(Some(second.clone())), "second".to_string())
    );
    assert_eq!(
        store
            .write_if(&k("a/one"), &file("3", "third"), &When::Is(first))
            .unwrap(),
        Wrote::Conflict
    );
    assert!(
        store
            .write_if(&k("b/two"), &file("3", "third"), &When::Absent)
            .unwrap()
            == Wrote::Written
    );
    assert_eq!(
        store
            .write_if(&k("b/two"), &file("3", "third"), &When::Absent)
            .unwrap(),
        Wrote::Conflict
    );
    store.write(&k("a/three"), &file("4", "")).unwrap();

    let listed = |prefix: &str| -> Vec<(String, u64)> {
        let objects = store.list(&p(prefix)).unwrap();
        objects
            .into_iter()
            .map(|object| (object.key.to_string(), object.size))
            .collect()
    };
    assert_eq!(
        listed(""),
        [
            ("a/one".to_string(), 6),
            ("a/three".to_string(), 0),
            ("b/two".to_string(), 5)
        ]
    );
    assert_eq!(listed("b/"), [("b/two".to_string(), 5)]);
    assert!(listed("c/").is_empty());

    store.delete(&k("a/one")).unwrap();
    assert_eq!(read("a/one", Some(&second)).0, Got::Missing);
    for key in ["", "/a", "a//b", "a/../b", "a/.", "a\\b"] {
        assert_eq!(ObjectKey::new(key).unwrap_err().code(), "io", "{key:?}");
    }
}

#[test]
fn a_store_in_memory() {
    let dir = tempfile::tempdir().unwrap();
    a_store(&MemoryStore::new(), dir.path());
}

#[test]
fn a_store_in_a_directory() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("not/there/yet");
    a_store(&FsStore::new(&root), dir.path());
    // the lock a writer takes is not an object
    assert!(root.join("a/.lock").exists());
}

#[test]
fn a_repository_in_a_directory() {
    let dir = tempfile::tempdir().unwrap();
    let (key, trust) = signer();
    let store = FsStore::new(dir.path().join("repos/a.example/main"));
    let repo = repository(&store);
    repo.init().unwrap();
    let work = dir.path().join("work");
    std::fs::create_dir(&work).unwrap();
    let archives = [
        build(&work, "app@1.0.0", "linux-arm64", Some(&key)),
        build(&work, "app@2.0.0", "linux-arm64", Some(&key)),
    ];
    repo.publish(&archives, &channels(&["stable"]), 0).unwrap();
    repo.prune(1, None).unwrap();
    assert_eq!(keys(&store).len(), 3);
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
    repo.gc(platform("linux-arm64"), later).unwrap();
    assert_eq!(
        keys(&store),
        [
            "linux-arm64/app@2.0.0-linux-arm64.opkg",
            "linux-arm64/metadata.db.zst"
        ]
    );
    let kept = dir.path().join("cache/linux-arm64.db");
    let linux = platform("linux-arm64");
    assert_eq!(
        repo.refresh(linux, &kept, &trust, &policy()).unwrap().state,
        Refresh::Changed
    );
    assert_eq!(
        repo.refresh(linux, &kept, &trust, &policy()).unwrap().state,
        Refresh::Unchanged
    );
    let metadata = Metadata::open_read_only(&kept).unwrap();
    let entry = metadata.get(&id("app@2.0.0")).unwrap().unwrap();
    let fetched = repo.fetch(&entry, &dir.path().join("packages")).unwrap();
    assert_eq!(
        std::fs::read(fetched).unwrap(),
        std::fs::read(&archives[1]).unwrap()
    );

    // what is not a repository is not written to
    let elsewhere = repository(FsStore::new(dir.path().join("repos/a.example/typo")));
    let error = elsewhere
        .publish(&archives, &channels(&["stable"]), 0)
        .unwrap_err();
    assert_eq!(error.code(), "no-such-repository");
    assert!(!dir.path().join("repos/a.example/typo").exists());
}

#[test]
fn publishers_in_a_directory_at_once_lose_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (key, trust) = signer();
    let store = FsStore::new(dir.path().join("repo"));
    repository(&store).init().unwrap();
    let work = dir.path().join("work");
    std::fs::create_dir(&work).unwrap();
    let archives: Vec<PathBuf> = (0..4)
        .map(|n| build(&work, &format!("p{n}@1.0.0"), "linux-arm64", Some(&key)))
        .collect();
    std::thread::scope(|scope| {
        for archive in &archives {
            let store = store.clone();
            scope.spawn(move || {
                // each may lose a few times, and four cannot all lose five
                let repo = repository(store);
                let stable = channels(&["stable"]);
                while let Err(error) = repo.publish(std::slice::from_ref(archive), &stable, 0) {
                    assert_eq!(error.code(), "busy");
                }
            });
        }
    });
    let kept = dir.path().join("kept.db");
    repository(&store)
        .refresh(platform("linux-arm64"), &kept, &trust, &policy())
        .unwrap();
    assert_eq!(Metadata::open_read_only(&kept).unwrap().len().unwrap(), 4);
}

#[test]
fn a_refresh_verifies_headers_and_leaves_out_what_does_not_verify() {
    let world = World::new();
    let repo = world.repo();
    let linux = platform("linux-arm64");
    let kept = world.dir.path().join("cache/linux-arm64.db");
    let stable = channels(&["stable"]);

    // one package by the publisher's key, and one by a key nobody knows
    let (stranger, other_trust) = signer();
    let forged = build(
        world.dir.path(),
        "evil@1.0.0",
        "linux-arm64",
        Some(&stranger),
    );
    repo.publish(
        &[world.build("app@1.0.0", "linux-arm64"), forged],
        &stable,
        0,
    )
    .unwrap();
    let refreshed = repo.refresh(linux, &kept, &world.trust, &policy()).unwrap();
    assert_eq!(refreshed.state, Refresh::Changed);
    assert_eq!(refreshed.unverified.len(), 1);
    assert_eq!(refreshed.unverified[0].id, id("evil@1.0.0"));
    assert_eq!(refreshed.unverified[0].why.code(), "no-valid-signature");
    // what is kept has only what verified
    let listed = |kept: &Path| -> Vec<String> {
        let metadata = Metadata::open_read_only(kept).unwrap();
        let entries = metadata.entries(&stable).unwrap();
        entries
            .iter()
            .map(|entry| entry.header.name.to_string())
            .collect()
    };
    assert_eq!(listed(&kept), ["app"]);
    // while something is left out, it is tried and said again each time
    let again = repo.refresh(linux, &kept, &world.trust, &policy()).unwrap();
    assert_eq!(again.state, Refresh::Changed);
    assert_eq!(again.unverified.len(), 1);

    // What was verified is not verified again. With a clock from before
    // anything was signed, a signature is dated in the future and fails:
    // the new package does, and the one that is kept is not looked at.
    world.publish(&["lib@1.0.0"], "linux-arm64", &["stable"], 0);
    let mut early = VerifyPolicy::at(datetime!(2026-12-21 00:00:00 UTC));
    early.max_trust_age = Some(Span::days(30));
    let refreshed = repo.refresh(linux, &kept, &world.trust, &early).unwrap();
    let ids: Vec<&Id> = refreshed.unverified.iter().map(|left| &left.id).collect();
    assert_eq!(ids, [&id("evil@1.0.0"), &id("lib@1.0.0")]);
    assert_eq!(listed(&kept), ["app"]);
    // a copy that is gone has nothing verified
    std::fs::remove_file(&kept).unwrap();
    let refreshed = repo.refresh(linux, &kept, &world.trust, &early).unwrap();
    assert_eq!(refreshed.unverified.len(), 3);
    assert!(listed(&kept).is_empty());
    assert_eq!(world.refresh_all("linux-arm64", &kept), 1);
    assert_eq!(listed(&kept), ["app", "lib"]);

    // Another trust is another answer: the copy is fetched and verified
    // again though the repository has not changed.
    let mut grown = world.trust.clone();
    grown.certs.extend(other_trust.certs.iter().cloned());
    grown.roots.extend(other_trust.roots.iter().cloned());
    let refreshed = repo.refresh(linux, &kept, &grown, &policy()).unwrap();
    assert_eq!(refreshed.state, Refresh::Changed);
    assert!(refreshed.unverified.is_empty());
    assert_eq!(listed(&kept), ["app", "evil", "lib"]);
    // the same trust fetched again later is the same trust
    let mut later = grown.clone();
    later.fetched_at += Span::minutes(30);
    later.expires_at += Span::minutes(30);
    let refreshed = repo.refresh(linux, &kept, &later, &policy()).unwrap();
    assert_eq!(refreshed.state, Refresh::Unchanged);

    // trust that has run out, or is another publisher's, verifies nothing
    let mut expired = world.trust.clone();
    expired.expires_at = NOW - Span::minutes(1);
    let error = repo.refresh(linux, &kept, &expired, &policy()).unwrap_err();
    assert_eq!(error.code(), "trust-expired");
    let mut old = policy();
    old.max_trust_age = Some(Span::minutes(5));
    let error = repo.refresh(linux, &kept, &world.trust, &old).unwrap_err();
    assert_eq!(error.code(), "trust-too-old");
    let mut theirs = world.trust.clone();
    theirs.domain = "b.example".parse().unwrap();
    let error = repo.refresh(linux, &kept, &theirs, &policy()).unwrap_err();
    assert_eq!(error.code(), "not-of-repository");
    assert_eq!(listed(&kept), ["app", "evil", "lib"]);
}

#[test]
fn checking_says_what_is_not_listed_and_what_is_missing() {
    let world = World::new();
    let repo = world.repo();
    let linux = platform("linux-arm64");
    assert_eq!(repo.check(linux).unwrap(), Default::default());

    world.publish(
        &["app@1.0.0", "lib@1.0.0", "tool@1.0.0"],
        "linux-arm64",
        &["stable"],
        0,
    );
    assert_eq!(repo.check(linux).unwrap(), Default::default());

    let key = |short: &str| format!("linux-arm64/{short}_{BUILT}-linux-arm64.opkg");
    let stray = world.build("stray@1.0.0", "linux-arm64");
    world.store.write(&k(&key("stray@1.0.0")), &stray).unwrap();
    world.store.delete(&k(&key("lib@1.0.0"))).unwrap();
    // an archive of another size is not the package
    world
        .store
        .write(&k(&key("tool@1.0.0")), &world.dir.path().join("cache"))
        .unwrap_err();
    let short = world.dir.path().join("short");
    std::fs::write(&short, b"cut off").unwrap();
    world.store.write(&k(&key("tool@1.0.0")), &short).unwrap();

    let check = repo.check(linux).unwrap();
    assert_eq!(check.unlisted, [key("stray@1.0.0")]);
    assert_eq!(check.missing, [id("lib@1.0.0"), id("tool@1.0.0")]);
    // and nothing was changed
    assert_eq!(world.keys().len(), 4);

    // publishing what is listed again puts its archive back
    world.publish(&["lib@1.0.0", "tool@1.0.0"], "linux-arm64", &["stable"], 0);
    assert!(repo.check(linux).unwrap().missing.is_empty());
}

#[test]
fn repairing_takes_out_what_has_no_archive() {
    let world = World::new();
    let repo = world.repo();
    let linux = platform("linux-arm64");
    world.publish(
        &["app@1.0.0", "lib@1.0.0", "tool@1.0.0"],
        "linux-arm64",
        &["stable"],
        0,
    );
    world.publish(&["app@1.0.0"], "darwin-arm64", &["stable"], 0);
    // a repository with nothing wrong is not written to
    assert!(
        repo.repair(None)
            .unwrap()
            .iter()
            .all(|changed| changed.removed.is_empty())
    );

    let key = |short: &str| format!("linux-arm64/{short}_{BUILT}-linux-arm64.opkg");
    world.store.delete(&k(&key("lib@1.0.0"))).unwrap();
    let short = world.dir.path().join("short");
    std::fs::write(&short, b"cut off").unwrap();
    world.store.write(&k(&key("tool@1.0.0")), &short).unwrap();
    let stray = world.build("stray@1.0.0", "linux-arm64");
    world.store.write(&k(&key("stray@1.0.0")), &stray).unwrap();

    let repaired = repo.repair(None).unwrap();
    let removed: Vec<(String, Vec<Id>)> = repaired
        .iter()
        .map(|changed| (changed.platform.to_string(), changed.removed.clone()))
        .collect();
    assert_eq!(
        removed,
        [
            ("darwin-arm64".to_string(), vec![]),
            (
                "linux-arm64".to_string(),
                vec![id("lib@1.0.0"), id("tool@1.0.0")]
            ),
        ]
    );
    // what is listed is what there is, and the archive that was cut off is gone
    assert_eq!(
        world.read(&k("linux-arm64"), &["stable"]),
        ["app@1.0.0 stable"]
    );
    assert_eq!(
        world.read(&k("darwin-arm64"), &["stable"]),
        ["app@1.0.0 stable"]
    );
    let check = repo.check(linux).unwrap();
    assert!(check.missing.is_empty());
    // one way: what is not listed is not put in, and is left for gc, as
    // the archive that was cut off is
    assert_eq!(check.unlisted, [key("stray@1.0.0"), key("tool@1.0.0")]);

    // what was taken out was not yanked, and is published again
    world.publish(&["lib@1.0.0"], "linux-arm64", &["dev"], 0);
    assert_eq!(world.read(&k("linux-arm64"), &["dev"]), ["lib@1.0.0 dev"]);

    // on a platform that is named
    world
        .store
        .delete(&k(&format!(
            "darwin-arm64/app@1.0.0_{BUILT}-darwin-arm64.opkg"
        )))
        .unwrap();
    assert_eq!(repo.repair(Some(&[linux])).unwrap()[0].removed, []);
    assert_eq!(
        world.read(&k("darwin-arm64"), &["stable"]),
        ["app@1.0.0 stable"]
    );
    let darwin = platform("darwin-arm64");
    assert_eq!(
        repo.repair(Some(&[darwin])).unwrap()[0].removed,
        [id("app@1.0.0")]
    );
    assert!(world.read(&k("darwin-arm64"), &["stable"]).is_empty());
}

/// A repository in a directory that the Go implementation reads, and one it
/// wrote that is read here. Run by hand, and by the Interop workflow of
/// orbital-go, with a directory the two share:
///
///     ORBITAL_INTEROP=/tmp/x cargo test --test repositories -- --ignored interop_write
///     (in orbital-go) ORBITAL_INTEROP=/tmp/x go test ./repository/ -run Interop
///     ORBITAL_INTEROP=/tmp/x cargo test --test repositories -- --ignored interop_read
mod interop {
    use super::*;

    fn shared(side: &str) -> PathBuf {
        let dir = std::env::var("ORBITAL_INTEROP").expect("ORBITAL_INTEROP names a directory");
        Path::new(&dir).join(side)
    }

    #[test]
    #[ignore = "writes where ORBITAL_INTEROP says"]
    fn interop_write() {
        let dir = shared("rust");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (key, trust) = signer();
        std::fs::write(dir.join("trust.json"), trust.to_json()).unwrap();
        let repo = repository(FsStore::new(dir.join("repo/a.example/main")));
        repo.init().unwrap();
        let work = tempfile::tempdir().unwrap();
        let archives = [
            build(work.path(), "app@1.0.0", "linux-arm64", Some(&key)),
            build(work.path(), "app@2.0.0", "linux-arm64", Some(&key)),
            build(work.path(), "lib@1.0.0", "all-all", Some(&key)),
        ];
        repo.publish(&archives, &channels(&["stable"]), 0).unwrap();
        repo.add_to_channel(&id("app@2.0.0"), &channels(&["dev"])[0], None)
            .unwrap();
        repo.yank(&id("app@1.0.0"), None).unwrap();
    }

    /// Read the repository `side` wrote: what `stable` of linux-arm64 has,
    /// with the names of what did not verify, having fetched and checked
    /// every package that did.
    fn read(side: &str) -> (Vec<String>, Vec<String>) {
        let dir = shared(side);
        let trust =
            DomainTrust::from_json(&std::fs::read_to_string(dir.join("trust.json")).unwrap())
                .unwrap();
        let repo = repository(FsStore::new(dir.join("repo/a.example/main")));
        let kept = tempfile::tempdir().unwrap();
        let kept_at = kept.path().join("linux-arm64.db");
        let refreshed = repo
            .refresh(platform("linux-arm64"), &kept_at, &trust, &policy())
            .unwrap();
        let unverified = refreshed
            .unverified
            .iter()
            .map(|left| left.id.name().name.to_string())
            .collect();
        let metadata = Metadata::open_read_only(&kept_at).unwrap();
        let mut listed = Vec::new();
        for entry in metadata.entries(&channels(&["stable"])).unwrap() {
            let fetched = repo.fetch(&entry, kept.path()).unwrap();
            let mut archive = Archive::open(File::open(fetched).unwrap()).unwrap();
            archive.manifest().verify(&trust, &policy()).unwrap();
            archive.check_contents().unwrap();
            let held: Vec<&str> = entry.channels.iter().map(Channel::as_str).collect();
            listed.push(format!("{} {}", entry.header.id().unwrap(), held.join(",")));
        }
        assert_eq!(metadata.yanked().unwrap(), [id("app@1.0.0")], "{side}");
        (listed, unverified)
    }

    #[test]
    #[ignore = "reads where ORBITAL_INTEROP says"]
    fn interop_read() {
        // what Go wrote
        let (listed, unverified) = read("go");
        assert_eq!(listed, [format!("{} dev,stable", id("app@2.0.0"))]);
        assert!(unverified.is_empty());
        // what this wrote, and Go then published a package of its own to:
        // its key is not in this trust, so its package is left out
        let (listed, unverified) = read("rust");
        assert_eq!(listed, [format!("{} dev,stable", id("app@2.0.0"))]);
        assert_eq!(unverified, ["tool"]);
    }
}

/// A store in which something else happens once, straight after the next
/// change to metadata is written: what another publisher does in between.
struct Between<'a> {
    store: &'a MemoryStore,
    then: std::cell::RefCell<Option<Box<dyn FnOnce() + 'a>>>,
}

impl Source for Between<'_> {
    fn read(&self, key: &ObjectKey, to: &mut dyn std::io::Write) -> orbital::Result<bool> {
        self.store.read(key, to)
    }

    fn read_versioned(
        &self,
        key: &ObjectKey,
        known: Option<&Tag>,
        to: &mut dyn std::io::Write,
    ) -> orbital::Result<Got> {
        self.store.read_versioned(key, known, to)
    }

    fn size(&self, key: &ObjectKey) -> orbital::Result<Size> {
        self.store.size(key)
    }
}

impl Store for Between<'_> {
    fn write(&self, key: &ObjectKey, from: &Path) -> orbital::Result<()> {
        self.store.write(key, from)
    }

    fn write_if(&self, key: &ObjectKey, from: &Path, when: &When) -> orbital::Result<Wrote> {
        let written = self.store.write_if(key, from, when)?;
        if written == Wrote::Written
            && let Some(then) = self.then.borrow_mut().take()
        {
            then();
        }
        Ok(written)
    }

    fn delete(&self, key: &ObjectKey) -> orbital::Result<()> {
        self.store.delete(key)
    }

    fn list(&self, prefix: &Prefix) -> orbital::Result<Vec<Object>> {
        self.store.list(prefix)
    }
}

#[test]
fn a_build_that_is_published_again_while_it_is_removed_keeps_its_archive() {
    let world = World::new();
    let linux = platform("linux-arm64");
    let archive = world.build("app@1.0.0", "linux-arm64");
    world
        .repo()
        .publish(std::slice::from_ref(&archive), &channels(&["stable"]), 0)
        .unwrap();

    // one takes the build from its last channel. Between its metadata being
    // written and whatever it does next, another publishes the same build
    // to another channel.
    let between = Between {
        store: &world.store,
        then: std::cell::RefCell::new(Some(Box::new(|| {
            let published = world
                .repo()
                .publish(std::slice::from_ref(&archive), &channels(&["dev"]), 0)
                .unwrap();
            assert_eq!(published[0].added, [id("app@1.0.0")]);
        }))),
    };
    let removed = repository(&between)
        .remove_from_channel(&id("app@1.0.0"), &channels(&["stable"])[0], None)
        .unwrap();
    assert_eq!(removed[0].removed, [id("app@1.0.0")]);
    assert!(between.then.borrow().is_none());

    // both were done, and what was published is there to be fetched
    assert_eq!(world.read(&k("linux-arm64"), &["dev"]), ["app@1.0.0 dev"]);
    let check = world.repo().check(linux).unwrap();
    assert!(check.missing.is_empty() && check.unlisted.is_empty());
    world.sweep();
    assert!(world.repo().check(linux).unwrap().missing.is_empty());
    let kept = world.dir.path().join("cache/linux-arm64.db");
    let listed = Metadata::open_read_only(&kept).unwrap();
    let entry = listed.get(&id("app@1.0.0")).unwrap().unwrap();
    let to = world.dir.path().join("fetched");
    assert!(world.repo().fetch(&entry, &to).unwrap().is_file());
}

#[test]
fn an_archive_that_is_not_listed_is_written_again_and_not_relied_on() {
    let world = World::new();
    let linux = platform("linux-arm64");
    let archive = world.build("app@1.0.0", "linux-arm64");
    let stable = channels(&["stable"]);
    world
        .repo()
        .publish(std::slice::from_ref(&archive), &stable, 0)
        .unwrap();
    world
        .repo()
        .remove_from_channel(&id("app@1.0.0"), &stable[0], None)
        .unwrap();
    // its archive is there still, and old enough to be deleted
    let old = world.store.list(&p("linux-arm64/app")).unwrap()[0].modified;
    assert_eq!(world.repo().check(linux).unwrap().unlisted.len(), 1);

    // published again, it is written again: it is as new as its publishing
    std::thread::sleep(Duration::from_millis(20));
    world
        .repo()
        .publish(std::slice::from_ref(&archive), &stable, 0)
        .unwrap();
    let new = world.store.list(&p("linux-arm64/app")).unwrap()[0].modified;
    assert!(new > old);
    // one that is listed is left as it is
    world
        .repo()
        .publish(std::slice::from_ref(&archive), &channels(&["dev"]), 0)
        .unwrap();
    assert_eq!(
        world.store.list(&p("linux-arm64/app")).unwrap()[0].modified,
        new
    );
}

#[test]
fn pruning_that_only_takes_from_a_channel_is_kept() {
    let world = World::new();
    world.publish(&["app@1.0.0"], "linux-arm64", &["stable", "dev"], 0);
    world.publish(&["app@2.0.0"], "linux-arm64", &["stable"], 0);

    // the older is taken from stable and is in dev still: nothing is
    // removed, and the metadata is changed all the same
    let pruned = world.repo().prune(1, None).unwrap();
    assert_eq!(pruned.len(), 1);
    assert!(pruned[0].changed && pruned[0].removed.is_empty());
    assert_eq!(
        world.read(&k("linux-arm64"), &["stable"]),
        ["app@2.0.0 stable"]
    );
    assert_eq!(world.read(&k("linux-arm64"), &["dev"]), ["app@1.0.0 dev"]);
    world.sweep();
    assert_eq!(world.keys().len(), 3);

    // and with nothing to take, nothing is changed
    let again = world.repo().prune(1, None).unwrap();
    assert!(!again[0].changed && again[0].removed.is_empty());
}

/// A store that does not say which version an object is.
struct Unversioned<'a>(&'a MemoryStore);

impl Source for Unversioned<'_> {
    fn read(&self, key: &ObjectKey, to: &mut dyn std::io::Write) -> orbital::Result<bool> {
        self.0.read(key, to)
    }

    fn read_versioned(
        &self,
        key: &ObjectKey,
        _known: Option<&Tag>,
        to: &mut dyn std::io::Write,
    ) -> orbital::Result<Got> {
        Ok(match self.0.read_versioned(key, None, to)? {
            Got::Found(_) => Got::Found(None),
            other => other,
        })
    }

    fn size(&self, key: &ObjectKey) -> orbital::Result<Size> {
        self.0.size(key)
    }
}

impl Store for Unversioned<'_> {
    fn write(&self, key: &ObjectKey, from: &Path) -> orbital::Result<()> {
        self.0.write(key, from)
    }

    fn write_if(&self, key: &ObjectKey, from: &Path, when: &When) -> orbital::Result<Wrote> {
        self.0.write_if(key, from, when)
    }

    fn delete(&self, key: &ObjectKey) -> orbital::Result<()> {
        self.0.delete(key)
    }

    fn list(&self, prefix: &Prefix) -> orbital::Result<Vec<Object>> {
        self.0.list(prefix)
    }
}

#[test]
fn metadata_whose_version_is_not_said_is_read_each_time_and_not_changed() {
    let world = World::new();
    world.publish(&["app@1.0.0"], "linux-arm64", &["stable"], 0);
    let unversioned = Unversioned(&world.store);
    let repo = repository(&unversioned);

    // read, it is fetched each time: nothing says it is as it was
    let kept = world.dir.path().join("cache/unversioned.db");
    let linux = platform("linux-arm64");
    for _ in 0..2 {
        let refreshed = repo.refresh(linux, &kept, &world.trust, &policy()).unwrap();
        assert_eq!(refreshed.state, Refresh::Changed);
    }
    // and it is not changed, since nothing would say that another had
    // changed it in between
    let more = world.build("app@2.0.0", "linux-arm64");
    let error = repo.publish(&[more], &channels(&["stable"]), 0);
    assert_eq!(error.unwrap_err().code(), "invalid-repository");
    assert_eq!(
        world.read(&k("linux-arm64"), &["stable"]),
        ["app@1.0.0 stable"]
    );
    // a platform that has no metadata yet is written: there is none to lose
    let mac = world.build("app@1.0.0", "darwin-arm64");
    repo.publish(&[mac], &channels(&["stable"]), 0).unwrap();
}

#[test]
fn a_key_is_checked_once_and_a_prefix_is_not_a_key() {
    // a key is parts with / between them, none of them empty, . or ..
    for good in [".ops", "linux-arm64/metadata.db.zst", "a/b/c.opkg"] {
        assert_eq!(k(good).as_str(), good);
    }
    for bad in ["", "/a", "a/", "a//b", "a/../b", "a/.", "a\\b", "a\0b"] {
        assert_eq!(ObjectKey::new(bad).unwrap_err().code(), "io", "{bad:?}");
    }
    // how keys begin: every key, the keys of a directory, or of a name
    for good in ["", "linux-arm64/", "linux-arm64/app", "a/b/"] {
        assert_eq!(p(good).as_str(), good);
    }
    for bad in ["/a", "a//b", "../a", "a/..", "a\\"] {
        assert_eq!(Prefix::new(bad).unwrap_err().code(), "io", "{bad:?}");
    }
    assert_eq!(Prefix::all().as_str(), "");
    assert_eq!(k("a/one").as_prefix().as_str(), "a/one");

    // what a repository calls its own objects is said in one place
    let linux = platform("linux-arm64");
    assert_eq!(ObjectKey::marker(), MARKER);
    assert_eq!(ObjectKey::metadata(linux), "linux-arm64/metadata.db.zst");
    assert_eq!(
        ObjectKey::archive(&id("app@1.0.0"), linux).as_str(),
        format!("linux-arm64/app@1.0.0_{BUILT}-linux-arm64.opkg")
    );
    assert_eq!(Prefix::platform(linux).as_str(), "linux-arm64/");
    assert!(ObjectKey::archive(&id("app@1.0.0"), linux).is_archive());
    assert!(!ObjectKey::metadata(linux).is_archive());
}
