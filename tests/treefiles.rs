//! Treefiles against the rules in `Design.md`.
//!
//! The cases are the cross-implementation test vectors. After changing them,
//! regenerate the file:
//!
//!     cargo test --test treefiles -- --ignored regenerate_vectors

#![cfg(feature = "engine")]

mod common;

use orbital::{engine::Treefile, tree::TrustEntry};
use pelz::vectors::Layout;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Outcome {
    /// `ok`, or an error code.
    result: String,
    /// For `ok`: what the file says of the platform, `-` for what it does
    /// not say: `linux-arm64`, `linux--`, `---`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    said: Option<String>,
    /// For `ok`: the platform of a tree that is made from it on the
    /// machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    platform: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    security: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    history: Option<u16>,
    /// For `ok`: the repositories, each written as a line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    repositories: Option<Vec<String>>,
    /// For `ok`: the packages, each as it is asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    packages: Option<Vec<String>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Case {
    name: String,
    /// The text of the Treefile.
    text: String,
    /// The platform of the machine a tree is made on.
    machine: String,
    expect: Outcome,
}

/// A repository as a line: its address, and then each thing an entry has.
fn line(entry: &TrustEntry) -> String {
    let or_none = |text: Option<String>| text.unwrap_or_else(|| "-".to_string());
    let channels: Vec<String> = entry.channels.iter().map(ToString::to_string).collect();
    format!(
        "{} channels={} priority={} prune={} enabled={} publish={} fetch-credential={} publish-credential={}",
        entry.address,
        channels.join(","),
        entry.priority,
        entry.prune,
        entry.enabled,
        or_none(entry.publish.as_ref().map(ToString::to_string)),
        or_none(entry.fetch_credential.clone()),
        or_none(entry.publish_credential.clone()),
    )
}

impl Case {
    fn run(&self) -> Outcome {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Treefile");
        std::fs::write(&path, &self.text).unwrap();
        let read = || -> orbital::Result<Outcome> {
            let file = Treefile::load(&path)?;
            let config = file.config(self.machine.parse()?)?;
            let part = |text: Option<String>| text.unwrap_or_else(|| "-".to_string());
            Ok(Outcome {
                result: "ok".to_string(),
                said: Some(format!(
                    "{}-{}",
                    part(file.os.map(|os| os.to_string())),
                    part(file.arch.map(|arch| arch.to_string()))
                )),
                platform: Some(config.platform.to_string()),
                security: Some(config.security.as_str().to_string()),
                history: Some(config.history),
                // those given by where they are, and then those given by
                // their short names, each of which begins with its name
                repositories: Some(
                    (file.repositories.iter().map(line))
                        .chain(file.named.iter().map(|named| {
                            let as_found = named.at("file:///nowhere/a/b".parse().unwrap());
                            line(&as_found).replacen(
                                "file:///nowhere/a/b",
                                &named.name.to_string(),
                                1,
                            )
                        }))
                        .collect(),
                ),
                packages: Some(file.packages.iter().map(ToString::to_string).collect()),
            })
        };
        read().unwrap_or_else(|error| err_outcome(pelz::Code::code(&error)))
    }
}

fn err_outcome(code: &str) -> Outcome {
    Outcome {
        result: code.to_string(),
        said: None,
        platform: None,
        security: None,
        history: None,
        repositories: None,
        packages: None,
    }
}

const AMENDS: &str = "amends \"orbital:/treefile.pkl\"\n\n";

/// A Treefile that amends the schema with `body`.
fn amending(body: &str) -> String {
    format!("{AMENDS}{body}")
}

/// A Treefile that amends the schema with one repository, whose body is
/// `body`.
fn with_repository(body: &str) -> String {
    amending(&format!("repositories {{\n  new {{\n{body}  }}\n}}\n"))
}

/// A Treefile that amends the schema with the packages `packages`.
fn with_packages(packages: &[&str]) -> String {
    let lines: String = packages
        .iter()
        .map(|package| format!("  \"{package}\"\n"))
        .collect();
    amending(&format!("packages {{\n{lines}}}\n"))
}

struct Ok<'a> {
    said: &'a str,
    platform: &'a str,
    security: &'a str,
    history: u16,
    repositories: &'a [&'a str],
    packages: &'a [&'a str],
}

/// What a Treefile that says nothing gives, on linux-arm64.
const NOTHING: Ok = Ok {
    said: "---",
    platform: "linux-arm64",
    security: "default",
    history: 5,
    repositories: &[],
    packages: &[],
};

fn ok_on(name: &str, machine: &str, text: String, expect: Ok) -> Case {
    let owned = |texts: &[&str]| texts.iter().map(ToString::to_string).collect();
    Case {
        name: name.to_string(),
        text,
        machine: machine.to_string(),
        expect: Outcome {
            result: "ok".to_string(),
            said: Some(expect.said.to_string()),
            platform: Some(expect.platform.to_string()),
            security: Some(expect.security.to_string()),
            history: Some(expect.history),
            repositories: Some(owned(expect.repositories)),
            packages: Some(owned(expect.packages)),
        },
    }
}

