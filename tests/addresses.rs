//! Where a repository is and how one is named, against the rules in
//! `Design.md`.
//!
//! The cases are the cross-implementation test vectors. After changing them,
//! regenerate the file:
//!
//!     cargo test -- --ignored regenerate_vectors

#![cfg(feature = "repository")]

mod common;

use orbital::{
    opki::dns::Repo,
    repository::{Address, Kind, Named, find},
};
use pelz::vectors::Layout;
use serde::{Deserialize, Serialize};

/// A record a publisher has in DNS, as opki reads it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Record {
    name: String,
    uri: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Outcome {
    /// `ok`, or an error code.
    result: String,
    /// For `ok`: `file`, `https`, `s3` or `gs`, or `shorthand` for a name that is
    /// one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    kind: Option<String>,
    /// For `ok` and not a shorthand: the URI as it is written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    uri: Option<String>,
    /// For `ok`: the repository, as `publisher/reponame`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    repository: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Case {
    name: String,
    /// `address`: `text` is read as a URI. `named`: `text` is read as what a
    /// repository is added by, a URI or a shorthand. `find`: `text` is a
    /// shorthand, looked for in `records`.
    kind: String,
    text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    records: Vec<Record>,
    expect: Outcome,
}

fn found(address: &Address) -> Outcome {
    Outcome {
        result: "ok".to_string(),
        kind: Some(
            match address.kind() {
                Kind::File => "file",
                Kind::Https => "https",
                Kind::S3 => "s3",
                Kind::Gcs => "gs",
                Kind::Azure => "az",
            }
            .to_string(),
        ),
        uri: Some(address.uri().to_string()),
        repository: Some(format!("{}/{}", address.publisher(), address.name())),
    }
}

impl Case {
    fn run(&self) -> Outcome {
        let run = || -> orbital::Result<Outcome> {
            Ok(match self.kind.as_str() {
                "address" => found(&self.text.parse()?),
                "named" => match self.text.parse()? {
                    Named::Address(address) => found(&address),
                    Named::Shorthand(repository) => Outcome {
                        result: "ok".to_string(),
                        kind: Some("shorthand".to_string()),
                        uri: None,
                        repository: Some(repository.to_string()),
                    },
                },
                "find" => {
                    let wanted: orbital::repository::RepositoryName = self.text.parse().unwrap();
                    let records: Vec<Repo> = self
                        .records
                        .iter()
                        .map(|record| Repo {
                            name: record.name.clone(),
                            uri: record.uri.clone(),
                        })
                        .collect();
                    found(&find(&wanted, &records)?)
                }
                other => panic!("unknown kind {other}"),
            })
        };
        run().unwrap_or_else(|error| Outcome {
            result: pelz::Code::code(&error).to_string(),
            kind: None,
            uri: None,
            repository: None,
        })
    }
}

fn ok(name: &str, kind: &str, text: &str, is: &str, uri: &str, repository: &str) -> Case {
    Case {
        name: name.to_string(),
        kind: kind.to_string(),
        text: text.to_string(),
        records: Vec::new(),
        expect: Outcome {
            result: "ok".to_string(),
            kind: Some(is.to_string()),
            uri: (!uri.is_empty()).then(|| uri.to_string()),
            repository: Some(repository.to_string()),
        },
    }
}

fn err(name: &str, kind: &str, text: &str, code: &str) -> Case {
    Case {
        name: name.to_string(),
        kind: kind.to_string(),
        text: text.to_string(),
        records: Vec::new(),
        expect: Outcome {
            result: code.to_string(),
            kind: None,
            uri: None,
            repository: None,
        },
    }
}

fn with(mut case: Case, records: &[(&str, &str)]) -> Case {
    case.records = records
        .iter()
        .map(|(name, uri)| Record {
            name: name.to_string(),
            uri: uri.to_string(),
        })
        .collect();
    case
}

