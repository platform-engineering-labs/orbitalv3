//! A repository read over HTTP, from a server on this machine that serves a
//! store.

#![cfg(feature = "https")]

use orbital::{
    Header, Metadata as Extra,
    archive::Archive,
    build::Builder,
    opki::{Algorithm, DomainTrust, PrivateKey, SigningKey, VerifyPolicy, ca},
    repository::{
        Got, HttpAuth, HttpSource, MemoryStore, Metadata, ObjectKey, Refresh, Repository, Size,
        Source, Store, Tag,
    },
};
use pelz::Code;
use std::{
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    sync::Arc,
    thread,
};
use time::{Duration, macros::datetime};

/// How the server answers.
#[derive(Clone, Default)]
struct Rules {
    /// The `Authorization` header a request must have.
    auth: Option<String>,
    /// Answer 403 and not 404 for what is not there, as a bucket does.
    forbidden_when_missing: bool,
    /// Send no `ETag`.
    no_tags: bool,
}

/// A key of a store.
fn k(text: &str) -> ObjectKey {
    text.parse().unwrap()
}

/// Serve `store` at a port of this machine, and return the URL of its root.
fn serve(store: Arc<MemoryStore>, rules: Rules) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (store, rules) = (store.clone(), rules.clone());
            thread::spawn(move || answer(stream, &store, &rules));
        }
    });
    format!("http://127.0.0.1:{port}/repos/a.example/main")
}

fn answer(stream: TcpStream, store: &MemoryStore, rules: &Rules) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut stream = stream;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        let mut parts = line.split_whitespace();
        let (method, path) = (
            parts.next().unwrap().to_string(),
            parts.next().unwrap().to_string(),
        );
        let (mut auth, mut known) = (None, None);
        loop {
            let mut header = String::new();
            reader.read_line(&mut header).unwrap();
            let header = header.trim_end();
            if header.is_empty() {
                break;
            }
            let (name, value) = header.split_once(':').unwrap();
            match name.to_ascii_lowercase().as_str() {
                "authorization" => auth = Some(value.trim().to_string()),
                "if-none-match" => known = Some(Tag(value.trim().trim_matches('"').to_string())),
                _ => {}
            }
        }
        let mut reply = |status: &str, tag: Option<&str>, body: &[u8]| {
            let mut head = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\n", body.len());
            if let Some(tag) = tag.filter(|_| !rules.no_tags) {
                head.push_str(&format!("ETag: \"{tag}\"\r\n"));
            }
            head.push_str("\r\n");
            stream.write_all(head.as_bytes()).unwrap();
            if method != "HEAD" {
                stream.write_all(body).unwrap();
            }
            stream.flush().unwrap();
        };
        if rules.auth.is_some() && auth != rules.auth {
            let status = if auth.is_some() {
                "403 Forbidden"
            } else {
                "401 Unauthorized"
            };
            reply(status, None, b"");
            continue;
        }
        let Some(key) = path.strip_prefix("/repos/a.example/main/") else {
            reply("404 Not Found", None, b"");
            continue;
        };
        let mut body = Vec::new();
        match store
            .read_versioned(&k(key), known.as_ref(), &mut body)
            .unwrap()
        {
            Got::Missing if rules.forbidden_when_missing => reply("403 Forbidden", None, b""),
            Got::Missing => reply("404 Not Found", None, b""),
            Got::Unchanged => reply(
                "304 Not Modified",
                known.as_ref().map(|tag| tag.0.as_str()),
                b"",
            ),
            Got::Found(tag) => reply("200 OK", tag.as_ref().map(|tag| tag.0.as_str()), &body),
        }
    }
}

fn store_with(objects: &[(&str, &[u8])]) -> Arc<MemoryStore> {
    let store = Arc::new(MemoryStore::new());
    let dir = tempfile::tempdir().unwrap();
    for (key, bytes) in objects {
        let path = dir.path().join("object");
        std::fs::write(&path, bytes).unwrap();
        store.write(&k(key), &path).unwrap();
    }
    store
}

fn read(source: &HttpSource, key: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    source.read(&k(key), &mut out).unwrap().then_some(out)
}

