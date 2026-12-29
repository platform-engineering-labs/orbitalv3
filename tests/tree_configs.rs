//! A tree's configuration against the rules in `Design.md`: what the
//! namespace `tree` of a tree's `config` says, and what a tree is by it.
//!
//! The cases are the cross-implementation test vectors. The expected result
//! of each is worked out by hand from the rules. After changing the cases,
//! regenerate the file:
//!
//!     cargo test -- --ignored regenerate_vectors

#![cfg(feature = "tree")]

mod common;

use orbital::tree::{Security, Setting, TreeConfig};
use pelz::vectors::Layout;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Outcome {
    /// `ok`, or an error code.
    result: String,
    /// For `ok`: what the tree is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    platform: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    security: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reversible: Option<u16>,
    /// For `ok`: the configuration as a tree's database has it, each
    /// `name:type=value`, in the order it is written.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    written: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Case {
    name: String,
    /// What the tree's database says, each `name=value`.
    settings: Vec<String>,
    /// The platform of the machine, where it is one a tree may be for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    machine: Option<String>,
    expect: Outcome,
}

impl Case {
    fn run(&self) -> Outcome {
        let settings: Vec<Setting> = self
            .settings
            .iter()
            .map(|short| {
                let (name, value) = short.split_once('=').unwrap();
                Setting {
                    name: name.to_string(),
                    // what it is written as is a record, and is not read
                    kind: "String".to_string(),
                    value: value.to_string(),
                }
            })
            .collect();
        let machine = self.machine.as_deref().map(|text| text.parse().unwrap());
        match TreeConfig::from_settings(&settings, machine) {
            Ok(config) => Outcome {
                result: "ok".to_string(),
                platform: Some(config.platform.to_string()),
                security: Some(config.security.as_str().to_string()),
                reversible: Some(config.reversible),
                written: config
                    .settings()
                    .iter()
                    .map(|one| format!("{}:{}={}", one.name, one.kind, one.value))
                    .collect(),
            },
            Err(error) => Outcome {
                result: pelz::Code::code(&error).to_string(),
                platform: None,
                security: None,
                reversible: None,
                written: Vec::new(),
            },
        }
    }
}

// --- writing a case ---

fn ok(
    name: &str,
    settings: &[&str],
    machine: Option<&str>,
    platform: &str,
    security: &str,
    reversible: u16,
) -> Case {
    let (os, arch) = platform.split_once('-').unwrap();
    Case {
        name: name.to_string(),
        settings: settings.iter().map(ToString::to_string).collect(),
        machine: machine.map(ToString::to_string),
        expect: Outcome {
            result: "ok".to_string(),
            platform: Some(platform.to_string()),
            security: Some(security.to_string()),
            reversible: Some(reversible),
            written: vec![
                format!("os:String={os}"),
                format!("arch:String={arch}"),
                format!("security:String={security}"),
                format!("reversible:Int={reversible}"),
            ],
        },
    }
}

fn err(name: &str, settings: &[&str], machine: Option<&str>, code: &str) -> Case {
    Case {
        name: name.to_string(),
        settings: settings.iter().map(ToString::to_string).collect(),
        machine: machine.map(ToString::to_string),
        expect: Outcome {
            result: code.to_string(),
            platform: None,
            security: None,
            reversible: None,
            written: Vec::new(),
        },
    }
}

