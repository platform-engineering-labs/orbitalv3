//! A tree's intent: Treefiles laid one over another, what they come to
//! written out as a Treefile, and as a tree's database has it.
//!
//! The cases are the cross-implementation test vectors. The expected result
//! of each is worked out by hand from the rules. After changing the cases,
//! regenerate the file:
//!
//!     cargo test -- --ignored regenerate_vectors

#![cfg(all(feature = "engine", unix))]

mod common;

use orbital::{
    engine::{Intent, Treefile},
    tree::Setting,
};
use pelz::vectors::Layout;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Outcome {
    /// `ok`, or the code of the error.
    result: String,
    /// What they come to, as a Treefile evaluates to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    value: Option<Value>,
    /// The same, written as a Treefile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pkl: Option<String>,
    /// The same, as the rows of a tree's `intent` table, each `kind name
    /// type value` in order. A repository's value is JSON, with its keys
    /// in the order of their names and no space in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rows: Option<Vec<[String; 4]>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Case {
    name: String,
    /// Treefiles, each as it evaluates: the first, and each that is laid
    /// over what came before it, in order.
    said: Vec<Value>,
    /// What the properties came to, each `name`, `type` and `value`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    properties: Vec<[String; 3]>,
    expect: Outcome,
}

impl Case {
    fn run(&self) -> Outcome {
        let came = || -> orbital::Result<Outcome> {
            let mut whole = Treefile::empty();
            for one in &self.said {
                whole.merge(&Treefile::from_value(one.clone())?)?;
            }
            let properties: Vec<Setting> = self
                .properties
                .iter()
                .map(|[name, kind, value]| Setting {
                    name: name.clone(),
                    kind: kind.clone(),
                    value: value.clone(),
                })
                .collect();
            let intent = Intent {
                said: whole,
                properties,
                layers: Vec::new(),
            };
            let recorded = intent.record();
            // what is recorded is read back as what it was
            let mut again = recorded.clone();
            again.layers = Vec::new();
            assert_eq!(Intent::read(again)?, intent, "{}", self.name);
            Ok(Outcome {
                result: "ok".to_string(),
                value: Some(intent.said.to_value()),
                pkl: Some(intent.said.to_pkl(&intent.properties)),
                rows: Some(
                    recorded
                        .rows
                        .into_iter()
                        .map(|row| [row.kind, row.name, row.written, row.value])
                        .collect(),
                ),
            })
        };
        came().unwrap_or_else(|error| Outcome {
            result: pelz::Code::code(&error).to_string(),
            value: None,
            pkl: None,
            rows: None,
        })
    }
}

// --- writing a case ---

fn ok(
    name: &str,
    said: Vec<Value>,
    properties: &[[&str; 3]],
    value: Value,
    pkl: &str,
    rows: &[[&str; 4]],
) -> Case {
    Case {
        name: name.to_string(),
        said,
        properties: properties
            .iter()
            .map(|one| one.map(str::to_string))
            .collect(),
        expect: Outcome {
            result: "ok".to_string(),
            value: Some(value),
            pkl: Some(pkl.to_string()),
            rows: Some(rows.iter().map(|row| row.map(str::to_string)).collect()),
        },
    }
}

fn refused(name: &str, said: Vec<Value>, code: &str) -> Case {
    Case {
        name: name.to_string(),
        said,
        properties: Vec::new(),
        expect: Outcome {
            result: code.to_string(),
            value: None,
            pkl: None,
            rows: None,
        },
    }
}

const MAIN: &str = "https://r.example/a.example/main";
const MORE: &str = "https://r.example/b.example/more";

