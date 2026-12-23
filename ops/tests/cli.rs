//! `ops`, run as a program: what it says and how it ends.
//!
//! Each test has a home of its own, so the registry of trees is its own.
//! Nothing here reaches a network: what needs a publisher's trust is tested
//! in the library, where what reaches outside can be stood in for.

use serde_json::Value;
use std::{path::Path, process::Command};

struct Ran {
    code: i32,
    out: String,
    err: String,
}

fn ops(home: &Path, args: &[&str]) -> Ran {
    let output = Command::new(env!("CARGO_BIN_EXE_ops"))
        .args(args)
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env_remove("OPS_TREE")
        .env("NO_COLOR", "1")
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    Ran {
        code: output.status.code().unwrap(),
        out: String::from_utf8(output.stdout).unwrap(),
        err: String::from_utf8(output.stderr).unwrap(),
    }
}

fn json(ran: &Ran) -> Value {
    serde_json::from_str(ran.out.trim()).unwrap_or_else(|_| panic!("not JSON: {}", ran.out))
}

#[test]
fn a_tree_is_made_listed_switched_to_and_destroyed() {
    let home = tempfile::tempdir().unwrap();
    let (one, two) = (home.path().join("one"), home.path().join("two"));
    let (one, two) = (one.to_str().unwrap(), two.to_str().unwrap());

    assert_eq!(ops(home.path(), &["tree", "list"]).code, 0);
    let made = ops(
        home.path(),
        &[
            "tree", "init", "one", one, "--os", "linux", "--arch", "arm64",
        ],
    );
    assert_eq!(made.code, 0, "{}", made.err);
    assert!(made.out.contains("for linux-arm64"), "{}", made.out);
    assert_eq!(
        ops(
            home.path(),
            &[
                "tree", "init", "two", two, "--os", "linux", "--arch", "arm64"
            ]
        )
        .code,
        0
    );

    // the first that is made is the current one
    let listed = json(&ops(home.path(), &["--json", "tree", "list"]));
    let trees = listed["trees"].as_array().unwrap();
    assert_eq!(trees.len(), 2);
    assert_eq!(trees[0]["name"], "one");
    assert_eq!(trees[0]["current"], true);
    assert_eq!(trees[1]["current"], false);

    assert_eq!(ops(home.path(), &["tree", "switch", "two"]).code, 0);
    let config = json(&ops(home.path(), &["--json", "tree", "config"]));
    assert_eq!(config["platform"], "linux-arm64");
    let changed = json(&ops(
        home.path(),
        &["--json", "tree", "config", "--reversible", "2"],
    ));
    assert_eq!(changed["reversible"], 2);

    // what would ask, with nobody to ask, says which flag goes on
    let asked = ops(home.path(), &["tree", "destroy", "one"]);
    assert_eq!(asked.code, 1);
    assert!(asked.err.contains("--yes"), "{}", asked.err);
    assert!(Path::new(one).join(".ops").exists());
    assert_eq!(
        ops(home.path(), &["--yes", "tree", "destroy", "one"]).code,
        0
    );
    assert!(!Path::new(one).join(".ops").exists());
    let left = json(&ops(home.path(), &["--json", "tree", "list"]));
    assert_eq!(left["trees"].as_array().unwrap().len(), 1);
}

#[test]
fn an_empty_tree_is_read() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("tree");
    let made = ops(
        home.path(),
        &[
            "tree",
            "init",
            "main",
            root.to_str().unwrap(),
            "--os",
            "linux",
            "--arch",
            "arm64",
        ],
    );
    assert_eq!(made.code, 0, "{}", made.err);

    assert_eq!(
        json(&ops(home.path(), &["--json", "list"]))["installed"],
        Value::Array(vec![])
    );
    assert_eq!(
        json(&ops(home.path(), &["--json", "status"]))["packages"],
        Value::Array(vec![])
    );
    assert_eq!(
        json(&ops(home.path(), &["--json", "transaction", "list"]))["transactions"],
        Value::Array(vec![])
    );
    // the tree can be said, where it is not the current one
    let elsewhere = ops(home.path(), &["--tree", root.to_str().unwrap(), "list"]);
    assert_eq!(elsewhere.code, 0);
    assert!(elsewhere.out.contains("nothing is installed"));
}

#[test]
fn what_goes_wrong_is_said_with_its_code() {
    let home = tempfile::tempdir().unwrap();
    // there is no tree
    let none = ops(home.path(), &["list"]);
    assert_eq!(none.code, 1);
    assert!(none.err.starts_with("error: "), "{}", none.err);
    let none = ops(home.path(), &["--json", "list"]);
    assert_eq!(none.code, 1);
    assert_eq!(json(&none)["error"]["code"], "no-tree");

    let root = home.path().join("tree");
    ops(
        home.path(),
        &[
            "tree",
            "init",
            "main",
            root.to_str().unwrap(),
            "--os",
            "linux",
            "--arch",
            "arm64",
        ],
    );
    // a name that is no name
    let bad = ops(home.path(), &["--json", "info", "Not A Name"]);
    assert_eq!(bad.code, 1);
    assert_eq!(json(&bad)["error"]["code"], "invalid-name");
    // a platform that is none
    let bad = ops(
        home.path(),
        &[
            "--json",
            "tree",
            "init",
            "x",
            root.join("x").to_str().unwrap(),
            "--os",
            "darwin",
            "--arch",
            "x8664",
        ],
    );
    assert_eq!(json(&bad)["error"]["code"], "invalid-platform");
    assert!(!root.join("x").exists());
    // what clap refuses ends as clap ends it
    assert_eq!(ops(home.path(), &["install"]).code, 2);
}
