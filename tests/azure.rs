//! A repository in a container of Azure Blob Storage.
//!
//! The tests that reach Blob Storage are run with a container to use, and
//! credentials that may read, write, delete and list in it:
//!
//!     ORBITAL_AZURE_TEST=az://account/container cargo test --features azure --test azure -- --ignored
//!
//! Each uses a path of its own in the container, and deletes what it wrote.

#![cfg(feature = "azure")]

use orbital::{
    Header, Metadata as Extra,
    archive::Archive,
    build::Builder,
    opki::{Algorithm, DomainTrust, PrivateKey, SigningKey, VerifyPolicy, ca},
    ostore::{AzureCredentials, AzureStore, Prefix, Store},
    repository::{Metadata, Refresh, Repository, RepositoryName},
};
use pelz::Code;
use std::{path::Path, time::SystemTime};
use time::{Duration, OffsetDateTime};

/// How keys begin, to list them by.
fn p(text: &str) -> Prefix {
    text.parse().unwrap()
}

/// The URL of a repository at a path of this test's own in the container that
/// was given.
fn url(test: &str) -> String {
    let container =
        std::env::var("ORBITAL_AZURE_TEST").expect("ORBITAL_AZURE_TEST names a container");
    let at = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!(
        "{}/tests/{test}-{at}/a.example/main",
        container.trim_end_matches('/')
    )
}

/// A store at a path of this test's own in the container that was given.
fn store(test: &str) -> AzureStore {
    AzureStore::new(&url(test), AzureCredentials::Ambient).unwrap()
}

fn empty(store: &AzureStore) {
    for object in store.list(&p("")).unwrap() {
        store.delete(&object.key).unwrap();
    }
    assert!(store.list(&p("")).unwrap().is_empty());
}

/// A signed package, its publisher's trust, and a policy for now.
fn package(dir: &Path, name: &str) -> (std::path::PathBuf, DomainTrust, VerifyPolicy) {
    let now = OffsetDateTime::now_utc();
    let domain: orbital::opki::Domain = "a.example".parse().unwrap();
    let key = || PrivateKey::generate(Algorithm::Ed25519).unwrap();
    let (root_key, issuer_key, signer_key) = (key(), key(), key());
    let at = |name: &str| ca::Params::named(name).not_before(now - Duration::days(3));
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
        authority: domain.clone(),
        roots: std::collections::BTreeSet::from([root.key_id()]),
        certs: vec![root, issuer, signer],
        fetched_at: now - Duration::hours(1),
        expires_at: now + Duration::hours(1),
    };
    let header = Header {
        name: name.parse().unwrap(),
        version: "1.0.0_20261221T093000Z".parse().unwrap(),
        publisher: domain,
        originator: None,
        license: None,
        arch: orbital::Arch::Arm64,
        os: orbital::Os::Linux,
        summary: String::new(),
        description: String::new(),
        requirements: Vec::new(),
        metadata: Extra::new(),
    };
    let (_, archive) = Builder::new(header).write_into(dir).unwrap();
    let mut signed = Vec::new();
    Archive::open(std::fs::File::open(&archive).unwrap())
        .unwrap()
        .sign(&signer_key, now - Duration::hours(12), &mut signed)
        .unwrap();
    std::fs::write(&archive, signed).unwrap();
    (archive, trust, VerifyPolicy::at(now))
}

