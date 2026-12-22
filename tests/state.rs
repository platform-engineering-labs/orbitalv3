//! A tree's database against the rules in `Design.md`: what is installed,
//! and the paths that two packages cannot both have.
//!
//! The cases are the cross-implementation test vectors. The expected result
//! of each is worked out by hand from the rules. After changing the cases,
//! regenerate the file:
//!
//!     cargo test -- --ignored regenerate_vectors

#![cfg(feature = "tree")]

mod common;

use orbital::{
    Manifest, PackageName,
    tree::{Access, State},
};
use pelz::vectors::Layout;
use serde::{Deserialize, Serialize};

const BUILT: &str = "20261221T093000Z";
const DIGEST: &str = "sha512:cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e";
/// The transaction that installs, unless a step says another.
const TX: &str = "3NnzQ7g1lKPBDW6SDpUWZGSOIGd";
const LATER: &str = "3NnzQ7hukquUC5KuGBoKjcxB2D9";

/// One thing that is done.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Step {
    /// - `record`: `manifest` is installed, `requested` or not, by the
    ///   transaction `by`.
    /// - `forget`: `package` is taken out.
    /// - `freeze`, `thaw`, `ask`, `unask`: of `package`.
    /// - `owners`: who has something at `path`.
    /// - `clashes`: the paths the packages `manifests` cannot have, with
    ///   `leaving` removed.
    op: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    manifest: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    requested: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    package: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    path: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    manifests: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    leaving: Vec<String>,
}

