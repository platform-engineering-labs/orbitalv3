//! `setup.sh`, run against answers that are files: what a resolver would
//! say, and the program a record points at. Nothing reaches a network.

use std::{path::Path, process::Command};

struct Ran {
    code: i32,
    err: String,
}

/// The SHA-512 of a file, as the machine's own tool says it.
fn sha512(path: &Path) -> String {
    let tool = |name: &str, args: &[&str]| {
        Command::new(name)
            .args(args)
            .arg(path)
            .output()
            .ok()
            .filter(|output| output.status.success())
            .map(|output| String::from_utf8(output.stdout).unwrap())
    };
    let said = tool("sha512sum", &[])
        .or_else(|| tool("shasum", &["-a", "512"]))
        .expect("sha512sum or shasum");
    said.split_whitespace().next().unwrap().to_string()
}

/// What a resolver answers, as JSON: the records, and whether it validated.
fn answer(records: &[String], validated: bool) -> String {
    let data: Vec<String> = records
        .iter()
        .map(|record| {
            // a record is sent as strings of at most 255 bytes
            let (first, rest) = record.split_at(record.len().min(200));
            format!(
                r#"{{"name":"ops._sig._opki.a.example","type":16,"TTL":300,"data":"\"{first}\" \"{rest}\""}}"#
            )
        })
        .collect();
    format!(
        r#"{{"Status": 0,"TC":false,"AD": {validated},"Question":[{{"name":"x","type":16}}],"Answer":[{}]}}"#,
        data.join(",")
    )
}

fn machine() -> (&'static str, &'static str) {
    let os = match std::env::consts::OS {
        "macos" => "darwin",
        other => other,
    };
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x8664",
        "aarch64" => "arm64",
        other => other,
    };
    (os, arch)
}

fn setup(home: &Path, resolvers: &str, args: &[&str]) -> Ran {
    let output = Command::new("sh")
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/setup.sh"))
        .args(args)
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("OPS_AUTHORITY", "a.example")
        .env("OPS_SETUP_RESOLVERS", resolvers)
        .env("OPS_SETUP_ALLOW_FILE", "1")
        .env(
            "OPS_REPOSITORY",
            format!("file://{}/repo/a.example/main", home.display()),
        )
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    Ran {
        code: output.status.code().unwrap(),
        err: String::from_utf8(output.stderr).unwrap(),
    }
}

