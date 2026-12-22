//! A tree's configuration against the rules in `Design.md`.
//!
//! The cases are the cross-implementation test vectors. After changing them,
//! regenerate the file:
//!
//!     cargo test -- --ignored regenerate_vectors

#![cfg(feature = "tree")]

mod common;

use orbital::tree::{Security, TreeConfig};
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
    /// For `ok`: the configuration written as a `tree.pkl`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    written: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Case {
    name: String,
    /// The text of the `tree.pkl`.
    text: String,
    expect: Outcome,
}

impl Case {
    fn run(&self) -> Outcome {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tree.pkl");
        std::fs::write(&path, &self.text).unwrap();
        match TreeConfig::load(&path) {
            Ok(config) => Outcome {
                result: "ok".to_string(),
                platform: Some(config.platform.to_string()),
                security: Some(config.security.as_str().to_string()),
                reversible: Some(config.reversible),
                written: Some(config.to_pkl()),
            },
            Err(error) => Outcome {
                result: pelz::Code::code(&error).to_string(),
                platform: None,
                security: None,
                reversible: None,
                written: None,
            },
        }
    }
}

const AMENDS: &str = "amends \"orbital:/tree.pkl\"\n\n";

/// A `tree.pkl` that amends the schema with `body`.
fn amending(body: &str) -> String {
    format!("{AMENDS}{body}")
}

fn ok(
    name: &str,
    text: String,
    platform: &str,
    security: &str,
    reversible: u16,
    more: &str,
) -> Case {
    let (os, arch) = platform.split_once('-').unwrap();
    Case {
        name: name.to_string(),
        text,
        expect: Outcome {
            result: "ok".to_string(),
            platform: Some(platform.to_string()),
            security: Some(security.to_string()),
            reversible: Some(reversible),
            written: Some(format!("{AMENDS}os = \"{os}\"\narch = \"{arch}\"\n{more}")),
        },
    }
}

fn err(name: &str, text: String, code: &str) -> Case {
    Case {
        name: name.to_string(),
        text,
        expect: Outcome {
            result: code.to_string(),
            platform: None,
            security: None,
            reversible: None,
            written: None,
        },
    }
}

fn cases() -> Vec<Case> {
    let linux = "os = \"linux\"\narch = \"arm64\"\n";
    vec![
        ok("a-tree", amending(linux), "linux-arm64", "default", 5, ""),
        ok(
            "every-platform-a-tree-may-be-for",
            amending("os = \"linux\"\narch = \"x8664\"\n"),
            "linux-x8664",
            "default",
            5,
            "",
        ),
        ok(
            "a-tree-for-darwin",
            amending("os = \"darwin\"\narch = \"arm64\"\n"),
            "darwin-arm64",
            "default",
            5,
            "",
        ),
        ok(
            "offline-and-nothing-reversed",
            amending(&format!("{linux}security = \"offline\"\nreversible = 0\n")),
            "linux-arm64",
            "offline",
            0,
            "security = \"offline\"\nreversible = 0\n",
        ),
        ok(
            "what-is-as-the-schema-has-it-is-not-written",
            amending(&format!("{linux}security = \"default\"\nreversible = 5\n")),
            "linux-arm64",
            "default",
            5,
            "",
        ),
        ok(
            "the-most-that-can-be-reversed",
            amending(&format!("{linux}reversible = 65535\n")),
            "linux-arm64",
            "default",
            65535,
            "reversible = 65535\n",
        ),
        ok(
            "a-value-that-is-worked-out",
            amending(
                "local mac = false\nos = if (mac) \"darwin\" else \"linux\"\narch = \"arm64\"\nreversible = 2 + 1\n",
            ),
            "linux-arm64",
            "default",
            3,
            "reversible = 3\n",
        ),
        // --- what a tree has to say ---
        err("no-platform", amending(""), "pkl"),
        err("no-architecture", amending("os = \"linux\"\n"), "pkl"),
        err(
            "a-platform-that-is-not-a-machines",
            amending("os = \"all\"\narch = \"all\"\n"),
            "pkl",
        ),
        err(
            "an-operating-system-that-is-not-one",
            amending("os = \"windows\"\narch = \"arm64\"\n"),
            "pkl",
        ),
        // each is one, and the two are not a platform
        err(
            "darwin-on-x8664",
            amending("os = \"darwin\"\narch = \"x8664\"\n"),
            "invalid-platform",
        ),
        err(
            "no-security-is-not-a-mode",
            amending(&format!("{linux}security = \"none\"\n")),
            "pkl",
        ),
        err(
            "fewer-than-none-reversed",
            amending(&format!("{linux}reversible = -1\n")),
            "pkl",
        ),
        err(
            "more-reversed-than-a-number-holds",
            amending(&format!("{linux}reversible = 65536\n")),
            "pkl",
        ),
        err(
            "a-setting-that-is-not-known",
            amending(&format!("{linux}mode = \"root\"\n")),
            "pkl",
        ),
        // --- a tree's configuration reads nothing ---
        err(
            "reading-the-environment",
            amending("os = read(\"env:HOME\")\narch = \"arm64\"\n"),
            "pkl",
        ),
        err(
            "reading-a-property",
            amending("os = read(\"prop:os\")\narch = \"arm64\"\n"),
            "pkl",
        ),
        err(
            "reading-a-file",
            amending("os = read(\"file:///etc/hostname\").text\narch = \"arm64\"\n"),
            "pkl",
        ),
        err("not-pkl", "this is not Pkl {".to_string(), "pkl"),
        // --- what is evaluated is checked again ---
        ok(
            "a-module-that-does-not-amend-the-schema",
            format!("{linux}security = \"offline\"\nreversible = 1\n"),
            "linux-arm64",
            "offline",
            1,
            "security = \"offline\"\nreversible = 1\n",
        ),
        err(
            "a-module-that-leaves-something-out",
            linux.to_string(),
            "invalid-tree",
        ),
        err(
            "a-module-with-something-more",
            format!("{linux}security = \"default\"\nreversible = 5\nmode = \"root\"\n"),
            "invalid-tree",
        ),
        err(
            "a-module-with-a-security-that-is-not-one",
            format!("{linux}security = \"none\"\nreversible = 5\n"),
            "invalid-tree",
        ),
        err(
            "a-module-with-a-count-that-is-not-one",
            format!("{linux}security = \"default\"\nreversible = \"five\"\n"),
            "invalid-tree",
        ),
    ]
}

vector_tests!("testdata/vectors/tree_configs.json", Layout::Pretty);

#[test]
fn what_is_written_is_read_back() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tree.pkl");
    for platform in ["linux-arm64", "linux-x8664", "darwin-arm64"] {
        let mut config = TreeConfig::new(platform.parse().unwrap()).unwrap();
        for (security, reversible) in [
            (Security::Default, 5),
            (Security::Offline, 0),
            (Security::Default, 12),
        ] {
            config.security = security;
            config.reversible = reversible;
            std::fs::write(&path, config.to_pkl()).unwrap();
            assert_eq!(TreeConfig::load(&path).unwrap(), config);
        }
    }
    for platform in ["linux-all", "all-all", "darwin-all"] {
        let error = TreeConfig::new(platform.parse().unwrap()).unwrap_err();
        assert_eq!(pelz::Code::code(&error), "invalid-platform");
    }
}