fn ok(name: &str, text: String, expect: Ok) -> Case {
    ok_on(name, "linux-arm64", text, expect)
}

fn err_on(name: &str, machine: &str, text: String, code: &str) -> Case {
    Case {
        name: name.to_string(),
        text,
        machine: machine.to_string(),
        expect: err_outcome(code),
    }
}

fn err(name: &str, text: String, code: &str) -> Case {
    err_on(name, "linux-arm64", text, code)
}

const MAIN: &str = "https://r.example/a.example/main";
const PLAIN: &str =
    " priority=0 prune=0 enabled=true publish=- fetch-credential=- publish-credential=-";

fn cases() -> Vec<Case> {
    let stable =
        "    address = \"https://r.example/a.example/main\"\n    channels { \"stable\" }\n";
    let main_stable = format!("{MAIN} channels=stable{PLAIN}");
    vec![
        // --- what a Treefile says ---
        ok("a-treefile-that-says-nothing", amending(""), NOTHING),
        ok(
            "everything-a-treefile-says",
            amending(
                "os = \"linux\"\narch = \"x8664\"\nsecurity = \"offline\"\nhistory = 2\n\
                 repositories {\n  new {\n    address = \"https://r.example/a.example/main\"\n    \
                 publish = \"s3://bucket/a.example/main\"\n    channels { \"stable\"; \"dev\" }\n    \
                 priority = 3\n    prune = 4\n    enabled = false\n    fetchCredential = \"reader\"\n    \
                 publishCredential = \"writer\"\n  }\n  new {\n    address = \"file:///srv/b.example/extra\"\n    \
                 channels { \"stable\" }\n  }\n}\n\
                 packages {\n  \"a.example/app\"\n  \"b.example/tool@1.2.3\"\n  \
                 \"a.example/lib@2.0.0_20261221T093000Z\"\n}\n",
            ),
            Ok {
                said: "linux-x8664",
                platform: "linux-x8664",
                security: "offline",
                history: 2,
                repositories: &[
                    "https://r.example/a.example/main channels=dev,stable priority=3 prune=4 \
                     enabled=false publish=s3://bucket/a.example/main fetch-credential=reader \
                     publish-credential=writer",
                    &format!("file:///srv/b.example/extra channels=stable{PLAIN}"),
                ],
                packages: &[
                    "a.example/app",
                    "b.example/tool@1.2.3",
                    "a.example/lib@2.0.0_20261221T093000Z",
                ],
            },
        ),
        // --- the platform ---
        ok_on(
            "what-is-not-said-of-the-platform-is-the-machines",
            "darwin-arm64",
            amending(""),
            Ok {
                platform: "darwin-arm64",
                ..NOTHING
            },
        ),
        ok_on(
            "an-operating-system-and-the-machines-architecture",
            "linux-x8664",
            amending("os = \"linux\"\n"),
            Ok {
                said: "linux--",
                platform: "linux-x8664",
                ..NOTHING
            },
        ),
        ok_on(
            "an-architecture-and-the-machines-operating-system",
            "darwin-arm64",
            amending("arch = \"arm64\"\n"),
            Ok {
                said: "--arm64",
                platform: "darwin-arm64",
                ..NOTHING
            },
        ),
        ok_on(
            "a-platform-that-is-not-the-machines",
            "darwin-arm64",
            amending("os = \"linux\"\narch = \"x8664\"\n"),
            Ok {
                said: "linux-x8664",
                platform: "linux-x8664",
                ..NOTHING
            },
        ),
        // each is one, and with the machine's the two are not a platform
        err_on(
            "darwin-on-a-machine-that-is-x8664",
            "linux-x8664",
            amending("os = \"darwin\"\n"),
            "invalid-platform",
        ),
        err(
            "darwin-on-x8664",
            amending("os = \"darwin\"\narch = \"x8664\"\n"),
            "invalid-platform",
        ),
        err(
            "a-platform-that-is-not-a-machines",
            amending("os = \"all\"\n"),
            "pkl",
        ),
        err(
            "an-operating-system-that-is-not-one",
            amending("os = \"windows\"\n"),
            "pkl",
        ),
        err(
            "no-security-is-not-a-mode",
            amending("security = \"none\"\n"),
            "pkl",
        ),
        err(
            "more-reversed-than-a-number-holds",
            amending("history = 65536\n"),
            "pkl",
        ),
        err(
            "a-setting-that-is-not-known",
            amending("mode = \"root\"\n"),
            "pkl",
        ),
        // --- repositories ---
        ok(
            "a-repository",
            with_repository(stable),
            Ok {
                repositories: &[&main_stable],
                ..NOTHING
            },
        ),
        err(
            "a-repository-without-an-address",
            with_repository("    channels { \"stable\" }\n"),
            "pkl",
        ),
        err(
            "a-repository-without-a-channel",
            with_repository("    address = \"https://r.example/a.example/main\"\n"),
            "invalid-channel",
        ),
        err(
            "a-repository-with-no-channels-in-its-list",
            with_repository(
                "    address = \"https://r.example/a.example/main\"\n    channels {}\n",
            ),
            "invalid-channel",
        ),
        err(
            "a-channel-that-is-not-one",
            with_repository(
                "    address = \"https://r.example/a.example/main\"\n    channels { \"Not A Channel\" }\n",
            ),
            "invalid-channel",
        ),
        // an address is where a repository is, and a short name is no address
        err(
            "a-repository-by-its-shorthand",
            with_repository("    address = \"a.example/main\"\n    channels { \"stable\" }\n"),
            "invalid-repository",
        ),
        // --- a repository that is given by its short name ---
        ok(
            "a-repository-by-its-short-name",
            with_repository(
                "    name = \"a.example/main\"\n    channels { \"stable\" }\n    priority = 3\n",
            ),
            Ok {
                repositories: &[
                    "a.example/main channels=stable priority=3 prune=0 enabled=true publish=- fetch-credential=- publish-credential=-",
                ],
                ..NOTHING
            },
        ),
        err(
            "a-repository-with-an-address-and-a-name",
            with_repository(
                "    address = \"https://r.example/a.example/main\"\n    name = \"a.example/main\"\n    channels { \"stable\" }\n",
            ),
            "pkl",
        ),
        err(
            "a-repository-with-neither-an-address-nor-a-name",
            with_repository("    channels { \"stable\" }\n"),
            "pkl",
        ),
        err(
            "a-short-name-that-is-not-one",
            with_repository("    name = \"main\"\n    channels { \"stable\" }\n"),
            "invalid-treefile",
        ),
        err(
            "a-short-name-that-is-an-address",
            with_repository(
                "    name = \"https://r.example/a.example/main\"\n    channels { \"stable\" }\n",
            ),
            "invalid-treefile",
        ),
        err(
            "a-repository-given-by-its-short-name-and-by-where-it-is",
            amending(
                "repositories {\n  new {\n    address = \"https://r.example/a.example/main\"\n    channels { \"stable\" }\n  }\n  new {\n    name = \"a.example/main\"\n    channels { \"stable\" }\n  }\n}\n",
            ),
            "invalid-treefile",
        ),
        err(
            "a-short-name-that-publishes-to-another-repository",
            with_repository(
                "    name = \"a.example/main\"\n    publish = \"s3://bucket/a.example/other\"\n    channels { \"stable\" }\n",
            ),
            "invalid-repository",
        ),
        err(
            "an-address-with-a-user-in-it",
            with_repository(
                "    address = \"https://user:secret@r.example/a.example/main\"\n    channels { \"stable\" }\n",
            ),
            "invalid-repository",
        ),
        err(
            "publishing-to-another-repository",
            with_repository(&format!(
                "{stable}    publish = \"s3://bucket/b.example/main\"\n"
            )),
            "invalid-repository",
        ),
        err(
            "a-credential-with-no-name",
            with_repository(&format!("{stable}    fetchCredential = \"\"\n")),
            "invalid-repository",
        ),
        err(
            "a-repository-twice",
            amending(&format!(
                "repositories {{\n  new {{\n{stable}  }}\n  new {{\n    \
                 address = \"file:///srv/a.example/main\"\n    channels {{ \"dev\" }}\n  }}\n}}\n"
            )),
            "invalid-treefile",
        ),
        err(
            "a-repository-with-something-more",
            with_repository(&format!("{stable}    mirror = true\n")),
            "pkl",
        ),
        err(
            "a-priority-below-none",
            with_repository(&format!("{stable}    priority = -1\n")),
            "pkl",
        ),
        // --- packages ---
        ok(
            "packages",
            with_packages(&["a.example/app", "a.example/lib@1.0.0"]),
            Ok {
                packages: &["a.example/app", "a.example/lib@1.0.0"],
                ..NOTHING
            },
        ),
        err(
            "a-package-without-its-publisher",
            with_packages(&["app"]),
            "invalid-treefile",
        ),
        err(
            "a-package-twice",
            with_packages(&["a.example/app", "a.example/app@1.0.0"]),
            "invalid-treefile",
        ),
        err(
            "a-package-whose-name-is-not-one",
            with_packages(&["a.example/Not A Name"]),
            "invalid-name",
        ),
        err(
            "a-package-whose-version-is-not-one",
            with_packages(&["a.example/app@one"]),
            "invalid-version",
        ),
        // --- a Treefile reads nothing ---
        err(
            "reading-the-environment",
            amending("os = read(\"env:OS\")\n"),
            "pkl",
        ),
        err(
            "reading-a-property",
            amending("os = read(\"prop:os\")\n"),
            "pkl",
        ),
        err("not-pkl", "this is not Pkl {".to_string(), "pkl"),
        // --- what is evaluated is checked again ---
        ok(
            "a-module-that-does-not-amend-the-schema",
            "os = \"linux\"\nhistory = 1\nrepositories {\n  new {\n    \
             address = \"https://r.example/a.example/main\"\n    channels { \"stable\" }\n  }\n}\n\
             packages { \"a.example/app\" }\n"
                .to_string(),
            Ok {
                said: "linux--",
                history: 1,
                repositories: &[&main_stable],
                packages: &["a.example/app"],
                ..NOTHING
            },
        ),
        ok(
            "a-module-that-says-nothing",
            "history = 5\n".to_string(),
            NOTHING,
        ),
        err(
            "a-module-with-something-more",
            "mode = \"root\"\n".to_string(),
            "invalid-treefile",
        ),
        err(
            "a-module-for-every-platform",
            "os = \"all\"\n".to_string(),
            "invalid-treefile",
        ),
        err(
            "a-module-with-an-operating-system-that-is-not-one",
            "os = \"windows\"\n".to_string(),
            "invalid-platform",
        ),
        err(
            "a-module-with-a-security-that-is-not-one",
            "security = \"none\"\n".to_string(),
            "invalid-treefile",
        ),
        err(
            "a-module-with-a-count-that-is-not-one",
            "history = 65536\n".to_string(),
            "invalid-treefile",
        ),
        err(
            "a-module-whose-packages-are-not-a-list",
            "packages = \"a.example/app\"\n".to_string(),
            "invalid-treefile",
        ),
        err(
            "a-module-with-a-package-that-is-not-text",
            "packages { 1 }\n".to_string(),
            "invalid-treefile",
        ),
        err(
            "a-module-with-a-repository-without-an-address",
            "repositories {\n  new {\n    channels { \"stable\" }\n  }\n}\n".to_string(),
            "invalid-treefile",
        ),
        err(
            "a-module-with-a-repository-with-something-more",
            "repositories {\n  new {\n    address = \"https://r.example/a.example/main\"\n    \
             channels { \"stable\" }\n    mirror = true\n  }\n}\n"
                .to_string(),
            "invalid-treefile",
        ),
    ]
}