/// A package as it is recorded.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Held {
    id: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    requested: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    frozen: bool,
    by: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Outcome {
    /// What each step gave. `record` and `forget` give `ok`. `freeze`,
    /// `thaw`, `ask` and `unask` give `changed` or `same`. `owners` gives
    /// each package and what it has, `a.example/app file`, with `, `
    /// between, or `none`. `clashes` gives each clash as it is written, with
    /// ` | ` between, or `none`. An error is its code.
    steps: Vec<String>,
    /// What is installed at the end, in order.
    installed: Vec<Held>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Case {
    name: String,
    steps: Vec<Step>,
    expect: Outcome,
}

impl Step {
    fn run(&self, state: &mut State) -> orbital::Result<String> {
        let package = || -> PackageName { self.package.as_deref().unwrap().parse().unwrap() };
        let flag = |changed: bool| match changed {
            true => "changed".to_string(),
            false => "same".to_string(),
        };
        Ok(match self.op.as_str() {
            "record" => {
                let manifest = Manifest::from_json(self.manifest.as_deref().unwrap().as_bytes())?;
                let by = self.by.as_deref().unwrap().parse()?;
                state.record(&manifest, self.requested, &by)?;
                "ok".to_string()
            }
            "forget" => {
                state.forget(&package())?;
                "ok".to_string()
            }
            "freeze" => flag(state.set_frozen(&package(), true)?),
            "thaw" => flag(state.set_frozen(&package(), false)?),
            "ask" => flag(state.set_requested(&package(), true)?),
            "unask" => flag(state.set_requested(&package(), false)?),
            "owners" => {
                let owners = state.owners(&self.path.as_deref().unwrap().parse()?)?;
                let listed: Vec<String> = owners
                    .iter()
                    .map(|(name, kind)| format!("{name} {kind}"))
                    .collect();
                match listed.is_empty() {
                    true => "none".to_string(),
                    false => listed.join(", "),
                }
            }
            "clashes" => {
                let mut manifests = Vec::new();
                for text in &self.manifests {
                    manifests.push(Manifest::from_json(text.as_bytes())?);
                }
                let incoming: Vec<&Manifest> = manifests.iter().collect();
                let leaving: Vec<PackageName> = self
                    .leaving
                    .iter()
                    .map(|name| name.parse().unwrap())
                    .collect();
                let clashes = state.clashes(&incoming, &leaving)?;
                let listed: Vec<String> = clashes.iter().map(ToString::to_string).collect();
                match listed.is_empty() {
                    true => "none".to_string(),
                    false => listed.join(" | "),
                }
            }
            other => panic!("unknown step {other}"),
        })
    }
}

impl Case {
    fn run(&self) -> Outcome {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.db");
        let mut state = State::open(&path, Access::Writable).unwrap();
        let steps = self
            .steps
            .iter()
            .map(|step| {
                step.run(&mut state)
                    .unwrap_or_else(|error| pelz::Code::code(&error).to_string())
            })
            .collect();
        // what is read is what the file holds once it is closed
        drop(state);
        let state = State::open(&path, Access::ReadOnly).unwrap();
        let installed = state
            .installed()
            .unwrap()
            .into_iter()
            .map(|package| {
                let record = state.get(&package.header.package_name()).unwrap().unwrap();
                assert_eq!(record.manifest.header(), &package.header);
                assert_eq!(
                    (record.requested, record.frozen),
                    (package.requested, package.frozen)
                );
                Held {
                    id: package.header.id().unwrap().to_string(),
                    requested: package.requested,
                    frozen: package.frozen,
                    by: record.installed_by.to_string(),
                }
            })
            .collect();
        Outcome { steps, installed }
    }
}

// --- writing a case ---

fn full(name: &str) -> String {
    match name.contains('/') {
        true => name.to_string(),
        false => format!("a.example/{name}"),
    }
}

/// The manifest of the package `short`, like `app@1.0.0`, with the contents
/// written short: `d:bin` is a directory, `f:bin/app` a file, `l:bin/a` a
/// symlink.
fn manifest(short: &str, contents: &[&str]) -> String {
    let (name, version) = short.split_once('@').unwrap();
    let name: PackageName = full(name).parse().unwrap();
    let header = format!(
        r#""v":1,"name":"{}","version":"{version}_{BUILT}","publisher":"{}","arch":"arm64","os":"linux","summary":"","description":"","requirements":[],"metadata":{{}}"#,
        name.name, name.publisher
    );
    let mut actions: Vec<(String, String)> = contents
        .iter()
        .map(|short| {
            let (kind, path) = short.split_once(':').unwrap();
            let action = match kind {
                "d" => format!(r#"{{"type":"Dir","path":"{path}","owner":"root","group":"root","mode":"0755"}}"#),
                "f" => format!(r#"{{"type":"File","path":"{path}","owner":"root","group":"root","mode":"0644","digest":"{DIGEST}","offset":0,"csize":0,"size":0}}"#),
                "l" => format!(r#"{{"type":"SymLink","path":"{path}","owner":"root","group":"root","target":"x"}}"#),
                other => panic!("{other}"),
            };
            (path.to_string(), action)
        })
        .collect();
    actions.sort();
    let actions: Vec<String> = actions.into_iter().map(|(_, action)| action).collect();
    let text = format!(r#"{{{header},"actions":[{}]}}"#, actions.join(","));
    // as a manifest is written
    Manifest::from_json(text.as_bytes()).unwrap().to_json()
}

fn id(short: &str) -> String {
    let (name, version) = short.split_once('@').unwrap();
    format!("{}@{version}_{BUILT}", full(name))
}

fn record(short: &str, contents: &[&str]) -> Step {
    Step {
        op: "record".to_string(),
        manifest: Some(manifest(short, contents)),
        by: Some(TX.to_string()),
        ..Step::default()
    }
}

fn asked(mut step: Step) -> Step {
    step.requested = true;
    step
}

fn by(mut step: Step, transaction: &str) -> Step {
    step.by = Some(transaction.to_string());
    step
}

fn of(op: &str, package: &str) -> Step {
    Step {
        op: op.to_string(),
        package: Some(full(package)),
        ..Step::default()
    }
}

fn owners(path: &str) -> Step {
    Step {
        op: "owners".to_string(),
        path: Some(path.to_string()),
        ..Step::default()
    }
}

fn clashes(manifests: &[String], leaving: &[&str]) -> Step {
    Step {
        op: "clashes".to_string(),
        manifests: manifests.to_vec(),
        leaving: leaving.iter().map(|name| full(name)).collect(),
        ..Step::default()
    }
}

fn held(short: &str) -> Held {
    Held {
        id: id(short),
        requested: false,
        frozen: false,
        by: TX.to_string(),
    }
}

fn case(name: &str, steps: Vec<Step>, gave: &[&str], installed: Vec<Held>) -> Case {
    Case {
        name: name.to_string(),
        steps,
        expect: Outcome {
            steps: gave.iter().map(ToString::to_string).collect(),
            installed,
        },
    }
}

fn cases() -> Vec<Case> {
    let app = &["d:bin", "f:bin/app"];
    vec![
        // --- what is installed ---
        case(
            "a-package-is-recorded",
            vec![
                asked(record("app@1.0.0", app)),
                owners("bin/app"),
                owners("bin"),
                owners("lib"),
            ],
            &["ok", "a.example/app file", "a.example/app dir", "none"],
            vec![Held {
                requested: true,
                ..held("app@1.0.0")
            }],
        ),
        case(
            "packages-are-in-the-order-of-their-names",
            vec![
                record("b.example/app@1.0.0", &[]),
                record("zeta@1.0.0", &[]),
                record("app@1.0.0", &[]),
            ],
            &["ok", "ok", "ok"],
            vec![
                held("app@1.0.0"),
                held("zeta@1.0.0"),
                held("b.example/app@1.0.0"),
            ],
        ),
        case(
            "two-publishers-packages-of-one-name",
            vec![
                record("app@1.0.0", &["f:bin/a"]),
                record("b.example/app@2.0.0", &["f:bin/b"]),
                owners("bin/a"),
                owners("bin/b"),
            ],
            &["ok", "ok", "a.example/app file", "b.example/app file"],
            vec![held("app@1.0.0"), held("b.example/app@2.0.0")],
        ),
        case(
            "another-version-takes-the-place-of-the-one-recorded",
            vec![
                asked(record("app@1.0.0", &["f:bin/old", "f:bin/app"])),
                by(record("app@2.0.0", &["f:bin/app", "f:bin/new"]), LATER),
                owners("bin/old"),
                owners("bin/new"),
            ],
            &["ok", "ok", "none", "a.example/app file"],
            // asked for or not is as the later one says
            vec![Held {
                by: LATER.to_string(),
                ..held("app@2.0.0")
            }],
        ),
        case(
            "a-frozen-package-that-is-replaced-stays-frozen",
            vec![
                record("app@1.0.0", app),
                of("freeze", "app"),
                record("app@2.0.0", app),
            ],
            &["ok", "changed", "ok"],
            vec![Held {
                frozen: true,
                ..held("app@2.0.0")
            }],
        ),
        case(
            "a-package-is-forgotten-with-its-paths",
            vec![
                record("app@1.0.0", app),
                record("lib@1.0.0", &["d:bin", "f:bin/lib"]),
                of("forget", "app"),
                owners("bin/app"),
                owners("bin"),
                of("forget", "app"),
            ],
            &[
                "ok",
                "ok",
                "ok",
                "none",
                "a.example/lib dir",
                "not-installed",
            ],
            vec![held("lib@1.0.0")],
        ),
        case(
            "freezing-and-thawing",
            vec![
                record("app@1.0.0", app),
                of("freeze", "app"),
                of("freeze", "app"),
                of("thaw", "app"),
                of("thaw", "app"),
                of("freeze", "app"),
                // only what is installed is frozen
                of("freeze", "lib"),
                of("thaw", "lib"),
            ],
            &[
                "ok",
                "changed",
                "same",
                "changed",
                "same",
                "changed",
                "not-installed",
                "not-installed",
            ],
            vec![Held {
                frozen: true,
                ..held("app@1.0.0")
            }],
        ),
        case(
            "asked-for-or-brought-in",
            vec![
                record("app@1.0.0", app),
                of("ask", "app"),
                of("ask", "app"),
                asked(record("lib@1.0.0", &[])),
                of("unask", "lib"),
                of("ask", "none"),
            ],
            &["ok", "changed", "same", "ok", "changed", "not-installed"],
            vec![
                Held {
                    requested: true,
                    ..held("app@1.0.0")
                },
                held("lib@1.0.0"),
            ],
        ),
        case(
            "a-directory-that-two-packages-have",
            vec![
                record("app@1.0.0", &["d:share", "f:share/a"]),
                record("lib@1.0.0", &["d:share", "f:share/b"]),
                owners("share"),
            ],
            &["ok", "ok", "a.example/app dir, a.example/lib dir"],
            vec![held("app@1.0.0"), held("lib@1.0.0")],
        ),
        // --- paths that two packages cannot both have ---
        case(
            "two-that-are-coming-have-one-file",
            vec![clashes(
                &[
                    manifest("app@1.0.0", &["f:bin/tool"]),
                    manifest("lib@1.0.0", &["f:bin/tool"]),
                ],
                &[],
            )],
            &["bin/tool: a.example/app has a file, and a.example/lib has a file"],
            vec![],
        ),
        case(
            "two-that-are-coming-have-one-directory",
            vec![clashes(
                &[
                    manifest("app@1.0.0", &["d:bin", "f:bin/a"]),
                    manifest("lib@1.0.0", &["d:bin", "f:bin/b"]),
                    // and one that has it only because it has something in it
                    manifest("tool@1.0.0", &["f:bin/c"]),
                ],
                &[],
            )],
            &["none"],
            vec![],
        ),
        case(
            "a-file-where-another-has-a-directory",
            vec![clashes(
                &[
                    manifest("app@1.0.0", &["f:share"]),
                    manifest("lib@1.0.0", &["d:share"]),
                ],
                &[],
            )],
            &["share: a.example/app has a file, and a.example/lib has a dir"],
            vec![],
        ),
        case(
            "a-file-where-another-has-something-beneath",
            vec![clashes(
                &[
                    manifest("app@1.0.0", &["f:share"]),
                    manifest("lib@1.0.0", &["f:share/doc/a"]),
                ],
                &[],
            )],
            &["share: a.example/app has a file, and a.example/lib has what is beneath it"],
            vec![],
        ),
        case(
            "a-symlink-where-another-has-a-directory",
            vec![clashes(
                &[
                    manifest("app@1.0.0", &["l:lib"]),
                    manifest("lib@1.0.0", &["d:lib"]),
                ],
                &[],
            )],
            &["lib: a.example/app has a symlink, and a.example/lib has a dir"],
            vec![],
        ),
        case(
            "more-than-one-clash-in-order",
            vec![clashes(
                &[
                    manifest("zed@1.0.0", &["f:bin/a", "f:etc/z"]),
                    manifest("app@1.0.0", &["f:bin/a", "l:etc/z"]),
                    manifest("b.example/app@1.0.0", &["f:bin/a"]),
                ],
                &[],
            )],
            &[
                "bin/a: a.example/app has a file, and a.example/zed has a file | \
               bin/a: a.example/app has a file, and b.example/app has a file | \
               bin/a: a.example/zed has a file, and b.example/app has a file | \
               etc/z: a.example/app has a symlink, and a.example/zed has a file",
            ],
            vec![],
        ),
        case(
            "one-that-is-coming-and-one-that-is-installed",
            vec![
                record("app@1.0.0", &["d:bin", "f:bin/tool"]),
                clashes(&[manifest("lib@1.0.0", &["d:bin", "f:bin/tool"])], &[]),
                // the directory they both have is no clash
                clashes(&[manifest("lib@1.0.0", &["d:bin", "f:bin/other"])], &[]),
            ],
            &[
                "ok",
                "bin/tool: a.example/app has a file, and a.example/lib has a file",
                "none",
            ],
            vec![held("app@1.0.0")],
        ),
        case(
            "what-is-leaving-is-not-in-the-way",
            vec![
                record("app@1.0.0", &["f:bin/tool"]),
                clashes(&[manifest("lib@1.0.0", &["f:bin/tool"])], &["app"]),
            ],
            &["ok", "none"],
            vec![held("app@1.0.0")],
        ),
        case(
            "a-package-takes-the-place-of-its-own-name",
            vec![
                record("app@1.0.0", &["f:bin/tool"]),
                clashes(&[manifest("app@2.0.0", &["f:bin/tool", "f:bin/more"])], &[]),
                // and not of another publisher's of that name
                clashes(&[manifest("b.example/app@2.0.0", &["f:bin/tool"])], &[]),
            ],
            &[
                "ok",
                "none",
                "bin/tool: a.example/app has a file, and b.example/app has a file",
            ],
            vec![held("app@1.0.0")],
        ),
        case(
            "a-file-where-something-installed-is-beneath",
            vec![
                record("app@1.0.0", &["f:share/doc/a"]),
                clashes(&[manifest("lib@1.0.0", &["f:share"])], &[]),
                clashes(&[manifest("lib@1.0.0", &["l:share/doc"])], &[]),
                // a path that only starts the same way is another path
                clashes(&[manifest("lib@1.0.0", &["f:share/do", "f:shar"])], &[]),
            ],
            &[
                "ok",
                "share: a.example/app has what is beneath it, and a.example/lib has a file",
                "share/doc: a.example/app has what is beneath it, and a.example/lib has a symlink",
                "none",
            ],
            vec![held("app@1.0.0")],
        ),
        case(
            "something-beneath-a-file-that-is-installed",
            vec![
                record("app@1.0.0", &["f:share", "l:lib"]),
                clashes(&[manifest("lib@1.0.0", &["f:share/doc/a", "f:lib/x"])], &[]),
            ],
            &[
                "ok",
                "lib: a.example/app has a symlink, and a.example/lib has what is beneath it | \
                 share: a.example/app has a file, and a.example/lib has what is beneath it",
            ],
            vec![held("app@1.0.0")],
        ),
    ]
}

vector_tests!("testdata/vectors/state.json", Layout::Pretty);

#[test]
fn a_database_is_read_by_everybody_and_made_only_to_be_changed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.db");
    let code = |result: orbital::Result<State>| match result {
        Ok(_) => "ok",
        Err(error) => pelz::Code::code(&error),
    };
    // one that is not there is not made to be read
    assert_eq!(code(State::open(&path, Access::ReadOnly)), "io");
    assert!(!path.exists());
    assert_eq!(code(State::open(&path, Access::Writable)), "ok");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o644);
    }
    // and nothing is beside it once it is closed
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    // what only reads does not change it
    let mut reader = State::open(&path, Access::ReadOnly).unwrap();
    let manifest = Manifest::from_json(manifest("app@1.0.0", &[]).as_bytes()).unwrap();
    let error = reader
        .record(&manifest, false, &TX.parse().unwrap())
        .unwrap_err();
    assert_eq!(pelz::Code::code(&error), "database");
    // a file that is not a tree's database is not taken for one
    std::fs::write(&path, "not a database, and long enough to be read as one").unwrap();
    assert_eq!(code(State::open(&path, Access::ReadOnly)), "invalid-tree");
    assert_eq!(code(State::open(&path, Access::Writable)), "invalid-tree");
}
