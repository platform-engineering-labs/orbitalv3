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
    ops_with(home, &[], args)
}

/// `ops`, with more in its environment.
fn ops_with(home: &Path, more: &[(&str, &str)], args: &[&str]) -> Ran {
    let output = Command::new(env!("CARGO_BIN_EXE_ops"))
        .args(args)
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env_remove("OPS_TREE")
        .env_remove("OPS_TEST_DNS")
        .env("NO_COLOR", "1")
        .envs(more.iter().copied())
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    Ran {
        code: output.status.code().unwrap(),
        out: String::from_utf8(output.stdout).unwrap(),
        err: String::from_utf8(output.stderr).unwrap(),
    }
}

/// What `cfg show tree` said of a tree, as one object: its platform, and
/// its security and history. What is no list of settings is as it is.
fn tree_config(ran: &Ran) -> Value {
    let said = json(ran);
    let Some(settings) = said["settings"].as_array() else {
        return said;
    };
    let of = |name: &str| -> String {
        settings
            .iter()
            .find(|one| one["name"] == name)
            .map(|one| one["value"].as_str().unwrap().to_string())
            .unwrap_or_default()
    };
    serde_json::json!({
        "platform": format!("{}-{}", of("os"), of("arch")),
        "security": of("security"),
        "history": of("history").parse::<u64>().unwrap(),
    })
}