#[test]
fn objects_are_read_and_only_when_they_have_changed() {
    let big = vec![7u8; 3 << 20];
    let store = store_with(&[
        (".ops", b""),
        ("linux-arm64/metadata.db.zst", b"first"),
        ("a/big", &big),
    ]);
    let source = HttpSource::new(&serve(store.clone(), Rules::default()), HttpAuth::None).unwrap();

    assert_eq!(
        read(&source, "linux-arm64/metadata.db.zst").unwrap(),
        b"first"
    );
    assert_eq!(read(&source, "a/big").unwrap(), big);
    assert_eq!(read(&source, "a/none"), None);
    assert_eq!(source.size(&k(".ops")).unwrap(), Size::Known(0));
    assert_eq!(source.size(&k("a/big")).unwrap(), Size::Known(3 << 20));
    assert_eq!(source.size(&k("a/none")).unwrap(), Size::Missing);

    let mut out = Vec::new();
    let Got::Found(Some(tag)) = source
        .read_versioned(&k("linux-arm64/metadata.db.zst"), None, &mut out)
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(out, b"first");
    let mut again = Vec::new();
    let got = source
        .read_versioned(&k("linux-arm64/metadata.db.zst"), Some(&tag), &mut again)
        .unwrap();
    assert_eq!((got, again.len()), (Got::Unchanged, 0));

    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("second"), b"second").unwrap();
    store
        .write(
            &k("linux-arm64/metadata.db.zst"),
            &dir.path().join("second"),
        )
        .unwrap();
    let mut changed = Vec::new();
    let got = source
        .read_versioned(&k("linux-arm64/metadata.db.zst"), Some(&tag), &mut changed)
        .unwrap();
    assert!(matches!(got, Got::Found(Some(new)) if new != tag));
    assert_eq!(changed, b"second");
    assert_eq!(
        source
            .read_versioned(&k("a/none"), Some(&tag), &mut changed)
            .unwrap(),
        Got::Missing
    );
}

#[test]
fn a_server_without_tags_is_read_each_time() {
    let store = store_with(&[("linux-arm64/metadata.db.zst", b"first")]);
    let rules = Rules {
        no_tags: true,
        ..Rules::default()
    };
    let source = HttpSource::new(&serve(store, rules), HttpAuth::None).unwrap();
    let mut out = Vec::new();
    let got = source
        .read_versioned(&k("linux-arm64/metadata.db.zst"), None, &mut out)
        .unwrap();
    assert_eq!(got, Got::Found(None));
}

#[test]
fn a_reader_says_who_it_is() {
    let store = store_with(&[(".ops", b""), ("a/one", b"one")]);
    // "reader:secret"
    let rules = Rules {
        auth: Some("Basic cmVhZGVyOnNlY3JldA==".to_string()),
        ..Rules::default()
    };
    let url = serve(store.clone(), rules);
    let basic = |password: &str| HttpAuth::Basic {
        username: "reader".to_string(),
        password: password.to_string(),
    };
    let source = HttpSource::new(&url, basic("secret")).unwrap();
    assert_eq!(read(&source, "a/one").unwrap(), b"one");
    assert_eq!(read(&source, "a/none"), None);

    let mut out = Vec::new();
    let wrong = HttpSource::new(&url, basic("guess")).unwrap();
    assert_eq!(
        wrong.read(&k("a/one"), &mut out).unwrap_err().code(),
        "access-denied"
    );
    let nobody = HttpSource::new(&url, HttpAuth::None).unwrap();
    assert_eq!(
        nobody.read(&k("a/one"), &mut out).unwrap_err().code(),
        "access-denied"
    );
    assert_eq!(nobody.size(&k(".ops")).unwrap_err().code(), "access-denied");

    let rules = Rules {
        auth: Some("Bearer t0ken".to_string()),
        ..Rules::default()
    };
    let source =
        HttpSource::new(&serve(store, rules), HttpAuth::Bearer("t0ken".to_string())).unwrap();
    assert_eq!(read(&source, "a/one").unwrap(), b"one");

    // a secret is not written out
    let shown = format!(
        "{:?} {:?}",
        basic("secret"),
        HttpAuth::Bearer("t0ken".to_string())
    );
    assert!(
        !shown.contains("secret") && !shown.contains("t0ken"),
        "{shown}"
    );
}

#[test]
fn what_a_bucket_forbids_is_not_there() {
    let store = store_with(&[("a/one", b"one")]);
    let rules = Rules {
        forbidden_when_missing: true,
        ..Rules::default()
    };
    let url = serve(store, rules);
    let source = HttpSource::new(&url, HttpAuth::None).unwrap();
    assert_eq!(read(&source, "a/none"), None);
    assert_eq!(source.size(&k("a/none")).unwrap(), Size::Missing);
    // to a reader that said who it is, forbidden is forbidden
    let named = HttpSource::new(&url, HttpAuth::Bearer("t".to_string())).unwrap();
    let mut out = Vec::new();
    assert_eq!(
        named.read(&k("a/none"), &mut out).unwrap_err().code(),
        "access-denied"
    );
}