fn cases() -> Vec<Case> {
    let linux = ["os=linux", "arch=arm64"];
    let with = |more: &[&'static str]| -> Vec<&'static str> {
        linux.iter().copied().chain(more.iter().copied()).collect()
    };
    vec![
        ok(
            "a-tree",
            &with(&["security=default", "reversible=5"]),
            None,
            "linux-arm64",
            "default",
            5,
        ),
        ok(
            "in-any-order",
            &["reversible=5", "security=default", "arch=arm64", "os=linux"],
            None,
            "linux-arm64",
            "default",
            5,
        ),
        ok(
            "a-tree-for-linux-on-x8664",
            &["os=linux", "arch=x8664"],
            None,
            "linux-x8664",
            "default",
            5,
        ),
        ok(
            "a-tree-for-darwin",
            &["os=darwin", "arch=arm64"],
            None,
            "darwin-arm64",
            "default",
            5,
        ),
        ok(
            "offline-and-nothing-reversed",
            &with(&["security=offline", "reversible=0"]),
            None,
            "linux-arm64",
            "offline",
            0,
        ),
        ok(
            "the-most-that-can-be-reversed",
            &with(&["reversible=65535"]),
            None,
            "linux-arm64",
            "default",
            65535,
        ),
        // what is not said is as a new tree has it
        ok(
            "what-is-not-said-is-as-a-new-tree-has-it",
            &linux,
            None,
            "linux-arm64",
            "default",
            5,
        ),
        // and the platform is then the machine's, whatever else is said
        ok(
            "no-platform-is-the-machines",
            &[],
            Some("darwin-arm64"),
            "darwin-arm64",
            "default",
            5,
        ),
        ok(
            "no-platform-with-the-rest-said",
            &["security=offline", "reversible=2"],
            Some("linux-x8664"),
            "linux-x8664",
            "offline",
            2,
        ),
        // what the tree says is what it is, whatever the machine is
        ok(
            "the-trees-platform-and-not-the-machines",
            &linux,
            Some("darwin-arm64"),
            "linux-arm64",
            "default",
            5,
        ),
        err("no-platform-and-no-machine", &[], None, "invalid-tree"),
        err(
            "an-operating-system-alone",
            &["os=linux"],
            Some("linux-arm64"),
            "invalid-tree",
        ),
        err(
            "an-architecture-alone",
            &["arch=arm64"],
            Some("linux-arm64"),
            "invalid-tree",
        ),
        err(
            "a-platform-that-is-not-a-machines",
            &["os=all", "arch=all"],
            None,
            "invalid-platform",
        ),
        err(
            "an-architecture-that-is-every-one",
            &["os=linux", "arch=all"],
            None,
            "invalid-platform",
        ),
        err(
            "an-operating-system-that-is-not-one",
            &["os=plan9", "arch=arm64"],
            None,
            "invalid-platform",
        ),
        err(
            "an-architecture-that-is-not-one",
            &["os=linux", "arch=mips"],
            None,
            "invalid-platform",
        ),
        err(
            "darwin-on-x8664",
            &["os=darwin", "arch=x8664"],
            None,
            "invalid-platform",
        ),
        err(
            "a-security-that-is-not-one",
            &with(&["security=none"]),
            None,
            "invalid-tree",
        ),
        err(
            "a-security-in-capitals",
            &with(&["security=Offline"]),
            None,
            "invalid-tree",
        ),
        err(
            "fewer-than-none-reversed",
            &with(&["reversible=-1"]),
            None,
            "invalid-tree",
        ),
        err(
            "more-reversed-than-a-number-holds",
            &with(&["reversible=65536"]),
            None,
            "invalid-tree",
        ),
        err(
            "a-count-that-is-not-one",
            &with(&["reversible=five"]),
            None,
            "invalid-tree",
        ),
        err(
            "a-count-with-a-sign",
            &with(&["reversible=+5"]),
            None,
            "invalid-tree",
        ),
        err(
            "a-count-that-is-nothing",
            &with(&["reversible="]),
            None,
            "invalid-tree",
        ),
        err(
            "a-setting-that-is-not-known",
            &with(&["colour=blue"]),
            None,
            "invalid-tree",
        ),
    ]
}

vector_tests!("testdata/vectors/tree_configs.json", Layout::Pretty);

#[test]
fn what_is_written_is_read_back() {
    for platform in ["linux-arm64", "linux-x8664", "darwin-arm64"] {
        let mut config = TreeConfig::new(platform.parse().unwrap()).unwrap();
        for (security, reversible) in [
            (Security::Default, 5),
            (Security::Offline, 0),
            (Security::Default, 12),
        ] {
            config.security = security;
            config.reversible = reversible;
            assert_eq!(
                TreeConfig::from_settings(&config.settings(), None).unwrap(),
                config
            );
        }
    }
    for platform in ["linux-all", "all-all", "darwin-all"] {
        let error = TreeConfig::new(platform.parse().unwrap()).unwrap_err();
        assert_eq!(pelz::Code::code(&error), "invalid-platform");
    }
}