/// Help is laid out by `ops`, and to a pipe nothing styles it: with
/// `NO_COLOR` or without.
#[test]
fn help_is_laid_out_under_headings_and_is_plain_to_a_pipe() {
    let home = tempfile::tempdir().unwrap();
    let help = |args: &[&str], no_color: bool| -> String {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ops"));
        command
            .args(args)
            .env("HOME", home.path())
            .env("XDG_CONFIG_HOME", home.path().join(".config"))
            .env_remove("OPS_TREE")
            .env_remove("NO_COLOR")
            .stdin(std::process::Stdio::null());
        if no_color {
            command.env("NO_COLOR", "1");
        }
        let output = command.output().unwrap();
        assert!(output.status.success(), "{args:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let headings = |help: &str, headings: &[&str]| {
        for heading in headings {
            assert!(
                help.lines().any(|line| line == *heading),
                "no {heading} in:\n{help}"
            );
        }
    };
    for args in [
        &["--help"][..],
        &["repo", "--help"],
        &["repo", "add", "--help"],
    ] {
        let said = help(args, false);
        assert!(!said.contains('\u{1b}'), "{said}");
        // with NO_COLOR it is the same, and with no terminal it is 80 wide
        assert_eq!(said, help(args, true));
        assert!(
            said.lines().all(|line| line.chars().count() <= 80),
            "{said}"
        );
    }
    let root = help(&["--help"], false);
    headings(
        &root,
        &[
            "USAGE",
            "MANAGE THE CURRENT TREE",
            "OTHER",
            "OPTIONS",
            "EXIT STATUS",
        ],
    );
    // its commands come first, and its options are one section that ends
    // with `--help`
    let at = |heading: &str| root.lines().position(|line| line == heading).unwrap();
    assert!(at("USAGE") < at("MANAGE THE CURRENT TREE"), "{root}");
    assert!(at("OTHER") < at("OPTIONS"), "{root}");
    assert!(at("OPTIONS") < at("EXIT STATUS"), "{root}");
    assert!(!root.contains("GLOBAL OPTIONS"), "{root}");
    assert!(
        root.contains("\n  -h, --help              Print help\n\nEXIT STATUS\n"),
        "{root}"
    );
    assert!(
        root.contains("\nUSAGE\n  ops [OPTIONS] <COMMAND>\n"),
        "{root}"
    );
    assert!(
        root.contains("\n  repo          Manage repositories\n"),
        "{root}"
    );
    assert!(root.contains("\n  0   the command succeeded\n"), "{root}");
    let repo = help(&["repo", "--help"], false);
    headings(&repo, &["USAGE", "OPTIONS", "GLOBAL OPTIONS", "COMMANDS"]);
    assert!(
        repo.contains("\n  ops repo [OPTIONS] <COMMAND>\n"),
        "{repo}"
    );
    assert!(
        repo.contains("\n  add        Add a repository to the tree\n"),
        "{repo}"
    );
    let add = help(&["repo", "add", "--help"], false);
    headings(&add, &["USAGE", "ARGUMENTS", "OPTIONS", "GLOBAL OPTIONS"]);
    assert!(
        add.contains("\n  ops repo add [OPTIONS] --channel <CHANNEL> <ADDRESS>\n"),
        "{add}"
    );
    // a short name is always in the same place, and what else there is to
    // know of an option is under what it does
    assert!(
        add.contains("\n  -c, --channel <CHANNEL>     Channels to install from\n"),
        "{add}"
    );
    assert!(
        add.contains("\n      --tree <PATH>           Path of the tree to operate on\n"),
        "{add}"
    );
    assert!(
        add.contains("\n                              env: OPS_TREE\n"),
        "{add}"
    );
    assert!(
        add.contains("\n                              values: default, offline\n"),
        "{add}"
    );
    // asked of `help`, it is the same
    assert_eq!(help(&["help", "repo", "add"], false), add);
    assert_eq!(help(&["repo", "add", "-h"], false), add);
}

/// Make a tree the current one on purpose: one that was made for another
/// platform than the machine's is not made current by being made.
fn switch(home: &Path, name: &str) {
    let ran = ops(home, &["tree", "switch", name]);
    assert_eq!(ran.code, 0, "{}", ran.err);
}

/// This machine's platform, and one it is not.
fn platforms() -> ((&'static str, &'static str), (&'static str, &'static str)) {
    let os = match std::env::consts::OS {
        "macos" => "darwin",
        other => other,
    };
    match std::env::consts::ARCH {
        "aarch64" => ((os, "arm64"), ("linux", "x8664")),
        _ => ((os, "x8664"), ("linux", "arm64")),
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
            "tree", "init", "--empty", "one", one, "--os", "linux", "--arch", "arm64",
        ],
    );
    assert_eq!(made.code, 0, "{}", made.err);
    assert!(made.out.contains("(linux-arm64)"), "{}", made.out);
    assert_eq!(
        ops(
            home.path(),
            &[
                "tree", "init", "--empty", "two", two, "--os", "linux", "--arch", "arm64"
            ]
        )
        .code,
        0
    );

    // the first that is made is the current one, where it is for this
    // machine: these are for one platform wherever the tests run
    switch(home.path(), "one");
    let listed = json(&ops(home.path(), &["--json", "tree", "list"]));
    let trees = listed["trees"].as_array().unwrap();
    assert_eq!(trees.len(), 2);
    assert_eq!(trees[0]["name"], "one");
    assert_eq!(trees[0]["current"], true);
    assert_eq!(trees[1]["current"], false);

    assert_eq!(ops(home.path(), &["tree", "switch", "two"]).code, 0);
    let config = tree_config(&ops(home.path(), &["--json", "cfg", "show", "tree"]));
    assert_eq!(config["platform"], "linux-arm64");
    let show = || tree_config(&ops(home.path(), &["--json", "cfg", "show", "tree"]));
    let set = |name: &str, value: &str| {
        let done = ops(home.path(), &["--json", "cfg", "set", name, value]);
        assert_eq!(done.code, 0, "{}{}", done.out, done.err);
    };
    set("tree.history", "2");
    assert_eq!(show()["history"], 2);
    // how keys are checked is said for one run, and the tree says what it
    // said: only setting it changes what the tree says
    let run = ops(home.path(), &["--security", "offline", "list"]);
    assert_eq!(run.code, 0, "{}", run.err);
    assert!(run.err.contains("--security offline"), "{}", run.err);
    assert_eq!(show()["security"], "default");
    set("tree.security", "offline");
    assert_eq!(show()["security"], "offline");
    // what a tree is not is refused, and it is as it was
    for (name, value, code) in [
        ("tree.security", "none", "invalid-tree"),
        ("tree.history", "many", "invalid-tree"),
        ("tree.history", "70000", "invalid-tree"),
        ("tree.os", "darwin", "invalid-platform"),
        ("tree.name", "main", "invalid-tree"),
    ] {
        let refused = ops(home.path(), &["--json", "cfg", "set", name, value]);
        assert_eq!(json(&refused)["error"]["code"], code, "{name}={value}");
    }
    // the platform it has can be said again, and is not taken away
    set("tree.os", "linux");
    assert_eq!(
        json(&ops(home.path(), &["--json", "cfg", "unset", "tree.arch"]))["error"]["code"],
        "invalid-platform"
    );
    // unset, a setting is what a new tree has
    assert_eq!(
        json(&ops(
            home.path(),
            &["--json", "cfg", "unset", "tree.security"]
        ))["removed"],
        true
    );
    assert_eq!(
        json(&ops(
            home.path(),
            &["--json", "cfg", "unset", "tree.security"]
        ))["removed"],
        false
    );
    assert_eq!(show()["security"], "default");
    assert_eq!(show()["history"], 2);
    assert_eq!(ops(home.path(), &["tree", "config"]).code, 2);

    // what would ask, with nobody to ask, says which flag goes on
    let asked = ops(home.path(), &["tree", "destroy", "one"]);
    assert_eq!(asked.code, 1);
    assert!(asked.err.contains("--yes"), "{}", asked.err);
    assert!(Path::new(one).join(".ops").exists());
    // and what would be deleted, by a name and by where the tree is
    let asked = ops(home.path(), &["tree", "destroy", "one", "--purge"]);
    assert!(
        asked.err.contains("everything in its directory"),
        "{}",
        asked.err
    );
    let asked = ops(home.path(), &["--tree", one, "tree", "destroy", "--purge"]);
    assert!(
        asked.err.contains("everything in its directory"),
        "{}",
        asked.err
    );
    // a tree is said one way, and not two
    let both = ops(
        home.path(),
        &["--yes", "--tree", two, "tree", "destroy", "one"],
    );
    assert_eq!(both.code, 1);
    assert!(Path::new(one).join(".ops").exists() && Path::new(two).join(".ops").exists());
    // the name that was typed is the tree, whatever the environment says
    let third = home.path().join("third");
    assert_eq!(
        ops(
            home.path(),
            &[
                "tree",
                "init",
                "--empty",
                "third",
                third.to_str().unwrap(),
                "--os",
                "linux",
                "--arch",
                "arm64"
            ]
        )
        .code,
        0
    );
    let named = Command::new(env!("CARGO_BIN_EXE_ops"))
        .args(["--yes", "tree", "destroy", "third"])
        .env("HOME", home.path())
        .env("XDG_CONFIG_HOME", home.path().join(".config"))
        .env("OPS_TREE", two)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(named.status.success());
    assert!(!third.join(".ops").exists());
    assert!(Path::new(two).join(".ops").exists());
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
            "--empty",
            "main",
            root.to_str().unwrap(),
            "--os",
            "linux",
            "--arch",
            "arm64",
        ],
    );
    assert_eq!(made.code, 0, "{}", made.err);
    switch(home.path(), "main");

    assert_eq!(
        json(&ops(home.path(), &["--json", "list"]))["installed"],
        Value::Array(vec![])
    );
    // status is of one package: what is installed is what list says
    assert_eq!(ops(home.path(), &["status"]).code, 2);
    assert_eq!(
        json(&ops(home.path(), &["--json", "status", "ghost"]))["error"]["code"],
        "no-such-package"
    );
    // and so is every build of it
    assert_eq!(
        json(&ops(
            home.path(),
            &["--json", "status", "ghost", "--builds"]
        ))["error"]["code"],
        "no-such-package"
    );
    assert_eq!(
        json(&ops(home.path(), &["--json", "transaction", "list"]))["transactions"],
        Value::Array(vec![])
    );
    // the tree can be said, where it is not the current one
    let elsewhere = ops(home.path(), &["--tree", root.to_str().unwrap(), "list"]);
    assert_eq!(elsewhere.code, 0);
    assert!(elsewhere.out.contains("No packages installed"));

    // a tree with nothing installed has nothing that differs, and nothing
    // to put right
    let verified = ops(home.path(), &["--json", "tree", "verify"]);
    assert_eq!(verified.code, 0, "{}", verified.err);
    assert_eq!(
        json(&verified),
        serde_json::json!({"sound": true, "issues": []})
    );
    let repaired = ops(home.path(), &["--json", "tree", "repair"]);
    assert_eq!(repaired.code, 0, "{}", repaired.err);
    assert_eq!(
        json(&repaired),
        serde_json::json!({"repaired": [], "unrepaired": []})
    );
    // a package that is not installed cannot be looked at
    let missing = ops(
        home.path(),
        &["--json", "tree", "verify", "a.example/nothing"],
    );
    assert_eq!(missing.code, 1);
    assert_eq!(json(&missing)["error"]["code"], "not-installed");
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
    // what to do about an error is said apart from what went wrong: in its
    // own field to a program, and on its own line to a pipe
    let said = json(&none);
    assert!(
        !said["error"]["message"]
            .as_str()
            .unwrap()
            .contains("tree init")
    );
    assert!(
        said["error"]["hint"]
            .as_str()
            .unwrap()
            .contains("ops tree init")
    );
    let bad = json(&ops(home.path(), &["--json", "tree", "forget", "none"]));
    assert_eq!(bad["error"]["code"], "no-such-tree");
    assert!(bad["error"]["hint"].is_null());
    let piped = ops(home.path(), &["list"]);
    assert!(
        piped.err.contains("\nhint: create one with"),
        "{}",
        piped.err
    );

    let root = home.path().join("tree");
    ops(
        home.path(),
        &[
            "tree",
            "init",
            "--empty",
            "main",
            root.to_str().unwrap(),
            "--os",
            "linux",
            "--arch",
            "arm64",
        ],
    );
    switch(home.path(), "main");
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
            "--empty",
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
    // the version is a command, and no flag
    let version = ops(home.path(), &["version"]);
    assert_eq!(
        version.out.trim(),
        concat!("ops ", env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(
        json(&ops(home.path(), &["--json", "version"]))["version"],
        env!("CARGO_PKG_VERSION")
    );
    assert_eq!(ops(home.path(), &["--version"]).code, 2);
    assert_eq!(ops(home.path(), &["-V"]).code, 2);
    assert_eq!(ops(home.path(), &["list", "--version"]).code, 2);
    // a command that is given nothing to act on says so, and does nothing
    for nothing in [&["freeze"][..], &["thaw"], &["plan", "install"]] {
        assert_eq!(ops(home.path(), nothing).code, 2, "{nothing:?}");
    }
    // a preview refreshes nothing, and does not take the flag
    assert_eq!(
        ops(home.path(), &["plan", "install", "lib", "--refresh"]).code,
        2
    );
}

#[test]
fn a_package_is_built_signed_and_published() {
    let home = tempfile::tempdir().unwrap();
    let at = |name: &str| home.path().join(name).to_str().unwrap().to_string();
    let keys = concat!(env!("CARGO_MANIFEST_DIR"), "/../testdata/vectors/keys");

    // the key a publisher signs with is kept, and listed without the key
    let kept = ops(
        home.path(),
        &[
            "--json",
            "keypair",
            "import",
            &format!("{keys}/a-signer.cert.pem"),
            &format!("{keys}/a-signer.key.pem"),
        ],
    );
    assert_eq!(kept.code, 0, "{}", kept.err);
    assert_eq!(json(&kept)["publisher"], "a.example");
    // one that issues, and does not sign, is not a key to sign with
    let issuer = ops(
        home.path(),
        &[
            "--json",
            "keypair",
            "import",
            &format!("{keys}/a-issuer.cert.pem"),
            &format!("{keys}/a-issuer.key.pem"),
        ],
    );
    assert_eq!(json(&issuer)["error"]["code"], "invalid-key");

    // what is beside the Opkgfile, in dist, is what goes in
    std::fs::create_dir_all(home.path().join("pkg/dist/bin")).unwrap();
    std::fs::write(home.path().join("pkg/dist/bin/hello"), "echo hello\n").unwrap();
    // and a template, which is a file of the package and is written to a
    // path that nothing is at
    std::fs::create_dir_all(home.path().join("pkg/dist/share")).unwrap();
    std::fs::write(
        home.path().join("pkg/dist/share/hello.conf.otpl"),
        "greeting = <%= cfg.hello.greeting %>\n",
    )
    .unwrap();
    std::fs::write(
        home.path().join("pkg/Opkgfile"),
        "amends \"orbital:/opkg.pkl\"\n\nimport \"pkl:semver\"\nimport \"orbital:/action.pkl\"\n\nname = \"hello\"\nversion = semver.Version(\"1.0.0\")\npublisher = \"a.example\"\nactions {\n  new action.Template { path = \"etc/hello.conf\"; name = \"hello.conf\"; source = \"share/hello.conf.otpl\" }\n}\n",
    )
    .unwrap();
    let built = ops(
        home.path(),
        &[
            "--json",
            "opkg",
            "build",
            &at("pkg/Opkgfile"),
            "--output-path",
            &at("out"),
            "--os",
            "linux",
            "--arch",
            "arm64",
            "--sign",
        ],
    );
    assert_eq!(built.code, 0, "{}{}", built.out, built.err);
    let built = json(&built);
    let (archive, id) = (
        built["archive"].as_str().unwrap(),
        built["package"].as_str().unwrap(),
    );
    assert!(id.starts_with("a.example/hello@1.0.0_"), "{id}");
    // signing leaves the archive readable as it was built
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(archive).unwrap().permissions().mode() & 0o777;
        assert_ne!(mode, 0o600, "{mode:o}");
        assert_eq!(mode & 0o044, 0o044, "{mode:o}");
    }

    let info = json(&ops(home.path(), &["--json", "opkg", "info", archive]));
    assert_eq!(info["platform"], "linux-arm64");
    assert_eq!(info["signed_by"].as_array().unwrap().len(), 1);
    assert_eq!(info["package"], "a.example/hello");
    assert_eq!(info["publisher"], "a.example");
    assert!(info["metadata"].as_object().unwrap().is_empty());
    // as a table, with no table for the requirements and metadata it has none of
    let shown = ops(home.path(), &["opkg", "info", archive]).out;
    let mut lines = shown.lines();
    assert_eq!(lines.next(), Some("package    a.example/hello"));
    assert!(lines.next().unwrap().starts_with("version    1.0.0_"));
    assert!(shown.contains("signed by  "), "{shown}");
    assert!(!shown.contains("metadata"), "{shown}");
    assert!(!shown.contains("requirement"), "{shown}");
    // the manifest as the archive has it: the header, the actions and the
    // signature among them
    let dumped = json(&ops(home.path(), &["opkg", "dump", archive]));
    assert_eq!(dumped["name"], "hello");
    assert_eq!(dumped["publisher"], "a.example");
    let actions = dumped["actions"].as_array().unwrap();
    assert!(
        actions
            .iter()
            .any(|one| one["type"] == "File" && one["path"] == "bin/hello")
    );
    assert!(actions.iter().any(|one| one["type"] == "Signature"));
    assert_eq!(
        json(&ops(home.path(), &["--json", "opkg", "dump", archive])),
        dumped
    );
    let contents = json(&ops(home.path(), &["--json", "opkg", "contents", archive]));
    assert!(
        contents["contents"]
            .as_array()
            .unwrap()
            .iter()
            .any(|one| one["path"] == "bin/hello")
    );
    // a template is listed with its name and the file it is made from
    let template = contents["contents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|one| one["kind"] == "template")
        .unwrap();
    assert_eq!(template["path"], "etc/hello.conf");
    assert_eq!(template["name"], "hello.conf");
    assert_eq!(template["source"], "share/hello.conf.otpl");
    let listed = ops(home.path(), &["opkg", "contents", archive]).out;
    assert!(
        listed
            .lines()
            .any(|line| line == "template etc/hello.conf hello.conf <- share/hello.conf.otpl"),
        "{listed}"
    );
    assert_eq!(
        ops(home.path(), &["opkg", "extract", archive, "-o", &at("x")]).code,
        0
    );
    assert!(home.path().join("x/bin/hello").is_file());
    // and is not written by extracting, which configures nothing
    assert!(home.path().join("x/share/hello.conf.otpl").is_file());
    assert!(!home.path().join("x/etc").exists());

    // a repository in a directory: made, published to, checked and changed
    assert_eq!(
        ops(
            home.path(),
            &[
                "tree",
                "init",
                "--empty",
                "main",
                &at("tree"),
                "--os",
                "linux",
                "--arch",
                "arm64"
            ]
        )
        .code,
        0
    );
    switch(home.path(), "main");
    let address = format!("file://{}", at("repo/a.example/main"));
    assert_eq!(
        ops(home.path(), &["repo", "add", &address, "-c", "stable"]).code,
        0
    );
    let listed = json(&ops(home.path(), &["--json", "repo", "list"]));
    assert_eq!(listed["repositories"][0]["repository"], "a.example/main");
    // it was added by where it is, and the list says so
    assert_eq!(listed["repositories"][0]["by_name"], false);
    assert_eq!(listed["repositories"][0]["address"], address);
    let shown = ops(home.path(), &["repo", "list"]).out;
    assert!(shown.contains("added by"), "{shown}");
    assert!(shown.contains("address"), "{shown}");
    // one is added by its short name by looking up where it is, which is
    // not done where nothing is looked up: nothing is reached, and nothing
    // is added
    let offline = ops(
        home.path(),
        &[
            "--json",
            "--security",
            "offline",
            "repo",
            "add",
            "b.example/main",
            "-c",
            "stable",
        ],
    );
    assert_eq!(json(&offline)["error"]["code"], "invalid-request");
    // what is neither a short name nor an address is refused as it was
    let neither = ops(
        home.path(),
        &["--json", "repo", "add", "main", "-c", "stable"],
    );
    assert_eq!(json(&neither)["error"]["code"], "invalid-repository");
    let listed = json(&ops(home.path(), &["--json", "repo", "list"]));
    assert_eq!(listed["repositories"].as_array().unwrap().len(), 1);
    assert_eq!(ops(home.path(), &["repo", "init"]).code, 0);
    // one is made by where it is to be, too, which needs no tree
    let elsewhere = format!("file://{}", at("made/a.example/other"));
    let made = json(&ops(home.path(), &["--json", "repo", "init", &elsewhere]));
    assert_eq!(made["repository"], "a.example/other");
    assert_eq!(made["emptied"], false);
    assert_eq!(made["address"], elsewhere);
    assert!(home.path().join("made/a.example/other/.ops").exists());
    assert_eq!(
        json(&ops(home.path(), &["--json", "repo", "init", &elsewhere]))["error"]["code"],
        "repository-exists"
    );
    // one that is there is emptied where that is forced, after asking
    let asked = ops(home.path(), &["repo", "init", &elsewhere, "--force"]);
    assert_ne!(asked.code, 0);
    std::fs::write(home.path().join("made/a.example/other/kept"), "").unwrap();
    let emptied = json(&ops(
        home.path(),
        &["--yes", "--json", "repo", "init", &elsewhere, "-f"],
    ));
    assert_eq!(emptied["repository"], "a.example/other");
    assert_eq!(emptied["emptied"], true);
    assert!(home.path().join("made/a.example/other/.ops").exists());
    assert!(!home.path().join("made/a.example/other/kept").exists());
    // forced or not, one that is not there is made
    let forced = format!("file://{}", at("made/a.example/forced"));
    assert_eq!(
        json(&ops(
            home.path(),
            &["--json", "repo", "init", &forced, "--force"]
        ))["repository"],
        "a.example/forced"
    );
    // and what is in a store that is no repository is never deleted
    std::fs::create_dir_all(home.path().join("made/a.example/theirs")).unwrap();
    std::fs::write(home.path().join("made/a.example/theirs/file"), "").unwrap();
    let theirs = format!("file://{}", at("made/a.example/theirs"));
    assert_eq!(
        json(&ops(
            home.path(),
            &["--yes", "--json", "repo", "init", &theirs, "--force"]
        ))["error"]["code"],
        "invalid-repository"
    );
    assert!(home.path().join("made/a.example/theirs/file").exists());
    // a web server is read and not published to: none is made there
    let web = ops(
        home.path(),
        &[
            "--json",
            "repo",
            "init",
            "https://hub.example/a.example/main",
        ],
    );
    assert_eq!(json(&web)["error"]["code"], "invalid-repository");
    assert_eq!(
        json(&ops(home.path(), &["--json", "repo", "init"]))["error"]["code"],
        "repository-exists"
    );
    let published = json(&ops(
        home.path(),
        &["--json", "publish", archive, "-c", "stable"],
    ));
    assert_eq!(published["published"][0]["added"][0], id);
    assert_eq!(
        json(&ops(home.path(), &["--json", "repo", "verify"]))["sound"],
        true
    );
    let added = json(&ops(home.path(), &["--json", "channel", "add", id, "dev"]));
    assert_eq!(added["added"][0]["changed"], true);

    // yanking asks, and with --yes it is done
    assert_eq!(ops(home.path(), &["yank", id]).code, 1);
    let yanked = json(&ops(home.path(), &["--json", "--yes", "yank", id]));
    assert_eq!(yanked["yanked"][0]["removed"][0], id);
    assert_eq!(
        json(&ops(home.path(), &["--json", "repo", "verify"]))["sound"],
        true
    );
    // a repository's settings are changed where it is
    let set = json(&ops(
        home.path(),
        &[
            "--json",
            "repo",
            "set",
            "--keep",
            "4",
            "--priority",
            "7",
            "-c",
            "dev",
            "-c",
            "stable",
        ],
    ));
    assert_eq!(
        (&set["keep"], &set["priority"]),
        (&serde_json::json!(4), &serde_json::json!(7))
    );
    assert_eq!(set["channels"], serde_json::json!(["dev", "stable"]));
    let listed = json(&ops(home.path(), &["--json", "repo", "list"]));
    assert_eq!(listed["repositories"][0]["keep"], 4);
    assert_eq!(
        json(&ops(home.path(), &["--json", "repo", "set", "--keep", "0"]))["priority"],
        7
    );

    // two more versions, and the repository is cleaned with one command to
    // the count that is said: the older one goes
    let mut newer = Vec::new();
    for version in ["2.0.0", "3.0.0"] {
        std::fs::write(
            home.path().join("pkg/Opkgfile"),
            format!(
                "amends \"orbital:/opkg.pkl\"\n\nimport \"pkl:semver\"\n\nname = \"hello\"\nversion = semver.Version(\"{version}\")\npublisher = \"a.example\"\n"
            ),
        )
        .unwrap();
        let built = json(&ops(
            home.path(),
            &[
                "--json",
                "opkg",
                "build",
                &at("pkg/Opkgfile"),
                "--output-path",
                &at("out"),
                "--os",
                "linux",
                "--arch",
                "arm64",
                "--sign",
            ],
        ));
        newer.push((
            built["archive"].as_str().unwrap().to_string(),
            built["package"].as_str().unwrap().to_string(),
        ));
    }
    let published = json(&ops(
        home.path(),
        &[
            "--json",
            "publish",
            &newer[0].0,
            &newer[1].0,
            "-c",
            "stable",
        ],
    ));
    assert_eq!(
        published["published"][0]["removed"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    let cleaned = json(&ops(
        home.path(),
        &["--json", "repo", "clean", "--keep", "1"],
    ));
    assert_eq!(cleaned["removed"][0]["platform"], "linux-arm64");
    assert_eq!(cleaned["removed"][0]["packages"][0], newer[0].1);
    assert_eq!(
        cleaned["removed"][0]["packages"].as_array().unwrap().len(),
        1
    );
    // with no count said it is the repository's, which keeps everything
    let cleaned = json(&ops(home.path(), &["--json", "repo", "clean"]));
    assert_eq!(cleaned["removed"].as_array().unwrap().len(), 0);
    for gone in ["prune", "gc", "reset"] {
        assert_eq!(ops(home.path(), &["repo", gone]).code, 2, "{gone}");
    }
    // and a publish takes the count too: the older one, published again,
    // is removed at once
    let again = json(&ops(
        home.path(),
        &[
            "--json",
            "publish",
            &newer[0].0,
            "-c",
            "stable",
            "--keep",
            "1",
        ],
    ));
    assert_eq!(again["published"][0]["removed"][0], newer[0].1);
    assert_eq!(
        json(&ops(home.path(), &["--json", "repo", "list"]))["repositories"][0]["keep"],
        0
    );

    // a repository that is not sound is said to be so once, as one JSON
    // value, and the command fails
    fn archives(dir: &Path, found: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            match path.is_dir() {
                true => archives(&path, found),
                false if path.extension().is_some_and(|ext| ext == "opkg") => found.push(path),
                false => {}
            }
        }
    }
    let mut stored = Vec::new();
    archives(&home.path().join("repo"), &mut stored);
    // every one: what is listed is among them
    for archive in &stored {
        std::fs::remove_file(archive).unwrap();
    }
    let checked = ops(home.path(), &["--json", "repo", "verify"]);
    assert_eq!(checked.code, 1);
    let found = json(&checked);
    assert_eq!(found["sound"], false);
    assert_eq!(
        found["platforms"][0]["missing"].as_array().unwrap().len(),
        1
    );
}

#[test]
fn a_tree_of_the_old_orbital_is_upgraded_or_left_as_it_was() {
    let home = tempfile::tempdir().unwrap();
    let at = |path: &str| home.path().join(path).to_str().unwrap().to_string();
    // a tree as the old orbital left one
    let old = home.path().join("old");
    std::fs::create_dir_all(old.join(".ops")).unwrap();
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/v2/state-4096.db"),
        old.join(".ops/state.db"),
    )
    .unwrap();
    std::fs::write(
        old.join(".ops/tree.pkl"),
        "amends \"orbital:/tree.pkl\"\n\nos = \"linux\"\narch = \"arm64\"\n",
    )
    .unwrap();
    let state = std::fs::read(old.join(".ops/state.db")).unwrap();
    let untouched = || {
        assert_eq!(std::fs::read(old.join(".ops/state.db")).unwrap(), state);
        assert!(!old.join(".ops-v2").exists());
        assert!(!old.join(".ops-upgrade").exists());
    };
    let treefile = |repositories: &str| {
        std::fs::write(
            home.path().join("Treefile"),
            format!("amends \"orbital:/treefile.pkl\"\n\n{repositories}\n"),
        )
        .unwrap();
        at("Treefile")
    };
    let upgrade = |file: &str| {
        ops(
            home.path(),
            &[
                "--yes",
                "--json",
                "--tree",
                &at("old"),
                "tree",
                "upgrade",
                file,
            ],
        )
    };

    // it is asked first, and a Treefile with no repository is refused: the
    // packages are updated from them
    let file = treefile("");
    let asked = ops(
        home.path(),
        &["--tree", &at("old"), "tree", "upgrade", &file],
    );
    assert_eq!(asked.code, 1);
    assert!(asked.err.contains("no repositories"), "{}", asked.err);
    untouched();

    // a repository that cannot be refreshed stops it before the tree is
    // changed, and what was staged is thrown away
    let file = treefile(&format!(
        "repositories {{\n  new {{\n    address = \"file://{}\"\n    channels {{ \"stable\" }}\n  }}\n}}",
        at("none/a.example/main")
    ));
    let asked = ops(
        home.path(),
        &["--tree", &at("old"), "tree", "upgrade", &file],
    );
    assert_eq!(asked.code, 1);
    assert!(asked.err.contains("--yes"), "{}", asked.err);
    untouched();
    let failed = upgrade(&file);
    assert_eq!(failed.code, 1);
    let message = json(&failed)["error"]["message"].to_string();
    assert!(message.contains("The tree was not changed"), "{message}");
    untouched();

    // what is no tree of the old orbital is said to be none, and a tree of
    // this orbital to need nothing
    std::fs::create_dir(home.path().join("empty")).unwrap();
    let none = ops(
        home.path(),
        &["--json", "--tree", &at("empty"), "tree", "upgrade", &file],
    );
    assert_eq!(none.code, 1);
    assert_eq!(
        ops(
            home.path(),
            &[
                "tree",
                "init",
                "--empty",
                "new",
                &at("new"),
                "--os",
                "linux",
                "--arch",
                "arm64"
            ]
        )
        .code,
        0
    );
    let current = json(&ops(
        home.path(),
        &["--json", "--tree", &at("new"), "tree", "upgrade", &file],
    ));
    assert_eq!(current["upgraded"], false);
}

#[cfg(feature = "bootstrap")]
#[test]
fn a_program_is_placed_by_what_it_is_for() {
    let home = tempfile::tempdir().unwrap();
    let to = format!("file://{}", home.path().join("get").display());
    // this program, which is for the machine the test runs on
    let program = env!("CARGO_BIN_EXE_ops");
    let (os, arch) = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => ("darwin", "arm64"),
        ("linux", "aarch64") => ("linux", "arm64"),
        ("linux", "x86_64") => ("linux", "x8664"),
        other => panic!("there is no ops for {other:?}"),
    };

    // where it would go is said, and nothing is published: the version is
    // the environment's, with or without its v
    let said = Command::new(program)
        .args([
            "--json",
            "bootstrap",
            "publish",
            "--name",
            "ops",
            "--to",
            &to,
        ])
        .args(["--url", "https://hub.example/get/", "--dry-run", program])
        .env("HOME", home.path())
        .env("XDG_CONFIG_HOME", home.path().join(".config"))
        .env("VERSION", "v1.4.0")
        .output()
        .unwrap();
    assert!(
        said.status.success(),
        "{}",
        String::from_utf8_lossy(&said.stderr)
    );
    let said: Value = serde_json::from_slice(&said.stdout).unwrap();
    assert_eq!(said["version"], "1.4.0");
    assert_eq!(said["dry_run"], true);
    assert!(said["withdrawn"].as_array().unwrap().is_empty());
    assert_eq!(said["published"][0]["platform"], format!("{os}-{arch}"));
    assert_eq!(
        said["published"][0]["uri"],
        format!("https://hub.example/get/{os}-{arch}/ops@1.4.0")
    );
    assert!(!home.path().join("get").exists());

    // a version that a script could not compare, a file that is no program,
    // and publishing with no key to sign with, are refused
    let refused = |args: &[String]| {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let ran = ops(home.path(), &args);
        assert_eq!(ran.code, 1, "{args:?}");
        ran.err
    };
    let publish = ["bootstrap", "publish", "--name", "ops", "--to", &to];
    fn joined<'a>(first: &[&'a str], more: &[&'a str]) -> Vec<&'a str> {
        [first, more].concat()
    }
    let with = |more: &[&str]| -> Vec<String> {
        joined(&publish, more)
            .iter()
            .map(ToString::to_string)
            .collect()
    };
    assert!(
        refused(&with(&["--version", "1.4.0-rc.1", "--dry-run", program]))
            .contains("major.minor.patch")
    );
    let script = home.path().join("script");
    std::fs::write(&script, "#!/bin/sh\n").unwrap();
    assert!(
        refused(&with(&[
            "--version",
            "1.4.0",
            "--dry-run",
            script.to_str().unwrap()
        ]))
        .contains("--platform")
    );
    assert!(refused(&with(&["--version", "1.4.0", program])).contains("keypair import"));
    assert!(!home.path().join("get").exists());
}

