//! A repository read over HTTP, from a server on this machine that serves a
//! store.

#![cfg(feature = "https")]

use orbital::{
    Header, Metadata as Extra,
    archive::Archive,
    build::Builder,
    opki::{Algorithm, DomainTrust, PrivateKey, SigningKey, VerifyPolicy, ca},
    ostore::{Got, HttpAuth, HttpSource, MemoryStore, ObjectKey, Source, Tag},
    repository::{Metadata, Refresh, Repository, RepositoryName},
};
use std::{
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    sync::Arc,
    thread,
};
use time::{Duration, macros::datetime};

/// A key of a store.
fn k(text: &str) -> ObjectKey {
    text.parse().unwrap()
}

/// Serve `store` at a port of this machine, and return the URL of its root.
fn serve(store: Arc<MemoryStore>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let store = store.clone();
            thread::spawn(move || answer(stream, &store));
        }
    });
    format!("http://127.0.0.1:{port}/repos/a.example/main")
}

fn answer(stream: TcpStream, store: &MemoryStore) {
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
        let mut known = None;
        loop {
            let mut header = String::new();
            reader.read_line(&mut header).unwrap();
            let header = header.trim_end();
            if header.is_empty() {
                break;
            }
            let (name, value) = header.split_once(':').unwrap();
            if name.eq_ignore_ascii_case("if-none-match") {
                known = Some(Tag(value.trim().trim_matches('"').to_string()));
            }
        }
        let mut reply = |status: &str, tag: Option<&str>, body: &[u8]| {
            let mut head = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\n", body.len());
            if let Some(tag) = tag {
                head.push_str(&format!("ETag: \"{tag}\"\r\n"));
            }
            head.push_str("\r\n");
            stream.write_all(head.as_bytes()).unwrap();
            if method != "HEAD" {
                stream.write_all(body).unwrap();
            }
            stream.flush().unwrap();
        };
        let Some(key) = path.strip_prefix("/repos/a.example/main/") else {
            reply("404 Not Found", None, b"");
            continue;
        };
        let mut body = Vec::new();
        match store
            .read_versioned(&k(key), known.as_ref(), &mut body)
            .unwrap()
        {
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
        RepositoryName::new(domain.clone(), name.clone()),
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
    let source = HttpSource::new(&serve(store), HttpAuth::None).unwrap();
    let reader = Repository::new(source, RepositoryName::new(domain, name));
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
