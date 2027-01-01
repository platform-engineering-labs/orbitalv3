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
        // What the tree is told, by namespace. A setting is a string, an
        // integer, a number or a Boolean, and anything else is JSON. What
        // is null is not said, and a namespace with nothing said of it is
        // there still.
        ok(
            "what-the-tree-is-told",
            vec![json!({
                "config": {
                    "app": {
                        "port": 8443,
                        "ratio": 0.5,
                        "whole": 2.0,
                        "debug": false,
                        "log-level": "info",
                        "hostnames": ["a.example", "b.example"],
                        "upstreams": {"api": {"weight": 3, "url": "http://10.0.0.5"}},
                        "nothing": null,
                    },
                    "empty": {},
                },
            })],
            &[],
            json!({
                "repositories": [],
                "packages": [],
                "config": {
                    "app": {
                        "debug": false,
                        "hostnames": ["a.example", "b.example"],
                        "log-level": "info",
                        "port": 8443,
                        "ratio": 0.5,
                        "upstreams": {"api": {"url": "http://10.0.0.5", "weight": 3}},
                        "whole": 2.0,
                    },
                    "empty": {},
                },
            }),
            "amends \"orbital:/treefile.pkl\"\n\nrepositories {}\n\npackages {}\n\n\
             config {\n  [\"app\"] {\n    debug = false\n    \
             hostnames = new Listing { \"a.example\"; \"b.example\" }\n    \
             `log-level` = \"info\"\n    port = 8443\n    ratio = 0.5\n    \
             upstreams = new Mapping { [\"api\"] = new Mapping { [\"url\"] = \"http://10.0.0.5\"; [\"weight\"] = 3 } }\n    \
             whole = 2.0\n  }\n  [\"empty\"] {}\n}\n",
            &[
                ["config", "app", "namespace", ""],
                ["config", "app.debug", "Boolean", "false"],
                [
                    "config",
                    "app.hostnames",
                    "other",
                    "[\"a.example\",\"b.example\"]",
                ],
                ["config", "app.log-level", "String", "info"],
                ["config", "app.port", "Int", "8443"],
                ["config", "app.ratio", "Float", "0.5"],
                [
                    "config",
                    "app.upstreams",
                    "other",
                    "{\"api\":{\"url\":\"http://10.0.0.5\",\"weight\":3}}",
                ],
                ["config", "app.whole", "Float", "2.0"],
                ["config", "empty", "namespace", ""],
            ],
        ),
        // A layer adds a namespace, and in one that is there adds a
        // setting or is in the place of the one of its name: what it does
        // not say is as it was.
        ok(
            "a-layer-adds-to-what-the-tree-is-told",
            vec![
                json!({"config": {"app": {"port": 8443, "name": "one"}, "logging": {"level": "warn"}}}),
                json!({"config": {"app": {"port": "none", "extra": true}, "cache": {"size": 64}}}),
            ],
            &[],
            json!({
                "repositories": [],
                "packages": [],
                "config": {
                    "app": {"extra": true, "name": "one", "port": "none"},
                    "cache": {"size": 64},
                    "logging": {"level": "warn"},
                },
            }),
            "amends \"orbital:/treefile.pkl\"\n\nrepositories {}\n\npackages {}\n\n\
             config {\n  [\"app\"] {\n    extra = true\n    name = \"one\"\n    port = \"none\"\n  }\n  \
             [\"cache\"] {\n    size = 64\n  }\n  [\"logging\"] {\n    level = \"warn\"\n  }\n}\n",
            &[
                ["config", "app", "namespace", ""],
                ["config", "app.extra", "Boolean", "true"],
                ["config", "app.name", "String", "one"],
                ["config", "app.port", "String", "none"],
                ["config", "cache", "namespace", ""],
                ["config", "cache.size", "Int", "64"],
                ["config", "logging", "namespace", ""],
                ["config", "logging.level", "String", "warn"],
            ],
        ),
        // a name that is a word Pkl keeps for itself is written between
        // backticks, as one that is no name of Pkl's is
        ok(
            "a-name-that-is-a-word-of-pkl",
            vec![
                json!({"config": {"app": {"nothing": 1, "new": "x", "_": true, "News": 2, "a.b": 3}}}),
            ],
            &[],
            json!({
                "repositories": [],
                "packages": [],
                "config": {"app": {"News": 2, "_": true, "a.b": 3, "new": "x", "nothing": 1}},
            }),
            "amends \"orbital:/treefile.pkl\"\n\nrepositories {}\n\npackages {}\n\n\
             config {\n  [\"app\"] {\n    News = 2\n    `_` = true\n    `a.b` = 3\n    \
             `new` = \"x\"\n    `nothing` = 1\n  }\n}\n",
            &[
                ["config", "app", "namespace", ""],
                ["config", "app.News", "Int", "2"],
                ["config", "app._", "Boolean", "true"],
                ["config", "app.a.b", "Int", "3"],
                ["config", "app.new", "String", "x"],
                ["config", "app.nothing", "Int", "1"],
            ],
        ),
        // A tree's own templates, in the order of their packages and then
        // of their names. A layer adds one, and one of the same package and
        // name is in the place of the one that was said, whole: so what it
        // does not say is not said.
        ok(
            "the-templates-of-a-tree",
            vec![
                json!({"templates": [
                    {"package": "b.example/web", "name": "site", "text": "one\n", "path": "etc/site", "mode": 416, "owner": "www", "group": "www"},
                    {"package": "a.example/app", "name": "server.conf", "text": "listen <%= cfg.app.port %>;\n"},
                ]}),
                json!({"templates": [
                    {"package": "b.example/web", "name": "site", "text": "a \"new\" one"},
                    {"package": "a.example/app", "name": "limits", "text": "", "path": "etc/app/limits"},
                ]}),
            ],
            &[],
            json!({
                "repositories": [],
                "packages": [],
                "templates": [
                    {"package": "a.example/app", "name": "limits", "text": "", "path": "etc/app/limits"},
                    {"package": "a.example/app", "name": "server.conf", "text": "listen <%= cfg.app.port %>;\n"},
                    {"package": "b.example/web", "name": "site", "text": "a \"new\" one"},
                ],
            }),
            "amends \"orbital:/treefile.pkl\"\n\nrepositories {}\n\npackages {}\n\n\
             templates {\n  new {\n    package = \"a.example/app\"\n    name = \"limits\"\n    \
             path = \"etc/app/limits\"\n    text = \"\"\n  }\n  \
             new {\n    package = \"a.example/app\"\n    name = \"server.conf\"\n    \
             text = \"listen <%= cfg.app.port %>;\\n\"\n  }\n  \
             new {\n    package = \"b.example/web\"\n    name = \"site\"\n    \
             text = \"a \\\"new\\\" one\"\n  }\n}\n",
            &[
                [
                    "template",
                    "a.example/app:limits",
                    "",
                    "{\"path\":\"etc/app/limits\",\"text\":\"\"}",
                ],
                [
                    "template",
                    "a.example/app:server.conf",
                    "",
                    "{\"text\":\"listen <%= cfg.app.port %>;\\n\"}",
                ],
                [
                    "template",
                    "b.example/web:site",
                    "",
                    "{\"text\":\"a \\\"new\\\" one\"}",
                ],
            ],
        ),
        // one that says where it is written, and how, says all of it
        ok(
            "a-template-of-a-tree-says-all-it-has",
            vec![json!({"templates": [
                {"package": "a.example/app", "name": "x", "text": "t", "path": "etc/x", "mode": 384, "owner": "app", "group": "daemon"},
            ]})],
            &[],
            json!({
                "repositories": [],
                "packages": [],
                "templates": [
                    {"package": "a.example/app", "name": "x", "text": "t", "path": "etc/x", "mode": 384, "owner": "app", "group": "daemon"},
                ],
            }),
            "amends \"orbital:/treefile.pkl\"\n\nrepositories {}\n\npackages {}\n\n\
             templates {\n  new {\n    package = \"a.example/app\"\n    name = \"x\"\n    \
             path = \"etc/x\"\n    mode = 0o600\n    owner = \"app\"\n    group = \"daemon\"\n    \
             text = \"t\"\n  }\n}\n",
            &[[
                "template",
                "a.example/app:x",
                "",
                "{\"group\":\"daemon\",\"mode\":384,\"owner\":\"app\",\"path\":\"etc/x\",\"text\":\"t\"}",
            ]],
        ),
        // what a Treefile may not say of a template: what is given by
        // where its file is has nowhere to be read from here
        refused(
            "a-template-with-neither-its-text-nor-its-file",
            vec![json!({"templates": [{"package": "a.example/app", "name": "x"}]})],
            "invalid-treefile",
        ),
        refused(
            "a-template-with-both-its-text-and-its-file",
            vec![
                json!({"templates": [{"package": "a.example/app", "name": "x", "text": "t", "source": "x.otpl"}]}),
            ],
            "invalid-treefile",
        ),
        refused(
            "a-template-by-a-file-with-nowhere-to-read-it",
            vec![
                json!({"templates": [{"package": "a.example/app", "name": "x", "source": "x.otpl"}]}),
            ],
            "invalid-treefile",
        ),
        refused(
            "a-template-by-a-file-that-is-not-beside",
            vec![
                json!({"templates": [{"package": "a.example/app", "name": "x", "source": "../x.otpl"}]}),
            ],
            "invalid-treefile",
        ),
        refused(
            "a-template-of-a-package-without-its-publisher",
            vec![json!({"templates": [{"package": "app", "name": "x", "text": "t"}]})],
            "invalid-treefile",
        ),
        refused(
            "a-template-with-a-name-that-is-none",
            vec![
                json!({"templates": [{"package": "a.example/app", "name": "a name", "text": "t"}]}),
            ],
            "invalid-treefile",
        ),
        refused(
            "a-template-said-twice",
            vec![json!({"templates": [
                {"package": "a.example/app", "name": "x", "text": "t"},
                {"package": "a.example/app", "name": "x", "text": "u"},
            ]})],
            "invalid-treefile",
        ),
        refused(
            "a-template-with-a-mode-that-is-none",
            vec![
                json!({"templates": [{"package": "a.example/app", "name": "x", "text": "t", "mode": 4096}]}),
            ],
            "invalid-treefile",
        ),
        // the bits that make what is written run as its owner are not a
        // Treefile's to set: 0o1000 is the least of them
        refused(
            "a-template-that-would-set-more-than-its-permissions",
            vec![
                json!({"templates": [{"package": "a.example/app", "name": "x", "text": "t", "mode": 512}]}),
            ],
            "invalid-treefile",
        ),
        refused(
            "a-template-with-something-more",
            vec![
                json!({"templates": [{"package": "a.example/app", "name": "x", "text": "t", "more": 1}]}),
            ],
            "invalid-treefile",
        ),
        // the tree's own namespaces are not a Treefile's to say
        refused(
            "the-namespace-of-the-tree-is-not-said",
            vec![json!({"config": {"tree": {"history": 9}}})],
            "invalid-treefile",
        ),
        refused(
            "the-namespace-of-properties-is-not-said",
            vec![json!({"config": {"properties": {"channel": "beta"}}})],
            "invalid-treefile",
        ),
        refused(
            "the-namespace-of-the-machine-is-not-said",
            vec![json!({"config": {"sys": {"cores": 99}}})],
            "invalid-treefile",
        ),
        // a namespace has no `.` in it, and a name may
        refused(
            "a-namespace-with-a-dot-is-refused",
            vec![json!({"config": {"a.b": {"c": 1}}})],
            "invalid-treefile",
        ),
        refused(
            "a-name-that-is-none-is-refused",
            vec![json!({"config": {"app": {"a name": 1}}})],
            "invalid-treefile",
        ),
        refused(
            "a-namespace-that-is-no-settings-is-refused",
            vec![json!({"config": {"app": 8443}})],
            "invalid-treefile",
        ),
        refused(
            "what-the-tree-is-told-that-is-no-mapping-is-refused",
            vec![json!({"config": ["app"]})],
            "invalid-treefile",
        ),
        // --- a repository that is given by its short name ---
        // it is kept as it was given, after those that are given by where
        // they are, and is written back by its name
        ok(
            "a-repository-is-given-by-its-short-name",
            vec![json!({
                "repositories": [
                    {"name": "b.example/more", "channels": ["stable"], "priority": 2},
                    main("stable"),
                ],
                "packages": [],
            })],
            &[],
            json!({
                "repositories": [
                    main("stable"),
                    {"name": "b.example/more", "channels": ["stable"], "priority": 2},
                ],
                "packages": [],
            }),
            "amends \"orbital:/treefile.pkl\"\n\n\
             repositories {\n  new {\n    address = \"https://r.example/a.example/main\"\n    \
             channels {\n      \"stable\"\n    }\n  }\n  \
             new {\n    name = \"b.example/more\"\n    \
             channels {\n      \"stable\"\n    }\n    priority = 2\n  }\n}\n\n\
             packages {}\n",
            &[
                [
                    "repository",
                    "a.example/main",
                    "",
                    "{\"address\":\"https://r.example/a.example/main\",\"channels\":[\"stable\"]}",
                ],
                [
                    "repository",
                    "b.example/more",
                    "",
                    "{\"channels\":[\"stable\"],\"name\":\"b.example/more\",\"priority\":2}",
                ],
            ],
        ),
        // a layer gives a repository as it gives it, whichever way it was
        // given before: the one that is laid over is the one that is meant
        ok(
            "a-layer-gives-by-its-short-name-what-was-given-by-where-it-is",
            vec![
                json!({"repositories": [main("stable")], "packages": []}),
                json!({
                    "repositories": [{"name": "a.example/main", "channels": ["beta"]}],
                    "packages": [],
                }),
            ],
            &[],
            json!({
                "repositories": [{"name": "a.example/main", "channels": ["beta"]}],
                "packages": [],
            }),
            "amends \"orbital:/treefile.pkl\"\n\n\
             repositories {\n  new {\n    name = \"a.example/main\"\n    \
             channels {\n      \"beta\"\n    }\n  }\n}\n\n\
             packages {}\n",
            &[[
                "repository",
                "a.example/main",
                "",
                "{\"channels\":[\"beta\"],\"name\":\"a.example/main\"}",
            ]],
        ),
        ok(
            "a-layer-gives-by-where-it-is-what-was-given-by-its-short-name",
            vec![
                json!({
                    "repositories": [{"name": "a.example/main", "channels": ["beta"]}],
                    "packages": [],
                }),
                json!({"repositories": [main("stable")], "packages": []}),
            ],
            &[],
            json!({"repositories": [main("stable")], "packages": []}),
            "amends \"orbital:/treefile.pkl\"\n\n\
             repositories {\n  new {\n    address = \"https://r.example/a.example/main\"\n    \
             channels {\n      \"stable\"\n    }\n  }\n}\n\n\
             packages {}\n",
            &[[
                "repository",
                "a.example/main",
                "",
                "{\"address\":\"https://r.example/a.example/main\",\"channels\":[\"stable\"]}",
            ]],
        ),
        // in one Treefile a repository is given once
        refused(
            "a-repository-given-both-ways-in-one-treefile-is-refused",
            vec![json!({
                "repositories": [main("stable"), {"name": "a.example/main", "channels": ["stable"]}],
                "packages": [],
            })],
            "invalid-treefile",
        ),
        refused(
            "a-repository-with-an-address-and-a-name-is-refused",
            vec![json!({
                "repositories": [{"address": MAIN, "name": "a.example/main", "channels": ["stable"]}],
                "packages": [],
            })],
            "invalid-treefile",
        ),
        refused(
            "a-repository-with-neither-is-refused",
            vec![json!({"repositories": [{"channels": ["stable"]}], "packages": []})],
            "invalid-treefile",
        ),
        refused(
            "a-short-name-that-is-not-one-is-refused",
            vec![json!({
                "repositories": [{"name": "main", "channels": ["stable"]}],
                "packages": [],
            })],
            "invalid-treefile",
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