#[test]
fn ops_acts_on_the_tree_it_is_in() {
    let home = tempfile::tempdir().unwrap();
    let run = |program: &Path, args: &[&str]| {
        let output = Command::new(program)
            .args(args)
            .env("HOME", home.path())
            .env("XDG_CONFIG_HOME", home.path().join(".config"))
            .env_remove("OPS_TREE")
            .env("NO_COLOR", "1")
            .env("PATH", "/usr/bin:/bin")
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        Ran {
            code: output.status.code().unwrap(),
            out: String::from_utf8(output.stdout).unwrap(),
            err: String::from_utf8(output.stderr).unwrap(),
        }
    };
    let built = Path::new(env!("CARGO_BIN_EXE_ops"));
    let (one, two) = (home.path().join("one"), home.path().join("two"));
    // two trees, made by naming each, with an ops put in the first: nothing
    // is registered for this, so that what follows has no registry to ask
    for tree in [&one, &two] {
        let made = run(
            built,
            &["--tree", tree.to_str().unwrap(), "cfg", "show", "tree"],
        );
        assert_eq!(made.code, 1, "there is no tree yet");
        std::fs::create_dir_all(tree).unwrap();
    }
    let registry = home.path().join(".config/orbital");
    assert!(
        run(
            built,
            &[
                "tree",
                "init",
                "--empty",
                "one",
                one.to_str().unwrap(),
                "--os",
                "linux",
                "--arch",
                "arm64"
            ]
        )
        .code
            == 0
    );
    assert!(
        run(
            built,
            &[
                "tree",
                "init",
                "--empty",
                "two",
                two.to_str().unwrap(),
                "--os",
                "linux",
                "--arch",
                "x8664"
            ]
        )
        .code
            == 0
    );
    std::fs::remove_dir_all(&registry).unwrap();
    std::fs::create_dir_all(one.join("bin")).unwrap();
    let inside = one.join("bin/ops");
    std::fs::copy(built, &inside).unwrap();

    // an ops that is in no tree, with none current and none named, has none
    let none = run(built, &["--json", "cfg", "show", "tree"]);
    assert_eq!(json(&none)["error"]["code"], "no-tree");
    // the one in a tree acts on that tree, with no registry and no symlink
    let own = tree_config(&run(&inside, &["--json", "cfg", "show", "tree"]));
    assert_eq!(own["platform"], "linux-arm64");
    assert!(!registry.exists());
    // and on the tree that is named, where one is
    let named = tree_config(&run(
        &inside,
        &[
            "--json",
            "--tree",
            two.to_str().unwrap(),
            "cfg",
            "show",
            "tree",
        ],
    ));
    assert_eq!(named["platform"], "linux-x8664");
    // a directory with a bin and no tree is not one it is in
    let stray = home.path().join("stray/bin/ops");
    std::fs::create_dir_all(stray.parent().unwrap()).unwrap();
    std::fs::copy(built, &stray).unwrap();
    assert_eq!(
        tree_config(&run(&stray, &["--json", "cfg", "show", "tree"]))["error"]["code"],
        "no-tree"
    );

    // the first time the registry is asked for, it adopts the tree ops is in
    let listed = json(&run(&inside, &["--json", "tree", "list"]));
    assert_eq!(listed["trees"][0]["name"], "default");
    assert_eq!(listed["trees"][0]["current"], true);
    let current = registry.join("current");
    assert_eq!(
        std::fs::canonicalize(&current).unwrap(),
        std::fs::canonicalize(&one).unwrap()
    );

    // what is run by its name is the current tree's: through the symlink,
    // ops is the first tree's, and acts on it
    let by_name = current.join("bin/ops");
    assert_eq!(
        tree_config(&run(&by_name, &["--json", "cfg", "show", "tree"]))["platform"],
        "linux-arm64"
    );
    // an ops in no tree acts on the current tree
    assert_eq!(
        tree_config(&run(built, &["--json", "cfg", "show", "tree"]))["platform"],
        "linux-arm64"
    );

    // making a tree with no ops in it current is said, with the line for the PATH
    assert_eq!(
        run(&inside, &["tree", "add", "two", two.to_str().unwrap()]).code,
        0
    );
    let switched = run(&inside, &["tree", "switch", two.to_str().unwrap()]);
    assert_eq!(switched.code, 0, "{}", switched.err);
    assert!(
        switched.err.contains("does not contain ops"),
        "{}",
        switched.err
    );
    assert!(switched.err.contains("export PATH="), "{}", switched.err);
    assert!(switched.err.contains("current/bin"), "{}", switched.err);
    // the ops in the first tree still acts on the first tree, whatever is current
    assert_eq!(
        tree_config(&run(&inside, &["--json", "cfg", "show", "tree"]))["platform"],
        "linux-arm64"
    );
    // and one in no tree now acts on the second
    assert_eq!(
        tree_config(&run(built, &["--json", "cfg", "show", "tree"]))["platform"],
        "linux-x8664"
    );
    // back, by its name: nothing is said of ops, which the first tree has
    let back = run(&inside, &["tree", "switch", "default"]);
    assert!(!back.err.contains("does not contain ops"), "{}", back.err);
}

