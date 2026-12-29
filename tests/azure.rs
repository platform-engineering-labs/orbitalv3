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
    repository::{
        AzureCredentials, AzureStore, Got, Metadata, ObjectKey, Prefix, Refresh, Repository, Size,
        Source, Store, Tag, When, Wrote,
    },
};
use pelz::Code;
use std::{path::Path, time::SystemTime};
use time::{Duration, OffsetDateTime};

/// A key of a store.
fn k(text: &str) -> ObjectKey {
    text.parse().unwrap()
}

/// How keys begin, to list them by.
fn p(text: &str) -> Prefix {
    text.parse().unwrap()
}

#[test]
fn a_url_names_an_account_a_container_and_nothing_more() {
    for url in [
        "https://account/container/repo",
        "account/container/repo",
        "az://",
        "az:///container/repo",
        // an account with no container
        "az://account",
        "az://account/",
        // what could not be the name of an account, and would be a host
        "az://evil.example/container/repo",
        "az://Account/container/repo",
        "az://KEY:SECRET@account/container/repo",
        "az://account/container/repo?sv=1",
        "az://account/container/repo#stable",
        "az://account/container/a b",
        // other schemes for the same store are not taken
        "azure://account/container/repo",
        "abfss://container@account.dfs.core.windows.net/repo",
        "s3://bucket/repo",
    ] {
        let error = AzureStore::new(url, AzureCredentials::Ambient).unwrap_err();
        assert_eq!(error.code(), "invalid-repository", "{url}");
        // a user that was put in a URL is not said back
        assert!(!error.to_string().contains("SECRET"), "{error}");
    }
    // what is said of a URL of another kind is said of that URL, without
    // its user
    let other =
        AzureStore::new("https://KEY:SECRET@host/a/b", AzureCredentials::Ambient).unwrap_err();
    assert!(other.to_string().contains("https://host/a/b"), "{other}");
    assert!(!other.to_string().contains("SECRET"), "{other}");
    // a secret is not written out, whoever asks
    let secret = AzureCredentials::ClientSecret {
        tenant: "not a tenant".to_string(),
        client: "client".to_string(),
        secret: "hunter2".to_string(),
    };
    let shown = format!("{secret:?}");
    assert!(!shown.contains("hunter2"), "{shown}");
    // and one that cannot be used is refused, and not said back
    let error = AzureStore::new("az://account/container/repo", secret).unwrap_err();
    assert_eq!(error.code(), "access-denied");
    assert!(!error.to_string().contains("hunter2"), "{error}");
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
    let url = format!(
        "{}/tests/{test}-{at}/a.example/main",
        container.trim_end_matches('/')
    );
    url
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

#[test]
#[ignore = "reaches Blob Storage"]
fn a_store_in_a_container() {
    let store = store("store");
    let dir = tempfile::tempdir().unwrap();
    let file = |name: &str, contents: &[u8]| {
        let path = dir.path().join(name);
        std::fs::write(&path, contents).unwrap();
        path
    };
    let read = |key: &str, known: Option<&Tag>| {
        let mut out = Vec::new();
        let got = store.read_versioned(&k(key), known, &mut out).unwrap();
        (got, out)
    };

    assert_eq!(read("a/one", None).0, Got::Missing);
    assert_eq!(store.size(&k("a/one")).unwrap(), Size::Missing);
    store.delete(&k("a/one")).unwrap();

    store.write(&k("a/one"), &file("1", b"first")).unwrap();
    let mut plain = Vec::new();
    assert!(store.read(&k("a/one"), &mut plain).unwrap());
    assert_eq!(plain, b"first");
    assert!(!store.read(&k("a/none"), &mut plain).unwrap());
    assert_eq!(store.size(&k("a/one")).unwrap(), Size::Known(5));
    let (Got::Found(Some(first)), contents) = read("a/one", None) else {
        panic!()
    };
    assert_eq!(contents, b"first");
    assert_eq!(read("a/one", Some(&first)), (Got::Unchanged, Vec::new()));

    // written only if it is absent, or as it was read
    assert_eq!(
        store
            .write_if(&k("a/one"), &file("2", b"second"), &When::Absent)
            .unwrap(),
        Wrote::Conflict
    );
    // a tag the object never had, and one that is no ETag of Azure's
    let stale = Tag("1".to_string());
    assert_eq!(
        store
            .write_if(
                &k("a/one"),
                &file("2", b"second"),
                &When::Is(Tag("\"etag\"".to_string()))
            )
            .unwrap(),
        Wrote::Conflict
    );
    assert_eq!(
        store
            .write_if(&k("a/one"), &file("2", b"second"), &When::Is(stale.clone()))
            .unwrap(),
        Wrote::Conflict
    );
    assert_eq!(read("a/one", None).1, b"first");
    assert_eq!(
        store
            .write_if(&k("a/one"), &file("2", b"second"), &When::Is(first.clone()))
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
        (Got::Found(Some(second)), b"second".to_vec())
    );
    assert_eq!(
        store
            .write_if(&k("a/one"), &file("3", b"third"), &When::Is(first))
            .unwrap(),
        Wrote::Conflict
    );
    assert!(
        store
            .write_if(&k("b/two"), &file("3", b"third"), &When::Absent)
            .unwrap()
            == Wrote::Written
    );
    assert_eq!(
        store
            .write_if(&k("b/two"), &file("3", b"third"), &When::Absent)
            .unwrap(),
        Wrote::Conflict
    );
    // on a condition that names a version, an object that is gone is not written
    assert_eq!(
        store
            .write_if(&k("b/gone"), &file("3", b"third"), &When::Is(stale))
            .unwrap(),
        Wrote::Conflict
    );
    store.write(&k("a/three"), &file("4", b"")).unwrap();

    // an object that is too large to be sent in one request
    let big = vec![9u8; (70 << 20) + 17];
    store.write(&k("a/big"), &file("big", &big)).unwrap();
    assert_eq!(
        store.size(&k("a/big")).unwrap(),
        Size::Known(big.len() as u64)
    );
    let mut back = Vec::new();
    assert!(store.read(&k("a/big"), &mut back).unwrap());
    assert!(back == big);

    let listed: Vec<(String, u64)> = store
        .list(&p(""))
        .unwrap()
        .into_iter()
        .map(|object| (object.key.to_string(), object.size))
        .collect();
    assert_eq!(
        listed,
        [
            ("a/big".to_string(), big.len() as u64),
            ("a/one".to_string(), 6),
            ("a/three".to_string(), 0),
            ("b/two".to_string(), 5)
        ]
    );
    assert_eq!(store.list(&p("b/")).unwrap().len(), 1);
    let written = store.list(&p("b/")).unwrap()[0].modified;
    assert!(written.elapsed().unwrap() < std::time::Duration::from_secs(3600));
    empty(&store);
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
    let name: orbital::repository::RepositoryName = "a.example/main".parse().unwrap();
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

/// Run on a machine with no credentials at all, which a test cannot make of
/// one that has them: with nothing that says who is asking, and not at
/// Azure.
///
///     real=$HOME; HOME=/nonexistent CARGO_HOME=$real/.cargo RUSTUP_HOME=$real/.rustup \
///     ORBITAL_AZURE_ANONYMOUS=1 ORBITAL_AZURE_TEST=az://account/container \
///     cargo test --features azure --test azure -- --ignored anybody
#[test]
#[ignore = "reaches Blob Storage"]
fn without_credentials_a_container_is_read_as_anybody_may_and_not_written() {
    if std::env::var("ORBITAL_AZURE_ANONYMOUS").is_err() {
        return;
    }
    let store = store("anybody");
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("file");
    std::fs::write(&file, b"contents").unwrap();
    // what the container does not let anybody read is, to anybody, not there
    assert_eq!(store.size(&k(".ops")).unwrap(), Size::Missing);
    let mut out = Vec::new();
    assert!(!store.read(&k("a/one"), &mut out).unwrap());
    assert_eq!(
        store.read_versioned(&k("a/one"), None, &mut out).unwrap(),
        Got::Missing
    );
    // and nothing is written
    assert_eq!(
        store.write(&k("a/one"), &file).unwrap_err().code(),
        "access-denied"
    );
    assert_eq!(
        store
            .write_if(&k("a/one"), &file, &When::Absent)
            .unwrap_err()
            .code(),
        "access-denied"
    );
    assert_eq!(
        store.delete(&k("a/one")).unwrap_err().code(),
        "access-denied"
    );
}
