//! The user's signing keys against the rules in `Design.md`.
//!
//! The cases are the cross-implementation test vectors. They use the keys
//! and certificates in `testdata/vectors/keys`, which were made once and are
//! for nothing but this. After changing the cases, regenerate the file:
//!
//!     cargo test -- --ignored regenerate_vectors

#![cfg(all(feature = "tree", unix))]

mod common;

use orbital::{
    opki::{Certificate, Domain, PrivateKey},
    tree::{Existing, KeyStore},
};
use pelz::vectors::Layout;
use serde::{Deserialize, Serialize};
use std::path::Path;
use time::format_description::well_known::Rfc3339;

const FIXTURES: &str = "testdata/vectors/keys";

/// One thing that is done.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Step {
    /// - `import`: keep the key in the file `key` with the certificate in
    ///   the file `certificate`, both in the fixtures, replacing the
    ///   publisher's if `replace`.
    /// - `get`: the key of `publisher`.
    /// - `remove`: take the key of `publisher` out.
    op: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    certificate: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    key: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    replace: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    publisher: Option<String>,
}

/// What is said of a key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Info {
    publisher: String,
    key_id: String,
    algorithm: String,
    name: String,
    not_before: String,
    not_after: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Outcome {
    /// What each step gave: `ok`, or for `import` and `get` `ok` and the id
    /// of the key, or for `get` of a publisher with none `none`, or an error
    /// code.
    steps: Vec<String>,
    /// What the store has at the end.
    keys: Vec<Info>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Case {
    name: String,
    steps: Vec<Step>,
    expect: Outcome,
}

fn fixture(name: &str) -> String {
    std::fs::read_to_string(Path::new(FIXTURES).join(name)).unwrap()
}

fn info_of(certificate: &Certificate) -> Info {
    Info {
        publisher: certificate.domain().to_string(),
        key_id: certificate.key_id().to_string(),
        algorithm: certificate.algorithm().as_str().to_string(),
        name: certificate.name().to_string(),
        not_before: certificate.not_before().format(&Rfc3339).unwrap(),
        not_after: certificate.not_after().format(&Rfc3339).unwrap(),
    }
}

impl Step {
    fn run(&self, store: &mut KeyStore) -> orbital::Result<String> {
        let publisher = || -> Domain { self.publisher.as_deref().unwrap().parse().unwrap() };
        match self.op.as_str() {
            "import" => {
                let certificate =
                    Certificate::from_pem(&fixture(self.certificate.as_deref().unwrap()))?;
                let key = PrivateKey::from_pkcs8_pem(&fixture(self.key.as_deref().unwrap()))?;
                let info = store.import(
                    &certificate,
                    &key,
                    match self.replace {
                        true => Existing::Replace,
                        false => Existing::Keep,
                    },
                )?;
                Ok(format!("ok {}", info.key_id))
            }
            "get" => Ok(match store.get(&publisher())? {
                Some(stored) => format!("ok {}", stored.certificate.key_id()),
                None => "none".to_string(),
            }),
            "remove" => {
                store.remove(&publisher())?;
                Ok("ok".to_string())
            }
            other => panic!("unknown step {other}"),
        }
    }
}

impl Case {
    fn run(&self) -> Outcome {
        let dir = tempfile::tempdir().unwrap();
        let user = dir.path().join("orbital");
        let mut store = KeyStore::open_or_create(&user).unwrap();
        let steps = self
            .steps
            .iter()
            .map(|step| {
                step.run(&mut store)
                    .unwrap_or_else(|error| pelz::Code::code(&error).to_string())
            })
            .collect();
        // what is listed is what the file holds once it is closed
        drop(store);
        let store = KeyStore::open(&user).unwrap().unwrap();
        let listed = store.list().unwrap();
        Outcome {
            steps,
            keys: listed
                .iter()
                .map(|info| Info {
                    publisher: info.publisher.to_string(),
                    key_id: info.key_id.to_string(),
                    algorithm: info.algorithm.as_str().to_string(),
                    name: info.name.clone(),
                    not_before: info.not_before.format(&Rfc3339).unwrap(),
                    not_after: info.not_after.format(&Rfc3339).unwrap(),
                })
                .collect(),
        }
    }
}

// --- writing a case ---

fn import(pair: &str) -> Step {
    import_with(pair, pair)
}

/// A certificate, and the key of another pair.
fn import_with(certificate: &str, key: &str) -> Step {
    Step {
        op: "import".to_string(),
        certificate: Some(format!("{certificate}.cert.pem")),
        key: Some(format!("{key}.key.pem")),
        ..Step::default()
    }
}

fn replace(pair: &str) -> Step {
    Step {
        replace: true,
        ..import(pair)
    }
}

fn of(op: &str, publisher: &str) -> Step {
    Step {
        op: op.to_string(),
        publisher: Some(publisher.to_string()),
        ..Step::default()
    }
}

/// What a pair of the fixtures is, by its certificate.
fn info(pair: &str) -> Info {
    info_of(&Certificate::from_pem(&fixture(&format!("{pair}.cert.pem"))).unwrap())
}

/// What importing or getting a pair gives.
fn ok(pair: &str) -> String {
    format!("ok {}", info(pair).key_id)
}

fn case(name: &str, steps: Vec<Step>, gave: &[&str], keys: &[&str]) -> Case {
    Case {
        name: name.to_string(),
        steps,
        expect: Outcome {
            steps: gave.iter().map(ToString::to_string).collect(),
            keys: keys.iter().map(|pair| info(pair)).collect(),
        },
    }
}

fn cases() -> Vec<Case> {
    vec![
        case(
            "a-key-is-kept-with-its-certificate",
            vec![
                import("a-signer"),
                of("get", "a.example"),
                of("get", "b.example"),
            ],
            &[&ok("a-signer"), &ok("a-signer"), "none"],
            &["a-signer"],
        ),
        case(
            "keys-are-listed-by-publisher",
            vec![import("b-signer"), import("a-signer")],
            &[&ok("b-signer"), &ok("a-signer")],
            &["a-signer", "b-signer"],
        ),
        case(
            "a-publisher-has-one-key",
            vec![import("a-signer"), import("a-second"), import("a-signer")],
            &[&ok("a-signer"), "key-exists", "key-exists"],
            &["a-signer"],
        ),
        case(
            "a-key-is-replaced-when-that-is-asked-for",
            vec![
                import("a-signer"),
                replace("a-second"),
                of("get", "a.example"),
            ],
            &[&ok("a-signer"), &ok("a-second"), &ok("a-second")],
            &["a-second"],
        ),
        case(
            "replacing-where-there-is-none-keeps-the-key",
            vec![replace("a-signer")],
            &[&ok("a-signer")],
            &["a-signer"],
        ),
        case(
            "a-key-that-is-not-the-certificates",
            vec![
                import_with("a-signer", "a-second"),
                import_with("a-signer", "b-signer"),
            ],
            &["invalid-key", "invalid-key"],
            &[],
        ),
        case(
            "a-certificate-that-is-not-a-signers",
            vec![import("a-issuer"), import("a-root")],
            &["invalid-key", "invalid-key"],
            &[],
        ),
        case(
            "a-key-is-removed",
            vec![
                import("a-signer"),
                import("b-signer"),
                of("remove", "a.example"),
                of("remove", "a.example"),
                of("get", "a.example"),
                import("a-second"),
            ],
            &[
                &ok("a-signer"),
                &ok("b-signer"),
                "ok",
                "no-such-key",
                "none",
                &ok("a-second"),
            ],
            &["a-second", "b-signer"],
        ),
    ]
}

vector_tests!("testdata/vectors/keys.json", Layout::Pretty);

/// Makes the keys and certificates the cases use. They are made once: the
/// vectors have their ids and their dates.
#[test]
#[ignore = "rewrites the keys the vectors are about"]
fn regenerate_key_fixtures() {
    use orbital::opki::{Algorithm, SigningKey, ca};
    use time::macros::datetime;
    let write = |name: &str, certificate: &Certificate, key: &PrivateKey| {
        let dir = Path::new(FIXTURES);
        std::fs::write(dir.join(format!("{name}.cert.pem")), certificate.to_pem()).unwrap();
        std::fs::write(dir.join(format!("{name}.key.pem")), key.to_pkcs8_pem()).unwrap();
    };
    let at = |name: &str| ca::Params::named(name).not_before(datetime!(2026-12-22 00:00:00 UTC));
    let key = || PrivateKey::generate(Algorithm::Ed25519).unwrap();
    for publisher in ["a", "b"] {
        let domain: Domain = format!("{publisher}.example").parse().unwrap();
        let (root_key, issuer_key) = (key(), key());
        let root = ca::root(&domain, &root_key, at("root")).unwrap();
        let issuer =
            ca::issuer(&root, &root_key, &issuer_key.public_key_der(), at("issuer")).unwrap();
        let signer = |name: &str| {
            let signer_key = key();
            let certificate =
                ca::signer(&issuer, &issuer_key, &signer_key.public_key_der(), at(name)).unwrap();
            (certificate, signer_key)
        };
        let (certificate, signer_key) = signer("release");
        write(&format!("{publisher}-signer"), &certificate, &signer_key);
        if publisher == "a" {
            let (certificate, signer_key) = signer("next");
            write("a-second", &certificate, &signer_key);
            write("a-issuer", &issuer, &issuer_key);
            write("a-root", &root, &root_key);
        }
    }
}

#[test]
fn a_key_store_that_others_can_read_is_not_used() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let user = dir.path().join("orbital");
    let code = |result: orbital::Result<Option<KeyStore>>| match result {
        Ok(Some(_)) => "ok",
        Ok(None) => "none",
        Err(error) => pelz::Code::code(&error),
    };
    assert_eq!(code(KeyStore::open(&user)), "none");
    drop(KeyStore::open_or_create(&user).unwrap());
    let file = user.join("signing.db");
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!((mode(&user), mode(&file)), (0o700, 0o600));
    assert_eq!(code(KeyStore::open(&user)), "ok");

    let set = |path: &Path, mode: u32| {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    for open in [0o640, 0o604, 0o660] {
        set(&file, open);
        assert_eq!(code(KeyStore::open(&user)), "invalid-key", "{open:o}");
    }
    set(&file, 0o600);
    for open in [0o750, 0o705, 0o770] {
        set(&user, open);
        assert_eq!(code(KeyStore::open(&user)), "invalid-key", "{open:o}");
    }
    set(&user, 0o700);
    assert_eq!(code(KeyStore::open(&user)), "ok");

    // a file that is not a key store is not taken for one
    std::fs::write(&file, "not a database, and long enough to be read as one").unwrap();
    assert_eq!(code(KeyStore::open(&user)), "invalid-key");
}

#[test]
fn a_stored_key_signs_and_is_not_written_out() {
    use orbital::opki::SigningKey;
    let dir = tempfile::tempdir().unwrap();
    let mut store = KeyStore::open_or_create(dir.path()).unwrap();
    let certificate = Certificate::from_pem(&fixture("a-signer.cert.pem")).unwrap();
    let pem = fixture("a-signer.key.pem");
    let key = PrivateKey::from_pkcs8_pem(&pem).unwrap();
    store.import(&certificate, &key, Existing::Keep).unwrap();
    let stored = store.get(&"a.example".parse().unwrap()).unwrap().unwrap();
    assert_eq!(stored.key_id(), certificate.key_id());
    assert!(certificate.matches_key(&stored));
    let shown = format!("{stored:?}");
    let secret = pem.lines().nth(1).unwrap();
    assert!(!shown.contains(secret), "{shown}");
}

/// A key store and a registry that the Go implementation reads, and ones it
/// wrote that are read here. Run by hand, and by the Interop workflow of
/// orbital-go, with a directory the two share:
///
///     ORBITAL_INTEROP=/tmp/x cargo test --test keys -- --ignored interop_write
///     (in orbital-go) ORBITAL_INTEROP=/tmp/x go test ./tree/ -run Interop
///     ORBITAL_INTEROP=/tmp/x cargo test --test keys -- --ignored interop_read
mod interop {
    use super::*;
    use orbital::tree::Registry;

    fn user(side: &str) -> std::path::PathBuf {
        let dir = std::env::var("ORBITAL_INTEROP").expect("ORBITAL_INTEROP names a directory");
        // apart from what the repositories' test of the same kind writes
        Path::new(&dir).join("keys").join(side).join("user")
    }

    fn pair(name: &str) -> (Certificate, PrivateKey) {
        (
            Certificate::from_pem(&fixture(&format!("{name}.cert.pem"))).unwrap(),
            PrivateKey::from_pkcs8_pem(&fixture(&format!("{name}.key.pem"))).unwrap(),
        )
    }

    #[test]
    #[ignore = "writes where ORBITAL_INTEROP says"]
    fn interop_write() {
        let user = user("rust");
        let _ = std::fs::remove_dir_all(user.parent().unwrap());
        let mut store = KeyStore::open_or_create(&user).unwrap();
        for name in ["b-signer", "a-signer"] {
            let (certificate, key) = pair(name);
            store.import(&certificate, &key, Existing::Keep).unwrap();
        }
        let tree = user.parent().unwrap().join("tree");
        std::fs::create_dir_all(tree.join(".ops")).unwrap();
        drop(
            orbital::tree::State::open(
                &tree.join(".ops/state.db"),
                orbital::tree::Access::Writable,
            )
            .unwrap(),
        );
        let mut registry = Registry::open_or_create(&user).unwrap();
        let name = "work".parse().unwrap();
        registry.add(&name, &tree).unwrap();
        registry.switch(&name).unwrap();
    }

    #[test]
    #[ignore = "reads where ORBITAL_INTEROP says"]
    fn interop_read() {
        // what Go wrote, and then what this wrote, to which Go added
        for (side, keys) in [
            ("go", vec!["a-signer", "b-signer"]),
            ("rust", vec!["a-second", "b-signer"]),
        ] {
            let user = user(side);
            let store = KeyStore::open(&user).unwrap().unwrap();
            let listed: Vec<Info> = store
                .list()
                .unwrap()
                .iter()
                .map(|info| Info {
                    publisher: info.publisher.to_string(),
                    key_id: info.key_id.to_string(),
                    algorithm: info.algorithm.as_str().to_string(),
                    name: info.name.clone(),
                    not_before: info.not_before.format(&Rfc3339).unwrap(),
                    not_after: info.not_after.format(&Rfc3339).unwrap(),
                })
                .collect();
            let expected: Vec<Info> = keys.iter().map(|name| info(name)).collect();
            assert_eq!(listed, expected, "{side}");
            let stored = store.get(&"b.example".parse().unwrap()).unwrap().unwrap();
            assert!(stored.certificate.matches_key(&stored.key), "{side}");

            let registry = Registry::open(&user).unwrap().unwrap();
            let trees: Vec<(String, bool)> = registry
                .list()
                .unwrap()
                .iter()
                .map(|listed| (listed.tree.name.to_string(), listed.current))
                .collect();
            let wanted = match side {
                "go" => vec![("work".to_string(), true)],
                _ => vec![("other".to_string(), true), ("work".to_string(), false)],
            };
            assert_eq!(trees, wanted, "{side}");
        }
    }
}