/// A Treefile's properties are options of the command that takes it, and
/// the tree keeps what it was applied with.
#[test]
fn a_treefile_takes_properties_as_options() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("tree");
    let file = home.path().join("Treefile");
    let write = |more: &str| {
        std::fs::write(
            &file,
            format!(
                r##"extends "orbital:/treefile.pkl"

properties: Props

class Props {{
  /// How many transactions can be reversed.
  history: UInt16 = 5

  /// Whether keys are checked without looking them up.
  offline: Boolean = false

  /// The channel to install from.
  @Flag {{ name = "release-channel" }}
  channel: "stable"|"beta" = "stable"

  /// What the repository is fetched with.
  @Sensitive {{}}
  token: String?
{more}}}

os = "linux"
arch = "arm64"
history = properties.history
security = if (properties.offline) "offline" else "default"

repositories {{
  new {{
    address = "file://{}/repo/a.example/main"
    channels {{ properties.channel }}
  }}
}}

packages {{}}
"##,
                home.path().display()
            ),
        )
        .unwrap();
    };
    write("");
    let (tree, treefile) = (root.to_str().unwrap(), file.to_str().unwrap());
    let apply = |more: &[&str]| {
        let mut args = vec!["--json", "--yes", "--tree", tree, "apply", treefile];
        args.extend_from_slice(more);
        ops(home.path(), &args)
    };
    let config = || {
        tree_config(&ops(
            home.path(),
            &["--json", "--tree", tree, "cfg", "show", "tree"],
        ))
    };
    let channels = || {
        json(&ops(
            home.path(),
            &["--json", "--tree", tree, "repo", "list"],
        ))["repositories"][0]["channels"]
            .clone()
    };

    // they are listed in the help of the command, for this Treefile
    let help = ops(home.path(), &["apply", treefile, "--help"]).out;
    assert!(help.contains("\nTREEFILE PROPERTIES\n"), "{help}");
    assert!(help.contains("--release-channel <VALUE>"), "{help}");
    // what a property is for, and under it what it is when it is not given
    let history: Vec<&str> = help
        .lines()
        .skip_while(|line| !line.contains("--history <INT>"))
        .take(2)
        .map(str::trim)
        .collect();
    assert_eq!(
        history,
        [
            "--history <INT>             How many transactions can be reversed.",
            "default: 5"
        ],
        "{help}"
    );
    assert!(help.contains("--offline[=<BOOL>]"), "{help}");
    // and not in the help of a command with no Treefile to read
    let none = ops(home.path(), &["apply", "nowhere/Treefile", "--help"]).out;
    assert!(!none.contains("TREEFILE PROPERTIES"), "{none}");
    assert!(none.contains("\nOPTIONS\n"), "{none}");

    // with nothing given, its defaults
    let made = apply(&[]);
    assert_eq!(made.code, 0, "{}{}", made.out, made.err);
    // one that is sensitive is not remembered, so where it is not given
    // that is said: and where it is given, it is not
    assert!(
        made.err.contains("property `token` is sensitive") && made.err.contains("not given"),
        "{}",
        made.err
    );
    let with = apply(&["--token", "s3cr3t"]);
    assert_eq!(with.code, 0, "{}", with.err);
    assert!(!with.err.contains("sensitive"), "{}", with.err);
    assert!(!with.err.contains("s3cr3t") && !with.out.contains("s3cr3t"));
    assert_eq!(config()["history"], 5);
    assert_eq!(channels(), serde_json::json!(["stable"]));

    // what is given is what it says
    let given = apply(&["--history", "9", "--offline", "--release-channel=beta"]);
    assert_eq!(given.code, 0, "{}{}", given.out, given.err);
    assert_eq!(config()["history"], 9);
    assert_eq!(config()["security"], "offline");
    assert_eq!(channels(), serde_json::json!(["beta"]));

    // and is kept: given nothing, or one of them, the rest are as they were
    assert_eq!(apply(&["--offline=false"]).code, 0);
    assert_eq!(config()["history"], 9);
    assert_eq!(config()["security"], "default");
    assert_eq!(channels(), serde_json::json!(["beta"]));

    // a value that will not do is refused, and the tree is as it was
    for (bad, code) in [
        (&["--history", "70000"][..], "pkl"),
        (&["--history", "many"], "invalid-treefile"),
        (&["--release-channel", "nightly"], "pkl"),
        (&["--offline=perhaps"], "invalid-treefile"),
    ] {
        let refused = apply(bad);
        assert_eq!(refused.code, 1, "{bad:?}");
        assert_eq!(json(&refused)["error"]["code"], code, "{bad:?}");
    }
    assert_eq!(config()["history"], 9);
    // one it does not have is no option at all
    assert_eq!(apply(&["--chanel", "beta"]).code, 2);

    // The tree has its intent, with the Treefile it is from, and no file
    // of it. With none named and a value given, that Treefile is evaluated
    // again: from wherever, with its properties as options still.
    assert!(!root.join(".ops/Treefile").exists());
    let alone = |more: &[&str]| {
        let mut args = vec!["--json", "--yes", "--tree", tree, "apply"];
        args.extend_from_slice(more);
        ops(home.path(), &args)
    };
    let again = alone(&["--history", "7"]);
    assert_eq!(again.code, 0, "{}{}", again.out, again.err);
    // what was asked of the intent is said to a program: the Treefiles
    // that were named, and whether it is the intent as it was recorded
    assert_eq!(
        json(&again)["intent"],
        serde_json::json!({"files": [], "layer": false, "recorded": false})
    );
    assert_eq!(
        json(&alone(&[]))["intent"],
        serde_json::json!({"files": [], "layer": false, "recorded": true})
    );
    assert_eq!(
        json(&apply(&["--history", "7"]))["intent"],
        serde_json::json!({"files": [treefile], "layer": false, "recorded": false})
    );
    // said to a person, so that nobody takes it for a file they edited
    let said = ops(home.path(), &["--yes", "--tree", tree, "apply"]);
    assert_eq!(said.code, 0, "{}", said.err);
    assert!(
        said.err.contains("the tree's recorded intent"),
        "{}",
        said.err
    );
    assert_eq!(config()["history"], 7);
    assert_eq!(channels(), serde_json::json!(["beta"]));
    assert_eq!(alone(&["--history", "9"]).code, 0);
    assert_eq!(config()["history"], 9);
    let help = ops(home.path(), &["--tree", tree, "apply", "--help"]).out;
    assert!(help.contains("--release-channel <VALUE>"), "{help}");
    let planned = ops(home.path(), &["--json", "--tree", tree, "plan", "apply"]);
    assert_eq!(planned.code, 0, "{}", planned.err);
    assert_eq!(json(&planned)["intent"]["recorded"], true);
    // what applies no Treefile says none
    let listed = json(&ops(
        home.path(),
        &["--json", "--tree", tree, "plan", "update"],
    ));
    assert!(listed.get("intent").is_none(), "{listed}");

    // The intent is shown as one Treefile, which says what the tree's
    // Treefile came to, and as what a program reads.
    let shown = ops(home.path(), &["--tree", tree, "intent", "show"]);
    assert_eq!(shown.code, 0, "{}", shown.err);
    assert!(
        shown.out.starts_with("amends \"orbital:/treefile.pkl\"\n"),
        "{}",
        shown.out
    );
    assert!(shown.out.contains("history = 9\n"), "{}", shown.out);
    assert!(
        shown.out.contains("//   release-channel = \"beta\"\n"),
        "{}",
        shown.out
    );
    let read = json(&ops(
        home.path(),
        &["--json", "--tree", tree, "intent", "show"],
    ));
    assert_eq!(read["intent"]["history"], 9);
    assert_eq!(read["layers"][0]["mode"], "exact");
    assert_eq!(read["layers"][0]["origin"], treefile);
    assert_eq!(read["layers"][0]["replayable"], true);
    assert_eq!(
        read["treefile"].as_str().unwrap().trim_end(),
        shown.out.trim_end()
    );
    // what is shown is a Treefile, and applied it is the same intent
    let written = home.path().join("Shown");
    std::fs::write(&written, &shown.out).unwrap();
    let same = ops(
        home.path(),
        &[
            "--json",
            "--yes",
            "--tree",
            tree,
            "plan",
            "apply",
            written.to_str().unwrap(),
        ],
    );
    assert_eq!(same.code, 0, "{}{}", same.out, same.err);
    assert_eq!(json(&same)["operations"], serde_json::json!([]));

    // A Treefile is laid over the intent with --layer: what it says is
    // added, and nothing is taken away. More than one is laid in order.
    let over = home.path().join("Over");
    std::fs::write(&over, "amends \"orbital:/treefile.pkl\"\n\nhistory = 3\n").unwrap();
    let last = home.path().join("Last");
    std::fs::write(&last, "amends \"orbital:/treefile.pkl\"\n\nhistory = 4\n").unwrap();
    let laid = alone(&["--layer", over.to_str().unwrap(), last.to_str().unwrap()]);
    assert_eq!(laid.code, 0, "{}{}", laid.out, laid.err);
    assert_eq!(json(&laid)["intent"]["layer"], true);
    assert_eq!(config()["history"], 4);
    // the repositories it does not say are the tree's still
    assert_eq!(channels(), serde_json::json!(["beta"]));
    let read = json(&ops(
        home.path(),
        &["--json", "--tree", tree, "intent", "show"],
    ));
    assert_eq!(read["intent"]["history"], 4);
    assert_eq!(read["layers"].as_array().unwrap().len(), 3);
    assert_eq!(read["layers"][2]["mode"], "layer");
    let listed = ops(home.path(), &["--tree", tree, "intent", "show", "--layers"]);
    assert!(listed.out.contains("Last"), "{}", listed.out);
    // more than one without it, and it with none, are refused
    for refused in [
        alone(&[over.to_str().unwrap(), last.to_str().unwrap()]),
        alone(&["--layer"]),
    ] {
        assert_eq!(refused.code, 1, "{}", refused.out);
        assert_eq!(json(&refused)["error"]["code"], "usage");
    }
    // and the first Treefile, evaluated again, is laid under the others
    assert_eq!(alone(&["--history", "8"]).code, 0);
    assert_eq!(config()["history"], 4);
    assert_eq!(apply(&["--history", "9"]).code, 0);
    assert_eq!(config()["history"], 9);

    // The tree is configured when that is asked for, and after what is
    // applied with --configure. Here no package has a template, so nothing
    // is written: what is said of it, to a program and to a person.
    for args in [
        &["configure"][..],
        &["plan", "configure"],
        &["configure", "nothing"],
    ] {
        let mut whole = vec!["--json", "--tree", tree];
        whole.extend_from_slice(args);
        let ran = ops(home.path(), &whole);
        match args.last() {
            // a package that is not installed is not configured
            Some(&"nothing") => {
                assert_eq!(ran.code, 1, "{args:?}");
                assert_eq!(json(&ran)["error"]["code"], "not-installed");
            }
            _ => {
                assert_eq!(ran.code, 0, "{args:?}: {}", ran.err);
                assert_eq!(json(&ran), serde_json::json!({"configured": []}));
            }
        }
    }
    let said = ops(home.path(), &["--tree", tree, "configure"]);
    assert!(said.out.contains("Nothing to configure"), "{}", said.out);
    let after = alone(&["--configure"]);
    assert_eq!(after.code, 0, "{}{}", after.out, after.err);
    assert_eq!(json(&after)["configured"], serde_json::json!([]));
    // and only what configured says what it wrote
    assert!(json(&alone(&[])).get("configured").is_none());

    // a tree that has no intent, and no tree at all, have none to apply
    let other = home.path().join("other");
    let none = ops(
        home.path(),
        &["--json", "--tree", other.to_str().unwrap(), "apply"],
    );
    assert_eq!(none.code, 1);
    assert_eq!(json(&none)["error"]["code"], "no-intent");
    assert!(
        json(&none)["error"]["hint"]
            .as_str()
            .unwrap()
            .contains("ops apply Treefile")
    );
    assert!(!other.exists());

    // what the tree keeps is set and unset by hand too, and is listed
    let set = |more: &[&str]| {
        let mut args = vec!["--json", "--tree", tree];
        args.extend_from_slice(more);
        ops(home.path(), &args)
    };
    let kept = || -> Vec<String> {
        json(&ops(
            home.path(),
            &["--json", "--tree", tree, "cfg", "show"],
        ))["settings"]
            .as_array()
            .unwrap()
            .iter()
            // what the tree itself is, and what the machine is, are among
            // them, and are not looked at here
            .filter(|one| one["namespace"] != "tree" && one["namespace"] != "sys")
            .map(|one| {
                format!(
                    "{}.{}:{}={}",
                    one["namespace"].as_str().unwrap(),
                    one["name"].as_str().unwrap(),
                    one["type"].as_str().unwrap(),
                    one["value"].as_str().unwrap()
                )
            })
            .collect()
    };
    assert_eq!(
        kept(),
        [
            "properties.history:Int=9",
            "properties.offline:Boolean=false",
            "properties.release-channel:String=beta"
        ]
    );
    // What the machine is is shown, found as it is asked for, and is not
    // set.
    let machine = json(&set(&["cfg", "show", "sys"]));
    let names: Vec<&str> = machine["settings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|one| one["name"].as_str().unwrap())
        .collect();
    for name in [
        "arch",
        "cores",
        "cores_usable",
        "memory",
        "memory_usable",
        "os",
    ] {
        assert!(names.contains(&name), "{name}: {names:?}");
    }
    let cores = json(&set(&["cfg", "show", "sys.cores"]));
    assert!(
        cores["settings"][0]["value"]
            .as_str()
            .unwrap()
            .parse::<u64>()
            .unwrap()
            >= 1
    );
    for refused in [
        set(&["cfg", "set", "sys.cores", "99"]),
        set(&["cfg", "unset", "sys.cores"]),
    ] {
        assert_eq!(refused.code, 1);
        assert_eq!(json(&refused)["error"]["code"], "invalid-tree");
    }

    let done = set(&["cfg", "set", "properties.history", "3"]);
    assert_eq!(done.code, 0, "{}", done.err);
    assert_eq!(
        json(&done),
        serde_json::json!({"namespace": "properties", "name": "history", "type": "Int", "value": "3"})
    );
    // one of another namespace is kept beside them, and is nothing to a
    // Treefile
    assert_eq!(
        set(&["cfg", "set", "site.owner", "ops", "--type", "string"]).code,
        0
    );
    assert_eq!(set(&["cfg", "set", "site.count", "12"]).code, 0);
    assert_eq!(
        json(&set(&["cfg", "unset", "properties.release-channel"]))["removed"],
        true
    );
    assert_eq!(
        json(&set(&["cfg", "unset", "properties.release-channel"]))["removed"],
        false
    );
    assert_eq!(
        kept(),
        [
            "properties.history:Int=3",
            "properties.offline:Boolean=false",
            "site.count:Int=12",
            "site.owner:String=ops"
        ]
    );
    // shown whole, by a namespace, and one alone: which is said by itself
    let shown = |key: &str| json(&set(&["cfg", "show", key]))["settings"].clone();
    assert_eq!(shown("site").as_array().unwrap().len(), 2);
    assert_eq!(shown("site.owner")[0]["value"], "ops");
    assert_eq!(shown("nothing").as_array().unwrap().len(), 0);
    assert_eq!(
        ops(home.path(), &["--tree", tree, "cfg", "show", "site.owner"]).out,
        "ops\n"
    );
    let all = ops(home.path(), &["--tree", tree, "cfg", "show"]).out;
    assert!(
        all.contains("site.count") && all.contains("properties.history"),
        "{all}"
    );
    // one that was asked for and is not set is an error
    let unset = set(&["cfg", "show", "site.nothing"]);
    assert_eq!(unset.code, 1);
    assert_eq!(json(&unset)["error"]["code"], "usage");

    // a value that is not what was said, and a name that is not one
    assert_eq!(
        set(&["cfg", "set", "site.count", "x", "--type", "int"]).code,
        1
    );
    for bad in ["nodot", ".name", "space.", "a b.c"] {
        let refused = set(&["cfg", "set", bad, "x"]);
        assert_eq!(json(&refused)["error"]["code"], "usage", "{bad}");
    }
    // the Treefile is applied with what was set, and its default for what
    // was unset: and what is of another namespace stays
    assert_eq!(apply(&[]).code, 0);
    assert_eq!(config()["history"], 3);
    assert_eq!(channels(), serde_json::json!(["stable"]));
    assert!(kept().contains(&"site.owner:String=ops".to_string()));

    // with what was kept left out, the defaults again
    assert_eq!(apply(&["--reset-properties"]).code, 0);
    assert_eq!(config()["history"], 5);
    assert_eq!(channels(), serde_json::json!(["stable"]));

    // a property with the name of an option of ops is refused
    write("\n  /// What the tree is called.\n  name: String = \"main\"\n");
    let clash = apply(&[]);
    assert_eq!(clash.code, 1);
    let said = json(&clash)["error"]["message"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        said.contains("property `name`") && said.contains("--name"),
        "{said}"
    );
    write("\n  /// Whether to print JSON.\n  json: Boolean = false\n");
    assert_eq!(json(&apply(&[]))["error"]["code"], "usage");
}