#[test]
fn a_url_is_https_and_holds_no_secret() {
    for url in [
        "https://hub.example/repos/a.example/main",
        "https://hub.example:8443/r/",
        "http://localhost:8080/r",
        "http://[::1]:8080/r",
    ] {
        HttpSource::new(url, HttpAuth::None).unwrap();
    }
    for url in [
        "http://hub.example/repos/a.example/main",
        "https://user:password@hub.example/r",
        "https://token@hub.example/r",
        "https://hub.example/r?region=x",
        "https://hub.example/r#stable",
        "https:///r",
        "s3://bucket/r",
        "hub.example/r",
        "https://hub.example/a b",
    ] {
        let error = HttpSource::new(url, HttpAuth::None).unwrap_err();
        assert_eq!(error.code(), "invalid-repository", "{url}");
        let said = error.to_string();
        assert!(
            !said.contains("password") && !said.contains("token"),
            "{said}"
        );
    }
    // nothing is listening
    let source = HttpSource::new("http://127.0.0.1:9/r", HttpAuth::None).unwrap();
    let mut out = Vec::new();
    assert_eq!(source.read(&k("a"), &mut out).unwrap_err().code(), "io");
}

#[test]
fn a_repository_is_refreshed_and_fetched_from_over_http() {
    // a publisher, and its trust
    let now = datetime!(2026-12-22 00:00:00 UTC);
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
    let policy = VerifyPolicy::at(now);

    // a package, published to a store
    let dir = tempfile::tempdir().unwrap();
    let header = Header {
        name: "app".parse().unwrap(),
        version: "1.0.0_20261221T093000Z".parse().unwrap(),
        publisher: domain.clone(),
        originator: None,
        license: None,
        arch: orbital::Arch::Arm64,
        os: orbital::Os::Linux,
        summary: String::new(),
        description: String::new(),
        requirements: Vec::new(),
        metadata: Extra::new(),
    };
    let (_, archive) = Builder::new(header).write_into(dir.path()).unwrap();
    let mut signed = Vec::new();
    Archive::open(std::fs::File::open(&archive).unwrap())
        .unwrap()
        .sign(&signer_key, now - Duration::hours(12), &mut signed)
        .unwrap();
    std::fs::write(&archive, &signed).unwrap();
    let store = Arc::new(MemoryStore::new());
    let name: orbital::Name = "main".parse().unwrap();
    let publisher = Repository::new(
        store.as_ref(),
        orbital::repository::RepositoryName::new(domain.clone(), name.clone()),
    );
    publisher.init().unwrap();
    publisher
        .publish(
            std::slice::from_ref(&archive),
            &["stable".parse().unwrap()],
            0,
        )
        .unwrap();

    // and a reader of it over HTTP
    let source = HttpSource::new(&serve(store.clone(), Rules::default()), HttpAuth::None).unwrap();
    let reader = Repository::new(
        source,
        orbital::repository::RepositoryName::new(domain, name),
    );
    assert!(reader.exists().unwrap());
    let linux = "linux-arm64".parse().unwrap();
    let kept = dir.path().join("cache/linux-arm64.db");
    let refreshed = reader.refresh(linux, &kept, &trust, &policy).unwrap();
    assert_eq!(refreshed.state, Refresh::Changed);
    assert!(refreshed.unverified.is_empty());
    assert_eq!(
        reader.refresh(linux, &kept, &trust, &policy).unwrap().state,
        Refresh::Unchanged
    );
    let other = "darwin-arm64".parse().unwrap();
    let absent = reader.refresh(other, &dir.path().join("cache/darwin.db"), &trust, &policy);
    assert_eq!(absent.unwrap().state, Refresh::Absent);

    let metadata = Metadata::open_read_only(&kept).unwrap();
    let entries = metadata.entries(&["stable".parse().unwrap()]).unwrap();
    let fetched = reader
        .fetch(&entries[0], &dir.path().join("packages"))
        .unwrap();
    assert_eq!(std::fs::read(fetched).unwrap(), signed);
}

/// Reaches a server on the internet, so it is run by hand:
///
///     ORBITAL_TLS=ok cargo test --test https -- --ignored a_server_is_verified
///
/// With `SSL_CERT_FILE` naming a file with another authority alone, and
/// `ORBITAL_TLS=refused`, the server is refused: the list that comes with the
/// program is not asked. With `SSL_CERT_FILE` naming an empty file, the
/// machine has no list and that one is used.
#[test]
#[ignore = "reaches the internet"]
fn a_server_is_verified_against_the_certificates_of_the_machine() {
    let source = HttpSource::new("https://static.crates.io", HttpAuth::None).unwrap();
    let got = source.size(&k("there-is-no-such-object"));
    match std::env::var("ORBITAL_TLS").as_deref() {
        Ok("ok") => assert_eq!(got.unwrap(), Size::Missing),
        Ok("refused") => {
            let error = got.unwrap_err();
            assert_eq!(error.code(), "io");
            println!("{error}");
        }
        other => panic!("set ORBITAL_TLS to ok or refused, not {other:?}"),
    }
}