fn cases() -> Vec<Case> {
    let main = |channel: &str| json!({"address": MAIN, "channels": [channel]});
    vec![
        ok(
            "nothing-is-said",
            vec![],
            &[],
            json!({"repositories": [], "packages": []}),
            "amends \"orbital:/treefile.pkl\"\n\nrepositories {}\n\npackages {}\n",
            &[],
        ),
        ok(
            "one-treefile-is-what-it-says",
            vec![json!({
                "os": "linux",
                "arch": "arm64",
                "security": "offline",
                "history": 7,
                "repositories": [main("stable")],
                "packages": ["a.example/app@1.0.0", "a.example/tool"],
            })],
            &[["channel", "String", "stable"], ["tool", "Boolean", "true"]],
            json!({
                "os": "linux",
                "arch": "arm64",
                "security": "offline",
                "history": 7,
                "repositories": [main("stable")],
                "packages": ["a.example/app@1.0.0", "a.example/tool"],
            }),
            "amends \"orbital:/treefile.pkl\"\n\n\
             // What the properties of the Treefiles this is from came to:\n\
             //   channel = \"stable\"\n\
             //   tool = true\n\n\
             os = \"linux\"\narch = \"arm64\"\nsecurity = \"offline\"\nhistory = 7\n\n\
             repositories {\n  new {\n    address = \"https://r.example/a.example/main\"\n    \
             channels {\n      \"stable\"\n    }\n  }\n}\n\n\
             packages {\n  \"a.example/app@1.0.0\"\n  \"a.example/tool\"\n}\n",
            &[
                ["setting", "os", "", "linux"],
                ["setting", "arch", "", "arm64"],
                ["setting", "security", "", "offline"],
                ["setting", "history", "", "7"],
                [
                    "repository",
                    "a.example/main",
                    "",
                    "{\"address\":\"https://r.example/a.example/main\",\"channels\":[\"stable\"]}",
                ],
                ["package", "a.example/app", "", "a.example/app@1.0.0"],
                ["package", "a.example/tool", "", "a.example/tool"],
                ["property", "channel", "String", "stable"],
                ["property", "tool", "Boolean", "true"],
            ],
        ),
        // what is as it is where it is not said is left out, and what a
        // repository says is all written
        ok(
            "a-repository-says-all-it-has",
            vec![json!({
                "security": "default",
                "history": 5,
                "repositories": [{
                    "address": MAIN,
                    "publish": "s3://bucket/a.example/main",
                    "channels": ["stable", "beta"],
                    "priority": 2,
                    "prune": 3,
                    "enabled": false,
                    "fetchCredential": "reader",
                    "publishCredential": "writer",
                }, {
                    "address": MORE,
                    "channels": ["stable"],
                    "priority": 0,
                    "prune": 0,
                    "enabled": true,
                }],
                "packages": [],
            })],
            &[
                ["labels", "other", "[\"one\"]"],
                ["note", "String", "a \"quoted\" \\ one"],
            ],
            json!({
                "security": "default",
                "history": 5,
                "repositories": [{
                    "address": MAIN,
                    "publish": "s3://bucket/a.example/main",
                    "channels": ["beta", "stable"],
                    "priority": 2,
                    "prune": 3,
                    "enabled": false,
                    "fetchCredential": "reader",
                    "publishCredential": "writer",
                }, {"address": MORE, "channels": ["stable"]}],
                "packages": [],
            }),
            "amends \"orbital:/treefile.pkl\"\n\n\
             // What the properties of the Treefiles this is from came to:\n\
             //   labels = [\"one\"]\n\
             //   note = \"a \\\"quoted\\\" \\\\ one\"\n\n\
             security = \"default\"\nhistory = 5\n\n\
             repositories {\n  new {\n    address = \"https://r.example/a.example/main\"\n    \
             publish = \"s3://bucket/a.example/main\"\n    \
             channels {\n      \"beta\"\n      \"stable\"\n    }\n    \
             priority = 2\n    prune = 3\n    enabled = false\n    \
             fetchCredential = \"reader\"\n    publishCredential = \"writer\"\n  }\n  \
             new {\n    address = \"https://r.example/b.example/more\"\n    \
             channels {\n      \"stable\"\n    }\n  }\n}\n\n\
             packages {}\n",
            &[
                ["setting", "security", "", "default"],
                ["setting", "history", "", "5"],
                [
                    "repository",
                    "a.example/main",
                    "",
                    "{\"address\":\"https://r.example/a.example/main\",\"channels\":[\"beta\",\"stable\"],\"enabled\":false,\"fetchCredential\":\"reader\",\"priority\":2,\"prune\":3,\"publish\":\"s3://bucket/a.example/main\",\"publishCredential\":\"writer\"}",
                ],
                [
                    "repository",
                    "b.example/more",
                    "",
                    "{\"address\":\"https://r.example/b.example/more\",\"channels\":[\"stable\"]}",
                ],
                ["property", "labels", "other", "[\"one\"]"],
                ["property", "note", "String", "a \"quoted\" \\ one"],
            ],
        ),
        // A layer adds what was not said, and is what holds where both
        // say: a package is asked for as the layer asks, where it was, and
        // a repository is the layer's whole.
        ok(
            "a-layer-adds-and-is-what-holds",
            vec![
                json!({
                    "os": "linux",
                    "history": 7,
                    "repositories": [{"address": MAIN, "channels": ["stable"], "priority": 4}],
                    "packages": ["a.example/app@1.0.0", "a.example/tool"],
                }),
                json!({
                    "arch": "arm64",
                    "security": "offline",
                    "repositories": [
                        {"address": MORE, "channels": ["stable"]},
                        main("beta"),
                    ],
                    "packages": ["b.example/extra", "a.example/app@2.0.0"],
                }),
            ],
            &[],
            json!({
                "os": "linux",
                "arch": "arm64",
                "security": "offline",
                "history": 7,
                "repositories": [main("beta"), {"address": MORE, "channels": ["stable"]}],
                "packages": ["a.example/app@2.0.0", "a.example/tool", "b.example/extra"],
            }),
            "amends \"orbital:/treefile.pkl\"\n\n\
             os = \"linux\"\narch = \"arm64\"\nsecurity = \"offline\"\nhistory = 7\n\n\
             repositories {\n  new {\n    address = \"https://r.example/a.example/main\"\n    \
             channels {\n      \"beta\"\n    }\n  }\n  \
             new {\n    address = \"https://r.example/b.example/more\"\n    \
             channels {\n      \"stable\"\n    }\n  }\n}\n\n\
             packages {\n  \"a.example/app@2.0.0\"\n  \"a.example/tool\"\n  \"b.example/extra\"\n}\n",
            &[
                ["setting", "os", "", "linux"],
                ["setting", "arch", "", "arm64"],
                ["setting", "security", "", "offline"],
                ["setting", "history", "", "7"],
                [
                    "repository",
                    "a.example/main",
                    "",
                    "{\"address\":\"https://r.example/a.example/main\",\"channels\":[\"beta\"]}",
                ],
                [
                    "repository",
                    "b.example/more",
                    "",
                    "{\"address\":\"https://r.example/b.example/more\",\"channels\":[\"stable\"]}",
                ],
                ["package", "a.example/app", "", "a.example/app@2.0.0"],
                ["package", "a.example/tool", "", "a.example/tool"],
                ["package", "b.example/extra", "", "b.example/extra"],
            ],
        ),
        // what a layer does not say is as it was, and each is laid over
        // what came of those before it
        ok(
            "layers-are-laid-in-order",
            vec![
                json!({"security": "offline", "history": 7, "packages": ["a.example/app"]}),
                json!({"history": 3, "packages": ["a.example/app@1.0.0"]}),
                json!({"security": "default", "packages": []}),
                json!({"history": 4}),
            ],
            &[],
            json!({
                "security": "default",
                "history": 4,
                "repositories": [],
                "packages": ["a.example/app@1.0.0"],
            }),
            "amends \"orbital:/treefile.pkl\"\n\n\
             security = \"default\"\nhistory = 4\n\n\
             repositories {}\n\n\
             packages {\n  \"a.example/app@1.0.0\"\n}\n",
            &[
                ["setting", "security", "", "default"],
                ["setting", "history", "", "4"],
                ["package", "a.example/app", "", "a.example/app@1.0.0"],
            ],
        ),
        // Treefiles that are laid one over another are for one platform
        refused(
            "a-layer-for-another-operating-system-is-refused",
            vec![json!({"os": "linux"}), json!({"os": "darwin"})],
            "invalid-platform",
        ),
        refused(
            "a-layer-for-another-architecture-is-refused",
            vec![
                json!({"os": "linux", "arch": "arm64"}),
                json!({"arch": "x8664"}),
            ],
            "invalid-platform",
        ),
        // and what they come to is a platform
        refused(
            "layers-that-come-to-no-platform-are-refused",
            vec![json!({"os": "darwin"}), json!({"arch": "x8664"})],
            "invalid-platform",
        ),
        // each is held to what a Treefile may say
        refused(
            "a-layer-that-is-no-treefile-is-refused",
            vec![json!({}), json!({"packages": ["app"]})],
            "invalid-treefile",
        ),
    ]
}

vector_tests!("testdata/vectors/intents.json", Layout::Pretty);