/// `tree init --empty` is what `tree init` was: a tree with no repository
/// and no package. For this machine's platform what it says to a person is
/// what it said, to the byte, and so is what it makes. To a program it has
/// the keys that a tree made ready has.
#[test]
fn an_empty_tree_is_made_as_a_tree_was_made() {
    let home = tempfile::tempdir().unwrap();
    let at = |name: &str| home.path().join(name).to_str().unwrap().to_string();
    let ((os, arch), _) = platforms();
    let note = format!(
        "note: the current tree's bin directory is not on your PATH. Add this line to your shell profile:\n  export PATH=\"{}:$PATH\"\n",
        home.path().join(".config/orbital/current/bin").display()
    );
    // nothing is reached: the records there are none of would stop one that
    // is made ready, as would the security
    let nothing = at("nothing.json");
    std::fs::write(&nothing, "[]").unwrap();
    let made = ops_with(
        home.path(),
        &[("OPS_TEST_DNS", &nothing)],
        &[
            "--security",
            "offline",
            "tree",
            "init",
            "main",
            &at("main"),
            "--empty",
        ],
    );
    assert_eq!(made.code, 0, "{}", made.err);
    let created = format!("Created tree main at {} ({os}-{arch})\n", at("main"));
    assert_eq!(made.out, created);
    assert_eq!(made.err, note);
    // to a program, every key a tree that is made ready has, and no note
    let made = ops(
        home.path(),
        &["--json", "tree", "init", "other", &at("other"), "--empty"],
    );
    assert_eq!(made.err, "");
    assert_eq!(
        json(&made),
        serde_json::json!({
            "name": "other",
            "path": at("other"),
            "platform": format!("{os}-{arch}"),
            "current": false,
            "repository": null,
            "installed": null,
        })
    );
    for tree in ["main", "other"] {
        let tree = at(tree);
        let said = |args: &[&str]| {
            json(&ops(
                home.path(),
                &[&["--json", "--tree", &tree], args].concat(),
            ))
        };
        assert_eq!(
            said(&["repo", "list"])["repositories"],
            serde_json::json!([])
        );
        assert_eq!(said(&["list"])["installed"], serde_json::json!([]));
        assert_eq!(said(&["intent", "show"])["intent"], Value::Null);
        let inside: Vec<_> = std::fs::read_dir(&tree)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(inside, [".ops"]);
    }
    // it is made over as it was: asked only where a tree is there
    let over = &["tree", "init", "main", &at("main"), "--empty"];
    assert_eq!(
        json(&ops(home.path(), &[&["--json"], &over[..]].concat()))["error"]["code"],
        "tree-exists"
    );
    assert_eq!(
        ops(home.path(), &[&over[..], &["--force"]].concat()).code,
        1
    );
    let forced = ops(home.path(), &[&["--yes"], &over[..], &["--force"]].concat());
    assert_eq!(forced.out, created);
    let listed = json(&ops(home.path(), &["--json", "tree", "list"]));
    assert_eq!(listed["trees"].as_array().unwrap().len(), 2);
    assert_eq!(listed["trees"][0]["current"], true);
}