vector_tests!("testdata/vectors/treefiles.json", Layout::Pretty);

#[test]
fn what_cannot_be_evaluated_is_said_to_be_the_file_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Treefile");
    std::fs::write(&path, "amends \"orbital:/treefile.pkl\"\nos = \n").unwrap();
    let error = orbital::engine::Treefile::load(&path).unwrap_err();
    assert_eq!(pelz::Code::code(&error), "pkl");
    let said = error.to_string();
    assert!(
        said.starts_with("the Treefile cannot be evaluated: "),
        "{said}"
    );
}

/// Where in the file the mistake is is said, by line and column, whether it
/// is in how the file is written or in what it says. Where a Treefile is
/// given a value it refuses, the place said is the Treefile's own, or none:
/// never one in the module that is written around it to give the value.
#[test]
fn what_cannot_be_evaluated_is_said_with_where_in_the_file_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let said = |name: &str, text: &str, values: &[(&str, &str)]| {
        let path = dir.path().join(name);
        std::fs::write(&path, text).unwrap();
        let values = values
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect();
        let error = Treefile::load_with(&path, &values).unwrap_err();
        assert_eq!(pelz::Code::code(&error), "pkl", "{error}");
        error.to_string()
    };
    // what it says
    let field = said(
        "Field",
        "amends \"orbital:/treefile.pkl\"\n\npackagez {}\n",
        &[],
    );
    assert!(field.ends_with("(Field, line 3, column 1)"), "{field}");
    // how it is written
    let broken = said(
        "Broken",
        "amends \"orbital:/treefile.pkl\"\npackages {\n  \"a.example/app\"\n",
        &[],
    );
    assert!(broken.contains("(Broken, line "), "{broken}");
    // a value it refuses
    let given = "extends \"orbital:/treefile.pkl\"\n\nproperties: Given\n\nclass Given {\n  channel: \"stable\"|\"beta\" = \"stable\"\n  count: Int(this > 0) = 1\n}\n";
    let constrained = said("Given", given, &[("count", "0")]);
    assert!(
        constrained.ends_with("(Given, line 7, column 14)"),
        "{constrained}"
    );
    let literal = said("Given", given, &[("channel", "nightly")]);
    assert!(literal.contains("in property 'channel'"), "{literal}");
    assert!(!literal.contains(", line "), "{literal}");
}