#[test]
#[ignore = "reaches Blob Storage"]
fn a_repository_in_a_container() {
    let store = store("repository");
    let dir = tempfile::tempdir().unwrap();
    let (archive, trust, policy) = package(dir.path(), "app");
    let repo = Repository::new(&store, "a.example/main".parse().unwrap());
    let stable = ["stable".parse().unwrap()];
    let linux = "linux-arm64".parse().unwrap();

    assert!(!repo.exists().unwrap());
    let error = repo
        .publish(std::slice::from_ref(&archive), &stable, 0)
        .unwrap_err();
    assert_eq!(error.code(), "no-such-repository");
    repo.init().unwrap();
    assert!(repo.exists().unwrap());

    let published = repo
        .publish(std::slice::from_ref(&archive), &stable, 0)
        .unwrap();
    assert_eq!(published[0].added.len(), 1);
    let again = repo
        .publish(std::slice::from_ref(&archive), &stable, 0)
        .unwrap();
    assert_eq!(again[0].had.len(), 1);
    assert_eq!(repo.check(linux).unwrap(), Default::default());

    let kept = dir.path().join("cache/linux-arm64.db");
    let refreshed = repo.refresh(linux, &kept, &trust, &policy).unwrap();
    assert_eq!(refreshed.state, Refresh::Changed);
    assert!(refreshed.unverified.is_empty());
    assert_eq!(
        repo.refresh(linux, &kept, &trust, &policy).unwrap().state,
        Refresh::Unchanged
    );
    let other = dir.path().join("cache/all.db");
    let absent = repo
        .refresh("all-all".parse().unwrap(), &other, &trust, &policy)
        .unwrap();
    assert_eq!(absent.state, Refresh::Absent);

    let metadata = Metadata::open_read_only(&kept).unwrap();
    let entries = metadata.entries(&stable).unwrap();
    let fetched = repo
        .fetch(&entries[0], &dir.path().join("packages"))
        .unwrap();
    assert_eq!(
        std::fs::read(fetched).unwrap(),
        std::fs::read(&archive).unwrap()
    );

    let id = entries[0].id();
    assert_eq!(repo.yank(&id, None).unwrap()[0].removed, [id]);
    assert_eq!(
        repo.refresh(linux, &kept, &trust, &policy).unwrap().state,
        Refresh::Changed
    );
    assert_eq!(store.list(&p("linux-arm64/")).unwrap().len(), 1);

    // a repository that is there is not made again, and nothing of it is
    // deleted to make one: emptying it is asked for by its name
    assert_eq!(repo.init().unwrap_err().code(), "repository-exists");
    assert!(store.list(&p("")).unwrap().len() > 1);
    repo.reset().unwrap();
    assert_eq!(store.list(&p("")).unwrap().len(), 1);
    empty(&store);
}

/// Publishers that change one platform of a repository at the same moment,
/// as the jobs of a release do: each with a store of its own, as each job
/// has. The container refuses the write of one that read the metadata before
/// another wrote it, and that one does its work over.
#[test]
#[ignore = "reaches Blob Storage"]
fn publishers_in_a_container_at_once_lose_nothing() {
    let url = url("publishers");
    let open = || AzureStore::new(&url, AzureCredentials::Ambient).unwrap();
    let name: RepositoryName = "a.example/main".parse().unwrap();
    let dir = tempfile::tempdir().unwrap();
    Repository::new(&open(), name.clone()).init().unwrap();
    let archives: Vec<std::path::PathBuf> = (0..4)
        .map(|n| package(dir.path(), &format!("p{n}")).0)
        .collect();

    std::thread::scope(|scope| {
        for archive in &archives {
            let (open, name) = (&open, name.clone());
            scope.spawn(move || {
                let store = open();
                let repo = Repository::new(&store, name);
                let stable = ["stable".parse().unwrap()];
                // each may lose a few times, and four cannot all lose five
                while let Err(error) = repo.publish(std::slice::from_ref(archive), &stable, 0) {
                    assert_eq!(error.code(), "busy", "{error}");
                }
            });
        }
    });

    // every one of them is listed, and has its archive: nothing of any was
    // written over by another
    let store = open();
    let repo = Repository::new(&store, name);
    let linux = "linux-arm64".parse().unwrap();
    assert_eq!(repo.check(linux).unwrap(), Default::default());
    let kept: Vec<String> = store
        .list(&p("linux-arm64/"))
        .unwrap()
        .into_iter()
        .map(|object| object.key.to_string())
        .filter(|key| key.ends_with(".opkg"))
        .collect();
    assert_eq!(kept.len(), 4, "{kept:?}");
    for n in 0..4 {
        assert!(
            kept.iter().any(|key| key.contains(&format!("p{n}@"))),
            "{kept:?}"
        );
    }
    empty(&store);
}