/// A tree for another platform than the machine's is registered and is not
/// made the current tree, by `tree init` or by `tree add`: what is run by
/// name is the current tree's, and its programs are not ones this machine
/// runs. It is made current on purpose.
#[test]
fn a_tree_for_another_platform_is_not_made_current() {
    let home = tempfile::tempdir().unwrap();
    let at = |name: &str| home.path().join(name).to_str().unwrap().to_string();
    let ((os, arch), (far_os, far_arch)) = platforms();
    let said = |name: &str| {
        format!(
            "note: tree {name} is for {far_os}-{far_arch}, and this machine is {os}-{arch}, so it was not made the current tree. To make it the current tree anyway, run `ops tree switch {name}`\n"
        )
    };
    let current = || -> Vec<String> {
        json(&ops(home.path(), &["--json", "tree", "list"]))["trees"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|tree| tree["current"] == true)
            .map(|tree| tree["name"].as_str().unwrap().to_string())
            .collect()
    };
    let far = &["--empty", "--os", far_os, "--arch", far_arch][..];
    // the first tree there is, and no tree is current: the line for the
    // PATH is not said of it
    let made = ops(
        home.path(),
        &[&["tree", "init", "far", &at("far")], far].concat(),
    );
    assert_eq!(
        made.out,
        format!("Created tree far at {} ({far_os}-{far_arch})\n", at("far"))
    );
    assert_eq!(made.err, said("far"));
    assert!(current().is_empty());
    assert!(!home.path().join(".config/orbital/current").exists());
    let made = json(&ops(
        home.path(),
        &[&["--json", "tree", "init", "further", &at("further")], far].concat(),
    ));
    assert_eq!(made["current"], false);
    assert_eq!(made["platform"], format!("{far_os}-{far_arch}"));
    // one that is registered is not made current either
    assert_eq!(ops(home.path(), &["tree", "forget", "far"]).code, 0);
    let added = ops(home.path(), &["tree", "add", "far", &at("far")]);
    assert_eq!(added.out, "Registered tree far\n");
    assert_eq!(added.err, said("far"));
    assert!(current().is_empty());
    // the first for this machine is
    let made = json(&ops(
        home.path(),
        &["--json", "tree", "init", "near", &at("near"), "--empty"],
    ));
    assert_eq!(made["current"], true);
    assert_eq!(current(), ["near"]);
    // and with a current tree there, one for another platform says the same
    let made = ops(
        home.path(),
        &[&["tree", "init", "third", &at("third")], far].concat(),
    );
    assert_eq!(made.err, said("third"));
    // it is made current on purpose, and made over it stays so
    switch(home.path(), "far");
    assert_eq!(current(), ["far"]);
    let over = json(&ops(
        home.path(),
        &[
            &["--json", "--yes", "tree", "init", "far", &at("far")],
            far,
            &["--force"],
        ]
        .concat(),
    ));
    assert_eq!(over["current"], true);
}