fn cases() -> Vec<Case> {
    let hub = "https://hub.example/repos/a.example/main";
    let bad = "invalid-repository";
    vec![
        // --- where a repository is ---
        ok("https", "address", hub, "https", hub, "a.example/main"),
        ok(
            "https-with-a-port",
            "address",
            "https://hub.example:8443/a.example/main",
            "https",
            "https://hub.example:8443/a.example/main",
            "a.example/main",
        ),
        ok(
            "a-slash-at-the-end-is-left-off",
            "address",
            "https://hub.example/repos/a.example/main/",
            "https",
            hub,
            "a.example/main",
        ),
        ok(
            "s3",
            "address",
            "s3://bucket/repos/a.example/main",
            "s3",
            "s3://bucket/repos/a.example/main",
            "a.example/main",
        ),
        ok(
            "gs",
            "address",
            "gs://bucket/repos/a.example/main",
            "gs",
            "gs://bucket/repos/a.example/main",
            "a.example/main",
        ),
        ok(
            "az",
            "address",
            "az://account/container/repos/a.example/main",
            "az",
            "az://account/container/repos/a.example/main",
            "a.example/main",
        ),
        ok(
            "az-at-the-root-of-a-container",
            "address",
            "az://account/container/a.example/main/",
            "az",
            "az://account/container/a.example/main",
            "a.example/main",
        ),
        ok(
            "gs-at-the-root-of-a-bucket",
            "address",
            "gs://bucket/a.example/main/",
            "gs",
            "gs://bucket/a.example/main",
            "a.example/main",
        ),
        ok(
            "s3-at-the-root-of-a-bucket",
            "address",
            "s3://bucket/a.example/main",
            "s3",
            "s3://bucket/a.example/main",
            "a.example/main",
        ),
        ok(
            "file",
            "address",
            "file:///srv/repos/a.example/main",
            "file",
            "file:///srv/repos/a.example/main",
            "a.example/main",
        ),
        ok(
            "file-on-this-machine",
            "address",
            "file://localhost/srv/repos/a.example/main",
            "file",
            "file://localhost/srv/repos/a.example/main",
            "a.example/main",
        ),
        ok(
            "http-to-this-machine",
            "address",
            "http://localhost:8080/a.example/main",
            "https",
            "http://localhost:8080/a.example/main",
            "a.example/main",
        ),
        ok(
            "http-to-a-loopback-address",
            "address",
            "http://[::1]:8080/a.example/main",
            "https",
            "http://[::1]:8080/a.example/main",
            "a.example/main",
        ),
        ok(
            "a-name-with-every-character-a-name-may-have",
            "address",
            "https://hub.example/a.example/main_2.x+y",
            "https",
            "https://hub.example/a.example/main_2.x+y",
            "a.example/main_2.x+y",
        ),
        err(
            "http-to-another-machine",
            "address",
            "http://hub.example/a.example/main",
            bad,
        ),
        err(
            "a-server-repository",
            "address",
            "ops://hub.example/a.example/main",
            bad,
        ),
        err(
            "another-scheme",
            "address",
            "ftp://hub.example/a.example/main",
            bad,
        ),
        err("no-scheme", "address", "hub.example/a.example/main", bad),
        err(
            "a-user",
            "address",
            "https://user@hub.example/a.example/main",
            bad,
        ),
        err(
            "a-user-and-password",
            "address",
            "https://user:secret@hub.example/a.example/main",
            bad,
        ),
        err(
            "keys-in-an-s3-uri",
            "address",
            "s3://KEY:SECRET@bucket/a.example/main",
            bad,
        ),
        err(
            "a-query",
            "address",
            "s3://bucket/a.example/main?region=us-west-2",
            bad,
        ),
        err(
            "a-fragment",
            "address",
            "https://hub.example/a.example/main#stable",
            bad,
        ),
        err(
            "a-space",
            "address",
            "https://hub.example/a.example/ma in",
            bad,
        ),
        err("no-host", "address", "https:///a.example/main", bad),
        err("no-bucket", "address", "s3:///a.example/main", bad),
        err("no-gs-bucket", "address", "gs:///a.example/main", bad),
        err("no-az-account", "address", "az:///c/a.example/main", bad),
        // the storage account comes first, and a container after it
        err(
            "az-with-no-container",
            "address",
            "az://account/a.example/main",
            bad,
        ),
        // the scheme Google's tools write is the one that is taken
        err(
            "gcs-is-no-scheme",
            "address",
            "gcs://bucket/a.example/main",
            bad,
        ),
        err(
            "a-file-on-another-machine",
            "address",
            "file://other/srv/a.example/main",
            bad,
        ),
        err("no-publisher", "address", "https://hub.example/main", bad),
        err("no-path", "address", "https://hub.example", bad),
        err(
            "a-publisher-that-is-not-a-domain",
            "address",
            "https://hub.example/re_pos/main",
            bad,
        ),
        // any valid domain is a publisher, as it is everywhere
        ok(
            "a-publisher-of-one-label",
            "address",
            "file:///srv/repos/localhost/main",
            "file",
            "file:///srv/repos/localhost/main",
            "localhost/main",
        ),
        err(
            "a-name-that-is-not-one",
            "address",
            "https://hub.example/a.example/Main",
            bad,
        ),
        err("empty", "address", "", bad),
        // --- how a repository is named ---
        ok(
            "named-by-a-shorthand",
            "named",
            "a.example/main",
            "shorthand",
            "",
            "a.example/main",
        ),
        ok(
            "named-by-a-uri",
            "named",
            hub,
            "https",
            hub,
            "a.example/main",
        ),
        err("named-by-a-name-alone", "named", "main", bad),
        err(
            "named-by-a-publisher-that-is-not-a-domain",
            "named",
            "ex_ample/main",
            bad,
        ),
        ok(
            "named-by-a-shorthand-with-a-publisher-of-one-label",
            "named",
            "localhost/main",
            "shorthand",
            "",
            "localhost/main",
        ),
        err("named-by-a-path", "named", "a.example/repos/main", bad),
        err(
            "named-by-a-bad-uri",
            "named",
            "https://hub.example/main",
            bad,
        ),
        err("named-by-nothing", "named", "", bad),
        // --- finding one by its shorthand ---
        with(
            ok(
                "found",
                "find",
                "a.example/main",
                "https",
                hub,
                "a.example/main",
            ),
            &[("other", "s3://bucket/a.example/other"), ("main", hub)],
        ),
        with(
            ok(
                "found-in-a-bucket",
                "find",
                "a.example/other",
                "s3",
                "s3://bucket/a.example/other",
                "a.example/other",
            ),
            &[("other", "s3://bucket/a.example/other"), ("main", hub)],
        ),
        with(
            err(
                "no-record-of-that-name",
                "find",
                "a.example/dev",
                "no-such-repository",
            ),
            &[("main", hub)],
        ),
        err("no-records", "find", "a.example/main", "no-such-repository"),
        with(
            err(
                "a-record-for-another-publisher",
                "find",
                "a.example/main",
                bad,
            ),
            &[("main", "https://hub.example/repos/b.example/main")],
        ),
        with(
            err("a-record-for-another-name", "find", "a.example/main", bad),
            &[("main", "https://hub.example/repos/a.example/other")],
        ),
        with(
            err(
                "a-record-that-is-not-where-a-repository-can-be",
                "find",
                "a.example/main",
                bad,
            ),
            &[("main", "ops://hub.example/a.example/main")],
        ),
        with(
            err("a-record-with-a-secret", "find", "a.example/main", bad),
            &[("main", "https://user:secret@hub.example/a.example/main")],
        ),
    ]
}

vector_tests!("testdata/vectors/addresses.json", Layout::Pretty);

#[test]
fn a_secret_in_a_uri_is_not_said_back() {
    for text in [
        "https://user:hunter2@hub.example/a.example/main",
        "s3://AKIDEXAMPLE:hunter2@bucket/a.example/main",
    ] {
        let said = text.parse::<Address>().unwrap_err().to_string();
        assert!(
            !said.contains("hunter2") && !said.contains("AKID"),
            "{said}"
        );
    }
    let address: Address = "file:///srv/repos/a.example/main".parse().unwrap();
    assert_eq!(
        address.path().unwrap().to_str(),
        Some("/srv/repos/a.example/main")
    );
    let address: Address = "file://localhost/srv/a.example/main".parse().unwrap();
    assert_eq!(
        address.path().unwrap().to_str(),
        Some("/srv/a.example/main")
    );
    let address: Address = "s3://bucket/a.example/main".parse().unwrap();
    assert_eq!(address.path(), None);
}