#[test]
fn the_program_is_found_checked_and_a_tree_is_made_with_it() {
    let home = tempfile::tempdir().unwrap();
    let program = Path::new(env!("CARGO_BIN_EXE_ops"));
    let digest = sha512(program);
    let (os, arch) = machine();
    let record = |version: &str, uri: &str, digest: &str, os: &str, arch: &str| {
        format!(
            "v=opki1; k=sig; u={uri}; alg=ed25519; id=24a4; at=1798018200; d=sha512:{digest}; s=AAAA; ver={version}; os={os}; arch={arch}"
        )
    };
    let here = format!("file://{}", program.display());
    let records = [
        // an older one, which is not at a place that could be fetched
        record("1.9.0", "file:///nowhere/old", &digest, os, arch),
        record("1.10.0", &here, &digest, os, arch),
        // a newer one, for another machine
        record("2.0.0", "file:///nowhere/other", &digest, "plan9", arch),
    ];
    let at = |name: &str| home.path().join(name);
    std::fs::write(at("good.json"), answer(&records, true)).unwrap();
    std::fs::write(at("unvalidated.json"), answer(&records, false)).unwrap();
    let url = |name: &str| format!("file://{}", at(name).display());

    // the first resolver does not answer, the second did not validate, and
    // the third did: the highest version for this machine is taken, 1.10.0
    // and not 1.9.0, which a comparison of text would take
    let tree = at("tree");
    let resolvers = format!(
        "{} {} {}",
        url("absent.json"),
        url("unvalidated.json"),
        url("good.json")
    );
    let ran = setup(
        home.path(),
        &resolvers,
        &["--yes", "--name", "first", "--path", tree.to_str().unwrap()],
    );
    assert!(ran.err.contains("Downloading ops 1.10.0"), "{}", ran.err);
    assert!(ran.err.contains("Verified ops 1.10.0"), "{}", ran.err);
    // the tree is made and given the repository, with the program that was
    // fetched
    assert!(tree.join(".ops").is_dir());
    let listed = Command::new(program)
        .args(["--json", "--tree", tree.to_str().unwrap(), "repo", "list"])
        .env("HOME", home.path())
        .output()
        .unwrap();
    assert!(
        String::from_utf8(listed.stdout)
            .unwrap()
            .contains("a.example/main"),
        "{}",
        ran.err
    );
    // and `ops` is installed into it as a package, which here goes no
    // further than looking its publisher up: nothing is published for the
    // name that stands in for one, and nothing was put in the tree by hand
    assert_eq!(ran.code, 1, "{}", ran.err);
    assert!(ran.err.contains("a.example"), "{}", ran.err);
    assert!(!tree.join("bin/ops").exists());

    // an answer that was not validated is not taken, whatever it says
    let ran = setup(
        home.path(),
        &url("unvalidated.json"),
        &["--yes", "--path", at("no").to_str().unwrap()],
    );
    assert_eq!(ran.code, 1);
    assert!(ran.err.contains("validated"), "{}", ran.err);
    assert!(!at("no").exists());

    // a program that is not what the record says is not run
    let wrong = [record("3.0.0", &here, &"0".repeat(128), os, arch)];
    std::fs::write(at("wrong.json"), answer(&wrong, true)).unwrap();
    let ran = setup(
        home.path(),
        &url("wrong.json"),
        &["--yes", "--path", at("no").to_str().unwrap()],
    );
    assert_eq!(ran.code, 1);
    assert!(
        ran.err.contains("checksum mismatch for ops 3.0.0"),
        "{}",
        ran.err
    );
    assert!(!at("no").exists());

    // What `ops` is installed from is a request, as `ops install` takes
    // one: `orbital` where none is given, and with a version the version of
    // ops that is downloaded too, in the place of the newest.
    let asked = |request: &[&str]| {
        let mut args = vec![
            "--yes".to_string(),
            "--path".to_string(),
            at("asked").to_str().unwrap().to_string(),
        ];
        args.extend(request.iter().map(ToString::to_string));
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        setup(home.path(), &url("good.json"), &args)
    };
    // the version that is named, and not the newest: here one that is at
    // no place it could be fetched from, so that it is seen which was taken
    let ran = asked(&["orbital@1.9.0"]);
    assert_eq!(ran.code, 1);
    assert!(ran.err.contains("ops 1.9.0"), "{}", ran.err);
    assert!(!ran.err.contains("1.10.0"), "{}", ran.err);
    // with its publisher, and with the build that is asked for after it
    for request in [
        "a.example/orbital@1.10.0",
        "orbital@1.10.0_20261230T000000Z",
    ] {
        let ran = asked(&[request]);
        assert!(
            ran.err.contains("Verified ops 1.10.0"),
            "{request}: {}",
            ran.err
        );
    }
    // one that is not published is said to be none
    let ran = asked(&["orbital@4.0.0"]);
    assert_eq!(ran.code, 1);
    assert!(
        ran.err.contains("has not published ops 4.0.0"),
        "{}",
        ran.err
    );
    // what is no request is refused before anything is looked up
    for (request, said) in [
        (&["orbital@"][..], "names no version"),
        (&["@1.0.0"], "names no package"),
        (&["orbital@latest"], "does not name a version"),
        (&["orbital@1.0"], "does not name a version"),
        (&["a/b/c"], "does not name a package"),
        (&["orbital", "other"], "more than one request"),
        (&["orbital@v1.10.0"], "does not name a version"),
        (&["--version", "1.10.0"], "unknown option"),
        // what follows a -- is for a Treefile's properties, and needs one
        (&["--", "--channel", "beta"], "no Treefile was given"),
        (&["--channel-of", "beta"], "after a --"),
        // and a Treefile is laid over a tree only where there is one
        (&["--layer"], "--layer needs a Treefile"),
    ] {
        let ran = asked(request);
        assert_eq!(ran.code, 1, "{request:?}");
        assert!(ran.err.contains(said), "{request:?}: {}", ran.err);
    }

    // A resolver that is not asked over https is not asked: what it says
    // of having validated is worth what the connection to it is.
    for resolver in ["http://resolver.example/dns-query", "resolver.example"] {
        let ran = setup(
            home.path(),
            resolver,
            &["--yes", "--path", at("no").to_str().unwrap()],
        );
        assert_eq!(ran.code, 1, "{resolver}");
        assert!(
            ran.err.contains("only https is allowed"),
            "{resolver}: {}",
            ran.err
        );
    }
    assert!(!at("no").exists());

    // with nobody to ask, and nothing said, nothing is made
    let ran = setup(home.path(), &url("good.json"), &[]);
    assert_eq!(ran.code, 1);
    assert!(ran.err.contains("--path"), "{}", ran.err);

    // A tree that Orbital 0.2 made is upgraded where it is, and only where
    // that was asked for. Here it goes no further than `ops tree upgrade`
    // refreshing the repository, which needs the publisher looked up: so it
    // is seen that the script took that way, and that a tree whose upgrade
    // could not be made ready is as it was.
    let old = at("old");
    std::fs::create_dir_all(old.join(".ops")).unwrap();
    std::fs::copy(
        concat!(env!("CARGO_MANIFEST_DIR"), "/tests/v2/state-4096.db"),
        old.join(".ops/state.db"),
    )
    .unwrap();
    std::fs::write(
        old.join(".ops/tree.pkl"),
        format!("amends \"orbital:/tree.pkl\"\n\nos = \"{os}\"\narch = \"{arch}\"\n"),
    )
    .unwrap();
    let state = std::fs::read(old.join(".ops/state.db")).unwrap();
    let path = ["--path", old.to_str().unwrap()];
    let ran = setup(home.path(), &url("good.json"), &path);
    assert_eq!(ran.code, 1);
    assert!(ran.err.contains("made by Orbital 0.2"), "{}", ran.err);
    assert!(ran.err.contains("pass --yes to upgrade it"), "{}", ran.err);
    let ran = setup(home.path(), &url("good.json"), &["--yes", path[0], path[1]]);
    assert_eq!(ran.code, 1, "{}", ran.err);
    assert!(ran.err.contains("The tree was not changed"), "{}", ran.err);
    assert_eq!(std::fs::read(old.join(".ops/state.db")).unwrap(), state);
    assert!(!old.join(".ops-v2").exists() && !old.join(".ops-upgrade").exists());

    // The repository is given by its short name, where what is said has no
    // :// in it, and the Treefile the script writes says it by `name`. One
    // that is no short name is refused as one, with nothing looked up and
    // no tree made: by `address` it would be refused as no URI.
    let named = at("named");
    let by = |repository: &str| {
        setup(
            home.path(),
            &url("good.json"),
            &[
                "--yes",
                "--path",
                named.to_str().unwrap(),
                "--repo",
                repository,
            ],
        )
    };
    let ran = by("main");
    assert_eq!(ran.code, 1, "{}", ran.err);
    assert!(ran.err.contains("short name"), "{}", ran.err);
    assert!(!ran.err.contains("is not a URI"), "{}", ran.err);
    assert!(!named.exists());
    // One that is a short name is looked up before a tree is made: the
    // name that stands in for a publisher here has no records, so no tree
    // is made, where by its address one was made before the publisher was
    // looked up.
    let ran = by("a.example/main");
    assert_eq!(ran.code, 1, "{}", ran.err);
    assert!(ran.err.contains("a.example"), "{}", ran.err);
    assert!(!named.exists());
    // and by its address it is as it was: the tree is made, with it
    let ran = by(&format!(
        "file://{}/repo/a.example/main",
        home.path().display()
    ));
    assert_eq!(ran.code, 1, "{}", ran.err);
    assert!(named.join(".ops").is_dir(), "{}", ran.err);
    let listed = Command::new(program)
        .args(["--json", "--tree", named.to_str().unwrap(), "repo", "list"])
        .env("HOME", home.path())
        .output()
        .unwrap();
    let listed = String::from_utf8(listed.stdout).unwrap();
    assert!(listed.contains("\"by_name\":false"), "{listed}");

    // and what is neither kind of tree is left alone
    let neither = at("neither");
    std::fs::create_dir_all(neither.join(".ops")).unwrap();
    let ran = setup(
        home.path(),
        &url("good.json"),
        &["--yes", "--path", neither.to_str().unwrap()],
    );
    assert_eq!(ran.code, 1);
    assert!(ran.err.contains("cannot read"), "{}", ran.err);
}