/// `tree init` makes a tree that is ready: it has the default repository,
/// by its short name, and `ops` itself installed from it. Or it makes
/// nothing. The publisher here is the real one's name with keys of the
/// test's own, its repository is in a directory, and its records in DNS
/// are a file: the one thing `ops` is told that a user cannot tell it.
#[test]
fn a_tree_is_made_ready_or_not_at_all() {
    use orbital::opki::{Algorithm, Domain, PrivateKey, SigningKey, ca, dns};

    let home = tempfile::tempdir().unwrap();
    let at = |name: &str| home.path().join(name).to_str().unwrap().to_string();
    let ok = |ran: Ran| {
        assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
        ran
    };

    // the publisher's keys: a root, what it issues with, and what signs
    let domain: Domain = "platform.engineering".parse().unwrap();
    let key = || PrivateKey::generate(Algorithm::Ed25519).unwrap();
    let (root_key, issuer_key, signer_key) = (key(), key(), key());
    let since = time::OffsetDateTime::now_utc() - time::Duration::days(1);
    let named = |name: &str| ca::Params::named(name).not_before(since);
    let root = ca::root(&domain, &root_key, named("root")).unwrap();
    let issuer = ca::issuer(
        &root,
        &root_key,
        &issuer_key.public_key_der(),
        named("issuer"),
    )
    .unwrap();
    let signer = ca::signer(
        &issuer,
        &issuer_key,
        &signer_key.public_key_der(),
        named("release"),
    )
    .unwrap();
    std::fs::write(at("signer.cert.pem"), signer.to_pem()).unwrap();
    std::fs::write(at("signer.key.pem"), signer_key.to_pkcs8_pem()).unwrap();
    ok(ops(
        home.path(),
        &[
            "keypair",
            "import",
            &at("signer.cert.pem"),
            &at("signer.key.pem"),
        ],
    ));

    // the package that is `ops`, for one platform, in its repository
    std::fs::create_dir_all(home.path().join("pkg/dist/bin")).unwrap();
    std::fs::write(home.path().join("pkg/dist/bin/ops"), "#!/bin/sh\n").unwrap();
    std::fs::write(
        home.path().join("pkg/Opkgfile"),
        "amends \"orbital:/opkg.pkl\"\n\nimport \"pkl:semver\"\n\nname = \"orbital\"\nversion = semver.Version(\"1.0.0\")\npublisher = \"platform.engineering\"\n",
    )
    .unwrap();
    let built = json(&ok(ops(
        home.path(),
        &[
            "--json",
            "opkg",
            "build",
            &at("pkg/Opkgfile"),
            "--output-path",
            &at("out"),
            "--os",
            "linux",
            "--arch",
            "arm64",
            "--sign",
        ],
    )));
    let (archive, id) = (
        built["archive"].as_str().unwrap(),
        built["package"].as_str().unwrap(),
    );
    let address = format!("file://{}", at("repo/platform.engineering/pel"));
    ok(ops(home.path(), &["repo", "init", &address]));
    let publisher = at("publisher");
    ok(ops(
        home.path(),
        &[
            "tree",
            "init",
            "publisher",
            &publisher,
            "--empty",
            "--os",
            "linux",
            "--arch",
            "arm64",
        ],
    ));
    switch(home.path(), "publisher");
    ok(ops(home.path(), &["repo", "add", &address, "-c", "stable"]));
    ok(ops(home.path(), &["publish", archive, "-c", "stable"]));

    // its records, as opki publishes them: its keys, and where its
    // repository is
    let zone = |name: &str, repository: Option<&str>| -> String {
        let mut sets = dns::desired_records(
            &domain,
            &[root.clone(), issuer.clone(), signer.clone()],
            300,
            255,
        )
        .unwrap();
        if let Some(uri) = repository {
            let repo = dns::Repo::new("pel", uri).unwrap();
            sets.push(dns::repo_records(&domain, &[repo], 300).unwrap());
        }
        std::fs::write(at(name), serde_json::to_vec(&sets).unwrap()).unwrap();
        at(name)
    };
    let good = zone("good.json", Some(&address));
    let init = |dns: Option<&str>, before: &[&str], name: &str, after: &[&str]| {
        let path = at(name);
        // a tree in a directory below is named for the whole of where it is
        let name = name.replace('/', "-");
        let args = [before, &["tree", "init", &name, &path], after].concat();
        match dns {
            Some(dns) => ops_with(home.path(), &[("OPS_TEST_DNS", dns)], &args),
            None => ops(home.path(), &args),
        }
    };
    let arm = &["--os", "linux", "--arch", "arm64"][..];
    let names = || -> Vec<String> {
        json(&ops(home.path(), &["--json", "tree", "list"]))["trees"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tree| tree["name"].as_str().unwrap().to_string())
            .collect()
    };
    let of = |tree: &str, args: &[&str]| {
        json(&ops(
            home.path(),
            &[&["--json", "--tree", &at(tree)], args].concat(),
        ))
    };

    // made ready: what `ops install` says, and then what init always said
    let made = ok(init(Some(&good), &[], "ready", arm));
    let lines: Vec<&str> = made.out.lines().collect();
    assert!(
        lines[1].starts_with("install  platform.engineering/orbital  1.0.0_"),
        "{}",
        made.out
    );
    assert!(lines[1].ends_with("  requested"), "{}", made.out);
    assert!(
        made.out.contains("\nArchives to fetch: 1 ("),
        "{}",
        made.out
    );
    assert!(made.out.contains("\nDone: transaction "), "{}", made.out);
    assert_eq!(
        lines.last().unwrap(),
        &format!("Created tree ready at {} (linux-arm64)", at("ready"))
    );
    for said in [
        "refreshing platform.engineering/pel\n",
        &format!("installed {id} (1/1)\n"),
    ] {
        assert!(made.err.contains(said), "{}", made.err);
    }
    // nothing was asked, and nothing is recorded as the tree's intent
    assert!(!made.err.contains("Proceed"), "{}", made.err);
    assert_eq!(of("ready", &["intent", "show"])["intent"], Value::Null);
    let listed = of("ready", &["repo", "list"]);
    let entry = &listed["repositories"][0];
    assert_eq!(listed["repositories"].as_array().unwrap().len(), 1);
    assert_eq!(entry["repository"], "platform.engineering/pel");
    assert_eq!(entry["by_name"], true);
    assert_eq!(entry["address"], address);
    assert_eq!(entry["channels"], serde_json::json!(["stable"]));
    let installed = of("ready", &["list"]);
    assert_eq!(installed["installed"].as_array().unwrap().len(), 1);
    assert_eq!(
        installed["installed"][0]["package"],
        "platform.engineering/orbital"
    );
    assert_eq!(installed["installed"][0]["requested"], true);
    assert!(home.path().join("ready/bin/ops").is_file());
    assert_eq!(names(), ["publisher", "ready"]);

    // to a program it is one value: what init always said, the repository
    // as `repo add` says one, and what was installed as `install` says it
    let made = ok(init(Some(&good), &["--json"], "program", arm));
    assert_eq!(made.out.lines().count(), 1, "{}", made.out);
    let said = json(&made);
    assert_eq!(said["name"], "program");
    assert_eq!(said["path"], at("program"));
    assert_eq!(said["platform"], "linux-arm64");
    assert!(said["current"].is_boolean(), "{said}");
    assert_eq!(said.as_object().unwrap().len(), 6, "{said}");
    assert_eq!(said["repository"], *entry);
    assert_eq!(said["installed"]["operations"][0]["change"], "install");
    assert_eq!(said["installed"]["operations"][0]["package"], id);
    assert_eq!(said["installed"]["fetch"][0]["package"], id);
    assert!(said["installed"]["transaction"].is_string(), "{said}");
    assert_eq!(said["installed"]["marked"], serde_json::json!([]));
    assert_eq!(names(), ["program", "publisher", "ready"]);

    // Not at all. Each of these fails with the error it met and says that
    // a tree can be made empty, and leaves no tree and no name.
    let refused = |ran: Ran, name: &str, code: &str| -> Value {
        assert_eq!(ran.code, 1, "{name}: {}{}", ran.out, ran.err);
        let said = json(&ran);
        assert_eq!(said["error"]["code"], code, "{name}: {said}");
        let hint = said["error"]["hint"].as_str().unwrap();
        assert!(
            hint.starts_with("no tree was created: ") && hint.contains("`--empty`"),
            "{name}: {hint}"
        );
        assert!(!home.path().join(name).join(".ops").exists(), "{name}");
        assert_eq!(names(), ["program", "publisher", "ready"], "{name}");
        said
    };
    // where the repository is, is not looked up
    refused(
        init(
            Some(&good),
            &["--json", "--security", "offline"],
            "offline",
            arm,
        ),
        "offline",
        "invalid-request",
    );
    assert!(!home.path().join("offline").exists());
    // the publisher has no record of it
    let unlisted = zone("unlisted.json", None);
    refused(
        init(Some(&unlisted), &["--json"], "unlisted", arm),
        "unlisted",
        "no-such-repository",
    );
    assert!(!home.path().join("unlisted").exists());
    // its record says a place where no repository is: by then the tree was
    // made, and it is taken away
    let nowhere = zone(
        "nowhere.json",
        Some(&format!(
            "file://{}",
            at("nowhere/platform.engineering/pel")
        )),
    );
    let said = refused(
        init(Some(&nowhere), &["--json"], "lost", arm),
        "lost",
        "no-such-repository",
    );
    assert!(
        said["error"]["message"]
            .as_str()
            .unwrap()
            .starts_with("failed to refresh platform.engineering/pel: "),
        "{said}"
    );
    assert!(!home.path().join("lost").exists());
    // the repository has no `ops` for the tree's platform: by then the
    // repository was added and refreshed. The directories that were made
    // to put the tree in go with it.
    let other = &["--os", "linux", "--arch", "x8664"][..];
    refused(
        init(Some(&good), &["--json"], "deep/er/tree", other),
        "deep/er/tree",
        "unsolvable",
    );
    assert!(!home.path().join("deep").exists());
    // a directory that was there stays, with what it had and no more
    std::fs::create_dir_all(home.path().join("theirs/bin")).unwrap();
    std::fs::write(home.path().join("theirs/kept"), "mine\n").unwrap();
    std::fs::create_dir(home.path().join("bare")).unwrap();
    for name in ["theirs", "bare"] {
        refused(
            init(Some(&good), &["--json"], name, other),
            name,
            "unsolvable",
        );
    }
    let inside = |name: &str| -> Vec<String> {
        let mut inside: Vec<String> = std::fs::read_dir(home.path().join(name))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        inside.sort();
        inside
    };
    assert_eq!(inside("theirs"), ["bin", "kept"]);
    assert_eq!(inside("bare"), Vec::<String>::new());
    // to a person the hint is under the error
    let said = init(Some(&unlisted), &[], "unlisted", arm);
    assert_eq!((said.code, said.out.as_str()), (1, ""), "{}", said.err);
    assert!(said.err.starts_with("error: "), "{}", said.err);
    assert!(
        said.err.contains("\nhint: no tree was created: ") && said.err.contains("`--empty`"),
        "{}",
        said.err
    );

    // `--force` is what it was: the tree that is there is destroyed first,
    // after asking. But the repository is found before that, so where it
    // is not found the tree that is there is as it was
    let asked = init(Some(&good), &[], "ready", &[arm, &["--force"]].concat());
    assert_eq!(asked.code, 1);
    assert!(asked.err.contains("--yes"), "{}", asked.err);
    refused(
        init(
            Some(&unlisted),
            &["--json", "--yes"],
            "unfound",
            &[arm, &["--force"]].concat(),
        ),
        "unfound",
        "no-such-repository",
    );
    let kept = init(
        Some(&unlisted),
        &["--json", "--yes"],
        "ready",
        &[arm, &["--force"]].concat(),
    );
    assert_eq!(json(&kept)["error"]["code"], "no-such-repository");
    assert!(home.path().join("ready/bin/ops").is_file());
    assert_eq!(
        of("ready", &["list"])["installed"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    // and it is made over, ready
    std::fs::write(home.path().join("ready/kept"), "mine\n").unwrap();
    let over = ok(init(
        Some(&good),
        &["--json", "--yes"],
        "ready",
        &[arm, &["--force"]].concat(),
    ));
    assert_eq!(json(&over)["installed"]["operations"][0]["package"], id);
    assert_eq!(inside("ready"), [".ops", "bin", "kept"]);
    // one that is made over and cannot be made ready is gone, as it was
    // asked to be: what no package put there stays, and so does its name
    let gone = init(
        Some(&good),
        &["--json", "--yes"],
        "ready",
        &[other, &["--force"]].concat(),
    );
    assert_eq!(json(&gone)["error"]["code"], "unsolvable");
    assert_eq!(inside("ready"), ["kept"]);
    assert_eq!(names(), ["program", "publisher", "ready"]);
}

/// `apply` and `tree upgrade` register the tree they make as `tree init`
/// does: the first is the current tree, unless it is for another platform
/// than the machine's, which is said.
#[test]
fn what_makes_a_tree_for_another_platform_does_not_make_it_current() {
    use orbital::opki::{Certificate, Domain, dns};

    let home = tempfile::tempdir().unwrap();
    let at = |name: &str| home.path().join(name).to_str().unwrap().to_string();
    let (near, far) = platforms();
    let said = |name: &str| {
        format!(
            "note: tree {name} is for {}-{}, and this machine is {}-{}, so it was not made the current tree. To make it the current tree anyway, run `ops tree switch {name}`\n",
            far.0, far.1, near.0, near.1
        )
    };
    let path = "note: the current tree's bin directory is not on your PATH.";
    let current = || -> Vec<String> {
        json(&ops(home.path(), &["--json", "tree", "list"]))["trees"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|tree| tree["current"] == true)
            .map(|tree| tree["name"].as_str().unwrap().to_string())
            .collect()
    };
    let names = || -> Vec<String> {
        json(&ops(home.path(), &["--json", "tree", "list"]))["trees"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tree| tree["name"].as_str().unwrap().to_string())
            .collect()
    };

    // a repository of a.example with nothing in it, and the publisher's
    // records as a file
    let address = format!("file://{}", at("repo/a.example/main"));
    assert_eq!(ops(home.path(), &["repo", "init", &address]).code, 0);
    let keys = concat!(env!("CARGO_MANIFEST_DIR"), "/../testdata/vectors/keys");
    let certs: Vec<Certificate> = ["a-root", "a-issuer", "a-signer"]
        .iter()
        .map(|name| {
            let pem = std::fs::read_to_string(format!("{keys}/{name}.cert.pem")).unwrap();
            Certificate::from_pem(&pem).unwrap()
        })
        .collect();
    let domain: Domain = "a.example".parse().unwrap();
    let sets = dns::desired_records(&domain, &certs, 300, 255).unwrap();
    std::fs::write(at("zone.json"), serde_json::to_vec(&sets).unwrap()).unwrap();
    let treefile = |name: &str, (os, arch): (&str, &str)| {
        std::fs::write(
            at(name),
            format!(
                "amends \"orbital:/treefile.pkl\"\n\nos = \"{os}\"\narch = \"{arch}\"\n\nrepositories {{\n  new {{\n    address = \"{address}\"\n    channels {{ \"stable\" }}\n  }}\n}}\n"
            ),
        )
        .unwrap();
        at(name)
    };
    let (for_far, for_near) = (treefile("Far", far), treefile("Near", near));

    // applied: the first tree there is, for another platform, is registered
    // and no tree is current. What apply says to a program is of the
    // change, and says nothing of the registry, as it did not.
    let apply = |tree: &str, file: &str, json: bool| {
        let tree = at(tree);
        let mut args = vec!["--yes", "--tree", &tree, "apply", file, "--name"];
        args.push(tree.rsplit('/').next().unwrap());
        if json {
            args.insert(0, "--json");
        }
        ops_with(home.path(), &[("OPS_TEST_DNS", &at("zone.json"))], &args)
    };
    let made = apply("applied-far", &for_far, false);
    assert_eq!(made.code, 0, "{}", made.err);
    assert!(made.err.contains(&said("applied-far")), "{}", made.err);
    assert!(!made.err.contains(path), "{}", made.err);
    assert!(current().is_empty());
    let made = apply("applied-further", &for_far, true);
    assert_eq!(made.code, 0, "{}", made.err);
    assert!(json(&made).get("current").is_none());
    assert!(current().is_empty());
    // the first for this machine is the current one, as it was
    let made = apply("applied-near", &for_near, false);
    assert_eq!(made.code, 0, "{}", made.err);
    assert!(made.err.contains(path), "{}", made.err);
    assert!(!made.err.contains("was not made"), "{}", made.err);
    assert_eq!(current(), ["applied-near"]);
    assert_eq!(names(), ["applied-far", "applied-further", "applied-near"]);

    // upgraded: a tree as the old orbital left one, for each platform, in a
    // registry of its own
    let other = home.path().join("other");
    let upgrade = |name: &str, (os, arch): (&str, &str), file: &str| {
        let old = other.join(name);
        std::fs::create_dir_all(old.join(".ops")).unwrap();
        std::fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/v2/state-4096.db"),
            old.join(".ops/state.db"),
        )
        .unwrap();
        std::fs::write(
            old.join(".ops/tree.pkl"),
            format!("amends \"orbital:/tree.pkl\"\n\nos = \"{os}\"\narch = \"{arch}\"\n"),
        )
        .unwrap();
        ops_with(
            &other,
            &[("OPS_TEST_DNS", &at("zone.json"))],
            &[
                "--yes",
                "--tree",
                old.to_str().unwrap(),
                "tree",
                "upgrade",
                file,
                "--name",
                name,
            ],
        )
    };
    let listed = || json(&ops(&other, &["--json", "tree", "list"]))["trees"].clone();
    let done = upgrade("old-far", far, &for_far);
    assert_eq!(done.code, 0, "{}", done.err);
    assert!(done.out.contains("Upgraded the tree at "), "{}", done.out);
    assert!(done.err.contains(&said("old-far")), "{}", done.err);
    assert!(!done.err.contains(path), "{}", done.err);
    assert_eq!(listed()[0]["name"], "old-far");
    assert_eq!(listed()[0]["current"], false);
    let done = upgrade("old-near", near, &for_near);
    assert_eq!(done.code, 0, "{}", done.err);
    assert!(done.err.contains(path), "{}", done.err);
    assert!(!done.err.contains("was not made"), "{}", done.err);
    assert_eq!(listed()[1]["name"], "old-near");
    assert_eq!(listed()[1]["current"], true);
}
